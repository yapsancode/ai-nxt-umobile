//! Telegram on the dispatch and settings routes, against a fake bot. Nothing real is called.

use super::testkit::*;
use crate::telegram::Telegram;
use axum::routing::post;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::timeout;

/// A local bot that records every message and answers `ok` with the given value.
async fn fake_bot(ok: bool) -> (Telegram, UnboundedReceiver<Value>, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/bot1:fake/sendMessage", listener.local_addr().unwrap());
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let bot = Router::new().route(
        "/bot1:fake/sendMessage",
        post(move |axum::Json(payload): axum::Json<Value>| {
            let tx = tx.clone();
            async move {
                tx.send(payload).unwrap();
                axum::Json(json!({ "ok": ok }))
            }
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, bot).await.unwrap() });
    (
        Telegram::with_client(crate::telegram::http_client(), endpoint, -42),
        rx,
        server,
    )
}

async fn wait_for_delivery(app: &Router, want: &str) {
    timeout(Duration::from_secs(3), async {
        loop {
            let (_, tasks) = call(app, get("/api/tasks")).await;
            if tasks.as_array().unwrap().last().unwrap()["telegram"] == want {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("delivery status");
}

#[tokio::test]
async fn telegram_is_off_by_default_dispatch_shows_no_delivery() {
    let (app, state) = app();
    assert!(state.telegram().is_none());
    let (_, t) = call(&app, post_json("/api/dispatch", json!({"action": "open_lane_2"}))).await;
    assert_eq!(t["status"], "sent");
    assert!(t.get("telegram").is_none());
    let (_, s) = call(&app, get("/api/settings")).await;
    assert_eq!(
        (s["telegram_on"].clone(), s["telegram_token_set"].clone()),
        (json!(false), json!(false))
    );
    let (_, r) = call(&app, post_json("/api/settings/telegram-test", json!({}))).await;
    assert_eq!(r["ok"], false);
    assert!(r["message"].as_str().unwrap().contains("Telegram is off"));
}

#[tokio::test]
async fn dispatch_sends_one_short_message_and_ack_done_stay_silent() {
    let (app, state) = app();
    let (bot, mut messages, server) = fake_bot(true).await;
    *state.telegram_override.lock().unwrap() = Some(bot);
    let (_, t) = call(&app, post_json("/api/dispatch", json!({"action": "open_lane_2"}))).await;
    assert_eq!(t["telegram"], "pending");
    let sent = timeout(Duration::from_secs(3), messages.recv()).await.unwrap().unwrap();
    assert_eq!(sent["chat_id"], -42);
    let text = sent["text"].as_str().unwrap();
    assert!(text.contains("SCENARIO") && text.contains("Task #1") && text.contains("Queue brief · built-in"));
    wait_for_delivery(&app, "sent").await;
    for step in ["ack", "done"] {
        let (st, _) = call(&app, post_json(&format!("/api/tasks/1/{step}"), json!({}))).await;
        assert_eq!(st, StatusCode::OK);
    }
    assert!(messages.try_recv().is_err());
    server.abort();
}

#[tokio::test]
async fn closing_a_checkout_is_dispatched_to_telegram_too() {
    let (app, state) = app();
    let (bot, mut messages, server) = fake_bot(true).await;
    *state.telegram_override.lock().unwrap() = Some(bot);
    {
        let mut floor = state.lock();
        floor.sim.apply_action(proto::WhatIfId::OpenLane2);
        floor.advance(4000);
    }
    let (st, t) = call(&app, post_json("/api/dispatch", json!({"action": "close_checkout"}))).await;
    assert_eq!(st, StatusCode::OK, "{t}");
    let sent = timeout(Duration::from_secs(3), messages.recv()).await.unwrap().unwrap();
    assert!(sent["text"].as_str().unwrap().contains("Close"));
    server.abort();
}

#[tokio::test]
async fn an_unconfirmed_send_is_shown_and_never_blocks_the_dispatch() {
    let (app, state) = app();
    let (bot, mut messages, server) = fake_bot(false).await;
    *state.telegram_override.lock().unwrap() = Some(bot);
    let (st, _) = call(&app, post_json("/api/dispatch", json!({"action": "fold_line"}))).await;
    assert_eq!(st, StatusCode::OK);
    messages.recv().await.unwrap();
    wait_for_delivery(&app, "unconfirmed").await;
    assert_eq!(state.lock().tasks[0].status, crate::state::TaskStatus::Sent);
    server.abort();
}

#[tokio::test]
async fn a_task_closed_before_the_send_is_skipped() {
    let (app, state) = app();
    let (bot, mut messages, server) = fake_bot(true).await;
    *state.telegram_override.lock().unwrap() = Some(bot);
    let (_, _) = call(&app, post_json("/api/dispatch", json!({"action": "open_lane_2"}))).await;
    let (st, _) = call(&app, post_json("/api/tasks/1/done", json!({}))).await;
    assert_eq!(st, StatusCode::OK);
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Either order is valid; what matters is that the status is final and consistent.
    let delivery = state.lock().tasks[0].telegram;
    let sent = messages.try_recv().is_ok();
    assert_eq!(sent, delivery == Some(crate::telegram::Delivery::Sent), "{delivery:?}");
    server.abort();
}

#[tokio::test]
async fn settings_save_telegram_masked_and_test_message_goes_through_the_bot() {
    let (app, state) = app();
    let token = "123456789:AAH-secret_token_value";
    let (st, s) = call(
        &app,
        post_json(
            "/api/settings",
            json!({"telegram_token": token, "telegram_chat_id": "-100777"}),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        (s["telegram_on"].clone(), s["telegram_chat_id"].clone()),
        (json!(true), json!("-100777"))
    );
    assert!(!s.to_string().contains("secret_token_value"));
    let (_, again) = call(&app, get("/api/settings")).await;
    assert!(again["telegram_token_hint"].as_str().unwrap().contains('…'));
    assert!(!again.to_string().contains("secret_token_value"));
    let (st, err) = call(&app, post_json("/api/settings", json!({"telegram_token": "oops"}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert!(!err.to_string().contains("oops"));
    let (bot, mut messages, server) = fake_bot(true).await;
    *state.telegram_override.lock().unwrap() = Some(bot);
    let (_, r) = call(&app, post_json("/api/settings/telegram-test", json!({}))).await;
    assert_eq!(r["ok"], true);
    assert!(
        messages.recv().await.unwrap()["text"]
            .as_str()
            .unwrap()
            .contains("test message")
    );
    server.abort();
}

/// A fake OpenAI-compatible endpoint that always answers `reply`; returns its `/v1` base URL.
async fn fake_ai(reply: &'static str) -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let ai = Router::new().route(
        "/v1/chat/completions",
        post(move || async move { axum::Json(json!({"choices": [{"message": {"content": reply}}]})) }),
    );
    (
        url,
        tokio::spawn(async move { axum::serve(listener, ai).await.unwrap() }),
    )
}

/// One forecast notice goes out through `floor_sender`; returns the Telegram text.
async fn floor_alert_text(ai_reply: &'static str, ai_on: bool) -> String {
    let (_app, state) = app();
    let (ai_url, ai) = fake_ai(ai_reply).await;
    state
        .settings()
        .update(crate::settings::SettingsUpdate {
            base_url: Some(ai_url),
            api_key: Some("test-key-123456".into()),
            fast_model: Some("wording-model".into()),
            engine: Some(if ai_on {
                crate::settings::Engine::Api
            } else {
                crate::settings::Engine::Off
            }),
            ..Default::default()
        })
        .unwrap();
    let (bot, mut messages, server) = fake_bot(true).await;
    *state.telegram_override.lock().unwrap() = Some(bot);
    {
        let mut guard = state.lock();
        let floor = &mut *guard;
        let mut f = floor.frame();
        f.forecast.spill_in_s = Some(60.0);
        assert!(
            floor
                .floor_alerts
                .update(Some(&f), &floor.sim, std::time::Instant::now())
        );
    }
    let wake = crate::telegram::floor_sender(state.clone());
    wake.send(()).await.unwrap();
    let sent = timeout(Duration::from_secs(8), messages.recv()).await.unwrap().unwrap();
    server.abort();
    ai.abort();
    let text = sent["text"].as_str().unwrap().to_owned();
    assert!(!text.contains("test-key"), "{text}");
    text
}

#[tokio::test]
async fn the_team_model_phrases_a_floor_alert_around_the_servers_facts() {
    let text = floor_alert_text(r#"{"message":"Please keep an eye on {area}.\n{details}"}"#, true).await;
    assert!(
        text.starts_with("SCENARIO · Please keep an eye on the line at "),
        "{text}"
    );
    assert!(text.contains("could reach the walkway in about"), "{text}");
    assert!(text.ends_with("Wording by wording-model"), "{text}");
}

#[tokio::test]
async fn a_model_sentence_with_a_number_or_a_new_instruction_falls_back_to_built_in_text() {
    for bad in [
        r#"{"message":"Please keep an eye on {area}, 40 people are queuing.\n{details}"}"#,
        r#"{"message":"Open another till at {area}.\n{details}"}"#,
        "not json at all",
    ] {
        let text = floor_alert_text(bad, true).await;
        assert!(text.contains("Keep an eye on the line at"), "{text}");
        assert!(text.ends_with("Built-in wording"), "{text}");
    }
    // AI off: the model is never asked
    let text = floor_alert_text(r#"{"message":"Please keep an eye on {area}.\n{details}"}"#, false).await;
    assert!(text.ends_with("Built-in wording"), "{text}");
}

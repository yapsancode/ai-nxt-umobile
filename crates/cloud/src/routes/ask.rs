//! `POST /api/ask`: a grounded question about the day (see `crate::ask`).

use super::common::*;
use crate::ask::{AskInput, AskResponse, LiveModel, TextModel};
use crate::auth::{self, ApiErr as ApiError, Ctx};
use crate::state::Shared;
use axum::Extension;
use axum::Json;
use axum::extract::State;
use std::time::Duration;

#[derive(serde::Deserialize)]
pub(super) struct AskBody {
    question: String,
}

/// HY4 reads the question and writes the sentences (a few seconds each over the API);
/// the numbers in between come from the seeded simulation. One question in flight per person.
pub(super) async fn post_ask(
    State(s): State<Shared>,
    Extension(ctx): Extension<Ctx>,
    Json(b): Json<AskBody>,
) -> ApiResult<AskResponse> {
    let _slot = auth::plan_slot(&s, &ctx.key)?;
    if !s.auth.rate_ok(&ctx.key, "ask", 8, Duration::from_secs(60)) {
        return Err(ApiError::busy());
    }
    let over = s.ask_model.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let live = match over {
        Some(_) => None,
        None => LiveModel::from_config(s.http.clone(), s.settings().ai_config()),
    };
    let model: Option<&dyn TextModel> = match (&over, &live) {
        (Some(m), _) => Some(m.as_ref()),
        (None, Some(m)) => Some(m),
        (None, None) => None,
    };
    let space = s.space();
    let store = s.history_store();
    // "what should I do now?" runs on this person's own frozen copy of the live floor, freshly
    // taken: Simulate then opens on that same copy, so the numbers on screen match the answer
    let live = Some(s.snapshot_for(&ctx.key, true));
    let r = crate::ask::ask(
        model,
        AskInput {
            question: &b.question,
            space: &space,
            store: store.as_ref(),
            today: &crate::history::today(),
            live: live.as_ref(),
        },
    )
    .await
    .map_err(bad)?;
    s.lock().log(
        "check",
        format!(
            "Asked: {} ({})",
            b.question.chars().take(60).collect::<String>(),
            r.source
        ),
    );
    Ok(Json(r))
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use crate::ask::{BoxFut, TextModel};
    use crate::history::{DaySummary, HistoryStore, weekday_of};
    use std::sync::Arc;

    /// Tests never call a real AI: the engine is off, so the built-in text answers.
    fn engine_off(state: &Shared) {
        state
            .settings()
            .update(crate::settings::SettingsUpdate {
                engine: Some(crate::settings::Engine::Off),
                ..Default::default()
            })
            .ok();
    }

    fn seed(state: &Shared) -> std::path::PathBuf {
        engine_off(state);
        // Tests run in parallel: each needs its own directory. A shared path is deleted by one
        // test while another is still reading its history, which made the seeded results flaky.
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("flowline-routes-ask-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        state.set_history_dir(dir.clone());
        let date = "2026-12-02";
        let a = vec![20u32, 40, 80, 60];
        HistoryStore::new(&dir)
            .write(&DaySummary {
                site: "demo-concourse".into(),
                date: date.into(),
                weekday: weekday_of(date).unwrap().into(),
                synthetic: true,
                source: "generated".into(),
                seed: Some(1),
                start: "09:00".into(),
                window_min: 15,
                arrivals: a.iter().sum(),
                served: a.iter().sum(),
                arrivals_per_15: a.clone(),
                wait_mean_s: 10.0,
                wait_p90_s: 20.0,
                peak_queue: 2,
                peak_at: "09:30".into(),
                walkway_blocked_min: 0.0,
                service_mean_s: 10.0,
                staffing_per_15: vec![1; 4],
            })
            .unwrap();
        dir
    }

    struct Canned;
    impl TextModel for Canned {
        fn name(&self) -> &str {
            "canned"
        }
        fn complete<'a>(&'a self, system: &'a str, _user: &'a str) -> BoxFut<'a, Result<String, String>> {
            let reply = if system.contains("STRICT JSON") {
                r#"{"kind":"expected_crowd","expected_people":240,"weekday":"wed"}"#.to_string()
            } else {
                "About 240 people are expected. The figures come from simulation.".to_string()
            };
            Box::pin(async move { Ok(reply) })
        }
    }

    #[tokio::test]
    async fn ask_works_with_the_keyword_fallback_and_is_repeatable() {
        let (app, state) = app();
        let dir = seed(&state);
        let q = json!({"question": "I expect 300 people on Wednesday, how many checkouts should I open?"});
        let (st, a) = call(&app, post_json("/api/ask", q.clone())).await;
        assert_eq!(st, StatusCode::OK, "{a}");
        let (_, b) = call(&app, post_json("/api/ask", q)).await;
        assert_eq!(a["result"], b["result"]);
        assert_eq!(a["intent"]["kind"], "staffing");
        assert_eq!(
            (a["source"].as_str(), a["intent_source"].as_str()),
            (Some("template"), Some("fallback"))
        );
        assert_eq!(a["inputs_used"]["days_used"], 1);
        assert_eq!(a["inputs_used"]["synthetic"], true);
        assert!(a["answer"].as_str().unwrap().contains("300"), "{a}");
        let (st, v) = call(&app, post_json("/api/ask", json!({"question": "  "}))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn ask_uses_the_configured_model_when_one_is_set() {
        let (app, state) = app();
        let dir = seed(&state);
        *state.ask_model.lock().unwrap() = Some(Arc::new(Canned));
        let (st, v) = call(
            &app,
            post_json("/api/ask", json!({"question": "how busy will Wednesday be?"})),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(
            (v["source"].as_str(), v["intent_source"].as_str()),
            (Some("canned"), Some("canned"))
        );
        assert_eq!(v["result"]["expected_people"], 240);
        assert_eq!(
            v["answer"],
            "About 240 people are expected. The figures come from simulation."
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn advise_proposes_a_control_plan_for_the_live_floor_and_changes_nothing() {
        let (app, state) = app();
        engine_off(&state);
        {
            let mut inner = state.lock();
            inner.sim.apply_preset(sim::Preset::Spot);
            inner.advance(1500); // 150 s of simulated time
        }
        let before = state.lock().sim.snapshot().queue.length;
        let q = json!({"question": "How do we reduce the crowd?"});
        let (st, v) = call(&app, post_json("/api/ask", q.clone())).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(v["intent"]["kind"], "advise");
        assert_eq!(v["source"], "template");
        let p = &v["proposal"];
        assert!(
            p["after"]["blocked_s"].as_f64() < p["before"]["blocked_s"].as_f64(),
            "{v}"
        );
        assert_eq!(p["minutes"], 15.0);
        assert!(
            p["changes"].as_array().unwrap().iter().any(|c| c["control"] == "lanes"),
            "{v}"
        );
        // asking changes nothing on the live floor, and the same floor gives the same plan
        assert_eq!(state.lock().sim.snapshot().queue.length, before);
        assert_eq!(state.lock().sim.lanes_open(), 1);
        let (_, w) = call(&app, post_json("/api/ask", q)).await;
        assert_eq!(v["proposal"], w["proposal"]);
        assert_eq!(v["answer"], w["answer"]);
    }

    #[tokio::test]
    async fn capacity_answers_from_the_live_set_up_and_changes_nothing() {
        let (app, state) = app();
        engine_off(&state);
        {
            let mut inner = state.lock();
            inner.sim.apply_preset(sim::Preset::Spot);
            inner.advance(1500);
        }
        let floor = || {
            let g = state.lock();
            (
                g.sim.snapshot().queue.length,
                g.sim.lanes_open(),
                g.sim.controls().clone(),
            )
        };
        let before = floor();
        let q = json!({"question": "at what capacity of people can i handle before the crowd fills"});
        let (st, v) = call(&app, post_json("/api/ask", q.clone())).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(v["intent"]["kind"], "capacity");
        assert_eq!(v["source"], "template");
        let c = &v["capacity"];
        assert!(c["safe_per_min"].as_u64().unwrap() >= 1, "{v}");
        assert_eq!((c["minutes"].as_u64(), c["lanes_open"].as_u64()), (Some(15), Some(1)));
        assert!(c["people_in_line"].as_u64().unwrap() >= 1 && c["now_per_min"].as_f64().unwrap() > 0.0);
        assert_eq!(c["safe_per_min"], v["result"]["capacity"]["safe_per_min"]);
        assert!(v["answer"].as_str().unwrap().contains("simulated floor"), "{v}");
        // asking changes nothing on the live floor, and the same floor gives the same answer
        let after = floor();
        assert_eq!(before, after);
        let (_, w) = call(&app, post_json("/api/ask", q)).await;
        assert_eq!(v["capacity"], w["capacity"]);
        assert_eq!(v["answer"], w["answer"]);
    }

    #[tokio::test]
    async fn ask_is_for_managers() {
        let (app, _) = room_app();
        let aina = join_as(&app, "Aina", "staff").await;
        let (st, _, _) = call_as(
            &app,
            "POST",
            "/api/ask",
            Some(&aina),
            Some(json!({"question": "hi"})),
            &[],
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN);
    }
}

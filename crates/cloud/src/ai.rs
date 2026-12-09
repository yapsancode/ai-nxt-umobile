//! HY4 access: an OpenAI-compatible chat client (TokenHub / WorkBuddy / custom), a CodeBuddy
//! CLI runner, and the deterministic fallback recommendation built from the what-if ranking.
//! HY4 recommends; the supervisor decides. Nothing here ever returns or logs the API key.

use crate::settings::{AiConfig, Engine};
use proto::{Los, WhatIf, WhatIfId, WhatIfOption};
use serde::Serialize;
use serde_json::{Value, json};
use sim::Snapshot;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Hy4,
    Api,
    Codebuddy,
    Fallback,
}

#[derive(Clone, Debug, Serialize)]
pub struct Recommendation {
    #[serde(rename = "move", with = "crate::ids")]
    pub mv: WhatIfId,
    pub title: String,
    pub reason: String,
    pub evidence: Vec<String>,
    pub confidence: f64,
    pub caveats: Vec<String>,
    pub source: Source,
    pub model: Option<String>,
    pub latency_ms: u64,
    pub error: Option<String>,
}

pub const SYSTEM_PROMPT: &str = "You are Flowline's operations advisor for a shared space where a service queue can block a \
through-passage. The supervisor decides, so give one clear recommendation they can accept or reject. \
Choose exactly one move from: do_nothing, open_lane_2, fold_line, reroute. Ground every claim in the numbers in the \
JSON context you are given; do not invent figures. Passage LOS D or worse counts as blocked. Mention that the passage \
AND the entrance must be checked after acting. The data is simulated; say so in the caveats. Reply ONLY with a JSON \
object, no markdown: {\"move\": string, \"title\": string, \"reason\": string, \"evidence\": [string], \
\"confidence\": number between 0 and 1, \"caveats\": [string]}.";

// ---------------------------------------------------------------- context

fn opt_json(o: &WhatIfOption) -> Value {
    json!({
        "move": o.id.id_str(), "label": o.label, "blocked_s": o.blocked_s, "avg_wait_s": o.avg_wait_s,
        "peak_queue": o.peak_queue, "worst_passage_los": o.passage_los, "worst_entrance_los": o.entrance_los,
        "staff_delta": o.staff_delta, "note": o.note, "recommended_by_simulation": o.recommended,
    })
}

/// Compact numbers-only context for the model (no people positions, no heat grid).
pub fn build_context(snap: &Snapshot, w: &WhatIf) -> Value {
    json!({
        "clock": snap.clock,
        "alert": {
            "level": snap.alert.level, "title": snap.alert.title, "reason": snap.alert.reason,
            "overlap_s": snap.alert.overlap_s, "confidence": snap.alert.confidence,
        },
        "forecast": snap.forecast,
        "passage": snap.passage,
        "entrance": snap.entrance,
        "queue": snap.queue,
        "floor": { "lanes_open": snap.lanes_open, "barrier": snap.barrier, "reroute": snap.reroute },
        "records": snap.records,
        "what_if": { "horizon_s": w.horizon_s, "options": w.options.iter().map(opt_json).collect::<Vec<_>>() },
    })
}

// ---------------------------------------------------------------- parsing

/// Find the model's JSON object in noisy output: code fences, prose around it, `<think>` blocks.
/// Prefers an object that has a `move` key.
pub fn extract_json(text: &str) -> Option<Value> {
    let t = text.trim();
    if let Ok(v) = serde_json::from_str::<Value>(t)
        && v.is_object()
    {
        return Some(v);
    }
    let mut first: Option<Value> = None;
    for (start, _) in t.match_indices('{') {
        let Some(len) = balanced_len(&t[start..]) else { continue };
        if let Ok(v) = serde_json::from_str::<Value>(&t[start..start + len])
            && v.is_object()
        {
            if v.get("move").is_some() {
                return Some(v);
            }
            first.get_or_insert(v);
        }
    }
    first
}

/// Length of the balanced `{...}` at the start of `s`, honouring strings and escapes.
fn balanced_len(s: &str) -> Option<usize> {
    let (mut depth, mut in_str, mut esc) = (0usize, false, false);
    for (i, c) in s.char_indices() {
        if in_str {
            match (esc, c) {
                (true, _) => esc = false,
                (false, '\\') => esc = true,
                (false, '"') => in_str = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

struct Parsed {
    mv: WhatIfId,
    title: String,
    reason: String,
    evidence: Vec<String>,
    confidence: f64,
    caveats: Vec<String>,
}

fn strings(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Value::String(s)) if !s.trim().is_empty() => vec![s.trim().to_string()],
        _ => Vec::new(),
    }
}

fn parse_recommendation(text: &str) -> Result<Parsed, String> {
    let v = extract_json(text).ok_or("Model reply had no JSON object")?;
    let mv = v
        .get("move")
        .and_then(Value::as_str)
        .and_then(crate::ids::parse)
        .ok_or("Model reply named an unknown move")?;
    let reason = v.get("reason").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if reason.is_empty() {
        return Err("Model reply had no reason".into());
    }
    let title = v
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(mv.task_title())
        .to_string();
    let confidence = v
        .get("confidence")
        .and_then(Value::as_f64)
        .unwrap_or(0.6)
        .clamp(0.0, 1.0);
    Ok(Parsed {
        mv,
        title,
        reason,
        evidence: strings(v.get("evidence")),
        confidence,
        caveats: strings(v.get("caveats")),
    })
}

// ---------------------------------------------------------------- OpenAI-compatible client

fn scrub(text: &str, key: &str) -> String {
    if key.is_empty() {
        text.to_string()
    } else {
        text.replace(key, "***")
    }
}

fn truncate(s: &str, n: usize) -> String {
    let s: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n {
        s
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ModelTier {
    Fast,
    Deep,
}

/// One chat completion. `Err` is a short human sentence, safe to show (key scrubbed).
pub async fn chat(
    client: &reqwest::Client,
    cfg: &AiConfig,
    tier: ModelTier,
    messages: Value,
    max_tokens: u32,
    json_mode: bool,
) -> Result<String, String> {
    let key = cfg.api_key.clone().ok_or("No API key set")?;
    let model = match tier {
        ModelTier::Fast => cfg.fast_model.as_str(),
        ModelTier::Deep => cfg.deep_model.as_str(),
    };
    let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
    let mut use_json_mode = json_mode;
    loop {
        let mut body = json!({"model": model, "messages": messages});
        match cfg.base_url.trim_end_matches('/') {
            "https://api.openai.com/v1" => body["max_completion_tokens"] = json!(max_tokens),
            "https://generativelanguage.googleapis.com/v1beta/openai" if model == "gemini-4-hydrogen" => {
                // The Gemini budget includes thinking as well as the requested text.
                body["reasoning_effort"] = json!("low");
                body["max_tokens"] = json!(max_tokens.max(1024));
            }
            "https://openrouter.ai/api/v1" if model == "google/gemini-4-hydrogen" => {
                body["reasoning"] = json!({"effort":"low"});
                body["max_tokens"] = json!(max_tokens.max(1024));
            }
            _ => {
                body["max_tokens"] = json!(max_tokens);
                body["temperature"] = json!(0.2);
            }
        }
        if tier == ModelTier::Fast && cfg.base_url.trim_end_matches('/') == "https://api.deepseek.com" {
            body["thinking"] = json!({"type": "disabled"});
        }
        if tier == ModelTier::Fast
            && model == "hy4-flash"
            && cfg.base_url.trim_end_matches('/') == crate::settings::TOKENHUB_URL
        {
            body["reasoning_effort"] = json!("no_think");
        }
        if use_json_mode {
            body["response_format"] = json!({"type": "json_object"});
        }
        let resp = client
            .post(&url)
            .bearer_auth(&key)
            .timeout(Duration::from_secs(cfg.timeout_s as u64))
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    format!("Timed out after {} s", cfg.timeout_s)
                } else {
                    scrub(&format!("Request failed: {}", e.without_url()), &key)
                }
            })?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| {
            if e.is_timeout() {
                format!("Timed out after {} s", cfg.timeout_s)
            } else {
                scrub(&format!("Could not read the reply: {}", e.without_url()), &key)
            }
        })?;
        if !status.is_success() {
            // Some providers reject response_format: retry once without it.
            if use_json_mode && matches!(status.as_u16(), 400 | 422) {
                use_json_mode = false;
                continue;
            }
            let detail = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| {
                    v.pointer("/error/message")
                        .or_else(|| v.get("message"))
                        .or_else(|| v.get("error"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .unwrap_or(text);
            return Err(truncate(
                &scrub(&format!("HTTP {}: {detail}", status.as_u16()), &key),
                200,
            ));
        }
        let v: Value = serde_json::from_str(&text).map_err(|_| "Provider reply was not JSON".to_string())?;
        return v
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .filter(|content| !content.trim().is_empty())
            .map(|content| scrub(content, &key))
            .ok_or_else(|| "Provider reply had no message content".to_string());
    }
}

/// A short round trip to the configured fast model.
pub async fn test_connection(client: &reqwest::Client, cfg: &AiConfig) -> crate::routes::SettingsTest {
    let model = cfg.fast_model.clone();
    let started = Instant::now();
    let msgs = json!([{"role": "user", "content": "Reply with OK."}]);
    // A host testing a key can wait for a cold model. Live advice and dispatch keep their own deadlines.
    let probe = AiConfig {
        timeout_s: cfg.timeout_s.max(60),
        ..cfg.clone()
    };
    let res = chat(client, &probe, ModelTier::Fast, msgs, 64, false).await;
    let latency_ms = started.elapsed().as_millis() as u64;
    let (ok, message) = match res {
        Ok(_) => (true, format!("Connected. {model} replied in {latency_ms} ms.")),
        Err(e) => (false, e),
    };
    crate::routes::SettingsTest {
        ok,
        latency_ms,
        model,
        message,
    }
}

// ---------------------------------------------------------------- CodeBuddy

/// Pull the model's text out of `codebuddy --output-format json` output (object or event array).
fn codebuddy_text(stdout: &str) -> String {
    let Ok(v) = serde_json::from_str::<Value>(stdout.trim()) else {
        return stdout.to_string();
    };
    let from_obj = |o: &Value| o.get("result").and_then(Value::as_str).map(str::to_string);
    match &v {
        Value::Array(a) => a.iter().rev().find_map(from_obj),
        other => from_obj(other),
    }
    .unwrap_or_else(|| stdout.to_string())
}

async fn run_codebuddy(cfg: &AiConfig, prompt: &str) -> Result<String, String> {
    use tokio::process::Command;
    let spawn = |cmd: &str| {
        Command::new(cmd)
            .args(["-p", prompt, "--output-format", "json", "--model", &cfg.deep_model])
            .kill_on_drop(true)
            .stdin(std::process::Stdio::null())
            .output()
    };
    // On Windows the npm shim is `codebuddy.cmd`, which `Command` only finds with the extension.
    let fut = async {
        match spawn(&cfg.codebuddy_cmd).await {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && cfg!(windows) => {
                spawn(&format!("{}.cmd", cfg.codebuddy_cmd)).await
            }
            other => other,
        }
    };
    let out = tokio::time::timeout(Duration::from_secs(cfg.timeout_s as u64), fut)
        .await
        .map_err(|_| format!("Timed out after {} s", cfg.timeout_s))?
        .map_err(|e| format!("Could not run `{}`: {e}", cfg.codebuddy_cmd))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(truncate(&format!("CodeBuddy exited with {}: {err}", out.status), 200));
    }
    Ok(codebuddy_text(&String::from_utf8_lossy(&out.stdout)))
}

// ---------------------------------------------------------------- fallback

fn los_str(l: Los) -> &'static str {
    l.letter()
}

/// Deterministic recommendation from the what-if ranking. Used when the AI path is off or failed.
pub fn fallback(snap: &Snapshot, w: &WhatIf) -> Recommendation {
    let mut ranked: Vec<&WhatIfOption> = w.options.iter().collect();
    ranked.sort_by(|a, b| {
        a.blocked_s
            .total_cmp(&b.blocked_s)
            .then(a.avg_wait_s.total_cmp(&b.avg_wait_s))
    });
    let best = w
        .options
        .iter()
        .find(|o| o.recommended)
        .or(ranked.first().copied())
        .expect("what-if has options");
    let nothing = w.options.iter().find(|o| o.id == WhatIfId::DoNothing).unwrap_or(best);
    let second = ranked.iter().find(|o| o.id != best.id).copied().unwrap_or(best);
    let gap = (second.blocked_s - best.blocked_s).max(0.0);
    let confidence = ((0.6 + 0.2 * (gap / 120.0).min(1.0)) * 100.0).round() / 100.0;
    let mins = (w.horizon_s / 60.0).round();

    let reason = if best.id == WhatIfId::DoNothing {
        format!(
            "No move beats waiting: the passage is blocked {:.0} s over the next {mins:.0} min even if nobody acts.",
            best.blocked_s
        )
    } else {
        format!(
            "{} keeps the passage blocked {:.0} s over the next {mins:.0} min, against {:.0} s if nobody acts.",
            best.label, best.blocked_s, nothing.blocked_s
        )
    };
    let evidence = vec![
        format!(
            "Passage at LOS D or worse: {:.0} s with {} vs {:.0} s doing nothing (next {mins:.0} min)",
            best.blocked_s, best.label, nothing.blocked_s
        ),
        format!(
            "Average wait {:.0} s vs {:.0} s; peak queue {} vs {}",
            best.avg_wait_s, nothing.avg_wait_s, best.peak_queue, nothing.peak_queue
        ),
        format!(
            "Now: queue {} people, passage LOS {} ({:.2} p/m²), entrance LOS {} ({:.2} p/m²)",
            snap.queue.length,
            los_str(snap.passage.los),
            snap.passage.density,
            los_str(snap.entrance.los),
            snap.entrance.density
        ),
        format!(
            "Forecast: {:.0} arrivals/min vs {:.0}/min capacity; passage expected LOS {} in 3 min; worst entrance LOS with this move {}",
            snap.forecast.arrivals_per_min,
            snap.forecast.capacity_per_min,
            los_str(snap.forecast.passage_los_in_3min),
            los_str(best.entrance_los)
        ),
    ];
    let mut caveats = vec![
        "Simulated data, not field measurements".to_string(),
        "Assumes staff respond within 60 s".to_string(),
        "Check the entrance as well as the passage after acting".to_string(),
    ];
    if best.staff_delta != 0 {
        caveats.push(format!("Needs {:+} staff on the floor", best.staff_delta));
    }
    Recommendation {
        mv: best.id,
        title: best.id.task_title().to_string(),
        reason,
        evidence,
        confidence,
        caveats,
        source: Source::Fallback,
        model: None,
        latency_ms: 0,
        error: None,
    }
}

// ---------------------------------------------------------------- entry point

/// Ask the configured engine; on any failure return the fallback with the reason in `error`.
pub async fn recommend(client: &reqwest::Client, cfg: &AiConfig, snap: &Snapshot, w: &WhatIf) -> Recommendation {
    let started = Instant::now();
    let context = build_context(snap, w).to_string();
    let attempt: Result<(Parsed, Source), String> = match cfg.engine {
        Engine::Off => Err("AI engine is set to off".into()),
        Engine::Api => {
            let msgs = json!([
                {"role": "system", "content": SYSTEM_PROMPT},
                {"role": "user", "content": format!("Current state and what-if results:\n{context}")},
            ]);
            match chat(client, cfg, ModelTier::Deep, msgs, 700, true).await {
                Ok(text) => parse_recommendation(&text).map(|p| {
                    let source = if cfg.base_url.trim_end_matches('/') == crate::settings::TOKENHUB_URL
                        && cfg.deep_model.starts_with("hy4")
                    {
                        Source::Hy4
                    } else {
                        Source::Api
                    };
                    (p, source)
                }),
                Err(e) => Err(e),
            }
        }
        Engine::Codebuddy => {
            let prompt = format!("{SYSTEM_PROMPT}\n\nCurrent state and what-if results:\n{context}");
            match run_codebuddy(cfg, &prompt).await {
                Ok(text) => parse_recommendation(&text).map(|p| (p, Source::Codebuddy)),
                Err(e) => Err(e),
            }
        }
    };
    let latency_ms = started.elapsed().as_millis() as u64;
    match attempt {
        Ok((p, source)) => Recommendation {
            mv: p.mv,
            title: p.title,
            reason: p.reason,
            evidence: p.evidence,
            confidence: p.confidence,
            caveats: p.caveats,
            source,
            model: Some(cfg.deep_model.clone()),
            latency_ms,
            error: None,
        },
        Err(e) => {
            let mut r = fallback(snap, w);
            r.latency_ms = latency_ms;
            r.error = Some(e);
            r
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::{Controls, Preset, Sim};

    fn live() -> (Snapshot, WhatIf) {
        let mut s = Sim::new(space::Space::demo_concourse(), Controls::default());
        s.apply_preset(Preset::Spot);
        for _ in 0..3000 {
            s.step(sim::DT);
        }
        let w = sim::whatif(&s, 600.0, &[1]);
        (s.snapshot(), w)
    }

    #[test]
    fn fallback_picks_the_recommended_option_with_numbers() {
        let (snap, w) = live();
        let r = fallback(&snap, &w);
        let rec = w.options.iter().find(|o| o.recommended).expect("one recommended");
        assert_eq!(r.mv, rec.id);
        assert_eq!(r.title, rec.id.task_title());
        assert_eq!(r.source, Source::Fallback);
        assert!(r.evidence.len() >= 3 && r.evidence.len() <= 4);
        assert!(
            r.evidence.iter().all(|e| e.chars().any(|c| c.is_ascii_digit())),
            "{:?}",
            r.evidence
        );
        assert!((0.6..=0.8).contains(&r.confidence), "{}", r.confidence);
        assert!(r.caveats.iter().any(|c| c.to_lowercase().contains("entrance")));
        assert!(r.caveats.iter().any(|c| c.contains("60 s")));
        let j = serde_json::to_value(&r).unwrap();
        assert_eq!(j["move"], rec.id.id_str());
        assert_eq!(j["source"], "fallback");
    }

    #[test]
    fn extracts_json_from_fenced_and_noisy_output() {
        let fenced = "Sure!\n```json\n{\"move\":\"open_lane_2\",\"reason\":\"a {brace} in text\",\"evidence\":[\"x\"]}\n```\nDone.";
        let v = extract_json(fenced).unwrap();
        assert_eq!(v["move"], "open_lane_2");
        let thinky = "<think>maybe {\"a\":1}</think> answer: {\"move\":\"reroute\",\"reason\":\"r\"}";
        assert_eq!(extract_json(thinky).unwrap()["move"], "reroute");
        assert!(extract_json("no json here").is_none());
        assert!(extract_json("{unterminated").is_none());
    }

    #[test]
    fn parses_and_validates_model_output() {
        let ok = r#"{"move":"fold_line","title":"Fold it","reason":"because","evidence":["a","b"],"confidence":1.7,"caveats":"sim"}"#;
        let p = parse_recommendation(ok).unwrap();
        assert_eq!(p.mv, WhatIfId::FoldLine);
        assert_eq!(p.confidence, 1.0);
        assert_eq!(p.caveats, vec!["sim"]);
        assert!(parse_recommendation(r#"{"move":"teleport","reason":"x"}"#).is_err());
        assert!(parse_recommendation(r#"{"move":"reroute"}"#).is_err());
    }

    #[test]
    fn codebuddy_output_shapes() {
        assert_eq!(codebuddy_text(r#"{"type":"result","result":"hi"}"#), "hi");
        assert_eq!(
            codebuddy_text(r#"[{"type":"system"},{"type":"result","result":"yo"}]"#),
            "yo"
        );
        assert_eq!(codebuddy_text("plain"), "plain");
    }

    #[tokio::test]
    async fn connection_test_waits_past_the_live_request_timeout() {
        use axum::{Json, Router, routing::post};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let mock = Router::new().route(
            "/chat/completions",
            post(|| async {
                tokio::time::sleep(Duration::from_millis(1400)).await;
                Json(json!({"choices":[{"message":{"content":"OK"}}]}))
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
        let mut cfg = crate::settings::SettingsStore::load(None, None).ai_config();
        cfg.base_url = base;
        cfg.api_key = Some("test-key".into());
        cfg.timeout_s = 1;
        let client = reqwest::Client::new();
        let (test, live) = tokio::join!(
            test_connection(&client, &cfg),
            chat(&client, &cfg, ModelTier::Fast, json!([]), 64, false)
        );
        assert!(test.ok, "{}", test.message);
        assert_eq!(live.unwrap_err(), "Timed out after 1 s");
        server.abort();
    }

    #[tokio::test]
    async fn no_key_gives_fallback_with_reason() {
        let (snap, w) = live();
        let cfg = AiConfig {
            base_url: "http://127.0.0.1:1".into(),
            api_key: None,
            fast_model: "f".into(),
            deep_model: "d".into(),
            engine: Engine::Api,
            codebuddy_cmd: "codebuddy".into(),
            timeout_s: 2,
        };
        let r = recommend(&reqwest::Client::new(), &cfg, &snap, &w).await;
        assert_eq!(r.source, Source::Fallback);
        assert_eq!(r.error.as_deref(), Some("No API key set"));
    }
}

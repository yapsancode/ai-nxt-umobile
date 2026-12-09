//! AI access, switchable in Settings: one OpenAI-compatible chat client (bring your own key:
//! TokenHub HY4 Flash, Gemini, OpenRouter, DeepSeek, OpenAI or a custom endpoint) or the
//! WorkBuddy/CodeBuddy CLI on this computer, behind one dispatcher (`complete`, `describe_image`),
//! plus the deterministic fallback recommendation built from the what-if ranking.
//! The model recommends; the supervisor decides. Nothing here ever returns or logs a key.

pub mod cli;
mod provider;

use crate::settings::{AiConfig, Engine};
use proto::{Los, WhatIf, WhatIfId, WhatIfOption};
use serde::Serialize;
use serde_json::{Value, json};
use sim::Snapshot;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// The configured model (HY4 Flash by default, or whichever provider the host chose).
    Hy4,
    /// HY4 through the WorkBuddy/CodeBuddy CLI.
    Cli,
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
through-passage. HY4 recommends; the supervisor decides, so give one clear recommendation they can accept or reject. \
Choose exactly one move, using a `move` id from what_if.options in the context. Ground every claim in the numbers in the \
JSON context you are given; do not invent figures. Passage LOS D or worse counts as blocked. Mention that the passage \
AND the entrance must be checked after acting. The data is simulated; say so in the caveats. Reply ONLY with a JSON \
object, no markdown: {\"move\": string, \"title\": string, \"reason\": string, \"evidence\": [string], \
\"confidence\": number between 0 and 1, \"caveats\": [string]}. \
Be quick and brief: the simulation has already ranked the options (recommended_by_simulation); check it \
against the numbers and decide without long deliberation. reason: at most 2 sentences. evidence: exactly 3 \
short items with rounded numbers. caveats: at most 3 short items. The reader is a shop owner, not an \
engineer: in title, reason, evidence and caveats use each option's `label`, never its id (write 'Open another \
checkout', not open_lane_2), say 'walkway' and 'crowded/blocked' instead of LOS letters, and minutes:seconds for waits.";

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

pub(crate) fn truncate(s: &str, n: usize) -> String {
    let s: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n {
        s
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

/// One chat completion. `Err` is a short human sentence, safe to show (key scrubbed).
pub async fn chat(
    client: &reqwest::Client,
    cfg: &AiConfig,
    model: &str,
    messages: Value,
    max_tokens: u32,
    json_mode: bool,
) -> Result<String, String> {
    let key = cfg.api_key.clone().ok_or("No API key set")?;
    let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
    let mut use_json_mode = json_mode;
    loop {
        let mut body = provider::request_body(cfg, model, &messages, max_tokens);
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

/// What one AI call needs besides the prompt. Same meaning on both engines.
#[derive(Clone, Copy, Debug)]
pub struct Opts {
    /// The deep model (recommendation) instead of the fast one. The CLI has one model.
    pub deep: bool,
    pub max_tokens: u32,
    /// Ask the API for a JSON object (the CLI is told in the prompt).
    pub json_mode: bool,
    /// Give up after this long. `None` = the API's own timeout setting. The CLI always gets at
    /// least `cli::MIN_TIMEOUT_S`: it needs ~6 s to start and 16-30 s to answer.
    pub deadline: Option<Duration>,
}

impl Opts {
    pub const fn fast(max_tokens: u32, json_mode: bool, deadline: Option<Duration>) -> Self {
        Opts {
            deep: false,
            max_tokens,
            json_mode,
            deadline,
        }
    }
}

/// The task line given to the CLI with the prompt on `-p`; the real instructions are the system prompt.
const CLI_TASK: &str = "Follow the system instructions using the Flowline data on stdin.";

/// Why no model can be asked right now, or `None` when one can. The CLI needs no key here:
/// an unusable CLI shows up as an error from the call itself.
pub fn unavailable(cfg: &AiConfig) -> Option<&'static str> {
    match cfg.engine {
        Engine::Off => Some("AI is off"),
        Engine::Api if cfg.api_key.is_none() => Some("No API key set"),
        Engine::Api | Engine::Cli => None,
    }
}

/// The model name that answers on this engine.
pub fn model_name(cfg: &AiConfig, deep: bool) -> String {
    match cfg.engine {
        Engine::Cli => cfg.cli_model.clone(),
        _ if deep => cfg.deep_model.clone(),
        _ => cfg.fast_model.clone(),
    }
}

/// THE one text call: system prompt + user text in, the model's text out, on whichever engine is
/// chosen. `Err` is a short human sentence, safe to show.
pub async fn complete(
    client: &reqwest::Client,
    cfg: &AiConfig,
    system: &str,
    user: &str,
    opts: Opts,
) -> Result<String, String> {
    if cfg.engine == Engine::Off {
        return Err("AI is off".into());
    }
    let call = async {
        match cfg.engine {
            Engine::Off => Err("AI is off".to_string()),
            Engine::Api => {
                let msgs = json!([
                    {"role": "system", "content": system},
                    {"role": "user", "content": user},
                ]);
                let model = model_name(cfg, opts.deep);
                chat(client, cfg, &model, msgs, opts.max_tokens, opts.json_mode).await
            }
            Engine::Cli => cli::run(cfg, system, CLI_TASK, user, opts.deadline).await,
        }
    };
    match opts.deadline {
        // The CLI enforces its own (longer) limit inside `cli::run`.
        Some(d) if cfg.engine == Engine::Api => tokio::time::timeout(d, call)
            .await
            .unwrap_or_else(|_| Err(format!("Timed out after {} s", d.as_secs()))),
        _ => call.await,
    }
}

/// The deadline to use for a short call: `api` on the API, the CLI's minimum on the CLI.
pub fn short_deadline(cfg: &AiConfig, api: Duration) -> Duration {
    match cfg.engine {
        Engine::Cli => api.max(Duration::from_secs(cli::MIN_TIMEOUT_S.into())),
        _ => api,
    }
}

/// Standard base64 with padding (the image is a few hundred kB, so this needs no crate).
pub fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The chat messages for one picture: a text part and the image as an OpenAI-style `image_url` data URL.
pub fn image_messages(system: &str, task: &str, png: &[u8]) -> Value {
    json!([
        {"role": "system", "content": system},
        {"role": "user", "content": [
            {"type": "text", "text": task},
            {"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{}", base64(png))}},
        ]},
    ])
}

/// THE one picture call: one still frame (every person already blurred) in, the model's text out.
/// API: an `image_url` message. CLI: the file is attached with `@file`. Nothing else leaves.
pub async fn describe_image(
    client: &reqwest::Client,
    cfg: &AiConfig,
    system: &str,
    task: &str,
    png_path: &std::path::Path,
    max_tokens: u32,
) -> Result<String, String> {
    // A picture takes longer than a sentence: give it more time than live advice gets.
    let long = Duration::from_secs(u64::from(cfg.timeout_s.max(cli::MIN_TIMEOUT_S)));
    match cfg.engine {
        Engine::Off => Err("AI is off".into()),
        Engine::Cli => cli::run_image(cfg, system, task, png_path, Some(long)).await,
        Engine::Api => {
            let png = std::fs::read(png_path).map_err(|_| "the still frame could not be read".to_string())?;
            let cfg = AiConfig {
                timeout_s: long.as_secs() as u32,
                ..cfg.clone()
            };
            chat(
                client,
                &cfg,
                &cfg.fast_model,
                image_messages(system, task, &png),
                max_tokens,
                false,
            )
            .await
        }
    }
}

/// `POST /api/settings/test`: a short round trip to the fast model (or the CLI).
pub async fn test_connection(client: &reqwest::Client, cfg: &AiConfig) -> crate::routes::SettingsTest {
    let model = model_name(cfg, false);
    let started = Instant::now();
    // Testing a key can wait for a cold model; live advice keeps its own, shorter deadline.
    let probe = AiConfig {
        timeout_s: cfg.timeout_s.max(60),
        ..cfg.clone()
    };
    let res = complete(
        client,
        &probe,
        "Reply with OK.",
        "Reply with OK.",
        Opts::fast(64, false, None),
    )
    .await;
    let latency_ms = started.elapsed().as_millis() as u64;
    let (ok, message) = match res {
        Ok(_) if cfg.engine == Engine::Cli => (
            true,
            format!("Connected through the WorkBuddy CLI. {model} replied in {latency_ms} ms."),
        ),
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
    let user = format!("Current state and what-if results:\n{context}");
    let source = if cfg.engine == Engine::Cli {
        Source::Cli
    } else {
        Source::Hy4
    };
    let opts = Opts {
        deep: true,
        max_tokens: 700,
        json_mode: true,
        deadline: None,
    };
    let attempt: Result<(Parsed, Source), String> = match complete(client, cfg, SYSTEM_PROMPT, &user, opts).await {
        Ok(text) => parse_recommendation(&text).map(|p| (p, source)),
        Err(e) => Err(e),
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
            model: Some(model_name(cfg, true)),
            source,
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

    #[tokio::test]
    async fn no_key_gives_fallback_with_reason() {
        let (snap, w) = live();
        let cfg = AiConfig {
            base_url: "http://127.0.0.1:1".into(),
            api_key: None,
            fast_model: "f".into(),
            deep_model: "d".into(),
            engine: Engine::Api,
            timeout_s: 2,
            cli_model: "hy4-flash".into(),
            cli_api_key: None,
            cli_cmd: "codebuddy".into(),
        };
        let r = recommend(&reqwest::Client::new(), &cfg, &snap, &w).await;
        assert_eq!(r.source, Source::Fallback);
        assert_eq!(r.error.as_deref(), Some("No API key set"));
    }

    fn cfg(engine: Engine) -> AiConfig {
        AiConfig {
            engine,
            ..SettingsStore::load(None, Some("k-1234567890".into())).ai_config()
        }
    }
    use crate::settings::SettingsStore;

    #[test]
    fn labels_and_availability_follow_the_engine() {
        assert_eq!(unavailable(&cfg(Engine::Off)), Some("AI is off"));
        assert_eq!(unavailable(&cfg(Engine::Cli)), None);
        assert_eq!(unavailable(&cfg(Engine::Api)), None);
        let no_key = AiConfig {
            api_key: None,
            ..cfg(Engine::Api)
        };
        assert_eq!(unavailable(&no_key), Some("No API key set"));
        let mut c = cfg(Engine::Cli);
        c.cli_model = "other".into();
        assert_eq!(model_name(&c, true), "other");
        assert_eq!(short_deadline(&c, Duration::from_secs(4)), Duration::from_secs(60));
        assert_eq!(
            short_deadline(&cfg(Engine::Api), Duration::from_secs(4)),
            Duration::from_secs(4)
        );
    }

    #[tokio::test]
    async fn off_never_asks_anything_and_the_cli_engine_runs_the_cli() {
        let client = reqwest::Client::new();
        let r = complete(&client, &cfg(Engine::Off), "s", "u", Opts::fast(10, false, None)).await;
        assert_eq!(r.unwrap_err(), "AI is off");
        // CLI engine with a command that does not exist: a plain "not installed" sentence, no network call
        let mut c = cfg(Engine::Cli);
        c.cli_cmd = "definitely-not-installed-cli".into();
        let e = complete(&client, &c, "s", "u", Opts::fast(10, false, None))
            .await
            .unwrap_err();
        assert!(e.contains("not installed"), "{e}");
        let (snap, w) = live();
        let rec = recommend(&client, &c, &snap, &w).await;
        assert_eq!(rec.source, Source::Fallback);
        assert!(rec.error.unwrap().contains("not installed"));
    }

    #[test]
    fn the_image_message_is_one_image_url_data_message() {
        let m = image_messages("sys", "task", &[0x89, b'P', b'N', b'G']);
        let parts = m[1]["content"].as_array().unwrap();
        assert_eq!(
            (parts[0]["type"].as_str(), parts[0]["text"].as_str()),
            (Some("text"), Some("task"))
        );
        assert_eq!(parts[1]["image_url"]["url"], "data:image/png;base64,iVBORw==");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(b"fo"), "Zm8=");
    }
}

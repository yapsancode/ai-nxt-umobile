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
through-passage. The AI recommends; the supervisor decides, so give one clear recommendation they can accept or reject. \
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

/// What is kept from the model's reply: the move it chose and its one `reason` sentence. Evidence,
/// confidence, title and caveats are all written by the server from the what-if result.
struct Parsed {
    mv: WhatIfId,
    reason: String,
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
    Ok(Parsed { mv, reason })
}

/// Every run of digits in `text` (`3`, `41.5`, `12`), as written. Any other numeric character
/// (full-width or Arabic-Indic digits, fractions) counts as a figure that cannot be checked.
fn figures(text: &str) -> Result<Vec<String>, ()> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if ch.is_ascii_digit() || (ch == '.' && !cur.is_empty() && chars.get(i + 1).is_some_and(char::is_ascii_digit)) {
            cur.push(ch);
            continue;
        }
        if ch.is_numeric() {
            return Err(());
        }
        if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

/// The figures the model may repeat: those in the context it was sent, their roundings, and
/// minutes / seconds of any seconds value (the prompt asks for minutes:seconds).
fn allowed_figures(context: &str) -> std::collections::HashSet<String> {
    let mut ok = std::collections::HashSet::new();
    for raw in figures(context).unwrap_or_default() {
        if let Ok(n) = raw.parse::<f64>() {
            ok.insert(format!("{}", n.round() as i64));
            ok.insert(format!("{:.1}", n));
            ok.insert(format!("{:.2}", n));
            ok.insert(format!("{}", n.floor() as i64));
            if n >= 60.0 {
                ok.insert(format!("{}", (n / 60.0).floor() as i64));
                ok.insert(format!("{}", (n / 60.0).round() as i64));
                ok.insert(format!("{:02}", (n % 60.0).round() as i64));
                ok.insert(format!("{}", (n % 60.0).round() as i64));
            }
        }
        ok.insert(raw);
    }
    ok
}

/// May this model-written sentence be shown? Only if every figure in it comes from the context.
fn reason_is_grounded(reason: &str, context: &str) -> bool {
    let Ok(used) = figures(reason) else { return false };
    let ok = allowed_figures(context);
    used.iter()
        .all(|f| ok.contains(f) || ok.contains(f.trim_end_matches('0').trim_end_matches('.')))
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

/// The simulator's own pick: the option flagged `recommended`, else the least blocked time.
fn best_option(w: &WhatIf) -> &WhatIfOption {
    let mut ranked: Vec<&WhatIfOption> = w.options.iter().collect();
    ranked.sort_by(|a, b| {
        a.blocked_s
            .total_cmp(&b.blocked_s)
            .then(a.avg_wait_s.total_cmp(&b.avg_wait_s))
    });
    w.options
        .iter()
        .find(|o| o.recommended)
        .or(ranked.first().copied())
        .expect("what-if has options")
}

/// Deterministic recommendation from the what-if ranking. Used when the AI path is off or failed.
pub fn fallback(snap: &Snapshot, w: &WhatIf) -> Recommendation {
    built_in(snap, w, best_option(w))
}

/// The card for `best`, every word and number written by the server from the what-if result.
fn built_in(snap: &Snapshot, w: &WhatIf, best: &WhatIfOption) -> Recommendation {
    let mut ranked: Vec<&WhatIfOption> = w.options.iter().collect();
    ranked.sort_by(|a, b| {
        a.blocked_s
            .total_cmp(&b.blocked_s)
            .then(a.avg_wait_s.total_cmp(&b.avg_wait_s))
    });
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
        Ok(text) => parse_recommendation(&text).and_then(|p| {
            // The model's one sentence may only repeat figures from the data it was given.
            if reason_is_grounded(&p.reason, &context) {
                Ok((p, source))
            } else {
                Err("The model quoted a figure that is not in the simulation data".to_string())
            }
        }),
        Err(e) => Err(e),
    };
    let latency_ms = started.elapsed().as_millis() as u64;
    match attempt {
        Ok((p, source)) => match w.options.iter().find(|o| o.id == p.mv) {
            // Numbers, evidence, confidence, title and caveats come from the simulator.
            Some(chosen) => Recommendation {
                reason: p.reason,
                model: Some(model_name(cfg, true)),
                source,
                latency_ms,
                ..built_in(snap, w, chosen)
            },
            None => with_error(
                snap,
                w,
                latency_ms,
                "The model chose a move that was not simulated".into(),
            ),
        },
        Err(e) => with_error(snap, w, latency_ms, e),
    }
}

fn with_error(snap: &Snapshot, w: &WhatIf, latency_ms: u64, error: String) -> Recommendation {
    let mut r = fallback(snap, w);
    r.latency_ms = latency_ms;
    r.error = Some(error);
    r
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
        assert_eq!((p.mv, p.reason.as_str()), (WhatIfId::FoldLine, "because"));
        assert!(parse_recommendation(r#"{"move":"teleport","reason":"x"}"#).is_err());
        assert!(parse_recommendation(r#"{"move":"reroute"}"#).is_err());
    }

    #[test]
    fn a_reason_may_only_repeat_figures_from_the_context() {
        let ctx = r#"{"blocked_s":41.0,"avg_wait_s":83.4,"peak_queue":12,"clock":"12:30"}"#;
        assert!(reason_is_grounded("Keeps the walkway clear.", ctx));
        assert!(reason_is_grounded("Blocked about 41 s, peak queue 12.", ctx));
        assert!(
            reason_is_grounded("Average wait 1:23.", ctx),
            "minutes:seconds of 83.4 s"
        );
        assert!(!reason_is_grounded("Cuts the wait by 90%.", ctx));
        assert!(!reason_is_grounded("Peak queue of 13.", ctx));
        // numerals in other scripts cannot be checked, so they are refused
        assert!(!reason_is_grounded("Peak queue \u{ff11}\u{ff12}.", ctx));
        assert!(!reason_is_grounded("About \u{0661}\u{0662} people.", ctx));
    }

    #[tokio::test]
    async fn the_card_numbers_come_from_the_simulator_not_the_model() {
        // a fake OpenAI-compatible server whose answer carries invented evidence and confidence
        use axum::{Json, Router, routing::post};
        let (snap, w) = live();
        let chosen = w.options.iter().find(|o| o.id != WhatIfId::DoNothing).unwrap().id;
        let reply = move |reason: &'static str| {
            let body = json!({"choices": [{"message": {"content": json!({
                "move": chosen.id_str(), "title": "Made-up title", "reason": reason,
                "evidence": ["Queue falls by 99%", "Wait 7 s", "Blocked 0 s"],
                "confidence": 0.99, "caveats": ["No risk at all"],
            }).to_string()}}]});
            Router::new().route("/chat/completions", post(move || async move { Json(body) }))
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            axum::serve(listener, reply("Keeps the walkway clear for the next few minutes."))
                .await
                .unwrap()
        });
        let mut c = cfg(Engine::Api);
        c.base_url = url;
        let r = recommend(&reqwest::Client::new(), &c, &snap, &w).await;
        assert_eq!(r.source, Source::Hy4, "{:?}", r.error);
        assert_eq!(r.mv, chosen);
        assert_eq!(r.reason, "Keeps the walkway clear for the next few minutes.");
        let built = built_in(&snap, &w, w.options.iter().find(|o| o.id == chosen).unwrap());
        assert_eq!(
            (r.evidence.clone(), r.confidence, r.caveats.clone()),
            (built.evidence, built.confidence, built.caveats)
        );
        assert_eq!(r.title, chosen.task_title());
        assert!(!r.evidence.join(" ").contains("99%") && r.confidence != 0.99);

        // a reason that quotes an invented figure is refused: built-in card, with the reason why
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, reply("Cuts the wait by 87%.")).await.unwrap() });
        let mut c = cfg(Engine::Api);
        c.base_url = url;
        let r = recommend(&reqwest::Client::new(), &c, &snap, &w).await;
        assert_eq!(r.source, Source::Fallback);
        assert!(r.error.unwrap().contains("not in the simulation"));
        assert!(!r.reason.contains("87"));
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

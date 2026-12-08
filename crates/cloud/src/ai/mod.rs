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

fn truncate(s: &str, n: usize) -> String {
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
        let mut body = json!({"model": model, "messages": messages, "max_tokens": max_tokens, "temperature": 0.2});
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
            .map(str::to_string)
            .ok_or_else(|| "Provider reply had no message content".to_string());
    }
}

/// `POST /api/settings/test`: a 5-token round trip to the fast model.
pub async fn test_connection(client: &reqwest::Client, cfg: &AiConfig) -> crate::routes::SettingsTest {
    let model = cfg.fast_model.clone();
    let started = Instant::now();
    let msgs = json!([{"role": "user", "content": "Reply with OK."}]);
    let res = chat(client, cfg, &model, msgs, 5, false).await;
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

/// The CLI needs ~6 s to start and hy4-flash then takes ~20-30 s, so the API timeout (default
/// 12 s) would always fail. The Now page shows the simulator's pick while this runs.
const CODEBUDDY_MIN_TIMEOUT_S: u32 = 60;

/// Through the CLI, `hy4` reasons at length (measured 98-150 s, ~9-11k output tokens on the live
/// context), while `hy4-flash` answers in ~23-27 s with the same pick. So the CLI uses the fast model.
fn codebuddy_model(cfg: &AiConfig) -> &str {
    &cfg.fast_model
}

/// The npm-installed CLI's entry script, so it can be run with `node` directly (Windows only;
/// elsewhere the `codebuddy` launcher is a real executable script).
fn npm_cli_script(cmd: &str) -> Option<std::path::PathBuf> {
    if !cfg!(windows) || cmd != "codebuddy" {
        return None;
    }
    let p = std::path::PathBuf::from(std::env::var_os("APPDATA")?)
        .join("npm/node_modules/@tencent-ai/codebuddy-code/bin/codebuddy");
    p.is_file().then_some(p)
}

/// Fixed CLI flags: one answer, no tools (the data is all in the prompt), no project settings,
/// memory or MCP servers loaded, nothing saved. Our own system prompt replaces the coding-agent one.
fn codebuddy_args(model: &str, system_prompt_file: &str) -> Vec<String> {
    [
        "-p",
        "Recommend one move using the Flowline data on stdin.",
        "--output-format",
        "json",
        "--model",
        model,
        "--tools=",
        "--max-turns",
        "1",
        "--no-session-persistence",
        "--strict-mcp-config",
        "--setting-sources=",
        "--effort",
        "low",
        "--system-prompt-file",
        system_prompt_file,
    ]
    .map(str::to_string)
    .to_vec()
}

/// Headless CodeBuddy (a.k.a. WorkBuddy Code) CLI call. Uses the account the CLI is logged into,
/// so no API key is needed. The context goes in on stdin, never on the command line: on Windows
/// the npm shim is a `.cmd` file run through cmd.exe, which can't safely carry quotes or newlines.
async fn run_codebuddy(cfg: &AiConfig, system_prompt: &str, context: &str) -> Result<String, String> {
    use std::fs::File;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tokio::process::Command;
    static CALL: AtomicU64 = AtomicU64::new(0);

    // Run outside the repo so the CLI picks up no project instructions or memory.
    let dir = std::env::temp_dir().join("flowline-codebuddy");
    std::fs::create_dir_all(&dir).map_err(|e| format!("CodeBuddy work dir: {e}"))?;
    let io = |e: std::io::Error| format!("CodeBuddy files: {e}");
    let prompt_file = dir.join("system-prompt.txt");
    std::fs::write(&prompt_file, system_prompt).map_err(io)?;
    let args = codebuddy_args(codebuddy_model(cfg), &prompt_file.to_string_lossy());

    // stdin/stdout/stderr are files, not pipes. The CLI starts a background daemon that can
    // inherit a pipe and hold it open, so reading a pipe to EOF would hang until the timeout.
    // With files we only wait for the process to exit, then read what it wrote.
    let n = CALL.fetch_add(1, Ordering::Relaxed);
    let tag = format!("{}-{n}", std::process::id());
    let (ctx_path, out_path, err_path) = (
        dir.join(format!("in-{tag}.txt")),
        dir.join(format!("out-{tag}.json")),
        dir.join(format!("err-{tag}.txt")),
    );
    std::fs::write(&ctx_path, context).map_err(io)?;
    let cleanup = || {
        for p in [&ctx_path, &out_path, &err_path] {
            let _ = std::fs::remove_file(p);
        }
    };

    let spawn_with = |cmd: &str, args: &[String]| -> std::io::Result<tokio::process::Child> {
        Command::new(cmd)
            .args(args)
            .current_dir(&dir)
            .kill_on_drop(true)
            .stdin(File::open(&ctx_path)?)
            .stdout(File::create(&out_path)?)
            .stderr(File::create(&err_path)?)
            .spawn()
    };
    // Prefer `node <cli script>`: with the npm `.cmd` shim, a timeout kills cmd.exe and leaves
    // the real node process running. Fall back to the command itself (or `<cmd>.cmd`).
    let child = match npm_cli_script(&cfg.codebuddy_cmd) {
        Some(script) => {
            let mut full = vec![script.to_string_lossy().into_owned()];
            full.extend(args.iter().cloned());
            spawn_with("node", &full)
        }
        None => match spawn_with(&cfg.codebuddy_cmd, &args) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && cfg!(windows) => {
                spawn_with(&format!("{}.cmd", cfg.codebuddy_cmd), &args)
            }
            other => other,
        },
    };
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            cleanup();
            return Err(format!("Could not run `{}`: {e}", cfg.codebuddy_cmd));
        }
    };
    let limit = cfg.timeout_s.max(CODEBUDDY_MIN_TIMEOUT_S);
    let status = tokio::time::timeout(Duration::from_secs(limit as u64), child.wait()).await;
    let stdout = std::fs::read(&out_path).unwrap_or_default();
    let stderr = std::fs::read(&err_path).unwrap_or_default();
    let status = match status {
        Err(_) => {
            let _ = child.kill().await;
            cleanup();
            return Err(format!("CodeBuddy timed out after {limit} s"));
        }
        Ok(s) => s,
    };
    cleanup();
    let status = status.map_err(|e| format!("CodeBuddy failed: {e}"))?;
    if !status.success() {
        let err = String::from_utf8_lossy(&stderr);
        return Err(truncate(&format!("CodeBuddy exited with {status}: {err}"), 200));
    }
    Ok(codebuddy_text(&String::from_utf8_lossy(&stdout)))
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
            match chat(client, cfg, &cfg.deep_model, msgs, 700, true).await {
                Ok(text) => parse_recommendation(&text).map(|p| (p, Source::Hy4)),
                Err(e) => Err(e),
            }
        }
        Engine::Codebuddy => {
            let data = format!("Current state and what-if results:\n{context}\n");
            match run_codebuddy(cfg, SYSTEM_PROMPT, &data).await {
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
            model: Some(match source {
                Source::Codebuddy => codebuddy_model(cfg).to_string(),
                _ => cfg.deep_model.clone(),
            }),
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

    #[test]
    fn codebuddy_args_are_headless_toolless_and_pick_the_model() {
        let a = codebuddy_args("hy4", "C:/tmp/sp.txt");
        let has = |pair: [&str; 2]| a.windows(2).any(|w| w[0] == pair[0] && w[1] == pair[1]);
        assert!(has(["--model", "hy4"]));
        assert!(has(["--output-format", "json"]));
        assert!(has(["--system-prompt-file", "C:/tmp/sp.txt"]));
        assert!(has(["--max-turns", "1"]));
        assert!(a.iter().any(|x| x == "--tools="), "no tools: all data is in the prompt");
        // Nothing user-controlled reaches the command line (cmd.exe shim on Windows).
        assert!(a.iter().all(|x| !x.contains('\n') && !x.contains('"')));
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

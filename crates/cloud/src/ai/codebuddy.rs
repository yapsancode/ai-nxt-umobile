//! The CodeBuddy CLI runner: one headless, tool-less answer from `hy4-flash` on the logged-in account.

use super::truncate;
use crate::settings::AiConfig;
use serde_json::Value;
use std::time::Duration;

/// Pull the model's text out of `codebuddy --output-format json` output (object or event array).
pub(super) fn codebuddy_text(stdout: &str) -> String {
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
pub(super) fn codebuddy_model(cfg: &AiConfig) -> &str {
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
fn codebuddy_args(model: &str, system_prompt_file: &str, task: &str) -> Vec<String> {
    [
        "-p",
        task,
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
pub async fn run_codebuddy(cfg: &AiConfig, system_prompt: &str, task: &str, context: &str) -> Result<String, String> {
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
    let args = codebuddy_args(codebuddy_model(cfg), &prompt_file.to_string_lossy(), task);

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

/// Same call with one picture: the image is copied into the CLI's work folder under a fixed,
/// quote-free name and referred to as `@<name>` in the task (the CLI attaches it as an image),
/// then deleted. Used for the blurred still frame of an uploaded clip.
pub async fn run_codebuddy_image(
    cfg: &AiConfig,
    system_prompt: &str,
    task: &str,
    image: &std::path::Path,
) -> Result<String, String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static IMG: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join("flowline-codebuddy");
    std::fs::create_dir_all(&dir).map_err(|e| format!("CodeBuddy work dir: {e}"))?;
    let name = format!(
        "still-{}-{}.png",
        std::process::id(),
        IMG.fetch_add(1, Ordering::Relaxed)
    );
    let copy = dir.join(&name);
    std::fs::copy(image, &copy).map_err(|e| format!("CodeBuddy image: {e}"))?;
    let r = run_codebuddy(
        cfg,
        system_prompt,
        &format!("{task} Photo: @{name}"),
        "See the attached photo.",
    )
    .await;
    let _ = std::fs::remove_file(&copy);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codebuddy_args_are_headless_toolless_and_pick_the_model() {
        let a = codebuddy_args("hy4", "C:/tmp/sp.txt", "Do it.");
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
}

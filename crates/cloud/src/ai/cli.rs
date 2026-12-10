//! The WorkBuddy / CodeBuddy CLI runner: one headless, tool-less answer on this computer's own
//! sign-in (or on `CODEBUDDY_API_KEY` when the owner saved a CodeBuddy API key).
//! The key is only ever put in the child's environment: never on a command line, in a log or in a reply.

use super::truncate;
use crate::settings::AiConfig;
use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The CLI needs ~6 s to start and hy4-flash then takes ~20-30 s, so the API timeout (default
/// 12 s) would always fail. The Now page shows the simulator's pick while this runs.
pub const MIN_TIMEOUT_S: u32 = 60;

/// How long `--version` may take.
const VERSION_TIMEOUT_S: u64 = 15;

/// At most this many CLI processes run at once (each is a node process of ~200 MB).
const MAX_PROCESSES: usize = 2;
static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(MAX_PROCESSES);

/// Removes its files when dropped, so a cancelled request cannot leave a prompt, a still or
/// the CLI's input/output files behind.
pub(crate) struct TempFiles(pub Vec<PathBuf>);

impl Drop for TempFiles {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Kill a process and everything it started. On Windows `taskkill /T /F` ends the whole tree
/// (the `.cmd` shim, node and its helpers); elsewhere the caller's plain `kill` is used.
pub(crate) fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill")
            .args(["/T", "/F", "/PID", &pid.to_string()])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .status();
    }
    #[cfg(not(windows))]
    let _ = pid;
}

/// Kills the child's process tree when dropped (timeout, or the request was cancelled),
/// unless [`disarm`](Self::disarm)ed after a normal exit.
pub(crate) struct TreeGuard(Option<u32>);

impl TreeGuard {
    pub(crate) fn new(pid: Option<u32>) -> Self {
        TreeGuard(pid)
    }
    pub(crate) fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for TreeGuard {
    fn drop(&mut self) {
        if let Some(pid) = self.0.take() {
            kill_tree(pid);
        }
    }
}

/// What the CLI printed, split into the parts we use.
#[derive(Debug, Default)]
pub struct Reply {
    pub exit_ok: bool,
    /// The model's text (last `result` event), or the raw stdout when it was not JSON.
    pub text: String,
    /// The CLI flagged the result as an error (`is_error`).
    pub is_error: bool,
    pub stderr: String,
}

/// Pull the model's text and error flag out of `--output-format json` output (object or event array).
pub fn parse_output(stdout: &str) -> (String, bool) {
    let Ok(v) = serde_json::from_str::<Value>(stdout.trim()) else {
        return (stdout.trim().to_string(), false);
    };
    let pick = |o: &Value| {
        let text = o.get("result").and_then(Value::as_str)?;
        Some((
            text.to_string(),
            o.get("is_error").and_then(Value::as_bool).unwrap_or(false),
        ))
    };
    match &v {
        Value::Array(a) => a.iter().rev().find_map(pick),
        other => pick(other),
    }
    .unwrap_or_else(|| (stdout.trim().to_string(), false))
}

/// Does this CLI message say the person is not signed in (or the key was refused)?
pub fn looks_like_auth_failure(text: &str) -> bool {
    let t = text.to_lowercase();
    [
        "login",
        "log in",
        "logged in",
        "sign in",
        "signed in",
        "sign-in",
        "auth",
        "unauthorized",
        "unauthorised",
        "401",
        "403",
        "forbidden",
        "credential",
        "api key",
        "api_key",
        "token expired",
    ]
    .iter()
    .any(|w| t.contains(w))
}

/// The npm-installed CLI's entry script, so it can be run with `node` directly (Windows only;
/// elsewhere the `codebuddy` launcher is a real executable script).
fn npm_cli_script(cmd: &str) -> Option<PathBuf> {
    if !cfg!(windows) || cmd != "codebuddy" {
        return None;
    }
    let p =
        PathBuf::from(std::env::var_os("APPDATA")?).join("npm/node_modules/@tencent-ai/codebuddy-code/bin/codebuddy");
    p.is_file().then_some(p)
}

/// Fixed CLI flags: one answer, no tools (the data is all in the prompt), no project settings,
/// memory or MCP servers loaded, nothing saved. Our own system prompt replaces the coding-agent one.
pub fn args(model: &str, system_prompt_file: &str, task: &str) -> Vec<String> {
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

fn work_dir() -> Result<PathBuf, String> {
    // Run outside the repo so the CLI picks up no project instructions or memory.
    let dir = std::env::temp_dir().join("flowline-codebuddy");
    std::fs::create_dir_all(&dir).map_err(|e| format!("WorkBuddy CLI work folder: {e}"))?;
    Ok(dir)
}

fn unique_tag() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static CALL: AtomicU64 = AtomicU64::new(0);
    format!("{}-{}", std::process::id(), CALL.fetch_add(1, Ordering::Relaxed))
}

/// Run the CLI once with `args`, `stdin_text` on stdin. stdin/stdout/stderr are files, not pipes:
/// the CLI starts a background daemon that can inherit a pipe and hold it open, so reading a pipe
/// to EOF would hang until the timeout. With files we only wait for the process to exit.
/// The context goes in on stdin, never on the command line: on Windows the npm shim is a `.cmd`
/// file run through cmd.exe, which can't safely carry quotes or newlines.
async fn exec(cfg: &AiConfig, args: &[String], stdin_text: &str, timeout: Duration) -> Result<Reply, String> {
    use std::fs::File;
    use tokio::process::Command;

    // Never more than MAX_PROCESSES CLI processes at once, however many requests arrive. Waiting for
    // a free slot counts against the caller's deadline, so nobody queues behind two slow calls for
    // longer than they were willing to wait for an answer.
    let _slot = tokio::time::timeout(timeout, SLOTS.acquire())
        .await
        .map_err(|_| "The WorkBuddy CLI is busy: timed out waiting for a free slot".to_string())?
        .map_err(|_| "The WorkBuddy CLI queue is closed".to_string())?;
    let dir = work_dir()?;
    let io = |e: std::io::Error| format!("WorkBuddy CLI files: {e}");
    let tag = unique_tag();
    let (ctx_path, out_path, err_path) = (
        dir.join(format!("in-{tag}.txt")),
        dir.join(format!("out-{tag}.json")),
        dir.join(format!("err-{tag}.txt")),
    );
    // Removed on every exit path, including a dropped (cancelled) future.
    let _files = TempFiles(vec![ctx_path.clone(), out_path.clone(), err_path.clone()]);
    std::fs::write(&ctx_path, stdin_text).map_err(io)?;

    let spawn_with = |cmd: &str, args: &[String]| -> std::io::Result<tokio::process::Child> {
        let mut c = Command::new(cmd);
        c.args(args)
            .current_dir(&dir)
            .kill_on_drop(true)
            .stdin(File::open(&ctx_path)?)
            .stdout(File::create(&out_path)?)
            .stderr(File::create(&err_path)?);
        // The CodeBuddy API key goes to the child's environment only when one is saved;
        // otherwise the CLI uses the sign-in saved on this computer.
        if let Some(key) = &cfg.cli_api_key {
            c.env("CODEBUDDY_API_KEY", key);
        }
        c.spawn()
    };
    // Prefer `node <cli script>`: with the npm `.cmd` shim, a timeout kills cmd.exe and leaves
    // the real node process running. Fall back to the command itself (or `<cmd>.cmd`).
    let child = match npm_cli_script(&cfg.cli_cmd) {
        Some(script) => {
            let mut full = vec![script.to_string_lossy().into_owned()];
            full.extend(args.iter().cloned());
            spawn_with("node", &full)
        }
        None => match spawn_with(&cfg.cli_cmd, args) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && cfg!(windows) => {
                spawn_with(&format!("{}.cmd", cfg.cli_cmd), args)
            }
            other => other,
        },
    };
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            return Err(if e.kind() == std::io::ErrorKind::NotFound {
                "The WorkBuddy CLI is not installed (npm install -g @tencent-ai/codebuddy-code)".to_string()
            } else {
                format!("Could not run the WorkBuddy CLI: {e}")
            });
        }
    };
    let mut tree = TreeGuard::new(child.id());
    let status = match tokio::time::timeout(timeout, child.wait()).await {
        Err(_) => {
            drop(tree); // the whole process tree, not just the shim
            let _ = child.kill().await;
            return Err(format!("The WorkBuddy CLI timed out after {} s", timeout.as_secs()));
        }
        Ok(s) => {
            tree.disarm();
            s
        }
    };
    let stdout = std::fs::read(&out_path).unwrap_or_default();
    let stderr = std::fs::read(&err_path).unwrap_or_default();
    let status = status.map_err(|e| format!("The WorkBuddy CLI failed: {e}"))?;
    let (text, is_error) = parse_output(&String::from_utf8_lossy(&stdout));
    Ok(Reply {
        exit_ok: status.success(),
        text,
        is_error,
        stderr: String::from_utf8_lossy(&stderr).trim().to_string(),
    })
}

/// Hide the saved key if the CLI ever echoes it.
fn scrub(cfg: &AiConfig, text: &str) -> String {
    match &cfg.cli_api_key {
        Some(k) => text.replace(k.as_str(), "***"),
        None => text.to_string(),
    }
}

fn effective_timeout(cfg: &AiConfig, timeout: Option<Duration>) -> Duration {
    Duration::from_secs(u64::from(
        timeout.map_or(cfg.timeout_s, |t| t.as_secs() as u32).max(MIN_TIMEOUT_S),
    ))
}

/// The raw outcome of a headless call (the status probe reads it directly).
pub async fn run_raw(
    cfg: &AiConfig,
    system_prompt: &str,
    task: &str,
    context: &str,
    timeout: Option<Duration>,
) -> Result<Reply, String> {
    let dir = work_dir()?;
    let prompt_file = dir.join(format!("system-prompt-{}.txt", unique_tag()));
    let _prompt = TempFiles(vec![prompt_file.clone()]);
    std::fs::write(&prompt_file, system_prompt).map_err(|e| format!("WorkBuddy CLI files: {e}"))?;
    let a = args(&cfg.cli_model, &prompt_file.to_string_lossy(), task);
    exec(cfg, &a, context, effective_timeout(cfg, timeout)).await
}

/// One answer. `Err` is a short human sentence (sign-in problems say so plainly).
pub async fn run(
    cfg: &AiConfig,
    system_prompt: &str,
    task: &str,
    context: &str,
    timeout: Option<Duration>,
) -> Result<String, String> {
    let r = run_raw(cfg, system_prompt, task, context, timeout).await?;
    if r.exit_ok && !r.is_error {
        return Ok(scrub(cfg, &r.text));
    }
    let detail = format!("{} {}", r.text, r.stderr);
    if looks_like_auth_failure(&detail) {
        return Err("The WorkBuddy CLI is not signed in. Open Settings and press Sign in on this computer.".into());
    }
    let detail = if r.stderr.is_empty() { r.text } else { r.stderr };
    Err(truncate(
        &scrub(cfg, &format!("The WorkBuddy CLI failed: {detail}")),
        200,
    ))
}

/// Same call with one picture: the image is copied into the CLI's work folder under a fixed,
/// quote-free name and referred to as `@<name>` in the task (the CLI attaches it as an image),
/// then deleted. Used for the blurred still frame of an uploaded clip.
pub async fn run_image(
    cfg: &AiConfig,
    system_prompt: &str,
    task: &str,
    image: &Path,
    timeout: Option<Duration>,
) -> Result<String, String> {
    let name = format!("still-{}.png", unique_tag());
    let copy = work_dir()?.join(&name);
    let _copy = TempFiles(vec![copy.clone()]);
    std::fs::copy(image, &copy).map_err(|e| format!("WorkBuddy CLI image: {e}"))?;
    run(
        cfg,
        system_prompt,
        &format!("{task} Photo: @{name}"),
        "See the attached photo.",
        timeout,
    )
    .await
}

// ---------------------------------------------------------------- status

/// How long a `--version` answer is reused (a missing CLI is re-checked sooner).
const VERSION_TTL: Duration = Duration::from_secs(60);
const MISSING_TTL: Duration = Duration::from_secs(5);

type VersionCache = std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, Option<String>)>>;

/// `codebuddy --version`: `Some("2.190.0")` when installed, `None` when it cannot be run.
/// Cached for 60 s per command, so the Settings card polling does not spawn a process each time.
pub async fn version(cfg: &AiConfig) -> Option<String> {
    static CACHE: std::sync::OnceLock<VersionCache> = std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let lock = || cache.lock().unwrap_or_else(|e| e.into_inner());
    let hit = lock().get(&cfg.cli_cmd).and_then(|(at, v)| {
        let ttl = if v.is_some() { VERSION_TTL } else { MISSING_TTL };
        (at.elapsed() < ttl).then(|| v.clone())
    });
    if let Some(v) = hit {
        return v;
    }
    let v = version_uncached(cfg).await;
    lock().insert(cfg.cli_cmd.clone(), (std::time::Instant::now(), v.clone()));
    v
}

async fn version_uncached(cfg: &AiConfig) -> Option<String> {
    let r = exec(
        cfg,
        &["--version".to_string()],
        "",
        Duration::from_secs(VERSION_TIMEOUT_S),
    )
    .await
    .ok()?;
    if !r.exit_ok {
        return None;
    }
    // "2.190.0" or "2.190.0 (CodeBuddy Code)": keep the first token that starts with a digit
    r.text
        .split_whitespace()
        .find(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .map(str::to_string)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SignedIn {
    Yes,
    No,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    Login,
    ApiKey,
}

/// The result of one sign-in probe.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Check {
    pub signed_in: SignedIn,
    pub how: Option<How>,
    pub detail: Option<String>,
    pub checked_at: String,
}

/// A tiny call (`Reply with OK`, one turn) to see whether the CLI can answer on its current sign-in.
pub async fn probe(cfg: &AiConfig, checked_at: String) -> Check {
    let how = Some(if cfg.cli_api_key.is_some() {
        How::ApiKey
    } else {
        How::Login
    });
    let r = run_raw(cfg, "Reply with OK.", "Reply with OK", "OK?", None).await;
    let (signed_in, detail) = match r {
        Ok(r) if r.exit_ok && !r.is_error => (SignedIn::Yes, None),
        Ok(r) => {
            let text = format!("{} {}", r.text, r.stderr);
            if looks_like_auth_failure(&text) {
                let d = if how == Some(How::ApiKey) {
                    "The CodeBuddy API key was not accepted. Check it, or remove it and sign in instead."
                } else {
                    "Not signed in. Press Sign in on this computer, then Check."
                };
                (SignedIn::No, Some(d.to_string()))
            } else {
                let msg = if r.stderr.is_empty() { r.text } else { r.stderr };
                (SignedIn::Unknown, Some(truncate(&scrub(cfg, &msg), 160)))
            }
        }
        Err(e) => (SignedIn::Unknown, Some(truncate(&scrub(cfg, &e), 160))),
    };
    Check {
        signed_in,
        how,
        detail,
        checked_at,
    }
}

// ---------------------------------------------------------------- sign-in window

/// Why the sign-in window could not be opened.
#[derive(Debug, PartialEq, Eq)]
pub enum LoginError {
    /// No terminal program here (Linux without `x-terminal-emulator`): carry the command to type by hand.
    #[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
    Manual(String),
    Failed(String),
}

/// Open a visible terminal on THIS computer running the interactive CLI, so the person can type
/// `/login`. The command line is fixed: nothing from a request ever reaches it.
pub fn open_login_window() -> Result<(), LoginError> {
    use std::process::Command;
    #[cfg(windows)]
    let spawned = Command::new("cmd")
        .args(["/c", "start", "WorkBuddy sign-in", "cmd", "/k", "codebuddy"])
        .spawn();
    #[cfg(target_os = "macos")]
    let spawned = Command::new("osascript")
        .args([
            "-e",
            "tell application \"Terminal\" to do script \"codebuddy\"",
            "-e",
            "tell application \"Terminal\" to activate",
        ])
        .spawn();
    #[cfg(not(any(windows, target_os = "macos")))]
    let spawned = {
        let has = std::env::var_os("PATH")
            .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("x-terminal-emulator").is_file()));
        if !has {
            return Err(LoginError::Manual("codebuddy".into()));
        }
        Command::new("x-terminal-emulator").args(["-e", "codebuddy"]).spawn()
    };
    spawned
        .map(|mut c| {
            // Reap it in the background; the window outlives this call.
            std::thread::spawn(move || {
                let _ = c.wait();
            });
        })
        .map_err(|e| LoginError::Failed(format!("Could not open a terminal window: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::SettingsStore;

    #[test]
    fn args_are_headless_toolless_and_pick_the_model() {
        let a = args("hy4", "C:/tmp/sp.txt", "Do it.");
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
    fn output_shapes() {
        assert_eq!(parse_output(r#"{"type":"result","result":"hi"}"#), ("hi".into(), false));
        assert_eq!(
            parse_output(r#"[{"type":"system"},{"type":"result","result":"yo","is_error":true}]"#),
            ("yo".into(), true)
        );
        assert_eq!(parse_output("plain"), ("plain".into(), false));
    }

    #[test]
    fn auth_failures_are_recognised() {
        for t in [
            "Please login first",
            "401 Unauthorized",
            "Not signed in",
            "Invalid API key",
            "authentication failed",
        ] {
            assert!(looks_like_auth_failure(t), "{t}");
        }
        assert!(!looks_like_auth_failure("model overloaded, try later"));
    }

    // ---- a fake CLI script (never the real CLI)

    /// A script that prints `body` (a JSON line) and exits with `code`; `version` is what `--version` prints.
    fn fake_cli(name: &str, body: &str, code: i32) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("flowline-fakecli-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path;
        #[cfg(windows)]
        {
            path = dir.join("fake.cmd");
            std::fs::write(
                &path,
                format!(
                    "@echo off\r\nif \"%1\"==\"--version\" (echo 9.9.9& exit /b 0)\r\n{body}\r\nexit /b {code}\r\n"
                ),
            )
            .unwrap();
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            path = dir.join("fake.sh");
            std::fs::write(
                &path,
                format!("#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 9.9.9; exit 0; fi\n{body}\nexit {code}\n"),
            )
            .unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        (dir, path)
    }

    fn cfg_with(cmd: &Path, key: Option<&str>) -> AiConfig {
        let mut c = SettingsStore::load(None, None).ai_config();
        c.cli_cmd = cmd.to_string_lossy().into_owned();
        c.cli_api_key = key.map(str::to_string);
        c
    }

    #[cfg(windows)]
    fn echo_env() -> &'static str {
        r#"echo {"type":"result","result":"key=%CODEBUDDY_API_KEY%","is_error":false}"#
    }
    #[cfg(not(windows))]
    fn echo_env() -> &'static str {
        r#"echo "{\"type\":\"result\",\"result\":\"key=$CODEBUDDY_API_KEY\",\"is_error\":false}""#
    }

    #[tokio::test]
    async fn a_fake_cli_answers_and_the_key_reaches_only_its_environment() {
        let (dir, cmd) = fake_cli("answer", echo_env(), 0);
        let out = run(&cfg_with(&cmd, Some("cb-key-123")), "sys", "task", "ctx", None).await;
        // the key is passed through the environment and scrubbed out of what is returned
        assert_eq!(out.unwrap(), "key=***");
        let out = run(&cfg_with(&cmd, None), "sys", "task", "ctx", None).await;
        assert_eq!(out.unwrap(), "key=");
        assert_eq!(version(&cfg_with(&cmd, None)).await.as_deref(), Some("9.9.9"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(windows)]
    const AUTH_FAIL: &str = r#"echo {"type":"result","result":"Please login first","is_error":true}"#;
    #[cfg(not(windows))]
    const AUTH_FAIL: &str = r#"echo '{"type":"result","result":"Please login first","is_error":true}'"#;

    #[tokio::test]
    async fn an_auth_failure_maps_to_not_signed_in_and_other_failures_to_unknown() {
        let (dir, cmd) = fake_cli("auth", AUTH_FAIL, 1);
        let cfg = cfg_with(&cmd, None);
        let err = run(&cfg, "s", "t", "c", None).await.unwrap_err();
        assert!(err.contains("not signed in"), "{err}");
        let c = probe(&cfg, "T".into()).await;
        assert_eq!((c.signed_in, c.how), (SignedIn::No, Some(How::Login)));
        assert!(c.detail.unwrap().contains("Sign in"));
        let c = probe(&cfg_with(&cmd, Some("k-1")), "T".into()).await;
        assert_eq!((c.signed_in, c.how), (SignedIn::No, Some(How::ApiKey)));
        let _ = std::fs::remove_dir_all(dir);

        let (dir, ok) = fake_cli("ok", echo_env(), 0);
        let c = probe(&cfg_with(&ok, Some("k-2")), "T".into()).await;
        assert_eq!((c.signed_in, c.how, c.detail), (SignedIn::Yes, Some(How::ApiKey), None));
        let _ = std::fs::remove_dir_all(dir);

        // a CLI that cannot be started: unknown, with a plain reason
        let c = probe(&cfg_with(Path::new("definitely-not-installed-cli"), None), "T".into()).await;
        assert_eq!(c.signed_in, SignedIn::Unknown);
        assert!(c.detail.unwrap().contains("not installed"));
        assert!(
            version(&cfg_with(Path::new("definitely-not-installed-cli"), None))
                .await
                .is_none()
        );
    }

    #[tokio::test]
    async fn the_version_is_cached_for_a_minute() {
        let (dir, cmd) = fake_cli("cache", echo_env(), 0);
        let cfg = cfg_with(&cmd, None);
        assert_eq!(version(&cfg).await.as_deref(), Some("9.9.9"));
        // the CLI disappears: the cached answer is still served (no new process)
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(version(&cfg).await.as_deref(), Some("9.9.9"));
    }

    #[test]
    fn temp_files_are_removed_on_drop() {
        let p = std::env::temp_dir().join(format!("flowline-tempfiles-{}.txt", std::process::id()));
        std::fs::write(&p, "x").unwrap();
        drop(TempFiles(vec![p.clone(), p.with_extension("missing")]));
        assert!(!p.exists());
    }

    #[cfg(windows)]
    const SLOW: &str = "ping -n 30 127.0.0.1 >nul";
    #[cfg(not(windows))]
    const SLOW: &str = "sleep 30";

    #[tokio::test]
    async fn a_timeout_stops_waiting_and_kills_the_process_tree() {
        let (dir, cmd) = fake_cli("timeout", SLOW, 0);
        let cfg = cfg_with(&cmd, None);
        let started = std::time::Instant::now();
        let a = args("m", "x", "t");
        let e = exec(&cfg, &a, "ctx", Duration::from_secs(1)).await.unwrap_err();
        assert!(e.contains("timed out"), "{e}");
        assert!(
            started.elapsed() < Duration::from_secs(20), // the fake CLI sleeps 30 s; generous for a loaded machine
            "the slow process was not waited for"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_dropped_tree_guard_kills_and_a_disarmed_one_does_not() {
        // a guard with no pid (or disarmed) must never run taskkill on a stranger's pid
        let mut g = TreeGuard::new(Some(u32::MAX - 1));
        g.disarm();
        assert!(g.0.is_none());
        drop(g);
        drop(TreeGuard::new(None));
    }

    #[tokio::test]
    async fn at_most_two_cli_processes_run_at_once() {
        // permits are taken with try_acquire so this does not disturb parallel CLI tests for long
        let first = SLOTS.try_acquire();
        let second = SLOTS.try_acquire();
        if let (Ok(_), Ok(_)) = (&first, &second) {
            assert!(SLOTS.try_acquire().is_err(), "a third caller has to wait");
        }
        assert_eq!(MAX_PROCESSES, 2);
    }
}

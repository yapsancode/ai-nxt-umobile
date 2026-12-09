//! Upload a clip -> analysed by `scripts/vision/analyze_clip.py` -> a draft floor plan
//! (docs/archive/video-floorplan.md). One job at a time. The clip and the blurred still frame are
//! deleted when the job ends; the job folder keeps only box coordinates and the draft.

pub mod hy4;

use crate::settings::AiConfig;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Longest a whole analysis may take before the script is killed.
const JOB_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// Video seconds analysed at most (CPU detection is ~1 s per processed frame).
pub const MAX_VIDEO_SECONDS: u32 = 120;
pub const MAX_UPLOAD_BYTES: u64 = 200 * 1024 * 1024;

struct Paths {
    /// `data/` (git-ignored): `video-jobs/<job>/` and `video/<site>.json`.
    data: PathBuf,
    /// `scripts/vision`, where `uv run python analyze_clip.py` runs.
    vision: PathBuf,
}

static PATHS: OnceLock<Paths> = OnceLock::new();
static JOBS: OnceLock<Mutex<HashMap<String, Job>>> = OnceLock::new();

/// Where jobs and attached clips live. Without it (tests, or no scripts folder) uploads are refused.
pub fn init(data: PathBuf, vision: PathBuf) {
    sweep(&data);
    let _ = PATHS.set(Paths { data, vision });
}

/// At startup no job is running, so every folder under `data/video-jobs` is a leftover (a clip
/// whose upload or analysis was cut off by a restart). Delete them all.
pub fn sweep(data: &Path) {
    let _ = std::fs::remove_dir_all(data.join("video-jobs"));
}

fn paths() -> Option<&'static Paths> {
    PATHS.get()
}

fn jobs() -> std::sync::MutexGuard<'static, HashMap<String, Job>> {
    JOBS.get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Finished jobs kept in memory (and on disk) for the editor and `attach`: the newest of these,
/// and none older than [`KEEP_FINISHED_FOR`].
const KEEP_FINISHED: usize = 20;
const KEEP_FINISHED_FOR: Duration = Duration::from_secs(3600);

struct Job {
    started: Instant,
    ended: Option<Instant>,
    ended_s: Option<f64>,
    file_name: Option<String>,
    stage: &'static str,
    message: String,
    dir: PathBuf,
    draft: Option<Value>,
    error: Option<String>,
}

/// What `GET /api/video/{job}` returns (`VideoJob` in web/src/api/types/video.ts).
#[derive(Clone, Debug, Serialize)]
pub struct JobView {
    pub job: String,
    pub stage: String,
    pub pct: f64,
    pub message: String,
    pub elapsed_s: f64,
    pub file_name: Option<String>,
    pub draft: Option<Value>,
    pub error: Option<String>,
}

/// A job id is `v<millis>`: safe as a folder name and in a URL.
pub fn valid_job_id(id: &str) -> bool {
    id.len() > 1 && id.len() < 24 && id.starts_with('v') && id[1..].chars().all(|c| c.is_ascii_digit())
}

/// Site ids that may name a file: `custom-<n>` and the built-in ids (letters, digits, dashes).
pub fn valid_site_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() < 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Is a clip being received or analysed now?
#[cfg(test)]
pub fn busy() -> bool {
    is_busy(&jobs())
}

fn is_busy(all: &HashMap<String, Job>) -> bool {
    all.values().any(|j| j.error.is_none() && j.stage != "done")
}

/// Drop finished jobs older than an hour, then all but the newest [`KEEP_FINISHED`], with their folders.
fn evict(all: &mut HashMap<String, Job>) {
    let mut finished: Vec<(String, Instant)> = all
        .iter()
        .filter_map(|(id, j)| j.ended.map(|t| (id.clone(), t)))
        .collect();
    finished.sort_by_key(|(_, t)| std::cmp::Reverse(*t));
    for (n, (id, t)) in finished.into_iter().enumerate() {
        if (n >= KEEP_FINISHED || t.elapsed() > KEEP_FINISHED_FOR)
            && let Some(j) = all.remove(&id)
        {
            let _ = std::fs::remove_dir_all(&j.dir);
        }
    }
}

/// Owns a job that is still receiving its upload. Dropping it (the client went away, an error,
/// the request future was cancelled) deletes the job and its folder; [`hand_off`](Self::hand_off)
/// gives the job to the worker instead.
pub struct UploadGuard {
    id: String,
    armed: bool,
}

impl UploadGuard {
    #[cfg(test)]
    pub fn id(&self) -> &str {
        &self.id
    }
    /// The clip is complete and the worker owns the job from here.
    pub fn hand_off(mut self) -> String {
        self.armed = false;
        self.id.clone()
    }
}

impl Drop for UploadGuard {
    fn drop(&mut self) {
        if self.armed {
            drop_job(&self.id);
        }
    }
}

/// Make the job folder for a new upload. The busy check and the insert happen under one lock, so
/// two uploads cannot both pass. `Err` = a user-facing sentence.
pub fn new_job(file_name: Option<String>) -> Result<(UploadGuard, PathBuf), String> {
    let p = paths().ok_or("Video analysis is not set up on this server.")?;
    let mut all = jobs();
    if is_busy(&all) {
        return Err("A clip is already being analysed. Wait for it to finish.".into());
    }
    evict(&mut all);
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let id = format!("v{ms}");
    let dir = p.data.join("video-jobs").join(&id);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not make the job folder: {e}"))?;
    all.insert(
        id.clone(),
        Job {
            started: Instant::now(),
            ended: None,
            ended_s: None,
            file_name,
            stage: "queued",
            message: "Receiving the clip".into(),
            dir: dir.clone(),
            draft: None,
            error: None,
        },
    );
    Ok((UploadGuard { id, armed: true }, dir))
}

/// Forget a job whose upload failed.
pub fn drop_job(id: &str) {
    if let Some(j) = jobs().remove(id) {
        let _ = std::fs::remove_dir_all(&j.dir);
    }
}

fn set(id: &str, stage: &'static str, message: impl Into<String>) {
    if let Some(j) = jobs().get_mut(id) {
        j.stage = stage;
        j.message = message.into();
    }
}

fn fail(id: &str, error: String) {
    if let Some(j) = jobs().get_mut(id) {
        j.ended = Some(Instant::now());
        j.ended_s = Some(j.started.elapsed().as_secs_f64());
        j.stage = "error";
        j.message = "Analysis failed".into();
        j.error = Some(error);
    }
}

/// The script's own progress file: `{stage, pct, message}`.
fn read_progress(dir: &Path) -> Option<(String, f64, String)> {
    let v: Value = serde_json::from_slice(&std::fs::read(dir.join("progress.json")).ok()?).ok()?;
    Some((
        v.get("stage")?.as_str()?.to_string(),
        v.get("pct").and_then(Value::as_f64).unwrap_or(0.0),
        v.get("message").and_then(Value::as_str).unwrap_or("").to_string(),
    ))
}

pub fn view(id: &str) -> Option<JobView> {
    let all = jobs();
    let j = all.get(id)?;
    let (mut stage, mut pct, mut message) = (j.stage.to_string(), 0.0, j.message.clone());
    match j.stage {
        // the script's stages (detect / layout) come from its progress file
        "detect" => {
            if let Some((s, p, m)) = read_progress(&j.dir)
                && s != "done"
                && s != "error"
            {
                stage = s;
                pct = p;
                if !m.is_empty() {
                    message = m;
                }
            }
        }
        "hy4" => pct = 95.0,
        "done" => pct = 100.0,
        _ => {}
    }
    Some(JobView {
        job: id.to_string(),
        stage,
        pct: pct.clamp(0.0, 100.0),
        message,
        elapsed_s: (j.ended_s.unwrap_or_else(|| j.started.elapsed().as_secs_f64()) * 10.0).round() / 10.0,
        file_name: j.file_name.clone(),
        draft: j.draft.clone(),
        error: j.error.clone(),
    })
}

/// Delete the clip and the still frame: the only pictures a job ever holds.
fn delete_pictures(dir: &Path) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("clip.") || name == "still.png" {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

fn tail(path: &Path, n: usize) -> String {
    let s = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = s.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(n)..].join(" | ")
}

/// Start a handed-off job. The analysis runs in its own task so that a panic there is caught
/// here: the clip and the still are deleted and the job is marked failed (never left running).
pub fn start(id: String, clip: PathBuf, ai: AiConfig, client: reqwest::Client) {
    let dir = clip.parent().map(Path::to_path_buf).unwrap_or_default();
    supervise(id.clone(), dir, run(id, clip, ai, client));
}

fn supervise(id: String, dir: PathBuf, work: impl std::future::Future<Output = ()> + Send + 'static) {
    tokio::spawn(async move {
        if let Err(e) = tokio::spawn(work).await {
            delete_pictures(&dir);
            let why = if e.is_panic() {
                "The analysis crashed."
            } else {
                "The analysis was cancelled."
            };
            fail(&id, format!("{why} The clip was deleted."));
        }
    });
}

/// Run the whole job: the analysis script, then the AI model on the blurred still, then the floor-plan check.
pub async fn run(id: String, clip: PathBuf, ai: AiConfig, client: reqwest::Client) {
    let Some(p) = paths() else {
        fail(&id, "Video analysis is not set up on this server.".into());
        return;
    };
    let dir = clip.parent().map(Path::to_path_buf).unwrap_or_default();
    set(&id, "detect", "Finding people");
    let result = run_script(&p.vision, &clip, &dir).await;
    if let Err(e) = result {
        delete_pictures(&dir);
        fail(&id, e);
        return;
    }
    let draft: Option<Value> = std::fs::read(dir.join("draft.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    let Some(mut draft) = draft else {
        delete_pictures(&dir);
        fail(&id, "The analysis finished but wrote no draft floor plan.".into());
        return;
    };

    // The AI names what it sees on ONE still frame with every person blurred
    let still = dir.join("still.png");
    let name = hy4::ai_name(&ai);
    if still.is_file() && hy4::unavailable(&ai).is_none() {
        set(&id, "hy4", format!("{name} looks at one blurred frame"));
        match hy4::read_still(&client, &ai, &still).await {
            Ok(read) => {
                hy4::apply(&mut draft, &read);
                hy4::label_model(
                    &mut draft,
                    &if ai.engine == crate::settings::Engine::Cli {
                        format!("{} (WorkBuddy CLI)", ai.cli_model)
                    } else {
                        crate::ai::model_name(&ai, false)
                    },
                );
            }
            Err(e) => hy4::note(
                &mut draft,
                &format!("{name} could not read the frame ({e}); the draft uses the tracker only."),
            ),
        }
    } else if still.is_file() {
        hy4::note(
            &mut draft,
            &format!(
                "{name} did not look at the frame: it needs an AI key in Settings. The draft uses the tracker only."
            ),
        );
    }
    delete_pictures(&dir);

    // the editor shows these errors; the draft is kept either way
    if let Some(sp) = draft
        .get("space")
        .cloned()
        .and_then(|v| serde_json::from_value::<space::Space>(v).ok())
    {
        draft["check"] = serde_json::to_value(sim::check_space(&sp)).unwrap_or(Value::Null);
    }
    let _ = std::fs::write(dir.join("draft.json"), serde_json::to_vec(&draft).unwrap_or_default());
    if let Some(j) = jobs().get_mut(&id) {
        j.ended = Some(Instant::now());
        j.ended_s = Some(j.started.elapsed().as_secs_f64());
        j.stage = "done";
        j.message = "Done".into();
        j.draft = Some(draft);
    }
}

async fn run_script(vision: &Path, clip: &Path, dir: &Path) -> Result<(), String> {
    use std::fs::File;
    let io = |e: std::io::Error| format!("Could not start the analysis: {e}");
    let out = File::create(dir.join("script-out.txt")).map_err(io)?;
    let err = File::create(dir.join("script-err.txt")).map_err(io)?;
    let max_s = MAX_VIDEO_SECONDS.to_string();
    let args = [
        "run".to_string(),
        "python".into(),
        "analyze_clip.py".into(),
        "--video".into(),
        clip.to_string_lossy().into_owned(),
        "--out".into(),
        dir.to_string_lossy().into_owned(),
        "--fps".into(),
        "3".into(),
        "--max-seconds".into(),
        max_s,
    ];
    // stdout/stderr go to files (never pipes we would have to drain)
    let mut child = tokio::process::Command::new("uv")
        .args(&args)
        .current_dir(vision)
        .kill_on_drop(true)
        .stdin(std::process::Stdio::null())
        .stdout(out)
        .stderr(err)
        .spawn()
        .map_err(|e| format!("Could not run `uv` in scripts/vision ({e}). Install uv and run `uv sync` there."))?;
    // `uv` starts python: on a timeout or a cancel the whole tree goes, not just `uv`.
    let mut tree = crate::ai::cli::TreeGuard::new(child.id());
    let status = match tokio::time::timeout(JOB_TIMEOUT, child.wait()).await {
        Err(_) => {
            drop(tree);
            let _ = child.kill().await;
            return Err(format!(
                "The analysis took longer than {} min and was stopped.",
                JOB_TIMEOUT.as_secs() / 60
            ));
        }
        Ok(s) => {
            tree.disarm();
            s.map_err(|e| format!("The analysis failed: {e}"))?
        }
    };
    if status.success() {
        return Ok(());
    }
    let said = read_progress(dir)
        .filter(|(s, _, m)| s == "error" && !m.is_empty())
        .map(|(_, _, m)| m)
        .unwrap_or_else(|| crate::ai::truncate(&tail(&dir.join("script-err.txt"), 3), 300));
    Err(if said.is_empty() {
        format!("The analysis stopped ({status}).")
    } else {
        said
    })
}

/// Keep the clip's numbers with the floor plan saved from its draft (`data/video/<site>.json`).
pub fn attach(job: &str, site_id: &str) -> Result<(), String> {
    let p = paths().ok_or("Video analysis is not set up on this server.")?;
    let (draft, file_name) = {
        let all = jobs();
        let j = all.get(job).ok_or("That analysis is no longer on the server.")?;
        (
            j.draft.clone().ok_or("That analysis has not finished.")?,
            j.file_name.clone(),
        )
    };
    let doc = json!({
        "site_id": site_id,
        "clip": file_name.unwrap_or_else(|| "uploaded clip".into()),
        "measured": draft.get("measured").cloned().unwrap_or(Value::Null),
        "found": draft.get("found").cloned().unwrap_or_else(|| json!([])),
    });
    let dir = p.data.join("video");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not save: {e}"))?;
    // Write a temp file and rename it over the target: a reader never sees half a document.
    let target = dir.join(format!("{site_id}.json"));
    let tmp = dir.join(format!("{site_id}.json.tmp"));
    std::fs::write(&tmp, serde_json::to_vec_pretty(&doc).unwrap_or_default())
        .and_then(|()| std::fs::rename(&tmp, &target))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("Could not save: {e}")
        })
}

pub fn for_site(site_id: &str) -> Option<Value> {
    let p = paths()?;
    serde_json::from_slice(&std::fs::read(p.data.join("video").join(format!("{site_id}.json"))).ok()?).ok()
}

/// `encodeURIComponent` undone (the browser sends the file name that way in a header).
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A short, safe display name and the file extension to store the clip under.
pub fn clip_name(header: Option<&str>) -> (Option<String>, &'static str) {
    let name = header
        .map(percent_decode)
        .map(|n| {
            n.rsplit(['/', '\\'])
                .next()
                .unwrap_or("")
                .chars()
                .filter(|c| !c.is_control())
                .take(80)
                .collect::<String>()
        })
        .filter(|n| !n.trim().is_empty());
    let ext = name
        .as_deref()
        .and_then(|n| n.rsplit_once('.'))
        .map(|(_, e)| e.to_ascii_lowercase())
        .and_then(|e| {
            ["mp4", "mov", "webm", "mkv", "avi", "m4v"]
                .into_iter()
                .find(|x| *x == e)
        })
        .unwrap_or("mp4");
    (name, ext)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_names_are_safe() {
        assert!(valid_job_id("v1765262000123"));
        assert!(!valid_job_id("v12/../x"));
        assert!(!valid_job_id("../v1"));
        assert!(valid_site_id("custom-3"));
        assert!(!valid_site_id("../settings"));
        assert!(!valid_site_id("Custom 3"));
        assert_eq!(percent_decode("checkout%20line.MP4"), "checkout line.MP4");
        assert_eq!(percent_decode("50%"), "50%");
        assert_eq!(
            clip_name(Some("C%3A%5Cclips%5Ccheckout.MOV")),
            (Some("checkout.MOV".into()), "mov")
        );
        assert_eq!(clip_name(Some("evil.exe")).1, "mp4");
        assert_eq!(clip_name(None), (None, "mp4"));
    }

    // ---- upload guard, eviction, sweep, supervision (these share the global job map: one at a time)

    static SERIAL: Mutex<()> = Mutex::new(());

    fn test_data() -> PathBuf {
        static DIR: OnceLock<PathBuf> = OnceLock::new();
        let d = DIR
            .get_or_init(|| std::env::temp_dir().join(format!("flowline-video-test-{}", std::process::id())))
            .clone();
        init(d.clone(), d.join("vision"));
        d
    }

    /// Finish and forget every job so the next test starts with none running.
    fn clear_jobs() {
        let mut all = jobs();
        for j in all.values() {
            let _ = std::fs::remove_dir_all(&j.dir);
        }
        all.clear();
    }

    #[test]
    fn a_dropped_upload_removes_the_job_and_its_partial_clip_unless_handed_off() {
        let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        test_data();
        clear_jobs();
        // the client disconnects mid-upload: the guard is dropped with a partial clip on disk
        let (guard, dir) = new_job(Some("a.mp4".into())).unwrap();
        let id = guard.id().to_string();
        std::fs::write(dir.join("clip.mp4"), b"partial").unwrap();
        assert!(busy());
        drop(guard);
        assert!(!busy(), "busy() must not stay true forever");
        assert!(view(&id).is_none());
        assert!(!dir.exists(), "the partial clip and its folder are gone");
        // handed to the worker: the job and its folder stay
        let (guard, dir) = new_job(None).unwrap();
        let id = guard.hand_off();
        assert!(view(&id).is_some() && dir.exists());
        assert!(busy(), "a running job blocks the next upload");
        clear_jobs();
    }

    #[test]
    fn only_one_of_many_simultaneous_uploads_gets_the_slot() {
        let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        test_data();
        clear_jobs();
        let results: Vec<_> = (0..8)
            .map(|_| std::thread::spawn(|| new_job(None).map(|(g, _)| g)))
            .collect::<Vec<_>>()
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect();
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        drop(results);
        clear_jobs();
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)] // serialises tests that share the global job map
    async fn a_panicking_analysis_deletes_the_clip_and_marks_the_job_failed() {
        let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        test_data();
        clear_jobs();
        let (guard, dir) = new_job(None).unwrap();
        let clip = dir.join("clip.mp4");
        std::fs::write(&clip, b"video").unwrap();
        std::fs::write(dir.join("still.png"), b"png").unwrap();
        let id = guard.hand_off();
        supervise(id.clone(), dir.clone(), async { panic!("detector blew up") });
        for _ in 0..100 {
            if view(&id).is_some_and(|v| v.stage == "error") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let v = view(&id).unwrap();
        assert_eq!(v.stage, "error");
        assert!(v.error.unwrap().contains("crashed"));
        assert!(!clip.exists() && !dir.join("still.png").exists());
        assert!(!busy(), "a failed job frees the slot");
        clear_jobs();
    }

    #[test]
    fn startup_sweeps_leftover_job_folders() {
        let data = std::env::temp_dir().join(format!("flowline-sweep-{}", std::process::id()));
        let left = data.join("video-jobs").join("v123");
        std::fs::create_dir_all(&left).unwrap();
        std::fs::write(left.join("clip.mp4"), b"x").unwrap();
        std::fs::create_dir_all(data.join("video")).unwrap();
        std::fs::write(data.join("video").join("site.json"), b"{}").unwrap();
        sweep(&data);
        assert!(!data.join("video-jobs").exists());
        assert!(
            data.join("video").join("site.json").exists(),
            "attached floor-plan data is kept"
        );
        let _ = std::fs::remove_dir_all(data);
    }

    fn finished(dir: PathBuf, age: Duration) -> Job {
        Job {
            started: Instant::now(),
            ended: Instant::now().checked_sub(age),
            ended_s: Some(1.0),
            file_name: None,
            stage: "done",
            message: String::new(),
            dir,
            draft: None,
            error: None,
        }
    }

    #[test]
    fn finished_jobs_are_evicted_after_twenty_or_an_hour() {
        let root = std::env::temp_dir().join(format!("flowline-evict-{}", std::process::id()));
        let mut all = HashMap::new();
        for i in 0..25u64 {
            let dir = root.join(format!("v{i}"));
            std::fs::create_dir_all(&dir).unwrap();
            all.insert(format!("v{i}"), finished(dir, Duration::from_secs(i + 1)));
        }
        let old = root.join("old");
        std::fs::create_dir_all(&old).unwrap();
        all.insert("vold".into(), finished(old.clone(), Duration::from_secs(2 * 3600)));
        let running = root.join("running");
        std::fs::create_dir_all(&running).unwrap();
        let mut r = finished(running, Duration::ZERO);
        (r.ended, r.stage) = (None, "detect");
        all.insert("vrun".into(), r);
        evict(&mut all);
        assert_eq!(all.len(), 21, "20 newest finished + the running one");
        assert!(all.contains_key("v0") && all.contains_key("v19") && !all.contains_key("v20"));
        assert!(!all.contains_key("vold") && !old.exists());
        assert!(all.contains_key("vrun"));
        let _ = std::fs::remove_dir_all(root);
    }
}

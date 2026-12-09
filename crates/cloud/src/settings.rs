//! AI provider settings, persisted to `<workspace>/data/settings.json` (git-ignored).
//! The API key is stored in that file but is never returned by the API: only `api_key_set`
//! and a masked hint leave this module.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const TOKENHUB_URL: &str = "https://tokenhub.tencentmaas.com/v1";

/// Manager-selected connections are supplied with each AI request and never persisted.
#[derive(Deserialize)]
pub struct PersonalConnection {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
}

#[derive(Serialize)]
pub struct ProviderPreset {
    provider: Provider,
    name: &'static str,
    base_url: &'static str,
    model: &'static str,
    openrouter_model: Option<&'static str>,
}

impl ProviderPreset {
    const fn new(
        provider: Provider,
        name: &'static str,
        base_url: &'static str,
        model: &'static str,
        openrouter_model: Option<&'static str>,
    ) -> Self {
        Self {
            provider,
            name,
            base_url,
            model,
            openrouter_model,
        }
    }
}

pub const PRESETS: &[ProviderPreset] = &[
    ProviderPreset::new(
        Provider::Gemini,
        "Gemini 4 Hydrogen",
        "https://generativelanguage.googleapis.com/v1beta/openai",
        "gemini-4-hydrogen",
        Some("google/gemini-4-hydrogen"),
    ),
    ProviderPreset::new(
        Provider::Tokenhub,
        "Tencent HY4 Flash",
        TOKENHUB_URL,
        "hy4-flash",
        Some("tencent/hy4-flash"),
    ),
    ProviderPreset::new(
        Provider::Openrouter,
        "OpenRouter",
        "https://openrouter.ai/api/v1",
        "tencent/hy4-flash",
        None,
    ),
    ProviderPreset::new(
        Provider::Deepseek,
        "DeepSeek V4.1 Flash",
        "https://api.deepseek.com",
        "deepseek-flash",
        Some("deepseek/deepseek-v4.1-flash-1017"),
    ),
    ProviderPreset::new(
        Provider::Openai,
        "OpenAI",
        "https://api.openai.com/v1",
        "gpt-4.1-mini",
        None,
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Tokenhub,
    Gemini,
    Openrouter,
    Deepseek,
    Openai,
    Workbuddy,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    Api,
    Codebuddy,
    Off,
}

/// What is written to disk (includes the secret).
#[derive(Clone, Serialize, Deserialize)]
struct Stored {
    provider: Provider,
    base_url: String,
    fast_model: String,
    deep_model: String,
    engine: Engine,
    codebuddy_cmd: String,
    timeout_s: u32,
    #[serde(default)]
    api_key: String,
}

impl Default for Stored {
    fn default() -> Self {
        Stored {
            provider: Provider::Tokenhub,
            base_url: TOKENHUB_URL.into(),
            fast_model: "hy4-flash".into(),
            deep_model: "hy4".into(),
            engine: Engine::Api,
            codebuddy_cmd: "codebuddy".into(),
            timeout_s: 12,
            api_key: String::new(),
        }
    }
}

/// The public shape (contract `Settings`). No secret.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Settings {
    pub provider: Provider,
    pub base_url: String,
    pub api_key_set: bool,
    pub api_key_hint: String,
    pub fast_model: String,
    pub deep_model: String,
    pub engine: Engine,
    pub codebuddy_cmd: String,
    pub timeout_s: u32,
}

/// POST body: `Partial<Settings> & { api_key?, clear_key? }`. Unknown fields (e.g. `api_key_set`) are ignored.
#[derive(Default, Deserialize)]
pub struct SettingsUpdate {
    pub provider: Option<Provider>,
    pub base_url: Option<String>,
    pub fast_model: Option<String>,
    pub deep_model: Option<String>,
    pub engine: Option<Engine>,
    pub codebuddy_cmd: Option<String>,
    pub timeout_s: Option<u32>,
    pub api_key: Option<String>,
    pub clear_key: Option<bool>,
}

/// Everything the AI client needs, with the key resolved (saved key, else environment).
#[derive(Clone)]
pub struct AiConfig {
    pub base_url: String,
    pub api_key: Option<String>,
    pub fast_model: String,
    pub deep_model: String,
    pub engine: Engine,
    pub codebuddy_cmd: String,
    pub timeout_s: u32,
}

pub struct SettingsStore {
    path: Option<PathBuf>,
    stored: Stored,
    /// `TOKENHUB_API_KEY` from the environment or `.env`; used when no key is saved.
    env_key: Option<String>,
}

/// First 3 chars + "…" + last 4. Short keys show only the ellipsis and the end.
pub fn mask_key(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.is_empty() {
        return String::new();
    }
    if chars.len() < 12 {
        let tail: String = chars[chars.len().saturating_sub(2)..].iter().collect();
        return format!("…{tail}");
    }
    let head: String = chars[..3].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}…{tail}")
}

/// Read one variable from a `.env` file without touching the process environment or logging it.
pub fn read_dotenv(path: &Path, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    text.lines().find_map(|line| {
        let line = line.trim();
        if line.starts_with('#') {
            return None;
        }
        let (k, v) = line.split_once('=')?;
        if k.trim().trim_start_matches("export ").trim() != name {
            return None;
        }
        let v = v.trim().trim_matches('"').trim_matches('\'').trim();
        (!v.is_empty()).then(|| v.to_string())
    })
}

impl SettingsStore {
    /// Load from `path` (missing or unreadable file = defaults). `path = None` keeps it in memory (tests).
    pub fn load(path: Option<PathBuf>, env_key: Option<String>) -> Self {
        let stored = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str::<Stored>(&t).ok())
            .unwrap_or_default();
        SettingsStore {
            path,
            stored,
            env_key: env_key.filter(|k| !k.trim().is_empty()),
        }
    }

    fn effective_key(&self) -> Option<&str> {
        let k = self.stored.api_key.as_str();
        if !k.is_empty() {
            return Some(k);
        }
        self.env_key
            .as_deref()
            .filter(|_| self.stored.base_url.trim_end_matches('/') == TOKENHUB_URL)
    }

    pub fn public(&self) -> Settings {
        let key = self.effective_key();
        Settings {
            provider: self.stored.provider,
            base_url: self.stored.base_url.clone(),
            api_key_set: key.is_some(),
            api_key_hint: key.map(mask_key).unwrap_or_default(),
            fast_model: self.stored.fast_model.clone(),
            deep_model: self.stored.deep_model.clone(),
            engine: self.stored.engine,
            codebuddy_cmd: self.stored.codebuddy_cmd.clone(),
            timeout_s: self.stored.timeout_s,
        }
    }

    pub fn ai_config(&self) -> AiConfig {
        AiConfig {
            base_url: self.stored.base_url.clone(),
            api_key: self.effective_key().map(str::to_string),
            fast_model: self.stored.fast_model.clone(),
            deep_model: self.stored.deep_model.clone(),
            engine: self.stored.engine,
            codebuddy_cmd: self.stored.codebuddy_cmd.clone(),
            timeout_s: self.stored.timeout_s,
        }
    }

    pub fn for_request(&self, personal: Option<PersonalConnection>) -> Result<AiConfig, String> {
        let Some(personal) = personal else {
            return Ok(self.ai_config());
        };
        let base = personal.base_url.trim().trim_end_matches('/');
        // Only a host administrator may introduce a new upstream destination.
        if !PRESETS.iter().any(|p| p.base_url == base) && base != self.stored.base_url.trim_end_matches('/') {
            return Err("Choose a listed provider or use the custom base URL configured by the host".into());
        }
        let url = reqwest::Url::parse(base).map_err(|_| "Invalid provider URL")?;
        let loopback = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if (url.scheme() != "https" && !(url.scheme() == "http" && loopback))
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("Use a plain HTTPS base URL, or HTTP on localhost".into());
        }
        let model = personal.model.trim();
        if model.is_empty()
            || model.len() > 180
            || !model
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._/:@".contains(&b))
        {
            return Err("Enter a valid model ID from your provider".into());
        }
        let key = personal.api_key.trim();
        if key.is_empty() || key.len() > 4096 || !key.bytes().all(|b| b.is_ascii_graphic()) || model.contains(key) {
            return Err("Enter a valid personal API key".into());
        }
        Ok(AiConfig {
            base_url: base.into(),
            api_key: Some(key.into()),
            fast_model: model.into(),
            deep_model: model.into(),
            engine: Engine::Api,
            codebuddy_cmd: String::new(),
            timeout_s: self.stored.timeout_s,
        })
    }

    /// Merge an update, persist, return the public view. `Err` carries a user-facing message.
    pub fn update(&mut self, u: SettingsUpdate) -> Result<Settings, String> {
        let mut next = self.stored.clone();
        if let Some(p) = u.provider {
            if p != next.provider
                && let Some(preset) = PRESETS.iter().find(|preset| preset.provider == p)
            {
                next.base_url = preset.base_url.into();
                next.fast_model = preset.model.into();
                next.deep_model = preset.model.into();
            }
            next.provider = p;
        }
        if let Some(url) = u.base_url {
            let url = url.trim().trim_end_matches('/').to_string();
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return Err("base_url must start with http:// or https://".into());
            }
            next.base_url = url;
        }
        for (slot, v) in [
            (&mut next.fast_model, u.fast_model),
            (&mut next.deep_model, u.deep_model),
            (&mut next.codebuddy_cmd, u.codebuddy_cmd),
        ] {
            if let Some(v) = v {
                let v = v.trim();
                if !v.is_empty() {
                    *slot = v.to_string();
                }
            }
        }
        if let Some(e) = u.engine {
            next.engine = e;
        }
        if let Some(t) = u.timeout_s {
            next.timeout_s = t.clamp(1, 120);
        }
        if self.stored.base_url.trim_end_matches('/') != next.base_url.trim_end_matches('/') {
            next.api_key.clear();
        }
        if u.clear_key == Some(true) {
            next.api_key.clear();
        } else if let Some(k) = u.api_key {
            // An empty string means "leave unchanged" so the form can be re-saved without retyping.
            let k = k.trim();
            if !k.is_empty() {
                next.api_key = k.to_string();
            }
        }
        self.persist(&next)?;
        self.stored = next;
        Ok(self.public())
    }

    fn persist(&self, s: &Stored) -> Result<(), String> {
        let Some(path) = &self.path else { return Ok(()) };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        let text = serde_json::to_vec_pretty(s).map_err(|e| e.to_string())?;
        let nonce = getrandom::u64().map_err(|e| e.to_string())?;
        let pending = path.with_extension(format!("json.{nonce:x}.tmp"));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options
            .open(&pending)
            .map_err(|e| format!("cannot save settings: {e}"))?;
        // An interrupted write must not truncate an already working team configuration.
        use std::io::Write;
        let written = file.write_all(&text).and_then(|()| file.sync_all());
        drop(file);
        written.and_then(|()| std::fs::rename(&pending, path)).map_err(|e| {
            let _ = std::fs::remove_file(&pending);
            format!("cannot save settings: {e}")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upd(f: impl FnOnce(&mut SettingsUpdate)) -> SettingsUpdate {
        let mut u = SettingsUpdate::default();
        f(&mut u);
        u
    }

    #[test]
    fn key_is_masked_and_never_returned() {
        let mut s = SettingsStore::load(None, None);
        assert!(!s.public().api_key_set);
        let out = s
            .update(upd(|u| u.api_key = Some("sk-abcdefghijklmnopA9F2".into())))
            .unwrap();
        assert!(out.api_key_set);
        assert_eq!(out.api_key_hint, "sk-…A9F2");
        let json = serde_json::to_string(&out).unwrap();
        assert!(!json.contains("abcdefgh"), "{json}");
    }

    #[test]
    fn empty_string_keeps_key_and_clear_removes_it() {
        let mut s = SettingsStore::load(None, None);
        s.update(upd(|u| u.api_key = Some("sk-abcdefghijklmnopA9F2".into())))
            .unwrap();
        let out = s.update(upd(|u| u.api_key = Some(String::new()))).unwrap();
        assert!(out.api_key_set, "empty api_key must leave the key unchanged");
        let out = s.update(upd(|u| u.clear_key = Some(true))).unwrap();
        assert!(!out.api_key_set);
        assert_eq!(out.api_key_hint, "");
    }

    #[test]
    fn env_key_is_the_fallback_and_saved_key_wins() {
        let mut s = SettingsStore::load(None, Some("envkey-1234567890-WXYZ".into()));
        assert!(s.public().api_key_set);
        assert_eq!(s.ai_config().api_key.as_deref(), Some("envkey-1234567890-WXYZ"));
        s.update(upd(|u| u.api_key = Some("saved-key-0123456789-ABCD".into())))
            .unwrap();
        assert_eq!(s.ai_config().api_key.as_deref(), Some("saved-key-0123456789-ABCD"));
    }

    #[test]
    fn changing_host_endpoint_never_reuses_another_providers_key() {
        let mut store = SettingsStore::load(None, Some("tokenhub-host-key".into()));
        store
            .update(upd(|u| u.api_key = Some("first-saved-key".into())))
            .unwrap();
        store
            .update(upd(|u| u.base_url = Some("https://example.org/v1".into())))
            .unwrap();
        assert!(store.ai_config().api_key.is_none());
        store
            .update(upd(|u| u.api_key = Some("replacement-key".into())))
            .unwrap();
        assert_eq!(store.ai_config().api_key.as_deref(), Some("replacement-key"));
        store.update(upd(|u| u.base_url = Some(TOKENHUB_URL.into()))).unwrap();
        assert_eq!(store.ai_config().api_key.as_deref(), Some("tokenhub-host-key"));
    }

    #[test]
    fn defaults_and_validation() {
        let mut s = SettingsStore::load(None, None);
        let p = s.public();
        assert_eq!(p.base_url, TOKENHUB_URL);
        assert_eq!(
            (p.fast_model.as_str(), p.deep_model.as_str(), p.timeout_s),
            ("hy4-flash", "hy4", 12)
        );
        assert!(s.update(upd(|u| u.base_url = Some("ftp://x".into()))).is_err());
        let out = s
            .update(upd(|u| {
                u.provider = Some(Provider::Workbuddy);
                u.base_url = Some("http://localhost:9000/v1/".into());
            }))
            .unwrap();
        assert_eq!(out.base_url, "http://localhost:9000/v1");
    }

    #[test]
    fn persists_to_disk_with_key_but_public_view_hides_it() {
        let dir = std::env::temp_dir().join(format!("flowline-settings-{}", std::process::id()));
        let path = dir.join("settings.json");
        let mut s = SettingsStore::load(Some(path.clone()), None);
        s.update(upd(|u| {
            u.provider = Some(Provider::Gemini);
            u.api_key = Some("sk-persisted-0123456789".into());
        }))
        .unwrap();
        let again = SettingsStore::load(Some(path.clone()), None);
        assert!(again.public().api_key_set);
        let cfg = again.for_request(None).unwrap();
        assert_eq!(cfg.fast_model, "gemini-4-hydrogen");
        assert_eq!(cfg.deep_model, cfg.fast_model);
        assert_eq!(cfg.api_key.as_deref(), Some("sk-persisted-0123456789"));
        assert!(!serde_json::to_string(&again.public()).unwrap().contains("persisted"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn dotenv_parsing() {
        let dir = std::env::temp_dir().join(format!("flowline-env-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(".env");
        std::fs::write(&p, "# c\nOTHER=1\nTOKENHUB_API_KEY=\"abc123\"\n").unwrap();
        assert_eq!(read_dotenv(&p, "TOKENHUB_API_KEY").as_deref(), Some("abc123"));
        assert_eq!(read_dotenv(&p, "MISSING"), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}

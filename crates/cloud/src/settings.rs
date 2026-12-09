//! AI provider settings, persisted to `<workspace>/data/settings.json` (git-ignored).
//! The API key is stored in that file but is never returned by the API: only `api_key_set`
//! and a masked hint leave this module.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const TOKENHUB_URL: &str = "https://tokenhub.tencentmaas.com/v1";

/// One entry of the provider picker (`GET /api/ai/providers`). `model` is the fast model the
/// preset applies; `openrouter_model` is the same model's id when reached through OpenRouter.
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

fn preset_for(provider: Provider) -> Option<&'static ProviderPreset> {
    PRESETS.iter().find(|p| p.provider == provider)
}

fn same_url(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    /// Also reads the retired `workbuddy` value from older settings files.
    #[serde(alias = "workbuddy")]
    Tokenhub,
    Gemini,
    Openrouter,
    Deepseek,
    Openai,
    Custom,
}

/// `Api` calls the configured OpenAI-compatible endpoint (bring your own key); `Cli` runs the
/// WorkBuddy/CodeBuddy command-line tool on this computer; `Off` uses the built-in text everywhere.
/// Settings files from the CodeBuddy-CLI days say `codebuddy`: that reads as `Cli`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    Api,
    Cli,
    Off,
}

impl<'de> Deserialize<'de> for Engine {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        match text.as_str() {
            "api" => Ok(Engine::Api),
            "cli" | "codebuddy" => Ok(Engine::Cli),
            "off" => Ok(Engine::Off),
            other => Err(serde::de::Error::unknown_variant(other, &["api", "cli", "off"])),
        }
    }
}

/// What is written to disk (includes the secret).
#[derive(Clone, Serialize, Deserialize)]
struct Stored {
    provider: Provider,
    base_url: String,
    fast_model: String,
    deep_model: String,
    engine: Engine,
    timeout_s: u32,
    #[serde(default)]
    api_key: String,
    /// Model name passed to the WorkBuddy/CodeBuddy CLI.
    #[serde(default = "default_cli_model")]
    cli_model: String,
    /// Optional CodeBuddy API key for the CLI (`CODEBUDDY_API_KEY`); empty = use the CLI's own sign-in.
    #[serde(default)]
    cli_api_key: String,
    /// Optional Telegram floor alerts. Off unless both are set (here or in the environment).
    #[serde(default)]
    telegram_token: String,
    #[serde(default)]
    telegram_chat_id: String,
}

fn default_cli_model() -> String {
    "hy4-flash".into()
}

impl Default for Stored {
    fn default() -> Self {
        Stored {
            provider: Provider::Tokenhub,
            base_url: TOKENHUB_URL.into(),
            fast_model: "hy4-flash".into(),
            deep_model: "hy4-flash".into(),
            engine: Engine::Api,
            timeout_s: 12,
            api_key: String::new(),
            cli_model: default_cli_model(),
            cli_api_key: String::new(),
            telegram_token: String::new(),
            telegram_chat_id: String::new(),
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
    pub timeout_s: u32,
    /// Model the WorkBuddy CLI is asked for.
    pub cli_model: String,
    /// A CodeBuddy API key is saved for the CLI (never returned).
    pub cli_key_set: bool,
    pub cli_key_hint: String,
    /// Telegram floor alerts: on only when a bot token and chat id are both available.
    pub telegram_on: bool,
    pub telegram_token_set: bool,
    pub telegram_token_hint: String,
    pub telegram_chat_id: String,
}

/// POST body: `Partial<Settings> & { api_key?, clear_key? }`. Unknown fields (e.g. `api_key_set`) are ignored.
#[derive(Default, Deserialize)]
pub struct SettingsUpdate {
    pub provider: Option<Provider>,
    pub base_url: Option<String>,
    pub fast_model: Option<String>,
    pub deep_model: Option<String>,
    pub engine: Option<Engine>,
    pub timeout_s: Option<u32>,
    pub api_key: Option<String>,
    pub clear_key: Option<bool>,
    pub cli_model: Option<String>,
    /// Empty = leave unchanged (like `api_key`).
    pub cli_api_key: Option<String>,
    pub clear_cli_key: Option<bool>,
    /// Empty = leave unchanged (like `api_key`).
    pub telegram_token: Option<String>,
    pub clear_telegram_token: Option<bool>,
    /// A number such as -1001234567890. Empty = forget the saved one.
    pub telegram_chat_id: Option<String>,
}

/// A usable Telegram destination. The token is a secret: never log or return it.
#[derive(Clone)]
pub struct TelegramConfig {
    pub token: String,
    pub chat_id: i64,
}

/// Everything the AI client needs, with the key resolved (saved key, else environment).
#[derive(Clone)]
pub struct AiConfig {
    pub base_url: String,
    pub api_key: Option<String>,
    pub fast_model: String,
    pub deep_model: String,
    pub engine: Engine,
    pub timeout_s: u32,
    /// WorkBuddy/CodeBuddy CLI: model, optional API key and the command to run.
    pub cli_model: String,
    pub cli_api_key: Option<String>,
    pub cli_cmd: String,
}

pub struct SettingsStore {
    path: Option<PathBuf>,
    stored: Stored,
    /// `TOKENHUB_API_KEY` from the environment or `.env`; used when no key is saved.
    env_key: Option<String>,
    /// `TELEGRAM_BOT_TOKEN` / `TELEGRAM_CHAT_ID`; used when nothing is saved.
    env_telegram: (Option<String>, Option<String>),
    /// The CLI program to run (`codebuddy`); tests point it at a fake script.
    cli_cmd: String,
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
        let env_key = env_key.filter(|k| !k.trim().is_empty());
        let text = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
        let saved = text.as_deref().and_then(|t| serde_json::from_str::<Stored>(t).ok());
        let mut stored = saved.unwrap_or_else(|| Stored {
            // Nothing saved yet: the API when a key is available, otherwise the built-in text.
            engine: if env_key.is_some() { Engine::Api } else { Engine::Off },
            ..Stored::default()
        });
        // An older file: the retired `workbuddy` provider with its own URL becomes the matching
        // preset (or Custom); `engine: "codebuddy"` reads as the CLI.
        if stored.provider == Provider::Tokenhub && !same_url(&stored.base_url, TOKENHUB_URL) {
            stored.provider = PRESETS
                .iter()
                .find(|p| same_url(p.base_url, &stored.base_url))
                .map_or(Provider::Custom, |p| p.provider);
        }
        SettingsStore {
            path,
            stored,
            env_key,
            env_telegram: (None, None),
            cli_cmd: "codebuddy".into(),
        }
    }

    /// Run another program as the CLI (tests only: a fake script).
    #[cfg(test)]
    pub fn with_cli_cmd(mut self, cmd: &str) -> Self {
        self.cli_cmd = cmd.into();
        self
    }

    /// Telegram values from the environment or `.env` (used until something is saved here).
    pub fn with_telegram_env(mut self, token: Option<String>, chat_id: Option<String>) -> Self {
        let clean = |v: Option<String>| v.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        self.env_telegram = (clean(token), clean(chat_id));
        self
    }

    fn effective_key(&self) -> Option<&str> {
        let k = self.stored.api_key.as_str();
        if !k.is_empty() {
            return Some(k);
        }
        // The host's TokenHub key must never be sent to another provider.
        self.env_key
            .as_deref()
            .filter(|_| self.stored.base_url.trim_end_matches('/') == TOKENHUB_URL)
    }

    fn telegram_token(&self) -> Option<&str> {
        Some(self.stored.telegram_token.as_str())
            .filter(|t| !t.is_empty())
            .or(self.env_telegram.0.as_deref())
    }

    fn telegram_chat(&self) -> Option<&str> {
        Some(self.stored.telegram_chat_id.as_str())
            .filter(|t| !t.is_empty())
            .or(self.env_telegram.1.as_deref())
    }

    /// Where floor alerts go, or `None` while Telegram is off or half-configured.
    pub fn telegram_config(&self) -> Option<TelegramConfig> {
        let token = self.telegram_token()?;
        let chat_id = parse_chat_id(self.telegram_chat()?)?;
        crate::telegram::valid_bot_token(token).then(|| TelegramConfig {
            token: token.to_owned(),
            chat_id,
        })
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
            timeout_s: self.stored.timeout_s,
            cli_model: self.stored.cli_model.clone(),
            cli_key_set: !self.stored.cli_api_key.is_empty(),
            cli_key_hint: mask_key(&self.stored.cli_api_key),
            telegram_on: self.telegram_config().is_some(),
            telegram_token_set: self.telegram_token().is_some(),
            telegram_token_hint: self.telegram_token().map(mask_key).unwrap_or_default(),
            telegram_chat_id: self.telegram_chat().unwrap_or_default().to_owned(),
        }
    }

    pub fn ai_config(&self) -> AiConfig {
        AiConfig {
            base_url: self.stored.base_url.clone(),
            api_key: self.effective_key().map(str::to_string),
            fast_model: self.stored.fast_model.clone(),
            deep_model: self.stored.deep_model.clone(),
            engine: self.stored.engine,
            timeout_s: self.stored.timeout_s,
            cli_model: self.stored.cli_model.clone(),
            cli_api_key: Some(self.stored.cli_api_key.clone()).filter(|k| !k.is_empty()),
            cli_cmd: self.cli_cmd.clone(),
        }
    }

    /// Merge an update, persist, return the public view. `Err` carries a user-facing message.
    pub fn update(&mut self, u: SettingsUpdate) -> Result<Settings, String> {
        let mut next = self.stored.clone();
        if let Some(p) = u.provider {
            // A new provider brings its preset URL and model, unless this request sets its own.
            if p != next.provider
                && let Some(preset) = preset_for(p)
            {
                if u.base_url.is_none() {
                    next.base_url = preset.base_url.into();
                }
                if u.fast_model.is_none() {
                    next.fast_model = preset.model.into();
                }
                if u.deep_model.is_none() {
                    next.deep_model = preset.model.into();
                }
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
        if let Some(m) = u.cli_model {
            let m = m.trim();
            if !m.is_empty() {
                next.cli_model = m.to_string();
            }
        }
        if u.clear_cli_key == Some(true) {
            next.cli_api_key.clear();
        } else if let Some(k) = u.cli_api_key {
            let k = k.trim();
            if !k.is_empty() {
                next.cli_api_key = k.to_string();
            }
        }
        if let Some(t) = u.timeout_s {
            next.timeout_s = t.clamp(1, 120);
        }
        // A key is only good for the endpoint it was issued for.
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
        if let Some(id) = u.telegram_chat_id {
            let id = id.trim();
            if !id.is_empty() && parse_chat_id(id).is_none() {
                return Err("Telegram chat ID must be a number such as -1001234567890".into());
            }
            next.telegram_chat_id = id.to_owned();
        }
        if u.clear_telegram_token == Some(true) {
            next.telegram_token.clear();
        } else if let Some(t) = u.telegram_token {
            let t = t.trim();
            if !t.is_empty() {
                if !crate::telegram::valid_bot_token(t) {
                    // The message never repeats what was typed.
                    return Err("That is not a Telegram bot token (it looks like 123456789:AA…)".into());
                }
                next.telegram_token = t.to_owned();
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
        // An interrupted write must not truncate a working configuration.
        use std::io::Write;
        let written = file.write_all(&text).and_then(|()| file.sync_all());
        drop(file);
        written.and_then(|()| std::fs::rename(&pending, path)).map_err(|e| {
            let _ = std::fs::remove_file(&pending);
            format!("cannot save settings: {e}")
        })
    }
}

fn parse_chat_id(text: &str) -> Option<i64> {
    text.trim().parse::<i64>().ok().filter(|id| *id != 0)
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
    fn changing_endpoint_never_reuses_another_providers_key() {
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

    const TOKEN: &str = "123456789:AAH-secret_token_value";

    #[test]
    fn telegram_is_off_until_token_and_chat_are_set_and_never_returned() {
        let mut s = SettingsStore::load(None, None);
        let p = s.public();
        assert!(!p.telegram_on && !p.telegram_token_set);
        assert!(s.telegram_config().is_none());
        s.update(upd(|u| u.telegram_token = Some(TOKEN.into()))).unwrap();
        assert!(s.telegram_config().is_none(), "a token alone is not enough");
        let out = s.update(upd(|u| u.telegram_chat_id = Some("-1001234".into()))).unwrap();
        assert!(out.telegram_on && out.telegram_token_set);
        assert_eq!(out.telegram_chat_id, "-1001234");
        let json = serde_json::to_string(&out).unwrap();
        assert!(!json.contains("secret_token_value") && !json.contains(TOKEN), "{json}");
        let cfg = s.telegram_config().unwrap();
        assert_eq!((cfg.token.as_str(), cfg.chat_id), (TOKEN, -1001234));
        // blank token keeps it; clear removes it
        assert!(
            s.update(upd(|u| u.telegram_token = Some(String::new())))
                .unwrap()
                .telegram_on
        );
        let out = s.update(upd(|u| u.clear_telegram_token = Some(true))).unwrap();
        assert!(!out.telegram_on && !out.telegram_token_set);
    }

    #[test]
    fn telegram_rejects_bad_input_without_echoing_it_and_falls_back_to_the_environment() {
        let mut s = SettingsStore::load(None, None).with_telegram_env(Some(TOKEN.into()), Some("42".into()));
        assert!(s.public().telegram_on, "environment values switch it on");
        let err = s
            .update(upd(|u| u.telegram_token = Some("not-a-token-xyz".into())))
            .unwrap_err();
        assert!(!err.contains("not-a-token-xyz"));
        assert!(s.update(upd(|u| u.telegram_chat_id = Some("abc".into()))).is_err());
        assert!(s.update(upd(|u| u.telegram_chat_id = Some("0".into()))).is_err());
        // emptying the saved chat id returns to the environment's
        s.update(upd(|u| u.telegram_chat_id = Some("-7".into()))).unwrap();
        assert_eq!(s.telegram_config().unwrap().chat_id, -7);
        s.update(upd(|u| u.telegram_chat_id = Some(String::new()))).unwrap();
        assert_eq!(s.telegram_config().unwrap().chat_id, 42);
    }

    #[test]
    fn defaults_and_validation() {
        let mut s = SettingsStore::load(None, None);
        let p = s.public();
        assert_eq!(p.base_url, TOKENHUB_URL);
        assert_eq!(
            (p.fast_model.as_str(), p.deep_model.as_str(), p.timeout_s),
            ("hy4-flash", "hy4-flash", 12)
        );
        assert_eq!(p.engine, Engine::Off, "no key: the built-in text");
        assert_eq!(
            SettingsStore::load(None, Some("k-123".into())).public().engine,
            Engine::Api
        );
        assert!(s.update(upd(|u| u.base_url = Some("ftp://x".into()))).is_err());
        let out = s
            .update(upd(|u| {
                u.provider = Some(Provider::Custom);
                u.base_url = Some("http://localhost:9000/v1/".into());
            }))
            .unwrap();
        assert_eq!(out.base_url, "http://localhost:9000/v1");
    }

    #[test]
    fn a_new_provider_applies_its_preset_unless_the_request_sets_its_own() {
        let mut s = SettingsStore::load(None, None);
        let out = s.update(upd(|u| u.provider = Some(Provider::Gemini))).unwrap();
        assert_eq!(out.provider, Provider::Gemini);
        assert!(out.base_url.contains("generativelanguage"));
        assert_eq!(
            (out.fast_model.as_str(), out.deep_model.as_str()),
            ("gemini-4-hydrogen", "gemini-4-hydrogen")
        );
        let out = s
            .update(upd(|u| {
                u.provider = Some(Provider::Deepseek);
                u.fast_model = Some("my-model".into());
            }))
            .unwrap();
        assert_eq!(
            (out.fast_model.as_str(), out.deep_model.as_str()),
            ("my-model", "deepseek-flash")
        );
        // Custom keeps whatever is there.
        let out = s.update(upd(|u| u.provider = Some(Provider::Custom))).unwrap();
        assert_eq!(out.base_url, "https://api.deepseek.com");
        assert_eq!(PRESETS.len(), 5);
    }

    #[test]
    fn a_saved_key_is_dropped_when_the_provider_changes_the_endpoint() {
        let mut s = SettingsStore::load(None, None);
        s.update(upd(|u| u.api_key = Some("tokenhub-key-123456".into())))
            .unwrap();
        let out = s.update(upd(|u| u.provider = Some(Provider::Openai))).unwrap();
        assert!(!out.api_key_set);
    }

    #[test]
    fn older_settings_files_still_load() {
        let dir = std::env::temp_dir().join(format!("flowline-legacy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let old = |engine: &str, provider: &str, url: &str, key: &str| {
            format!(
                r#"{{"provider":"{provider}","base_url":"{url}","fast_model":"hy4-flash","deep_model":"hy4","engine":"{engine}","codebuddy_cmd":"codebuddy","timeout_s":12,"api_key":"{key}"}}"#
            )
        };
        // the old CLI engine name reads as the CLI, with the default model and no CLI key
        std::fs::write(&path, old("codebuddy", "workbuddy", TOKENHUB_URL, "")).unwrap();
        let s = SettingsStore::load(Some(path.clone()), None).public();
        assert_eq!((s.engine, s.provider), (Engine::Cli, Provider::Tokenhub));
        assert_eq!((s.cli_model.as_str(), s.cli_key_set), ("hy4-flash", false));
        // workbuddy on its own URL becomes Custom; the engine choice is kept as saved
        std::fs::write(&path, old("api", "workbuddy", "http://localhost:9000/v1", "k-12345678")).unwrap();
        let s = SettingsStore::load(Some(path.clone()), None).public();
        assert_eq!((s.engine, s.provider), (Engine::Api, Provider::Custom));
        // an explicit off is kept
        std::fs::write(&path, old("off", "tokenhub", TOKENHUB_URL, "k-12345678")).unwrap();
        assert_eq!(SettingsStore::load(Some(path), None).public().engine, Engine::Off);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn engine_reads_api_cli_off_and_the_legacy_name() {
        let e = |t: &str| serde_json::from_str::<Engine>(&format!("\"{t}\""));
        assert_eq!(e("api").unwrap(), Engine::Api);
        assert_eq!(e("cli").unwrap(), Engine::Cli);
        assert_eq!(e("codebuddy").unwrap(), Engine::Cli);
        assert_eq!(e("off").unwrap(), Engine::Off);
        assert!(e("magic").is_err());
        assert_eq!(serde_json::to_string(&Engine::Cli).unwrap(), "\"cli\"");
    }

    #[test]
    fn the_cli_key_and_model_are_saved_masked_never_returned_and_removable() {
        let mut s = SettingsStore::load(None, None);
        let p = s.public();
        assert_eq!(
            (p.cli_model.as_str(), p.cli_key_set, p.cli_key_hint.as_str()),
            ("hy4-flash", false, "")
        );
        assert!(s.ai_config().cli_api_key.is_none());
        let out = s
            .update(upd(|u| {
                u.engine = Some(Engine::Cli);
                u.cli_model = Some(" hy4 ".into());
                u.cli_api_key = Some("cb-secret-key-9876543210".into());
            }))
            .unwrap();
        assert_eq!(
            (out.engine, out.cli_model.as_str(), out.cli_key_set),
            (Engine::Cli, "hy4", true)
        );
        assert_eq!(out.cli_key_hint, "cb-…3210");
        let json = serde_json::to_string(&out).unwrap();
        assert!(!json.contains("secret-key") && !json.contains("cli_api_key"), "{json}");
        assert_eq!(s.ai_config().cli_api_key.as_deref(), Some("cb-secret-key-9876543210"));
        // empty keeps, blank model keeps, clear removes
        let out = s
            .update(upd(|u| {
                u.cli_api_key = Some(String::new());
                u.cli_model = Some("  ".into());
            }))
            .unwrap();
        assert!(out.cli_key_set && out.cli_model == "hy4");
        let out = s.update(upd(|u| u.clear_cli_key = Some(true))).unwrap();
        assert!(!out.cli_key_set && out.cli_key_hint.is_empty());
        assert!(s.ai_config().cli_api_key.is_none());
    }

    #[test]
    fn the_cli_key_survives_a_restart_and_a_provider_change() {
        let dir = std::env::temp_dir().join(format!("flowline-clikey-{}", std::process::id()));
        let path = dir.join("settings.json");
        let mut s = SettingsStore::load(Some(path.clone()), None);
        s.update(upd(|u| u.cli_api_key = Some("cb-secret-key-9876543210".into())))
            .unwrap();
        s.update(upd(|u| u.provider = Some(Provider::Openai))).unwrap();
        let again = SettingsStore::load(Some(path), None);
        assert!(
            again.public().cli_key_set,
            "an API endpoint change must not touch the CLI key"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn persists_to_disk_with_key_but_public_view_hides_it() {
        let dir = std::env::temp_dir().join(format!("flowline-settings-{}", std::process::id()));
        let path = dir.join("settings.json");
        let mut s = SettingsStore::load(Some(path.clone()), None);
        s.update(upd(|u| u.api_key = Some("sk-persisted-0123456789".into())))
            .unwrap();
        s.update(upd(|u| {
            u.telegram_token = Some(TOKEN.into());
            u.telegram_chat_id = Some("5".into());
        }))
        .unwrap();
        let again = SettingsStore::load(Some(path.clone()), None);
        assert!(again.public().api_key_set && again.public().telegram_on);
        assert!(
            !serde_json::to_string(&again.public())
                .unwrap()
                .contains("secret_token_value")
        );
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

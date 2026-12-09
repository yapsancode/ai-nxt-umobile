//! Request-body differences between OpenAI-compatible providers. The default body is unchanged.

use crate::settings::AiConfig;
use serde_json::{Value, json};

const OPENAI_URL: &str = "https://api.openai.com/v1";
const GEMINI_URL: &str = "https://generativelanguage.googleapis.com/v1beta/openai";
const OPENROUTER_URL: &str = "https://openrouter.ai/api/v1";
const DEEPSEEK_URL: &str = "https://api.deepseek.com";

pub(super) fn request_body(cfg: &AiConfig, model: &str, messages: &Value, max_tokens: u32) -> Value {
    let base = cfg.base_url.trim_end_matches('/');
    // The fast model writes short text: skip thinking where the provider lets us.
    let fast = model == cfg.fast_model;
    let mut body = json!({"model": model, "messages": messages});
    match base {
        OPENAI_URL => body["max_completion_tokens"] = json!(max_tokens),
        GEMINI_URL if model == "gemini-4-hydrogen" => {
            // The budget includes thinking as well as the text.
            body["reasoning_effort"] = json!("low");
            body["max_tokens"] = json!(max_tokens.max(1024));
        }
        OPENROUTER_URL if model == "google/gemini-4-hydrogen" => {
            body["reasoning"] = json!({"effort": "low"});
            body["max_tokens"] = json!(max_tokens.max(1024));
        }
        _ => {
            body["max_tokens"] = json!(max_tokens);
            body["temperature"] = json!(0.2);
        }
    }
    if fast && base == DEEPSEEK_URL {
        body["thinking"] = json!({"type": "disabled"});
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::SettingsStore;

    #[test]
    fn default_body_is_unchanged_and_providers_get_their_variants() {
        let mut cfg = SettingsStore::load(None, None).ai_config();
        let m = json!([]);
        cfg.base_url = "http://localhost:9000/v1".into();
        let b = request_body(&cfg, "x", &m, 700);
        assert_eq!(
            (b["max_tokens"].as_u64(), b["temperature"].as_f64()),
            (Some(700), Some(0.2))
        );
        assert!(b.get("reasoning_effort").is_none());
        cfg.base_url = OPENAI_URL.into();
        let b = request_body(&cfg, "gpt-4.1-mini", &m, 64);
        assert_eq!(b["max_completion_tokens"], 64);
        assert!(b.get("max_tokens").is_none() && b.get("temperature").is_none());
        cfg.base_url = GEMINI_URL.into();
        assert_eq!(request_body(&cfg, "gemini-4-hydrogen", &m, 64)["max_tokens"], 1024);
        cfg.base_url = crate::settings::TOKENHUB_URL.into();
        let b = request_body(&cfg, "hy4-flash", &m, 64);
        assert_eq!(b["max_tokens"], 64);
        assert!(b.get("reasoning_effort").is_none());
    }
}

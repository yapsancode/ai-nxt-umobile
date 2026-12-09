//! The AI model looks at ONE still frame (every person blurred by the analysis script) and names the kind
//! of place, the objects it sees and the entrance side. It never gives sizes or counts: positions
//! and sizes in the draft come from the tracker. Its words land in the draft's `found` list as `hy4`
//! (with the model's name in `model`). The still goes through the same OpenAI-compatible chat API
//! as every other AI call, as an `image_url` data URL; nothing else of the video leaves the server.

use crate::settings::{AiConfig, Engine};
use serde_json::{Value, json};
use std::path::Path;

pub const PLACES: [&str; 5] = [
    "supermarket checkout",
    "cafe counter",
    "ticket desk",
    "clinic reception",
    "other",
];

const SYSTEM: &str = "You look at one still photo from a shop or service-area camera. Every person in it is blurred on purpose. \
Reply with JSON only, no prose, exactly: \
{\"place\":\"supermarket checkout|cafe counter|ticket desk|clinic reception|other\",\
\"objects\":[\"up to 8 short nouns you can see, e.g. conveyor belt, card reader, shelves, door\"],\
\"entrance_side\":\"left|right|front|back|unknown\",\"notes\":\"one short sentence\"}. \
Never estimate sizes, distances or how many people there are.";

const TASK: &str = "Name the place and the objects in the attached photo as the JSON described.";

/// What HY4 said, validated.
#[derive(Clone, Debug, PartialEq)]
pub struct StillRead {
    pub place: String,
    pub objects: Vec<String>,
    pub entrance_side: String,
    pub notes: String,
}

/// Parse and validate HY4's reply; anything outside the allowed words is dropped.
pub fn parse(text: &str) -> Option<StillRead> {
    let v = crate::ai::extract_json(text)?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_lowercase();
    let place = s("place");
    let place = PLACES
        .iter()
        .find(|p| **p == place)
        .copied()
        .unwrap_or("other")
        .to_string();
    let side = s("entrance_side");
    let side = ["left", "right", "front", "back"]
        .into_iter()
        .find(|x| *x == side)
        .unwrap_or("unknown")
        .to_string();
    let objects = v
        .get("objects")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(|o| o.trim().chars().take(30).collect::<String>())
                // numbers are the tracker's job, not HY4's
                .filter(|o| !o.is_empty() && !o.chars().any(|c| c.is_ascii_digit()))
                .take(8)
                .collect()
        })
        .unwrap_or_default();
    let notes = v
        .get("notes")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .chars()
        .take(160)
        .collect();
    Some(StillRead {
        place,
        objects,
        entrance_side: side,
        notes,
    })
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

/// The chat messages: one text part and the blurred still as an OpenAI-style `image_url` data URL.
pub fn image_messages(png: &[u8]) -> Value {
    json!([
        {"role": "system", "content": SYSTEM},
        {"role": "user", "content": [
            {"type": "text", "text": TASK},
            {"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{}", base64(png))}},
        ]},
    ])
}

/// Why the model was not asked, or `None` when it can be.
pub fn unavailable(cfg: &AiConfig) -> Option<&'static str> {
    (cfg.engine == Engine::Off || cfg.api_key.is_none()).then_some("needs an AI key in Settings")
}

/// What the draft and progress text call the AI: "HY4" on the TokenHub preset, otherwise the
/// provider's model name, e.g. `AI (gemini-4-hydrogen)`.
pub fn ai_name(cfg: &AiConfig) -> String {
    if cfg.base_url.trim_end_matches('/') == crate::settings::TOKENHUB_URL {
        "HY4".into()
    } else {
        format!("AI ({})", cfg.fast_model)
    }
}

pub async fn read_still(client: &reqwest::Client, cfg: &AiConfig, still: &Path) -> Result<StillRead, String> {
    if let Some(why) = unavailable(cfg) {
        return Err(why.into());
    }
    let png = std::fs::read(still).map_err(|_| "the still frame could not be read".to_string())?;
    // A picture takes longer than a sentence: give it more time than live advice gets.
    let cfg = AiConfig {
        timeout_s: cfg.timeout_s.max(60),
        ..cfg.clone()
    };
    let text = crate::ai::chat(client, &cfg, &cfg.fast_model, image_messages(&png), 400, false)
        .await
        // A 4xx on a picture means the model or endpoint takes text only.
        .map_err(|e| {
            if e.starts_with("HTTP 4") {
                "this model did not accept the image".to_string()
            } else {
                e
            }
        })?;
    parse(&text).ok_or_else(|| "its reply was not the JSON asked for".to_string())
}

/// Stamp the model's name on the entries it wrote, so the card can say which AI looked.
pub fn label_model(draft: &mut Value, model: &str) {
    if let Some(f) = draft.get_mut("found").and_then(Value::as_array_mut) {
        for x in f.iter_mut().filter(|x| x["source"] == "hy4") {
            x["model"] = json!(model);
        }
    }
}

fn found(draft: &mut Value) -> Option<&mut Vec<Value>> {
    if !draft.get("found").is_some_and(Value::is_array) {
        draft["found"] = json!([]);
    }
    draft.get_mut("found").and_then(Value::as_array_mut)
}

/// Add a plain note to the draft's assumptions.
pub fn note(draft: &mut Value, text: &str) {
    if !draft.get("assumptions").is_some_and(Value::is_array) {
        draft["assumptions"] = json!([]);
    }
    if let Some(a) = draft.get_mut("assumptions").and_then(Value::as_array_mut) {
        a.push(json!(text));
    }
}

fn lane_kind(place: &str) -> Option<&'static str> {
    match place {
        "supermarket checkout" => Some("staffed"),
        "ticket desk" => Some("ticket_check"),
        "clinic reception" => Some("clinic_desk"),
        "cafe counter" => Some("food_stall"),
        _ => None,
    }
}

fn title(place: &str) -> String {
    let mut c = place.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

/// Put HY4's reading into the draft: the plan's name, the checkout kind, and `found` notes.
pub fn apply(draft: &mut Value, r: &StillRead) {
    if r.place != "other" {
        draft["space"]["name"] = json!(format!("{} (from video)", title(&r.place)));
        if let Some(kind) = lane_kind(&r.place)
            && let Some(sps) = draft["space"]["service_points"].as_array_mut()
        {
            for sp in sps {
                if let Some(lanes) = sp["lanes"].as_array_mut() {
                    for l in lanes {
                        l["kind"] = json!(kind);
                    }
                }
            }
        }
    }
    let seen_entrance = draft.get("found").and_then(Value::as_array).is_some_and(|f| {
        f.iter().any(|x| {
            x["source"] == "seen"
                && x["what"]
                    .as_str()
                    .is_some_and(|w| w.to_lowercase().contains("entrance"))
        })
    });
    let mut add = vec![json!({
        "what": format!("Looks like a {}", r.place),
        "source": "hy4",
        "detail": if r.objects.is_empty() { r.notes.clone() } else { format!("Sees: {}", r.objects.join(", ")) },
    })];
    if r.entrance_side != "unknown" && !seen_entrance {
        add.push(json!({
            "what": format!("Entrance probably on the {} of the view", r.entrance_side),
            "source": "hy4",
            "detail": "Not moved on the plan: check the door position.",
        }));
    }
    if let Some(f) = found(draft) {
        f.extend(add);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_keeps_only_allowed_words_and_drops_numbers() {
        let r = parse(r#"Sure: {"place":"Supermarket Checkout","objects":["conveyor belt","3 people","card reader"],"entrance_side":"LEFT","notes":"A single lane."}"#).unwrap();
        assert_eq!(r.place, "supermarket checkout");
        assert_eq!(r.objects, vec!["conveyor belt", "card reader"]);
        assert_eq!(r.entrance_side, "left");
        let r = parse(r#"{"place":"spaceship","entrance_side":"up"}"#).unwrap();
        assert_eq!((r.place.as_str(), r.entrance_side.as_str()), ("other", "unknown"));
        assert!(parse("no json here").is_none());
    }

    #[test]
    fn base64_matches_the_standard_vectors() {
        for (i, o) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(i.as_bytes()), o);
        }
    }

    #[test]
    fn the_still_goes_out_as_one_image_url_data_message() {
        let m = image_messages(&[0x89, b'P', b'N', b'G']);
        let parts = m[1]["content"].as_array().unwrap();
        assert_eq!(parts[0]["type"], "text");
        assert_eq!(parts[1]["type"], "image_url");
        assert_eq!(parts[1]["image_url"]["url"], "data:image/png;base64,iVBORw==");
    }

    #[tokio::test]
    async fn read_still_sends_one_image_to_the_chat_api_and_skips_without_a_key() {
        use axum::{Json, Router, routing::post};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (seen, mut requests) = tokio::sync::mpsc::unbounded_channel::<Value>();
        let app = Router::new().route(
            "/chat/completions",
            post(move |Json(body): Json<Value>| {
                seen.send(body).unwrap();
                async {
                    Json(json!({"choices":[{"message":{"content":
                        "{\"place\":\"ticket desk\",\"objects\":[\"barrier\"],\"entrance_side\":\"left\",\"notes\":\"x\"}"}}]}))
                }
            }),
        );
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let dir = std::env::temp_dir().join(format!("flowline-still-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let still = dir.join("still.png");
        std::fs::write(&still, [0x89, b'P', b'N', b'G']).unwrap();

        let mut cfg = crate::settings::SettingsStore::load(None, None).ai_config();
        cfg.base_url = url;
        let client = reqwest::Client::new();
        // no key: the model is never asked
        assert_eq!(
            read_still(&client, &cfg, &still).await.unwrap_err(),
            "needs an AI key in Settings"
        );
        assert!(requests.try_recv().is_err());
        cfg.api_key = Some("test-key".into());
        cfg.engine = Engine::Api;
        cfg.fast_model = "fast-vision".into();
        let read = read_still(&client, &cfg, &still).await.unwrap();
        assert_eq!(read.place, "ticket desk");
        let body = requests.try_recv().unwrap();
        assert_eq!(body["model"], "fast-vision");
        assert_eq!(
            body["messages"][1]["content"][1]["image_url"]["url"],
            "data:image/png;base64,iVBORw=="
        );
        assert_eq!(ai_name(&cfg), "AI (fast-vision)");
        server.abort();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn apply_names_the_plan_sets_the_lane_kind_and_respects_the_tracker() {
        let mut d = json!({
            "space": {"name": "From video: x", "service_points": [{"lanes": [{"id": "c1", "kind": "staffed"}]}]},
            "found": [{"what": "Entrance (where people come in)", "source": "seen"}],
        });
        let r = StillRead {
            place: "ticket desk".into(),
            objects: vec!["barrier".into()],
            entrance_side: "right".into(),
            notes: String::new(),
        };
        apply(&mut d, &r);
        assert_eq!(d["space"]["name"], "Ticket desk (from video)");
        assert_eq!(d["space"]["service_points"][0]["lanes"][0]["kind"], "ticket_check");
        let f = d["found"].as_array().unwrap();
        assert_eq!(f.len(), 2, "no entrance guess when the tracker saw the entrance");
        assert_eq!(f[1]["source"], "hy4");
    }
}

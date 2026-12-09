//! HY4 looks at ONE still frame (every person blurred by the analysis script) and names the kind
//! of place, the objects it sees and the entrance side. It never gives sizes or counts: positions
//! and sizes in the draft come from the tracker. Its words land in the draft's `found` list as `hy4`.

use crate::settings::AiConfig;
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

pub async fn read_still(cfg: &AiConfig, still: &Path) -> Result<StillRead, String> {
    let text = crate::ai::codebuddy::run_codebuddy_image(cfg, SYSTEM, TASK, still).await?;
    parse(&text).ok_or_else(|| "its reply was not the JSON asked for".to_string())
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

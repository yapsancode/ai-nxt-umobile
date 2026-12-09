//! `proto::WhatIfId` derives serde with `rename_all = "snake_case"`, which turns `OpenLane2` into
//! `open_lane2`, but the contract says `open_lane_2`. proto is not ours to edit, so every place
//! that puts an id on the wire goes through here and uses `WhatIfId::id_str()` instead.

use proto::{WhatIf, WhatIfId};
use serde::{Deserialize, Deserializer, Serializer};
use serde_json::Value;

/// Accepts the contract spelling (and proto's own `open_lane2`).
pub fn parse(s: &str) -> Option<WhatIfId> {
    let s = s.trim().to_lowercase();
    WhatIfId::EVERY
        .into_iter()
        .find(|id| id.id_str() == s || (s == "open_lane2" && *id == WhatIfId::OpenLane2))
}

pub fn serialize<S: Serializer>(id: &WhatIfId, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(id.id_str())
}

pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<WhatIfId, D::Error> {
    let s = String::deserialize(d)?;
    parse(&s).ok_or_else(|| {
        serde::de::Error::custom("unknown action (do_nothing|open_lane_2|fold_line|reroute|single_line|close_checkout)")
    })
}

/// The what-if as contract JSON (option ids rewritten to `id_str`).
pub fn whatif_json(w: &WhatIf) -> Value {
    let mut v = serde_json::to_value(w).unwrap_or(Value::Null);
    if let Some(opts) = v.get_mut("options").and_then(Value::as_array_mut) {
        for (o, src) in opts.iter_mut().zip(&w.options) {
            o["id"] = Value::from(src.id.id_str());
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_lane_2_has_the_contract_spelling() {
        assert_eq!(parse("open_lane_2"), Some(WhatIfId::OpenLane2));
        assert_eq!(parse("open_lane2"), Some(WhatIfId::OpenLane2));
        assert_eq!(parse("nope"), None);
        let w = WhatIf {
            horizon_s: 1.0,
            computed_ms: 1.0,
            options: vec![proto::WhatIfOption {
                id: WhatIfId::OpenLane2,
                label: "x".into(),
                blocked_s: 0.0,
                avg_wait_s: 0.0,
                peak_queue: 0,
                passage_los: proto::Los::A,
                entrance_los: proto::Los::A,
                staff_delta: 0,
                note: String::new(),
                recommended: false,
            }],
        };
        assert_eq!(whatif_json(&w)["options"][0]["id"], "open_lane_2");
    }
}

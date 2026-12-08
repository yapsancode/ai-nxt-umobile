//! The pure parts of the scenario and plan endpoints, shared by the server (`crates/cloud`) and the
//! in-browser engine (`crates/wasm`) so both answer with the same JSON and the same error text.

use crate::engine::{CheckoutPatch, Controls, LineMode, Sim};
use crate::plan::PlanResult;
use serde_json::{Map, Value};

/// The controls as the contract's `ScenarioControls`: the engine's fields plus `checkouts`, the list
/// of every checkout (the engine's own open set and per-checkout seconds are internal and left out).
pub fn scenario_json(sim: &Sim) -> Value {
    let mut v = serde_json::to_value(sim.controls()).unwrap_or(Value::Null);
    if let Some(o) = v.as_object_mut() {
        o.remove("staffed_open");
        o.remove("service_each");
        o.insert(
            "checkouts".into(),
            serde_json::to_value(sim.checkout_states()).unwrap_or(Value::Null),
        );
    }
    v
}

/// The controls after a `POST /api/scenario` body: plain control fields merge onto the current ones,
/// `checkouts` changes some checkouts by id and `line` picks a line layout. Nothing is applied; errors
/// are plain sentences for a 400.
pub fn merged_controls(sim: &Sim, obj: &Map<String, Value>) -> Result<Controls, String> {
    let patches: Option<Vec<CheckoutPatch>> = match obj.get("checkouts").filter(|v| !v.is_null()) {
        Some(v) => Some(
            serde_json::from_value(v.clone()).map_err(|_| "checkouts must be a list of { id, open?, service_s? }")?,
        ),
        None => None,
    };
    let line: Option<LineMode> = match obj.get("line").filter(|v| !v.is_null()) {
        Some(v) => Some(
            serde_json::from_value(v.clone()).map_err(|_| "line must be one of normal, folded, into_aisle, shared")?,
        ),
        None => None,
    };
    let mut merged = serde_json::to_value(sim.controls()).map_err(|e| e.to_string())?;
    for (k, v) in obj {
        if let Some(slot) = merged.get_mut(k.as_str()) {
            *slot = v.clone();
        }
    }
    let mut merged: Controls = serde_json::from_value(merged).map_err(|e| format!("invalid controls: {e}"))?;
    if !(0.1..=20.0).contains(&merged.speed) {
        return Err("speed must be between 0.1 and 20".into());
    }
    if [
        merged.checkout_per_min,
        merged.passers_per_min,
        merged.service_s,
        merged.walk_speed,
    ]
    .iter()
    .any(|v| !v.is_finite() || *v < 0.0)
    {
        return Err("rates, service_s and walk_speed must be non-negative numbers".into());
    }
    if merged.service_s <= 0.0 || merged.walk_speed <= 0.0 {
        return Err("service_s and walk_speed must be above 0".into());
    }
    let max_tills = sim.max_tills();
    if merged.tills < 1 || merged.tills > max_tills {
        return Err(format!("tills must be between 1 and {max_tills} for this site"));
    }
    // the all-checkouts service time sets every checkout; per-checkout patches then refine it
    if (merged.service_s - sim.controls().service_s).abs() > 1e-9 {
        merged.service_each = vec![None; merged.service_each.len()];
    }
    if let Some(p) = &patches {
        merged = sim.apply_patches(merged, p)?;
    }
    if let Some(mode) = line {
        merged = sim.apply_line(merged, mode)?;
    }
    Ok(merged)
}

/// A plan result as the wire carries it: action ids use the contract spelling (`open_lane_2`).
pub fn plan_json(r: &PlanResult) -> Result<Value, String> {
    let mut v = serde_json::to_value(r).map_err(|e| e.to_string())?;
    v["baseline"]["action"] = Value::from(r.baseline.action.id_str());
    v["suggested"]["action"] = Value::from(r.suggested.action.id_str());
    if let Some(others) = v.get_mut("others").and_then(Value::as_array_mut) {
        for (o, src) in others.iter_mut().zip(&r.others) {
            o["action"] = Value::from(src.action.id_str());
        }
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Controls, DT};
    use serde_json::json;
    use space::Space;

    fn market() -> Sim {
        let sp = Space::demo_supermarket();
        Sim::new(sp.clone(), Controls::for_space(&sp))
    }

    fn body(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    fn run(s: &mut Sim, secs: f64) {
        for _ in 0..(secs / DT) as usize {
            s.step(DT);
        }
    }

    #[test]
    fn the_scenario_lists_every_checkout_and_hides_the_internals() {
        let v = scenario_json(&market());
        let list = v["checkouts"].as_array().expect("checkouts");
        assert_eq!(list.len(), 10);
        assert_eq!(list[0]["label"], "Checkout 1");
        assert_eq!(list[0]["id"], "T1");
        assert_eq!(list[0]["open"], true);
        assert_eq!(list[3]["open"], false, "three of six staffed checkouts start open");
        assert_eq!(list[6]["label"], "Self-checkout 1");
        assert_eq!(list[6]["kind"], "self_checkout");
        assert_eq!(list[6]["open"], true, "self-checkouts are always open");
        assert_eq!(
            (list[0]["service_s"].as_f64(), list[6]["service_s"].as_f64()),
            (Some(45.0), Some(90.0))
        );
        assert_eq!(v["tills"], 3);
        assert!(v.get("staffed_open").is_none() && v.get("service_each").is_none());
    }

    #[test]
    fn opening_a_checkout_by_id_opens_that_checkout_and_its_cashier_walks_to_it() {
        let mut s = market();
        let c = merged_controls(&s, &body(json!({"checkouts": [{"id": "T5", "open": true}]}))).unwrap();
        assert_eq!(c.staffed_open, vec![true, true, true, false, true, false]);
        assert_eq!(c.tills, 4, "the count stays in sync");
        s.set_controls(c);
        run(&mut s, 90.0);
        let snap = s.snapshot();
        let open: Vec<bool> = snap.lanes.iter().take(6).map(|l| l.open).collect();
        assert_eq!(
            open,
            vec![true, true, true, false, true, false],
            "T5 opens, T4 stays closed"
        );
        assert_eq!(snap.lanes_open, 4);
        assert_eq!(snap.lanes[4].label, "Checkout 5");
        let log: Vec<String> = s.take_history().into_iter().map(|h| h.text).collect();
        assert!(log.iter().any(|t| t.starts_with("Checkout 5 open")), "{log:?}");
    }

    #[test]
    fn the_first_checkout_can_be_closed_and_the_rest_keep_serving() {
        let mut s = market();
        run(&mut s, 120.0);
        let before = s.waits().len();
        let c = merged_controls(
            &s,
            &body(json!({"checkouts": [{"id": "T1", "open": false}, {"id": "T4", "open": true}]})),
        )
        .unwrap();
        s.set_controls(c);
        run(&mut s, 240.0);
        let snap = s.snapshot();
        assert!(!snap.lanes[0].open && snap.lanes[3].open);
        assert!(s.waits().len() > before + 5, "people are still being served");
        assert_eq!(
            snap.lanes[0].queue, 0,
            "its line was handed to the checkouts that stay open"
        );
        // a customer is never left at a closed checkout for ever: every line has an open checkout
        assert!(snap.lanes.iter().filter(|l| l.open).count() >= 3);
    }

    #[test]
    fn per_checkout_service_time_and_the_all_checkouts_setting() {
        let mut s = market();
        let c = merged_controls(
            &s,
            &body(json!({"checkouts": [{"id": "T2", "service_s": 20}, {"id": "S1", "service_s": 60}]})),
        )
        .unwrap();
        s.set_controls(c);
        let v = scenario_json(&s);
        let sv = |i: usize| v["checkouts"][i]["service_s"].as_f64().unwrap();
        assert_eq!((sv(0), sv(1), sv(6), sv(7)), (45.0, 20.0, 60.0, 90.0));
        assert_eq!(s.snapshot().lanes[1].service_s, 20.0);
        // the existing all-checkouts control sets every checkout again
        let c = merged_controls(&s, &body(json!({"service_s": 30}))).unwrap();
        s.set_controls(c);
        let v = scenario_json(&s);
        let all: Vec<f64> = v["checkouts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["service_s"].as_f64().unwrap())
            .collect();
        assert_eq!(&all[..6], &[30.0; 6]);
        assert_eq!(&all[6..], &[60.0; 4], "self-checkouts stay twice as slow");
        // a faster checkout adds to what the floor can serve
        let cap = s.nominal_capacity_per_min();
        let c = merged_controls(&s, &body(json!({"checkouts": [{"id": "T1", "service_s": 10}]}))).unwrap();
        s.set_controls(c);
        assert!(s.nominal_capacity_per_min() > cap + 3.0);
    }

    #[test]
    fn line_modes_and_the_plain_errors() {
        let mut s = market();
        for (mode, folded, aisle, shared) in [
            ("folded", true, false, false),
            ("into_aisle", false, true, false),
            ("shared", false, false, true),
            ("normal", false, false, false),
        ] {
            let c = merged_controls(&s, &body(json!({"line": mode}))).unwrap();
            assert_eq!(
                (c.barrier == crate::Barrier::Folded, c.reroute, c.single_line),
                (folded, aisle, shared),
                "{mode}"
            );
            s.set_controls(c);
        }
        let concourse = Sim::new(Space::demo_concourse(), Controls::default());
        let e = merged_controls(&concourse, &body(json!({"line": "shared"}))).unwrap_err();
        assert!(e.contains("3 or more checkouts"), "{e}");
        let e = merged_controls(&s, &body(json!({"checkouts": [{"id": "nope", "open": true}]}))).unwrap_err();
        assert!(e.contains("no checkout with id \"nope\""), "{e}");
        let shut: Vec<Value> = (1..=6).map(|k| json!({"id": format!("T{k}"), "open": false})).collect();
        let e = merged_controls(&s, &body(json!({ "checkouts": shut }))).unwrap_err();
        assert!(e.contains("At least one staffed checkout"), "{e}");
        assert!(merged_controls(&s, &body(json!({"line": "sideways"}))).is_err());
        assert!(merged_controls(&s, &body(json!({"checkouts": [{"id": "T1", "service_s": -3}]}))).is_err());
        // the count still works the old way: more checkouts open the lowest-numbered closed ones
        let c = merged_controls(&s, &body(json!({"tills": 5}))).unwrap();
        s.set_controls(c);
        assert_eq!(s.controls().staffed_open, vec![true, true, true, true, true, false]);
        assert_eq!(s.controls().tills, 5);
    }
}

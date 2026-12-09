//! Rates and behaviour of the venue templates (clinic, restaurant, kiosk hall, event entry). All of
//! them are ASSUMED, typical for the venue; the spot-a-queue rate is about 1.6 to 2 times what the
//! counters open at the start can serve, like `presets::custom_presets` does for plans from the editor.

use super::*;

/// What a venue template overrides in the generated layout.
pub(super) struct Venue {
    pub defaults: SiteDefaults,
    pub presets: [PresetSpec; 3],
    /// (people already there when the floor starts, newcomers per minute at the reference demand)
    pub crowd: (usize, f64),
    pub self_share: f64,
    pub self_factor: f64,
    /// What alerts call the place where the line forms ("the line at Registration").
    pub queue_name: &'static str,
    /// The concourse scenarios (rush, the evaluation) are written for 6 checkouts/min; this scales them.
    pub demand_scale: f64,
}

fn preset(name: &'static str, rate: f64, passers: Option<f64>, tills: u32, reset: bool) -> PresetSpec {
    PresetSpec {
        name,
        checkout_per_min: rate,
        passers_per_min: passers,
        tills,
        reset_layout: reset,
    }
}

impl SimLayout {
    /// The owner's word for a staffed lane here ("checkout", "counter", "gate", "kiosk", "till"),
    /// the majority of the staffed lanes' labels without their number; "checkout" when unclear.
    pub fn lane_noun(&self) -> &'static str {
        const NOUNS: [&str; 5] = ["checkout", "counter", "gate", "kiosk", "till"];
        let mut n = [0usize; 5];
        for l in self.lane_labels.iter().take(self.n_staffed) {
            let w = l
                .trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ')
                .to_lowercase();
            if let Some(i) = NOUNS.iter().position(|x| *x == w) {
                n[i] += 1;
            }
        }
        let best = n
            .iter()
            .enumerate()
            .max_by_key(|(i, c)| (**c, usize::MAX - i))
            .map_or(0, |(i, _)| i);
        if n[best] == 0 { NOUNS[0] } else { NOUNS[best] }
    }

    /// `lane_noun` in the plural.
    pub fn lane_nouns(&self) -> String {
        format!("{}s", self.lane_noun())
    }

    /// Server wording written for checkouts, in this venue's word. The checkout venues are unchanged.
    pub fn reword(&self, text: &str) -> String {
        let noun = self.lane_noun();
        if noun == "checkout" {
            return text.to_string();
        }
        let cap = {
            let mut c = noun.chars();
            c.next()
                .map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
        };
        text.replace("self-checkout", "\u{1}")
            .replace("checkouts", &format!("{noun}s"))
            .replace("checkout", noun)
            .replace("Checkouts", &format!("{cap}s"))
            .replace("Checkout", &cap)
            .replace('\u{1}', "self-checkout")
    }
}

pub(super) fn profile(id: &str) -> Option<Venue> {
    match id {
        // order ~55 s at the tills, kiosks ~66 s; a third of people order at a kiosk
        "restaurant-qsr" => Some(Venue {
            defaults: SiteDefaults {
                checkout_per_min: 2.4,
                passers_per_min: 24.0,
                service_s: 55.0,
                tills: 2,
            },
            presets: [
                preset("1 Observe flow: 2.4 orders/min, 2 tills open", 2.4, Some(24.0), 2, true),
                preset(
                    "2 Spot a queue: lunch rush, 7 orders/min, 2 tills open (~2.2/min) plus the kiosks (~1.8/min)",
                    7.0,
                    Some(24.0),
                    2,
                    true,
                ),
                preset("3 Respond: 3 tills open; the rush eases to 4/min", 4.0, None, 3, false),
            ],
            crowd: (6, 1.5),
            self_share: 0.33,
            self_factor: 1.2,
            queue_name: "Order counter",
            demand_scale: 1.0,
        }),
        // registration ~75 s per patient, walk-ins only
        "clinic-outpatient" => Some(Venue {
            defaults: SiteDefaults {
                checkout_per_min: 1.1,
                passers_per_min: 14.0,
                service_s: 75.0,
                tills: 2,
            },
            presets: [
                preset(
                    "1 Observe flow: 1.1 patients/min, 2 counters open",
                    1.1,
                    Some(14.0),
                    2,
                    true,
                ),
                preset(
                    "2 Spot a queue: morning surge, 2.6 patients/min, 2 counters open (~1.6/min)",
                    2.6,
                    Some(14.0),
                    2,
                    true,
                ),
                preset(
                    "3 Respond: counter 3 opens; the surge eases to 2/min",
                    2.0,
                    None,
                    3,
                    false,
                ),
            ],
            crowd: (8, 1.0),
            self_share: 0.0,
            self_factor: 1.0,
            queue_name: "Registration",
            demand_scale: 0.5,
        }),
        // kiosks ~48 s (+ help), help counters ~60 s; most people use a kiosk
        "kiosk-hall" => Some(Venue {
            defaults: SiteDefaults {
                checkout_per_min: 6.0,
                passers_per_min: 30.0,
                service_s: 60.0,
                tills: 1,
            },
            presets: [
                preset("1 Observe flow: 6/min, 1 help counter open", 6.0, Some(30.0), 1, true),
                preset(
                    "2 Spot a queue: peak, 14/min; 7 kiosks (~8.8/min) and 1 help counter (1/min)",
                    14.0,
                    Some(30.0),
                    1,
                    true,
                ),
                preset(
                    "3 Respond: help counter 2 opens; the peak eases to 9/min",
                    9.0,
                    None,
                    2,
                    false,
                ),
            ],
            crowd: (10, 2.0),
            self_share: 0.8,
            self_factor: 0.8,
            queue_name: "Kiosks",
            demand_scale: 1.5,
        }),
        // bag check + ticket scan ~20 s a gate, 4 of 6 gates open at the start
        "event-entry" => Some(Venue {
            defaults: SiteDefaults {
                checkout_per_min: 8.0,
                passers_per_min: 45.0,
                service_s: 20.0,
                tills: 4,
            },
            presets: [
                preset("1 Observe flow: 8/min, 4 gates open", 8.0, Some(45.0), 4, true),
                preset(
                    "2 Spot a queue: doors-open surge, 19/min, 4 gates open (~12/min)",
                    19.0,
                    Some(45.0),
                    4,
                    true,
                ),
                preset(
                    "3 Respond: 6 gates open; the surge eases to 14/min",
                    14.0,
                    None,
                    6,
                    false,
                ),
            ],
            crowd: (12, 3.0),
            self_share: 0.0,
            self_factor: 1.0,
            queue_name: "Entry gates",
            demand_scale: 2.2,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Controls, DT, Preset, Sim};

    #[test]
    fn lane_noun_follows_the_staffed_lane_labels() {
        for (id, want) in [
            ("demo-concourse", "checkout"),
            ("mall-supermarket", "checkout"),
            ("restaurant-qsr", "till"),
            ("clinic-outpatient", "counter"),
            ("kiosk-hall", "counter"),
            ("event-entry", "gate"),
        ] {
            let l = SimLayout::for_space(&Space::by_id(id).unwrap());
            assert_eq!(l.lane_noun(), want, "{id}: {:?}", l.lane_labels);
        }
        let l = SimLayout::for_space(&Space::by_id("event-entry").unwrap());
        assert_eq!(
            l.reword("Staff another checkout; self-checkout stays."),
            "Staff another gate; self-checkout stays."
        );
        let c = SimLayout::for_space(&Space::by_id("demo-concourse").unwrap());
        assert_eq!(c.reword("the checkouts"), "the checkouts");
    }

    const NEW: [&str; 4] = ["restaurant-qsr", "clinic-outpatient", "kiosk-hall", "event-entry"];

    fn sim(id: &str, p: Preset) -> Sim {
        let space = Space::by_id(id).unwrap();
        let mut s = Sim::new(
            space.clone(),
            Controls {
                seed: 42,
                ..Controls::for_space(&space)
            },
        );
        s.heat_enabled = false;
        s.apply_preset(p);
        s
    }

    /// Run 20 simulated minutes; returns (peak queue, queue and crowd size at the end).
    fn twenty_minutes(id: &str, p: Preset) -> (usize, usize, usize) {
        let mut s = sim(id, p);
        let mut peak = 0;
        for k in 0..(1200.0 / DT) as usize {
            s.step(DT);
            if k % 10 == 0 {
                peak = peak.max(s.queue_len());
            }
        }
        (peak, s.queue_len(), s.snapshot().people.len())
    }

    #[test]
    fn venue_plans_can_be_simulated() {
        for id in NEW {
            let c = crate::check_space(&Space::by_id(id).unwrap());
            assert!(c.ok, "{id}: {:?}", c.errors);
        }
    }

    #[test]
    fn every_preset_runs_twenty_minutes_deterministically_and_spot_makes_a_queue() {
        for id in NEW {
            let observe = twenty_minutes(id, Preset::Observe);
            let spot = twenty_minutes(id, Preset::Spot);
            let respond = twenty_minutes(id, Preset::Respond);
            for (p, r) in [
                (Preset::Observe, observe),
                (Preset::Spot, spot),
                (Preset::Respond, respond),
            ] {
                assert_eq!(twenty_minutes(id, p), r, "{id} {p:?} is the same on a second run");
            }
            assert!(spot.0 >= 12, "{id}: spot peaks at {} waiting", spot.0);
            assert!(spot.0 > 2 * observe.0, "{id}: spot {} vs observe {}", spot.0, observe.0);
            assert!(respond.0 < spot.0, "{id}: respond {} vs spot {}", respond.0, spot.0);
        }
    }

    #[test]
    fn spot_is_derived_from_the_capacity_open_at_the_start() {
        for id in NEW {
            let s = sim(id, Preset::Observe);
            let l = &s.layout;
            let cap = s.planned_capacity_per_min();
            let spot = l.presets[1].checkout_per_min;
            assert!(
                (1.3..=2.0).contains(&(spot / cap)),
                "{id}: spot {spot}/min vs capacity {cap:.1}/min"
            );
            assert!(l.presets[0].checkout_per_min < cap, "{id}: observe is under capacity");
            assert!(
                l.presets[2].tills >= l.presets[1].tills,
                "{id}: respond opens at least as many"
            );
        }
    }

    #[test]
    fn lines_use_the_venue_words_and_walkable_slots() {
        for id in NEW {
            let space = Space::by_id(id).unwrap();
            let l = SimLayout::for_space(&space);
            assert!(
                !l.lane_labels.iter().any(|t| t.starts_with("Checkout")),
                "{id}: {:?}",
                l.lane_labels
            );
            assert_ne!(l.queue_name, "Checkout", "{id}");
            for single in [false, true] {
                for b in [Barrier::Straight, Barrier::Folded] {
                    for r in [false, true] {
                        for line in 0..l.n_lines() {
                            for p in l.lane_slots(line, b, r, single).iter().chain(l.spill_slots(r).iter()) {
                                assert!(
                                    !space.solid_at(*p),
                                    "{id}: slot {p:?} (line {line}, {b:?}, reroute {r})"
                                );
                            }
                        }
                    }
                }
            }
            // the line reaches the passage once it is full
            let before =
                l.lane_slots(0, Barrier::Straight, false, false).len() + l.slots_before_passage(&l.spill_slots(false));
            assert!(before >= 8, "{id}: first line holds only {before} before the passage");
        }
    }

    /// A gate venue says "gate" in its alerts, what-if labels and notes, task title, quiet-time
    /// advice and errors, and never "checkout"; the two checkout sites keep their words.
    #[test]
    fn a_gate_venue_never_says_checkout_in_server_text() {
        let no_checkout = |what: &str, t: &str| {
            assert!(
                !t.to_lowercase().replace("self-checkout", "").contains("checkout"),
                "{what}: {t}"
            );
        };
        let mut s = sim("event-entry", Preset::Spot);
        let mut alerts = String::new();
        for k in 0..(1200.0 / DT) as usize {
            s.step(DT);
            if k % 10 == 0 {
                let a = s.snapshot().alert;
                no_checkout("alert", &format!("{} {}", a.title, a.reason));
                alerts.push_str(&a.reason);
            }
        }
        assert!(alerts.contains("gate"), "an alert named the gate: {alerts}");
        let w = crate::whatif::whatif(&s, 300.0, &[1]);
        assert!(w.options.iter().any(|o| o.label.contains("gate")), "{:?}", w.options);
        for o in &w.options {
            no_checkout("what-if", &format!("{} / {}", o.label, o.note));
        }
        no_checkout("task title", &s.layout.reword(proto::WhatIfId::OpenLane2.task_title()));
        assert_eq!(
            s.layout.reword(proto::WhatIfId::OpenLane2.task_title()),
            "Open another gate now"
        );
        let bad = s
            .apply_patches(
                s.controls().clone(),
                &[crate::CheckoutPatch {
                    id: "nope".into(),
                    service_s: None,
                    open: None,
                }],
            )
            .unwrap_err();
        assert!(bad.contains("no gate with id"), "{bad}");
        // the checkout sites are untouched
        let c = sim("demo-concourse", Preset::Spot);
        let w = crate::whatif::whatif(&c, 300.0, &[1]);
        assert!(
            w.options.iter().any(|o| o.label == "Open another checkout"),
            "{:?}",
            w.options
        );
    }
}

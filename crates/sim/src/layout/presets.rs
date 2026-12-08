//! Default rates and the three scenario presets per site kind.

use super::*;

/// Starting rates for a plan drawn in the editor, from its size (a small shop is not a supermarket).
pub(super) fn custom_defaults(n_staffed: usize, passage_len: f64) -> SiteDefaults {
    let service_s = 20.0;
    let tills = n_staffed.div_ceil(2).max(1) as u32;
    let cap = tills as f64 * 60.0 / service_s;
    SiteDefaults {
        checkout_per_min: ((cap * 0.8 * 10.0).round() / 10.0).max(1.0),
        passers_per_min: (30.0 * passage_len / 40.0).clamp(6.0, 60.0).round(),
        service_s,
        tills,
    }
}

pub(super) fn builtin_presets() -> [PresetSpec; 3] {
    [
        PresetSpec {
            name: "1 Observe flow: 4/min to checkout, 3 checkouts open",
            checkout_per_min: 4.0,
            passers_per_min: Some(30.0),
            tills: 3,
            reset_layout: true,
        },
        PresetSpec {
            name: "2 Spot a queue: 13/min to checkout, 3 checkouts open (~4/min) plus the self-checkouts (~2.7/min)",
            checkout_per_min: 13.0,
            passers_per_min: Some(30.0),
            tills: 3,
            reset_layout: true,
        },
        PresetSpec {
            name: "3 Respond: 5 checkouts open; rush easing to 5.5/min",
            checkout_per_min: 5.5,
            passers_per_min: None,
            tills: 5,
            reset_layout: false,
        },
    ]
}

pub(super) fn custom_presets(d: &SiteDefaults, n_staffed: usize) -> [PresetSpec; 3] {
    let per = 60.0 / d.service_s;
    let more = (d.tills as usize + 2).min(n_staffed).max(1) as u32;
    [
        PresetSpec {
            name: "1 Observe flow: a normal day, a few checkouts open",
            checkout_per_min: d.checkout_per_min,
            passers_per_min: Some(d.passers_per_min),
            tills: d.tills,
            reset_layout: true,
        },
        PresetSpec {
            name: "2 Spot a queue: more customers than the open checkouts can serve",
            checkout_per_min: ((d.tills as f64 * per * 1.6 * 10.0).round() / 10.0).max(2.0),
            passers_per_min: Some(d.passers_per_min),
            tills: d.tills,
            reset_layout: true,
        },
        PresetSpec {
            name: "3 Respond: more checkouts open; the rush eases",
            checkout_per_min: ((more as f64 * per * 0.9 * 10.0).round() / 10.0).max(2.0),
            passers_per_min: None,
            tills: more,
            reset_layout: false,
        },
    ]
}

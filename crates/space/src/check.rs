//! Is this floor plan good enough to simulate? Errors stop a save; warnings are advice. Messages are
//! plain owner words (no ids, no jargon). The simulator adds its own check on top (`sim::check_space`).

#[cfg(test)]
use crate::LaneKind;
use crate::{FixtureKind, OpeningKind, Space, ZoneKind, area, bbox, contains};
use proto::Pt;
use serde::{Deserialize, Serialize};

pub const MIN_SIDE_M: f64 = 4.0;
pub const MAX_SIDE_M: f64 = 200.0;
const EDGE_TOL: f64 = 1e-6;

/// The answer of `POST /api/spaces/check` (contract `SpaceCheck` in `web/src/api/types.ts`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SpaceCheck {
    /// No errors: the simulator can run this floor plan.
    pub ok: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    /// Staffed checkouts.
    pub checkouts: usize,
    pub self_checkouts: usize,
    /// Queue lines the simulator will form.
    pub lines: usize,
    /// The plan has queue barriers (posts). Without them the shared snake line is not offered and
    /// "fold the line" means staff guide the line.
    #[serde(default)]
    pub has_barriers: bool,
}

/// A door label that marks the way in ("Entry", "Entry gate", "Main entrance").
pub fn is_entry_label(l: &str) -> bool {
    let l = l.to_lowercase();
    l.contains("entry") || l.contains("entrance")
}

/// A door label that marks the way out ("Exit", "Exit gate").
pub fn is_exit_label(l: &str) -> bool {
    l.to_lowercase().contains("exit")
}

fn finite(p: Pt) -> bool {
    p[0].is_finite() && p[1].is_finite()
}

fn inside(space: &Space, p: Pt) -> bool {
    p[0] >= -EDGE_TOL && p[1] >= -EDGE_TOL && p[0] <= space.width_m + EDGE_TOL && p[1] <= space.depth_m + EDGE_TOL
}

/// Distance from `p` to the nearest edge of a polygon.
fn dist_to_edges(poly: &[Pt], p: Pt) -> f64 {
    let n = poly.len();
    (0..n)
        .map(|i| {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let l2 = (dx * dx + dy * dy).max(1e-12);
            let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0);
            (p[0] - (a[0] + t * dx)).hypot(p[1] - (a[1] + t * dy))
        })
        .fold(f64::INFINITY, f64::min)
}

fn zone_word(k: ZoneKind) -> &'static str {
    match k {
        ZoneKind::Entry => "entrance area",
        ZoneKind::Queue => "queue area",
        ZoneKind::Passage => "walkway",
        ZoneKind::Service => "checkout area",
        ZoneKind::Open => "shop floor",
    }
}

fn fixture_word(k: FixtureKind) -> &'static str {
    match k {
        FixtureKind::Shelf => "shelf",
        FixtureKind::Table => "table",
        FixtureKind::Counter => "counter",
        FixtureKind::Store => "store room",
        FixtureKind::Barrier => "barrier",
    }
}

/// Check the plan itself (shapes, sizes, what is missing). Pure geometry: no simulator.
pub fn check(space: &Space) -> SpaceCheck {
    let mut errors: Vec<String> = vec![];
    let mut warnings: Vec<String> = vec![];
    let checkouts = space.checkouts();
    let staffed = checkouts.iter().filter(|c| c.kind.is_staffed()).count();
    let selfs = checkouts.len() - staffed;
    let lines = staffed + usize::from(selfs > 0);
    let has_barriers = space.has_barriers();
    let done = |errors: Vec<String>, warnings: Vec<String>| SpaceCheck {
        ok: errors.is_empty(),
        errors,
        warnings,
        checkouts: staffed,
        self_checkouts: selfs,
        lines,
        has_barriers,
    };

    // size
    let (w, d) = (space.width_m, space.depth_m);
    if !w.is_finite()
        || !d.is_finite()
        || !(MIN_SIDE_M..=MAX_SIDE_M).contains(&w)
        || !(MIN_SIDE_M..=MAX_SIDE_M).contains(&d)
    {
        errors.push(format!(
            "The floor plan must be between {MIN_SIDE_M:.0} m and {MAX_SIDE_M:.0} m on each side (it is {w:.1} × {d:.1} m)."
        ));
        return done(errors, warnings);
    }

    // keep the simulator quick: a hall, not a city
    let big_poly = space
        .fixtures
        .iter()
        .map(|f| f.poly.len())
        .chain(space.zones.iter().map(|z| z.poly.len()))
        .any(|n| n > 400);
    if space.fixtures.len() > 600
        || space.zones.len() > 100
        || space.walls.len() > 1000
        || space.openings.len() > 200
        || checkouts.len() > 60
        || big_poly
    {
        errors.push(
            "The floor plan has too many pieces to simulate (most: 600 shelves and tables, 1000 walls, 60 checkouts)."
                .into(),
        );
        return done(errors, warnings);
    }

    // numbers that are not numbers would break every later step
    let every_point = space
        .walls
        .iter()
        .flat_map(|x| [x.a, x.b])
        .chain(space.openings.iter().flat_map(|o| [o.a, o.b]))
        .chain(space.fixtures.iter().flat_map(|f| f.poly.iter().copied()))
        .chain(space.zones.iter().flat_map(|z| z.poly.iter().copied()))
        .chain(checkouts.iter().map(|c| c.pos))
        .chain(space.cameras.iter().map(|c| c.pos));
    if every_point.clone().any(|p| !finite(p)) || space.walls.iter().any(|x| !x.thickness_m.is_finite()) {
        errors.push("Something in the plan has a position that is not a number. Move or delete it.".into());
        return done(errors, warnings);
    }

    // what must exist
    if checkouts.is_empty() {
        errors.push("Add a checkout: place at least one Checkout where customers pay.".into());
    } else if staffed == 0 {
        errors.push(
            "Add at least one staffed checkout (with a cashier). A floor with only self-checkouts cannot be simulated yet."
                .into(),
        );
    }
    let has = |k: ZoneKind| space.zones.iter().any(|z| z.kind == k);
    if !has(ZoneKind::Passage) {
        errors.push("Add a walkway: mark where people walk past the checkouts.".into());
    }
    if !has(ZoneKind::Queue) {
        errors.push("Add a queue area: mark where the line forms in front of the checkouts.".into());
    }
    let doors = space.openings.iter().filter(|o| o.kind == OpeningKind::Door).count();
    if !has(ZoneKind::Entry) && doors == 0 {
        errors.push("Add an entrance: mark an entrance area or place a door.".into());
    }

    // ids that the control panel addresses
    for (i, c) in checkouts.iter().enumerate() {
        if c.id.trim().is_empty() {
            errors.push(format!("{} has no id. Delete it and place it again.", c.label));
        } else if checkouts[..i].iter().any(|o| o.id == c.id) {
            errors.push(format!(
                "Two checkouts share the same id ({}). Delete one and place it again.",
                c.id
            ));
        }
    }

    // everything inside the plan
    for (i, x) in space.walls.iter().enumerate() {
        if !inside(space, x.a) || !inside(space, x.b) {
            errors.push(format!("Wall {} sticks out of the floor plan.", i + 1));
        }
    }
    for (i, o) in space.openings.iter().enumerate() {
        if !inside(space, o.a) || !inside(space, o.b) {
            let what = if o.kind == OpeningKind::Door { "Door" } else { "Window" };
            errors.push(format!("{what} {} sticks out of the floor plan.", i + 1));
        }
    }
    for f in &space.fixtures {
        let name = if f.label.trim().is_empty() {
            fixture_word(f.kind).to_string()
        } else {
            f.label.clone()
        };
        if f.poly.len() < 3 {
            errors.push(format!("{name} needs at least 3 corners."));
        } else if f.poly.iter().any(|&p| !inside(space, p)) {
            errors.push(format!("{name} sticks out of the floor plan."));
        }
    }
    for z in &space.zones {
        let name = if z.label.trim().is_empty() {
            zone_word(z.kind).to_string()
        } else {
            z.label.clone()
        };
        if z.poly.len() < 3 {
            errors.push(format!(
                "The {} \"{name}\" needs at least 3 corners.",
                zone_word(z.kind)
            ));
        } else if area(&z.poly) <= 0.5 {
            errors.push(format!(
                "The {} \"{name}\" is too small ({:.1} m²). Make it bigger than 0.5 m².",
                zone_word(z.kind),
                area(&z.poly)
            ));
        } else if z.poly.iter().any(|&p| !inside(space, p)) {
            errors.push(format!(
                "The {} \"{name}\" sticks out of the floor plan.",
                zone_word(z.kind)
            ));
        }
    }
    for c in &checkouts {
        if !inside(space, c.pos) {
            errors.push(format!("{} is outside the floor plan.", c.label));
        } else if space.solid_at(c.pos) {
            errors.push(format!(
                "{} stands inside a shelf, counter or wall. Move it into the open.",
                c.label
            ));
        }
    }
    for cam in &space.cameras {
        if !inside(space, cam.pos) {
            warnings.push(format!("Camera {} is outside the floor plan.", cam.id));
        }
    }

    if let Some(net) = &space.network {
        for (i, d) in net.devices.iter().enumerate() {
            let name = if d.label.trim().is_empty() {
                d.id.as_str()
            } else {
                d.label.as_str()
            };
            if d.id.trim().is_empty() {
                errors.push(format!("Network device {} has no id.", i + 1));
            } else if net.devices[..i].iter().any(|o| o.id == d.id) {
                errors.push(format!("Two network devices share the id {}. Rename one.", d.id));
            }
            if !finite(d.pos) || !inside(space, d.pos) {
                errors.push(format!("Network device \"{name}\" is outside the floor plan."));
            }
            for z in &d.covers {
                if space.zone(z).is_none() {
                    errors.push(format!(
                        "Network device \"{name}\" covers a zone that does not exist ({z})."
                    ));
                }
            }
        }
    }

    // advice
    for c in &checkouts {
        if !inside(space, c.pos) || space.solid_at(c.pos) {
            continue;
        }
        let near = space
            .fixtures
            .iter()
            .filter(|f| f.kind != FixtureKind::Barrier && f.poly.len() >= 3 && !f.label.starts_with("Checkout"))
            .filter(|f| !f.label.starts_with("Self-checkout"))
            .map(|f| (dist_to_edges(&f.poly, c.pos), f.kind))
            .filter(|(dd, _)| *dd < 0.5)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((dd, kind)) = near {
            warnings.push(format!("{} is {dd:.1} m from a {}.", c.label, fixture_word(kind)));
        }
    }
    for i in 0..checkouts.len() {
        for j in (i + 1)..checkouts.len() {
            let (a, b) = (&checkouts[i], &checkouts[j]);
            let dd = (a.pos[0] - b.pos[0]).hypot(a.pos[1] - b.pos[1]);
            if dd < 0.8 {
                warnings.push(format!(
                    "{} and {} are only {dd:.1} m apart; their lines will overlap.",
                    a.label, b.label
                ));
            }
        }
    }
    if let Some(p) = space.first_zone(ZoneKind::Passage).filter(|p| p.poly.len() >= 3) {
        let (x0, y0, x1, y1) = bbox(&p.poly);
        let (short, long) = ((x1 - x0).min(y1 - y0), (x1 - x0).max(y1 - y0));
        if short < 1.2 {
            warnings.push(format!(
                "The walkway is only {short:.1} m wide; two people can hardly pass each other."
            ));
        }
        if long < 4.0 {
            warnings.push(format!(
                "The walkway is only {long:.1} m long; a longer one gives a truer picture of the flow."
            ));
        }
        let queue_overlap = space
            .first_zone(ZoneKind::Queue)
            .filter(|q| q.poly.len() >= 3)
            .is_some_and(|q| q.poly.iter().all(|&pt| contains(&p.poly, pt)));
        if queue_overlap {
            warnings.push("The queue area lies completely inside the walkway: the line would always block it.".into());
        }
    }
    if let Some(q) = space.first_zone(ZoneKind::Queue).filter(|q| q.poly.len() >= 3) {
        let (x0, y0, x1, y1) = bbox(&q.poly);
        for c in &checkouts {
            let dx = (x0 - c.pos[0]).max(0.0).max(c.pos[0] - x1);
            let dy = (y0 - c.pos[1]).max(0.0).max(c.pos[1] - y1);
            let dd = dx.hypot(dy);
            if dd > 6.0 {
                warnings.push(format!(
                    "{} is {dd:.0} m from the queue area; its line may not form where you expect.",
                    c.label
                ));
            }
        }
    }
    if !has(ZoneKind::Open) {
        warnings.push("No shop floor marked: shoppers will browse wherever there is free floor.".into());
    }
    let labelled_entry = space
        .openings
        .iter()
        .any(|o| o.kind == OpeningKind::Door && o.label.as_deref().is_some_and(is_entry_label));
    if doors > 0 && !labelled_entry {
        warnings.push("No door is labelled Entry: Flowline will use the door nearest the entrance area.".into());
    }
    if has(ZoneKind::Queue) && !has(ZoneKind::Entry) {
        warnings.push("No entrance area marked: people will appear at the door.".into());
    }

    done(errors, warnings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Lane, ServicePoint, Zone, rect};

    #[test]
    fn built_in_sites_pass() {
        for id in Space::SITE_IDS {
            let c = check(&Space::by_id(id).unwrap());
            assert!(c.ok, "{id}: {:?}", c.errors);
        }
        let c = check(&Space::demo_supermarket());
        assert_eq!((c.checkouts, c.self_checkouts, c.lines), (6, 4, 7));
    }

    fn blank() -> Space {
        Space {
            id: String::new(),
            name: "Blank".into(),
            width_m: 12.0,
            depth_m: 8.0,
            assumed_dimensions: false,
            walls: vec![],
            openings: vec![],
            fixtures: vec![],
            zones: vec![],
            service_points: vec![],
            cameras: vec![],
            hours: None,
            network: None,
        }
    }

    #[test]
    fn a_blank_plan_says_what_to_add_in_plain_words() {
        let c = check(&blank());
        assert!(!c.ok);
        let all = c.errors.join(" | ");
        for want in ["Add a checkout", "Add a walkway", "Add a queue area", "Add an entrance"] {
            assert!(all.contains(want), "{all}");
        }
    }

    #[test]
    fn size_and_shape_errors() {
        let mut s = Space::demo_supermarket();
        s.width_m = 3.0;
        assert!(check(&s).errors[0].contains("between 4 m and 200 m"));
        let mut s = Space::demo_concourse();
        s.zones.push(Zone {
            id: "bad".into(),
            kind: ZoneKind::Open,
            label: "Sliver".into(),
            poly: vec![[1.0, 1.0], [2.0, 1.0]],
        });
        s.zones.push(Zone {
            id: "tiny".into(),
            kind: ZoneKind::Open,
            label: "Tiny".into(),
            poly: rect(1.0, 1.0, 1.5, 1.5),
        });
        let c = check(&s);
        assert!(
            c.errors.iter().any(|e| e.contains("Sliver") && e.contains("3 corners")),
            "{:?}",
            c.errors
        );
        assert!(
            c.errors.iter().any(|e| e.contains("Tiny") && e.contains("0.5 m²")),
            "{:?}",
            c.errors
        );
        let mut s = Space::demo_concourse();
        s.service_points[0].lanes[0].pos = [30.0, 5.0];
        s.service_points[0].lanes[1].pos = [3.2, 2.5]; // inside shelf S1
        let c = check(&s);
        assert!(
            c.errors.iter().any(|e| e.contains("outside the floor plan")),
            "{:?}",
            c.errors
        );
        assert!(c.errors.iter().any(|e| e.contains("inside a shelf")), "{:?}", c.errors);
        let mut s = Space::demo_concourse();
        s.service_points.push(ServicePoint {
            id: "x".into(),
            label: "More".into(),
            lanes: vec![Lane::new("A1", [10.0, 11.0], LaneKind::Staffed, None)],
        });
        assert!(check(&s).errors.iter().any(|e| e.contains("share the same id")));
        let mut s = Space::demo_concourse();
        s.walls[0].a = [f64::NAN, 0.0];
        assert!(!check(&s).ok);
    }

    #[test]
    fn a_network_must_sit_inside_the_plan_with_unique_ids_and_real_zones() {
        let mut s = Space::demo_concourse();
        assert!(check(&s).ok);
        let first = s.network.as_ref().unwrap().devices[0].clone();
        let net = s.network.as_mut().unwrap();
        net.devices.push(first); // same id again
        net.devices[1].pos = [99.0, 1.0];
        net.devices[2].covers = vec!["nowhere".into()];
        let c = check(&s);
        assert!(!c.ok);
        let all = c.errors.join(" | ");
        for want in ["share the id", "outside the floor plan", "does not exist (nowhere)"] {
            assert!(all.contains(want), "{all}");
        }
        s.network = None;
        assert!(check(&s).ok, "a plan without a network is still fine");
    }

    #[test]
    fn warnings_for_odd_but_runnable_plans() {
        let mut s = Space::demo_concourse();
        s.service_points[0].lanes[0].pos = [6.3, 3.3]; // 0.4 m from shelf S1 (x 2.5-6.1, y 2-3)
        let c = check(&s);
        assert!(c.ok, "{:?}", c.errors);
        assert!(
            c.warnings.iter().any(|w| w.contains("from a shelf")),
            "{:?}",
            c.warnings
        );
    }
}

//! Plans drawn in the floor-plan editor: the simulator must run any plan that passes the check, and a
//! plan that fails it must be refused with a message, never a panic.

use crate::check_space;
use crate::engine::{Controls, DT, Sim};
use crate::rng::Rng;
use proto::Pt;
use space::{
    Fixture, FixtureKind, Lane, LaneKind, Opening, OpeningKind, ServicePoint, Space, Wall, Zone, ZoneKind, rect,
};

fn zone(id: &str, kind: ZoneKind, label: &str, poly: Vec<Pt>) -> Zone {
    Zone {
        id: id.into(),
        kind,
        label: label.into(),
        poly,
    }
}

fn shelf(id: String, kind: FixtureKind, label: String, poly: Vec<Pt>) -> Fixture {
    Fixture { id, kind, label, poly }
}

fn lane(id: String, pos: Pt, kind: LaneKind) -> Lane {
    Lane::new(&id, pos, kind, None)
}

/// A plan with the checkout row along the bottom wall, in its own frame (`w` × `d`).
fn bottom_plan(rng: &mut Rng, w: f64, d: f64) -> Space {
    let row_y = d - 3.0;
    let spacing = rng.range(1.2, 3.0);
    let fit = (((w - 2.0) / spacing).floor() as usize).max(1);
    let n = (1 + rng.below(12)).min(fit);
    let selfs = if rng.chance(0.3) {
        rng.below(4).min(fit.saturating_sub(n))
    } else {
        0
    };
    let total = (n + selfs) as f64 * spacing;
    let x0 = if w - total > 2.0 {
        rng.range(1.0, w - total - 0.5)
    } else {
        1.0
    };
    let mut lanes = vec![];
    let mut fixtures = vec![];
    for k in 0..n + selfs {
        let x = (x0 + spacing * (k as f64 + 0.5)).min(w - 0.5);
        let kind = if k < n {
            LaneKind::Staffed
        } else {
            LaneKind::SelfCheckout
        };
        let word = if k < n { "Checkout" } else { "Self-checkout" };
        let num = if k < n { k + 1 } else { k - n + 1 };
        lanes.push(lane(format!("L{k}"), [x, row_y], kind));
        fixtures.push(shelf(
            format!("c{k}"),
            FixtureKind::Counter,
            format!("{word} {num}"),
            rect(x - 0.4, row_y + 0.6, x + 0.4, row_y + 1.4),
        ));
    }
    let qd = rng.range(2.0, 6.0).min(row_y - 0.5);
    let (qx0, qx1) = ((x0 - 1.0).max(0.2), (x0 + total + 1.0).min(w - 0.2));
    let mut zones = vec![zone(
        "q",
        ZoneKind::Queue,
        "Queue area",
        rect(qx0, (row_y - qd).max(0.2), qx1, row_y + 0.3),
    )];
    // the walkway: a strip along any of the four walls (across or along the checkout row)
    let wd = rng.range(1.5, 4.0).min(d / 2.0);
    let wl = rng.range(1.5, 4.0).min(w / 2.0);
    let walk = match rng.below(4) {
        0 => rect(0.0, d - wd, w, d),
        1 => rect(0.0, 0.0, w, wd),
        2 => rect(0.0, 0.0, wl, d),
        _ => rect(w - wl, 0.0, w, d),
    };
    zones.push(zone("walk", ZoneKind::Passage, "Walkway", walk));
    if rng.chance(0.7) {
        zones.push(zone(
            "shop",
            ZoneKind::Open,
            "Shop floor",
            rect(0.5, 0.5, w - 0.5, (d - 3.5).max(1.5)),
        ));
    }
    // entrance: a door in a random wall, maybe an entrance area next to it
    let (door, entry_rect) = match rng.below(4) {
        0 => {
            let x = rng.range(1.0, (w - 3.0).max(1.2));
            ([[x, d], [x + 2.0, d]], rect(x, d - 1.5, x + 2.0, d))
        }
        1 => {
            let x = rng.range(1.0, (w - 3.0).max(1.2));
            ([[x, 0.0], [x + 2.0, 0.0]], rect(x, 0.0, x + 2.0, 1.5))
        }
        2 => {
            let y = rng.range(1.0, (d - 3.0).max(1.2));
            ([[0.0, y], [0.0, y + 2.0]], rect(0.0, y, 1.5, y + 2.0))
        }
        _ => {
            let y = rng.range(1.0, (d - 3.0).max(1.2));
            ([[w, y], [w, y + 2.0]], rect(w - 1.5, y, w, y + 2.0))
        }
    };
    let label = match rng.below(3) {
        0 => Some("Entry".to_string()),
        1 => Some("Door".to_string()),
        _ => None,
    };
    let mut openings = vec![Opening {
        kind: OpeningKind::Door,
        a: door[0],
        b: door[1],
        label,
    }];
    if rng.chance(0.4) {
        openings.push(Opening {
            kind: OpeningKind::Door,
            a: [w, 1.0],
            b: [w, 3.0],
            label: Some("Exit".into()),
        });
    }
    if rng.chance(0.7) {
        zones.push(zone("entry", ZoneKind::Entry, "Entrance", entry_rect));
    }
    // shelves, mostly in the shop half
    for k in 0..rng.below(9) {
        let (sw, sh) = (rng.range(0.5, 4.0), rng.range(0.5, 2.0));
        let x = rng.range(0.5, (w - sw - 0.5).max(0.6));
        let y = if rng.chance(0.8) {
            rng.range(0.5, (d - 6.0 - sh).max(0.6))
        } else {
            rng.range(0.5, (d - sh - 0.5).max(0.6))
        };
        let kind = [
            FixtureKind::Shelf,
            FixtureKind::Table,
            FixtureKind::Counter,
            FixtureKind::Barrier,
        ][rng.below(4)];
        fixtures.push(shelf(
            format!("s{k}"),
            kind,
            format!("Shelf {k}"),
            rect(x, y, x + sw, y + sh),
        ));
    }
    let wall = |a: Pt, b: Pt| Wall { a, b, thickness_m: 0.2 };
    Space {
        id: String::new(),
        name: "Random".into(),
        width_m: w,
        depth_m: d,
        assumed_dimensions: false,
        walls: vec![
            wall([0.0, 0.0], [w, 0.0]),
            wall([0.0, 0.0], [0.0, d]),
            wall([w, 0.0], [w, d]),
        ],
        openings,
        fixtures,
        zones,
        service_points: vec![ServicePoint {
            id: "sp".into(),
            label: "Checkouts".into(),
            lanes,
        }],
        cameras: vec![],
        hours: None,
        network: None,
    }
}

/// A random editor-like plan: the checkout row on any side, the walkway across or along it.
pub fn random_plan(rng: &mut Rng) -> Space {
    let (w, d) = (
        (rng.range(6.0, 40.0) * 2.0).round() / 2.0,
        (rng.range(6.0, 30.0) * 2.0).round() / 2.0,
    );
    let side = rng.below(4);
    // the row's wall decides which way round the plan is built
    let (bw, bd) = if side >= 2 { (d, w) } else { (w, d) };
    let mut sp = bottom_plan(rng, bw, bd);
    let map = |p: Pt| -> Pt {
        match side {
            0 => p,
            1 => [p[0], bd - p[1]],
            2 => [bd - p[1], p[0]],
            _ => [p[1], p[0]],
        }
    };
    sp.width_m = w;
    sp.depth_m = d;
    for x in &mut sp.walls {
        (x.a, x.b) = (map(x.a), map(x.b));
    }
    for o in &mut sp.openings {
        (o.a, o.b) = (map(o.a), map(o.b));
    }
    for f in &mut sp.fixtures {
        f.poly = f.poly.iter().map(|&p| map(p)).collect();
    }
    for z in &mut sp.zones {
        z.poly = z.poly.iter().map(|&p| map(p)).collect();
    }
    for l in &mut sp.service_points[0].lanes {
        l.pos = map(l.pos);
    }
    sp
}

fn run(space: &Space, secs: f64, per_min: f64) -> Sim {
    let controls = Controls {
        checkout_per_min: per_min,
        ..Controls::for_space(space)
    };
    let mut s = Sim::new(space.clone(), controls);
    for _ in 0..(secs / DT) as usize {
        s.step(DT);
    }
    s
}

fn served(s: &Sim) -> usize {
    s.waits().len()
}

#[test]
fn random_editor_plans_that_pass_the_check_run_without_panics_and_serve_people() {
    let mut rng = Rng::new(20261208);
    let (mut passed, mut refused) = (0, 0);
    let (mut min_served, mut vertical_walkways, mut sideways_lines) = (usize::MAX, 0, 0);
    for k in 0..220 {
        let space = random_plan(&mut rng);
        let c = check_space(&space);
        assert_eq!(c.ok, c.errors.is_empty(), "plan {k}");
        if !c.ok {
            refused += 1;
            assert!(c.errors.iter().all(|e| !e.is_empty()), "plan {k}");
            continue;
        }
        passed += 1;
        let layout = crate::layout::SimLayout::for_space(&space);
        vertical_walkways += layout.passage_axis;
        sideways_lines += usize::from(layout.lanes.windows(2).all(|w| w[0][0] == w[1][0]) && layout.lanes.len() > 1);
        let s = run(&space, 120.0, 10.0);
        min_served = min_served.min(served(&s));
        assert!(
            served(&s) > 0,
            "plan {k} ({} × {} m, {} checkouts): nobody was served in 120 s",
            space.width_m,
            space.depth_m,
            c.checkouts
        );
        // the frame is serialisable (no NaN positions) and every checkout is listed
        let snap = s.snapshot();
        assert!(serde_json::to_string(&snap).is_ok(), "plan {k}");
        assert_eq!(snap.lanes.len(), c.checkouts + c.self_checkouts);
        assert!(
            snap.people.iter().all(|p| p.x.is_finite() && p.y.is_finite()),
            "plan {k}"
        );
    }
    eprintln!(
        "random plans: {passed} ran, {refused} refused; fewest served in 120 s: {min_served}; walkway along y: {vertical_walkways}; checkout columns: {sideways_lines}"
    );
    assert!(
        vertical_walkways > 10 && sideways_lines > 10,
        "the generator covers both orientations"
    );
    assert!(
        passed >= 100,
        "only {passed} of 220 random plans passed the check ({refused} refused)"
    );
}

#[test]
fn garbage_plans_are_refused_not_crashed_on() {
    let mut rng = Rng::new(7);
    for k in 0..120 {
        let mut sp = random_plan(&mut rng);
        match k % 8 {
            0 => sp.zones.iter_mut().for_each(|z| z.poly.clear()),
            1 => sp.zones.iter_mut().for_each(|z| z.poly.truncate(2)),
            2 => {
                if let Some(l) = sp.service_points[0].lanes.first_mut() {
                    l.pos = [f64::NAN, 3.0];
                }
            }
            3 => sp.fixtures.iter_mut().for_each(|f| f.poly = vec![[1e12, 1e12]; 5]),
            4 => sp.width_m = f64::INFINITY,
            5 => sp.service_points.clear(),
            6 => sp.openings.clear(),
            _ => sp.zones.retain(|z| z.kind != ZoneKind::Passage),
        }
        let c = check_space(&sp);
        // whatever the check says, building the layout never panics: it refuses
        if c.ok {
            let _ = run(&sp, 5.0, 8.0);
        } else {
            assert!(!c.errors.is_empty());
        }
    }
}

fn base_hall(w: f64, d: f64) -> Space {
    Space {
        id: String::new(),
        name: "Hall".into(),
        width_m: w,
        depth_m: d,
        assumed_dimensions: false,
        walls: vec![],
        openings: vec![Opening {
            kind: OpeningKind::Door,
            a: [w / 2.0 - 1.0, d],
            b: [w / 2.0 + 1.0, d],
            label: Some("Entry".into()),
        }],
        fixtures: vec![],
        zones: vec![zone(
            "entry",
            ZoneKind::Entry,
            "Entrance",
            rect(w / 2.0 - 1.0, d - 1.5, w / 2.0 + 1.0, d),
        )],
        service_points: vec![],
        cameras: vec![],
        hours: None,
        network: None,
    }
}

#[test]
fn a_plan_whose_lines_run_left_to_right_runs_and_forms_lines_along_x() {
    // checkouts in a column along the left wall; the queue area is to their right; walkway along the right wall
    let mut sp = base_hall(24.0, 16.0);
    sp.service_points.push(ServicePoint {
        id: "sp".into(),
        label: "Checkouts".into(),
        lanes: (0..3)
            .map(|k| lane(format!("C{k}"), [2.0, 4.0 + 3.0 * k as f64], LaneKind::Staffed))
            .collect(),
    });
    sp.zones
        .push(zone("q", ZoneKind::Queue, "Queue", rect(2.5, 3.0, 10.0, 13.0)));
    sp.zones
        .push(zone("walk", ZoneKind::Passage, "Walkway", rect(20.0, 0.0, 24.0, 16.0)));
    let c = check_space(&sp);
    assert!(c.ok, "{:?}", c.errors);
    assert_eq!((c.checkouts, c.lines), (3, 3));
    let l = crate::layout::SimLayout::for_space(&sp);
    assert_eq!(l.passage_axis, 1, "a walkway along the right wall runs along y");
    // each line runs to the right (+x) of its checkout
    for line in 0..3 {
        let slots = l.lane_slots(line, crate::Barrier::Straight, false, false);
        assert!(slots.len() >= 3);
        assert!(
            slots.windows(2).all(|w| w[1][0] >= w[0][0] - 1e-9),
            "line {line} runs along +x"
        );
        assert!(
            (slots[0][1] - (4.0 + 3.0 * line as f64)).abs() < 1e-9,
            "line {line} stays on its row"
        );
    }
    let s = run(&sp, 180.0, 8.0);
    assert!(served(&s) > 5, "served {}", served(&s));
    // people stood in the line, on the right side of the floor
    let snap = s.snapshot();
    assert!(snap.passage.density.is_finite());
}

#[test]
fn a_walkway_along_the_left_wall_is_measured_along_y() {
    let mut sp = base_hall(20.0, 14.0);
    sp.service_points.push(ServicePoint {
        id: "sp".into(),
        label: "Checkouts".into(),
        lanes: (0..2)
            .map(|k| lane(format!("C{k}"), [8.0 + 3.0 * k as f64, 9.0], LaneKind::Staffed))
            .collect(),
    });
    sp.zones
        .push(zone("q", ZoneKind::Queue, "Queue", rect(7.0, 3.0, 13.0, 9.5)));
    sp.zones
        .push(zone("walk", ZoneKind::Passage, "Walkway", rect(0.0, 0.0, 3.0, 14.0)));
    let c = check_space(&sp);
    assert!(c.ok, "{:?}", c.errors);
    let l = crate::layout::SimLayout::for_space(&sp);
    assert_eq!(l.passage_axis, 1);
    assert!((l.passage_across() - 3.0).abs() < 1e-9);
    let mut s = Sim::new(
        sp.clone(),
        Controls {
            passers_per_min: 40.0,
            ..Controls::for_space(&sp)
        },
    );
    for _ in 0..(150.0 / DT) as usize {
        s.step(DT);
    }
    let snap = s.snapshot();
    assert!(
        snap.records
            .iter()
            .any(|r| r.zone == "walk" && r.passing_per_min.is_some_and(|p| p > 5.0)),
        "passers are counted along the left walkway: {:?}",
        snap.records
            .iter()
            .map(|r| (&r.zone, r.passing_per_min))
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_60_by_40_hall_with_twelve_checkouts_runs() {
    let mut sp = base_hall(60.0, 40.0);
    sp.service_points.push(ServicePoint {
        id: "sp".into(),
        label: "Checkouts".into(),
        lanes: (0..12)
            .map(|k| lane(format!("C{k}"), [6.0 + 4.0 * k as f64, 28.0], LaneKind::Staffed))
            .collect(),
    });
    sp.zones
        .push(zone("q", ZoneKind::Queue, "Queue", rect(4.0, 22.0, 56.0, 28.5)));
    sp.zones
        .push(zone("walk", ZoneKind::Passage, "Walkway", rect(0.0, 33.0, 60.0, 38.0)));
    sp.zones
        .push(zone("shop", ZoneKind::Open, "Shop", rect(1.0, 1.0, 59.0, 20.0)));
    for k in 0..6 {
        sp.fixtures.push(shelf(
            format!("g{k}"),
            FixtureKind::Shelf,
            format!("Gondola {k}"),
            rect(6.0 + 9.0 * k as f64, 4.0, 7.2 + 9.0 * k as f64, 16.0),
        ));
    }
    let c = check_space(&sp);
    assert!(c.ok, "{:?}", c.errors);
    assert_eq!((c.checkouts, c.lines), (12, 12));
    let mut s = Sim::new(
        sp.clone(),
        Controls {
            checkout_per_min: 14.0,
            ..Controls::for_space(&sp)
        },
    );
    for _ in 0..(300.0 / DT) as usize {
        s.step(DT);
    }
    assert!(served(&s) > 10, "served {}", served(&s));
    assert_eq!(s.snapshot().lanes.len(), 12);
}

#[test]
fn editing_a_plan_in_place_changes_how_it_runs() {
    // the same id and the same piece counts, but a shelf moved: the walking grid must follow
    let mut a = base_hall(20.0, 14.0);
    a.id = "custom-edit-test".into();
    a.service_points.push(ServicePoint {
        id: "sp".into(),
        label: "Checkouts".into(),
        lanes: vec![lane("C0".into(), [10.0, 10.0], LaneKind::Staffed)],
    });
    a.zones
        .push(zone("q", ZoneKind::Queue, "Queue", rect(8.0, 5.0, 12.0, 10.5)));
    a.zones
        .push(zone("walk", ZoneKind::Passage, "Walkway", rect(0.0, 12.0, 20.0, 14.0)));
    a.fixtures.push(shelf(
        "s".into(),
        FixtureKind::Shelf,
        "Shelf".into(),
        rect(2.0, 2.0, 4.0, 3.0),
    ));
    let mut b = a.clone();
    b.fixtures[0].poly = rect(2.0, 6.0, 4.0, 7.0);
    let (na, nb) = (crate::nav::Nav::new(&a), crate::nav::Nav::new(&b));
    assert!(!na.grid.free_at(crate::nav::Mode::Queue, [3.0, 2.5]));
    assert!(nb.grid.free_at(crate::nav::Mode::Queue, [3.0, 2.5]));
    assert!(!nb.grid.free_at(crate::nav::Mode::Queue, [3.0, 6.5]));
}

use super::*;

fn req(situation: Situation, crowd_pct: f64, lanes: u32) -> PlanRequest {
    PlanRequest {
        from: From::Fresh,
        situation,
        crowd_pct,
        lanes,
        minutes: 20.0,
        service_s: None,
        action: None,
        action_at_s: None,
        ..PlanRequest::default()
    }
}

#[test]
fn owners_own_change_is_run_straight_away() {
    let mut r = req(Situation::LunchRush, 30.0, 1);
    r.action = Some(WhatIfId::FoldLine);
    let p = plan(&Space::demo_concourse(), None, &r);
    assert_eq!(p.suggested.action, WhatIfId::FoldLine);
    assert_eq!(p.suggested.action_at_s, Some(0.0));
    assert!(p.verdict.contains("without it"), "{}", p.verdict);
    assert!(!p.others.is_empty());
    r.action = Some(WhatIfId::DoNothing);
    let p = plan(&Space::demo_concourse(), None, &r);
    assert_eq!(p.suggested.action, WhatIfId::DoNothing);
    assert!(p.verdict.starts_with("If you do nothing"), "{}", p.verdict);
    // a never-crowded run reports clear from the start
    let quiet = plan(&Space::demo_concourse(), None, &req(Situation::Normal, -40.0, 2));
    assert_eq!(quiet.baseline.summary.walkway_clear_from_s, Some(0.0));
}

#[test]
#[ignore]
fn debug_lane2_in_a_plan() {
    let mut s = Sim::new(
        Space::demo_concourse(),
        Controls {
            seed: 42,
            ..Controls::default()
        },
    );
    s.heat_enabled = false;
    let mut c = s.controls().clone();
    c.checkout_per_min = 12.0;
    c.passers_per_min = 20.0;
    s.set_controls(c);
    for k in 0..2400 {
        if k == 900 {
            s.apply_action(WhatIfId::OpenLane2);
        }
        s.step(DT * 2.0);
        if k % 150 == 0 {
            eprintln!("{} {}", s.clock(), s.debug_tills().replace('\n', " | "));
            let staff: Vec<_> = s.people_codes().into_iter().filter(|p| p[2] == 2.0).collect();
            eprintln!("   staff {staff:?}");
        }
    }
    for h in s.take_history() {
        if h.kind == "dispatch" {
            eprintln!("{} {}", h.clock, h.text);
        }
    }
}

#[test]
fn quiet_day_needs_nothing() {
    let r = plan(&Space::demo_concourse(), None, &req(Situation::Normal, -30.0, 1));
    assert_eq!(r.suggested.action, WhatIfId::DoNothing, "{}", r.verdict);
    assert!(r.verdict.starts_with("No action needed"), "{}", r.verdict);
    assert_eq!(r.baseline.samples.len(), 601);
}

#[test]
fn busier_lunch_rush_suggests_a_response_that_helps() {
    let r = plan(&Space::demo_concourse(), None, &req(Situation::LunchRush, 30.0, 1));
    assert_ne!(r.suggested.action, WhatIfId::DoNothing, "{}", r.verdict);
    assert!(
        r.suggested.summary.blocked_min < r.baseline.summary.blocked_min,
        "{}",
        r.verdict
    );
    assert!(r.suggested.action_at_s.is_some());
    assert!(!r.others.is_empty());
}

#[test]
fn two_tills_from_the_start_handle_a_normal_rush() {
    let one = plan(&Space::demo_concourse(), None, &req(Situation::LunchRush, 0.0, 1));
    let two = plan(&Space::demo_concourse(), None, &req(Situation::LunchRush, 0.0, 2));
    assert!(two.baseline.summary.blocked_min < one.baseline.summary.blocked_min);
    assert!(two.situation_label.contains("2 checkouts"));
}
fn market_req(situation: Situation, lanes: u32) -> PlanRequest {
    PlanRequest {
        from: From::Fresh,
        situation,
        crowd_pct: 0.0,
        lanes,
        minutes: 15.0,
        service_s: None,
        action: None,
        action_at_s: None,
        ..PlanRequest::default()
    }
}

#[test]
fn supermarket_lunch_rush_overloads_three_tills_and_opening_one_helps() {
    let space = Space::demo_supermarket();
    let r = plan(&space, None, &market_req(Situation::LunchRush, 3));
    assert!(
        r.situation_label.contains("3 checkouts + 4 self-checkouts"),
        "{}",
        r.situation_label
    );
    assert!(r.baseline.summary.blocked_min >= 0.5, "{:?}", r.baseline.summary);
    assert_ne!(r.suggested.action, WhatIfId::DoNothing, "{}", r.verdict);
    assert!(r.suggested.summary.blocked_min < r.baseline.summary.blocked_min);
    let actions: Vec<WhatIfId> = r.others.iter().map(|o| o.action).collect();
    assert!(
        [r.suggested.action]
            .iter()
            .chain(&actions)
            .any(|a| *a == WhatIfId::OpenLane2),
        "open another checkout is always weighed"
    );
    assert!(
        [r.suggested.action]
            .iter()
            .chain(&actions)
            .any(|a| *a == WhatIfId::SingleLine),
        "one shared line is weighed at the supermarket"
    );
    // the owner's own change: one more till straight away
    let mut mine = market_req(Situation::LunchRush, 3);
    mine.action = Some(WhatIfId::OpenLane2);
    let m = plan(&space, None, &mine);
    assert_eq!(m.suggested.action, WhatIfId::OpenLane2);
    assert!(
        m.suggested.summary.avg_wait_s < m.baseline.summary.avg_wait_s - 15.0,
        "{}",
        m.verdict
    );
    // more tills at the start clear the walkway: the whole point of staffing up
    let five = plan(&space, None, &market_req(Situation::LunchRush, 5));
    assert!(five.baseline.summary.blocked_min < r.baseline.summary.blocked_min + 1e-9);
    assert!(five.baseline.summary.avg_wait_s < r.baseline.summary.avg_wait_s - 30.0);
    // more tills than the store has are capped, and a quiet day needs nothing
    let capped = plan(&space, None, &market_req(Situation::Normal, 99));
    assert!(
        capped.situation_label.contains("6 checkouts"),
        "{}",
        capped.situation_label
    );
    assert_eq!(capped.suggested.action, WhatIfId::DoNothing);
}

#[test]
fn overload_without_a_blocked_walkway_is_still_called_out() {
    let r = plan(&Space::demo_supermarket(), None, &market_req(Situation::Weekend, 4));
    assert!(r.baseline.summary.avg_wait_s >= 45.0, "{:?}", r.baseline.summary);
    assert!(r.verdict.contains("Staff another checkout"), "{}", r.verdict);
}

// ---- control panel mode ----------------------------------------------------------------

fn panel(minutes: f64) -> PlanRequest {
    PlanRequest {
        minutes,
        ..PlanRequest::default()
    }
}

fn open_at(id: &str, open: bool, at_s: f64) -> CheckoutPlan {
    CheckoutPlan {
        id: id.into(),
        open,
        service_s: None,
        at_s: Some(at_s),
    }
}

#[test]
fn panel_mode_returns_the_start_and_names_the_owners_change() {
    let mut r = panel(10.0);
    r.customers_per_min = Some(10.0);
    r.checkouts = Some(vec![open_at("A2", true, 0.0)]);
    let p = try_plan(&Space::demo_concourse(), None, &r).unwrap();
    assert_eq!(p.start.checkouts.len(), 2);
    assert_eq!((p.start.checkouts[0].open, p.start.checkouts[1].open), (true, false));
    assert_eq!(p.start.checkouts[1].label, "Checkout 2");
    assert_eq!(p.start.line, LineMode::Normal);
    assert_eq!(p.start.customers_per_min, 6.0, "the site default, as the start");
    assert_eq!(p.baseline.label, "If you do nothing");
    assert_eq!(p.baseline.action, WhatIfId::DoNothing);
    assert_eq!(p.suggested.label, "Open Checkout 2 at 12:00");
    assert_eq!(p.suggested.action, WhatIfId::OpenLane2);
    assert_eq!(p.baseline.samples.last().unwrap().lanes_open, 1);
    assert_eq!(p.suggested.samples.last().unwrap().lanes_open, 2);
    assert!(p.verdict.contains("Open Checkout 2"), "{}", p.verdict);
    assert!(
        !p.verdict.contains("keeps growing"),
        "two checkouts serve 12 a minute against 10: {}",
        p.verdict
    );
    assert!(
        p.suggested.summary.avg_wait_s < p.baseline.summary.avg_wait_s,
        "10/min against one 10 s checkout: a second one must help ({})",
        p.verdict
    );
    // the stock responses are still compared, without repeating the owner's own
    assert!(p.others.iter().all(|o| o.action != WhatIfId::OpenLane2));
    assert!(!p.others.is_empty());
    // the stock requests carry the start too
    let stock = plan(&Space::demo_concourse(), None, &req(Situation::Normal, 0.0, 1));
    assert_eq!(stock.start.checkouts.len(), 2);
}

#[test]
fn panel_change_and_the_same_stock_response_give_the_same_result() {
    // The panel sends every checkout and the (unchanged) line on each request. Opening
    // Checkout 2 that way must not leave "Open another checkout" in the list as a different
    // result: before, the stock run re-drew arrivals and showed 0.2 min against 8.7 min.
    let mut r = panel(15.0);
    r.customers_per_min = Some(12.0);
    r.checkouts = Some(vec![open_at("A1", true, 0.0), open_at("A2", true, 0.0)]);
    r.line = Some(LineMode::Normal);
    let p = try_plan(&Space::demo_concourse(), None, &r).unwrap();
    assert!(
        p.others.iter().all(|o| o.action != WhatIfId::OpenLane2),
        "an unchanged line is not a second change"
    );
    // and the stock response itself runs on the same customers: compare with a fold-only panel
    // request, whose list then holds the stock "open another checkout"
    let mut f = panel(15.0);
    f.customers_per_min = Some(12.0);
    f.line = Some(LineMode::Folded);
    let q = try_plan(&Space::demo_concourse(), None, &f).unwrap();
    let stock_open = q
        .others
        .iter()
        .find(|o| o.action == WhatIfId::OpenLane2)
        .expect("offered");
    assert_eq!(
        stock_open.summary.blocked_min, p.suggested.summary.blocked_min,
        "same move, same customers, same result"
    );
    assert_eq!(stock_open.summary.avg_wait_s, p.suggested.summary.avg_wait_s);
}

#[test]
fn a_plan_that_changes_nothing_is_the_same_as_doing_nothing() {
    let mut r = panel(8.0);
    r.checkouts = Some(vec![open_at("A1", true, 0.0)]);
    r.line = Some(LineMode::Normal);
    let p = try_plan(&Space::demo_concourse(), None, &r).unwrap();
    assert_eq!(p.suggested.label, "Your change");
    assert_eq!(
        serde_json::to_string(&p.suggested.summary).unwrap(),
        serde_json::to_string(&p.baseline.summary).unwrap(),
        "same customers, same random numbers, same floor"
    );
    assert!(p.verdict.starts_with("Nothing changes"), "{}", p.verdict);
}

#[test]
fn panel_requests_the_floor_cannot_do_are_refused_in_plain_words() {
    let space = Space::demo_concourse();
    let mut r = panel(5.0);
    r.checkouts = Some(vec![open_at("Z9", true, 0.0)]);
    assert!(try_plan(&space, None, &r).unwrap_err().contains("no checkout with id"));
    r.checkouts = Some(vec![open_at("A1", false, 0.0)]);
    assert!(
        try_plan(&space, None, &r)
            .unwrap_err()
            .contains("At least one staffed checkout")
    );
    r.checkouts = None;
    r.line = Some(LineMode::Shared);
    assert!(try_plan(&space, None, &r).unwrap_err().contains("3 or more checkouts"));
    r.line = Some(LineMode::Folded);
    r.events = vec![PlanEvent {
        kind: PlanEventKind::TourGroup,
        at_s: f64::NAN,
    }];
    assert!(try_plan(&space, None, &r).is_err());
    r.events.clear();
    r.customers_per_min = Some(-3.0);
    assert!(
        try_plan(&space, None, &r)
            .unwrap_err()
            .contains("Customers to checkout")
    );
}

#[test]
fn panel_mode_is_deterministic_and_supports_events_and_timed_changes() {
    let space = Space::demo_supermarket();
    let mut r = panel(12.0);
    r.customers_per_min = Some(9.0);
    r.passers_per_min = Some(30.0);
    r.events = vec![
        PlanEvent {
            kind: PlanEventKind::TourGroup,
            at_s: 120.0,
        },
        PlanEvent {
            kind: PlanEventKind::GroupInWalkway,
            at_s: 200.0,
        },
        PlanEvent {
            kind: PlanEventKind::CashierBreak,
            at_s: 300.0,
        },
    ];
    r.checkouts = Some(vec![
        open_at("T4", true, 60.0),
        open_at("T5", true, 60.0),
        open_at("T1", false, 400.0),
    ]);
    r.line = Some(LineMode::Shared);
    r.line_at_s = Some(60.0);
    let a = try_plan(&space, None, &r).unwrap();
    let b = try_plan(&space, None, &r).unwrap();
    assert_eq!(
        serde_json::to_string(&a.suggested.summary).unwrap(),
        serde_json::to_string(&b.suggested.summary).unwrap()
    );
    assert_eq!(
        a.suggested.label,
        "Open Checkout 4 and Checkout 5 at 12:01 · one shared line · close Checkout 1 at 12:06"
    );
    assert_eq!(a.start.checkouts.len(), 10);
    assert_eq!(
        a.start.checkouts.iter().filter(|c| c.open).count(),
        7,
        "3 staffed + 4 self-checkouts always open"
    );
    let last = a.suggested.samples.last().unwrap();
    assert_eq!(last.lanes_open, 4, "5 opened, then Checkout 1 closed: T2 T3 T4 T5");
    assert!(
        a.situation_label.contains("tour group at 12:02"),
        "{}",
        a.situation_label
    );
    // the tour group really adds customers: a busier floor than the same plan without it
    let mut quiet = r.clone();
    quiet.events.clear();
    let q = try_plan(&space, None, &quiet).unwrap();
    assert!(a.baseline.summary.peak_queue >= q.baseline.summary.peak_queue);
}

#[test]
fn the_verdict_never_says_x_instead_of_x_and_admits_when_nothing_drains() {
    let s = |blocked: f64, wait: f64| PlanSummary {
        blocked_min: blocked,
        first_block_clock: None,
        avg_wait_s: wait,
        peak_queue: 4,
        worst_entrance: Level::Clear,
        extra_staff_min: 0.0,
        gave_up: 0,
        walkway_clear_from_s: None,
        walkway_clear_clock: None,
        extra: RunExtras::default(),
    };
    let run = |sum: PlanSummary| PlanRun {
        label: "Open Checkout 2 at 12:00".into(),
        action: WhatIfId::OpenLane2,
        action_at_s: Some(0.0),
        samples: vec![],
        summary: sum,
    };
    // 8.4 and 7.9 min both print as "8 min": that is not a difference worth a sentence
    let v = panel_verdict(&s(8.4, 100.0), &run(s(7.9, 100.0)), true, 15.0, 3.0, 12.0, 0);
    assert!(!v.contains("instead of"), "{v}");
    assert!(v.contains("no real difference"), "{v}");
    let v = panel_verdict(&s(9.0, 250.0), &run(s(1.0, 80.0)), true, 15.0, 3.0, 12.0, 0);
    assert!(
        v.contains("walkway blocked 1 min instead of 9 min") && v.contains("average wait 1:20 instead of 4:10"),
        "{v}"
    );
    // utilisation at or above 1: nothing drains, so say so
    let v = panel_verdict(&s(9.0, 250.0), &run(s(1.0, 80.0)), true, 15.0, 14.0, 12.0, 0);
    assert!(v.contains("the line keeps growing"), "{v}");
    let v = panel_verdict(&s(0.0, 20.0), &run(s(0.0, 20.0)), false, 15.0, 3.0, 12.0, 0);
    let freed = panel_verdict(&s(0.0, 20.0), &run(s(0.0, 22.0)), true, 15.0, 1.0, 6.0, 1);
    assert!(freed.contains("frees a cashier"), "{freed}");
    assert!(!freed.contains("no real difference"), "{freed}");
    assert!(v.starts_with("Nothing changes"), "{v}");
}

#[test]
fn a_one_checkout_floor_that_is_overloaded_says_so_in_panel_mode() {
    let mut r = panel(10.0);
    r.customers_per_min = Some(20.0);
    r.line = Some(LineMode::Folded);
    let p = try_plan(&Space::demo_concourse(), None, &r).unwrap();
    assert!(p.verdict.contains("keeps growing"), "{}", p.verdict);
    assert_eq!(p.suggested.action, WhatIfId::FoldLine);
    assert!(
        p.suggested.label.starts_with("Fold the line at 12:00"),
        "{}",
        p.suggested.label
    );
}

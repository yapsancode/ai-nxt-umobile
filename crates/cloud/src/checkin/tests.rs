//! The check-in rules with injected clocks (no sleeping, no database).

use super::*;

fn clock() -> Stamp {
    Stamp::now()
}

fn view(in_line: u32, hold_at: u32) -> View {
    View {
        in_line,
        hold_at,
        lanes_open: 2,
        secs_per_customer: 10.0,
        ..View::default()
    }
}

fn guest() -> Request {
    Request::default()
}

fn auto(in_line: u32, hold_at: u32) -> Checkin {
    let mut c = Checkin::new(0, clock().unix);
    c.set_mode(Mode::Auto);
    c.refresh(view(in_line, hold_at));
    c
}

fn status(c: &Checkin, t: &str) -> String {
    c.ticket_json(t).unwrap()["status"].as_str().unwrap().to_string()
}

#[test]
fn with_the_barrier_off_a_new_ticket_is_called_at_once() {
    let mut c = Checkin::new(0, clock().unix);
    let t = c.check_in(clock(), guest()).unwrap();
    assert_eq!(status(&c, &t), "called");
}

#[test]
fn closed_calls_nobody_and_open_calls_in_turn_like_auto() {
    let mut c = Checkin::new(0, clock().unix);
    c.set_mode(Mode::Closed);
    c.refresh(view(0, 5));
    let t = c.check_in(clock(), guest()).unwrap();
    assert_eq!(status(&c, &t), "waiting");
    c.set_mode(Mode::Open);
    c.tick(clock());
    assert_eq!(status(&c, &t), "called");
}

#[test]
fn auto_holds_a_ticket_while_the_line_is_full_then_calls_the_oldest_first() {
    let now = clock();
    let mut c = auto(5, 5);
    let a = c.check_in(now, guest()).unwrap();
    let b = c.check_in(now, guest()).unwrap();
    assert_eq!(
        (status(&c, &a).as_str(), status(&c, &b).as_str()),
        ("waiting", "waiting")
    );
    assert_eq!(c.ticket_json(&b).unwrap()["ahead"], 1);
    // the line drops to 4 of 5: exactly one place
    c.refresh(view(4, 5));
    c.tick(now);
    assert_eq!(
        (status(&c, &a).as_str(), status(&c, &b).as_str()),
        ("called", "waiting")
    );
    // nothing more while that place is reserved
    c.tick(now);
    assert_eq!(status(&c, &b), "waiting");
    assert_eq!(c.state(), "open");
}

#[test]
fn called_plus_in_line_never_exceeds_the_hold() {
    let now = clock();
    let mut c = auto(1, 4);
    for _ in 0..20 {
        c.check_in(now, guest()).unwrap();
        assert!(c.view.in_line as usize + c.called() <= 4);
    }
    assert_eq!(c.called(), 3);
    assert_eq!(c.waiting(), 17);
}

#[test]
fn enter_works_only_when_called_and_counts_one_more_in_line() {
    let now = clock();
    let mut c = auto(5, 5);
    let t = c.check_in(now, guest()).unwrap();
    assert_eq!(c.enter(&t, now), Err(Fail::NotYourTurn));
    c.refresh(view(4, 5));
    c.tick(now);
    c.enter(&t, now.plus_s(30)).unwrap();
    assert_eq!(status(&c, &t), "entered");
    assert_eq!(c.view.in_line, 5);
    assert_eq!(c.ticket_json(&t).unwrap()["entered_at"].as_str().unwrap().len(), 20);
    assert!(c.supervisor_json(now.plus_s(31))["pulse_until"].is_string());
    assert!(
        c.supervisor_json(now.plus_s(30 + PULSE_S + 1))
            .get("pulse_until")
            .is_none()
    );
    assert_eq!(c.enter(&t, now), Err(Fail::NotYourTurn), "only once");
    assert_eq!(c.enter("nope", now), Err(Fail::Unknown));
}

#[test]
fn a_called_ticket_expires_after_its_window_and_the_next_is_called() {
    let now = clock();
    let mut c = auto(4, 5);
    let a = c.check_in(now, guest()).unwrap();
    let b = c.check_in(now, guest()).unwrap();
    assert_eq!(
        (status(&c, &a).as_str(), status(&c, &b).as_str()),
        ("called", "waiting")
    );
    c.tick(now.plus_s(CALL_WINDOW_S - 1));
    assert_eq!(status(&c, &a), "called");
    c.tick(now.plus_s(CALL_WINDOW_S));
    assert_eq!(
        (status(&c, &a).as_str(), status(&c, &b).as_str()),
        ("expired", "called")
    );
    assert_eq!(c.enter(&a, now.plus_s(CALL_WINDOW_S)), Err(Fail::NotYourTurn));
}

#[test]
fn entering_after_the_window_is_refused_even_before_the_next_tick() {
    let now = clock();
    let mut c = auto(0, 5);
    let a = c.check_in(now, guest()).unwrap();
    assert_eq!(c.enter(&a, now.plus_s(CALL_WINDOW_S + 1)), Err(Fail::NotYourTurn));
    assert_eq!(status(&c, &a), "expired");
}

#[test]
fn leaving_frees_the_place_for_the_next_ticket() {
    let now = clock();
    let mut c = auto(4, 5);
    let a = c.check_in(now, guest()).unwrap();
    let b = c.check_in(now, guest()).unwrap();
    c.leave(&a, now).unwrap();
    assert_eq!((status(&c, &a).as_str(), status(&c, &b).as_str()), ("left", "called"));
    assert_eq!(c.leave("nope", now), Err(Fail::Unknown));
    assert!(c.ticket_json("nope").is_none());
}

#[test]
fn numbers_count_up_per_day_and_the_wait_estimate_uses_the_live_floor() {
    let now = clock();
    let mut c = auto(6, 6);
    let a = c.check_in(now, guest()).unwrap();
    let b = c.check_in(now, guest()).unwrap();
    assert_eq!(c.ticket_json(&a).unwrap()["number"], "A-001");
    let tb = c.ticket_json(&b).unwrap();
    assert_eq!(tb["number"], "A-002");
    // (1 ahead + 6 in line) x 10 s / 2 lanes
    assert_eq!(tb["est_wait_s"], 35);
    assert_eq!(c.info_json()["simulated"], true);
}

#[test]
fn members_join_return_and_can_be_forgotten_and_names_are_cleaned() {
    let now = clock();
    let mut c = Checkin::new(0, now.unix);
    let t = c
        .check_in(
            now,
            Request {
                join: Some(Some("  Aina\u{7}  Binti Abdullah Rahman Long ".into())),
                ..Request::default()
            },
        )
        .unwrap();
    let j = c.ticket_json(&t).unwrap();
    let id = j["member"]["id"].as_str().unwrap().to_string();
    assert_eq!(j["member"]["visits"], 1);
    let name = j["member"]["name"].as_str().unwrap();
    assert_eq!(name.chars().count(), 24);
    assert!(name.starts_with("Aina") && !name.contains('\u{7}'));
    let later = now.plus_s(60);
    let t2 = c
        .check_in(
            later,
            Request {
                member_id: Some(id.clone()),
                ..Request::default()
            },
        )
        .unwrap();
    assert_eq!(c.ticket_json(&t2).unwrap()["member"]["visits"], 2);
    let s = c.supervisor_json(later);
    assert_eq!(
        (s["today"]["members"].clone(), s["today"]["returning"].clone()),
        (json!(1), json!(1))
    );
    // an unknown id is a guest, no error and no member
    let t3 = c
        .check_in(
            later,
            Request {
                member_id: Some("unknown".into()),
                ..Request::default()
            },
        )
        .unwrap();
    assert!(c.ticket_json(&t3).unwrap().get("member").is_none());
    // an empty name joins without one
    let t4 = c
        .check_in(
            later,
            Request {
                join: Some(Some("   ".into())),
                ..Request::default()
            },
        )
        .unwrap();
    assert!(c.ticket_json(&t4).unwrap()["member"].get("name").is_none());
    c.forget(&id);
    assert_eq!(c.member_visits(&id), None);
    assert!(c.ticket_json(&t2).unwrap().get("member").is_none());
    assert_eq!(c.member_count(), 1);
    assert!(
        c.take_writes()
            .iter()
            .any(|w| matches!(w, Write::Forget(f) if *f == id))
    );
}

#[test]
fn today_counts_by_hour_average_wait_and_terms() {
    let now = clock();
    let mut c = Checkin::new(0, now.unix);
    let a = c
        .check_in(
            now,
            Request {
                terms: Some("v1".into()),
                ..Request::default()
            },
        )
        .unwrap();
    let b = c.check_in(now, guest()).unwrap();
    let _c = c.check_in(now, guest()).unwrap();
    c.enter(&a, now.plus_s(40)).unwrap();
    c.leave(&b, now).unwrap();
    let s = c.supervisor_json(now);
    assert_eq!(s["today"]["checkins"], 3);
    assert_eq!(s["today"]["entered"], 1);
    assert_eq!(s["today"]["left_or_expired"], 1);
    assert_eq!(s["today"]["avg_wait_s"], 40);
    assert_eq!(s["today"]["terms_accepted"], 1);
    assert_eq!(s["stored"], "memory");
    let hour = ((now.unix.rem_euclid(86_400)) / 3600) as usize;
    assert_eq!(s["by_hour"].as_array().unwrap().len(), 24);
    assert_eq!(s["by_hour"][hour]["checkins"], 3);
}

#[test]
fn the_terms_version_is_cleaned_and_a_bad_one_is_dropped() {
    assert_eq!(clean_terms("v1").as_deref(), Some("v1"));
    assert_eq!(clean_terms(" V12abc ").as_deref(), Some("V12abc"));
    for bad in ["", "   ", "version-1", "toolongval", "v 1", "v1;drop"] {
        assert_eq!(clean_terms(bad), None, "{bad}");
    }
}

#[test]
fn at_most_500_tickets_are_active_and_leaving_makes_room() {
    let now = clock();
    let mut c = auto(9, 5);
    let mut first = None;
    for i in 0..MAX_ACTIVE {
        let t = c.check_in(now, guest()).unwrap();
        first.get_or_insert((i, t));
    }
    assert_eq!(c.check_in(now, guest()), Err(Fail::Full));
    c.leave(&first.unwrap().1, now).unwrap();
    assert!(c.check_in(now, guest()).is_ok());
}

#[test]
fn held_sim_counts_what_the_floor_held_since_switch_on_and_survives_a_floor_reset() {
    let mut c = Checkin::new(0, clock().unix);
    c.set_mode(Mode::Auto);
    c.refresh(View {
        gate_held: 3,
        ..view(0, 5)
    });
    assert_eq!(c.supervisor_json(clock())["held_sim"], 3);
    c.refresh(View {
        gate_held: 5,
        ..view(0, 5)
    });
    assert_eq!(c.supervisor_json(clock())["held_sim"], 5);
    // the floor was reset: its counter starts again
    c.refresh(View {
        gate_held: 2,
        ..view(0, 5)
    });
    assert_eq!(c.supervisor_json(clock())["held_sim"], 7);
    c.set_mode(Mode::Off);
    c.set_mode(Mode::Auto);
    assert_eq!(c.supervisor_json(clock())["held_sim"], 0);
}

#[test]
fn a_new_day_expires_open_tickets_and_restarts_the_numbers() {
    let now = clock();
    let mut c = auto(9, 5);
    let t = c.check_in(now, guest()).unwrap();
    c.tick(now.plus_s(86_400 * 2));
    assert_eq!(status(&c, &t), "expired");
    let t2 = c.check_in(now.plus_s(86_400 * 2), guest()).unwrap();
    assert_eq!(c.ticket_json(&t2).unwrap()["number"], "A-001");
}

#[test]
fn the_supervisor_view_shows_short_ids_and_no_tokens() {
    let now = clock();
    let mut c = Checkin::new(0, now.unix);
    let t = c
        .check_in(
            now,
            Request {
                join: Some(Some("Aina".into())),
                ..Request::default()
            },
        )
        .unwrap();
    c.check_in(now.plus_s(5), guest()).unwrap();
    let id = c.ticket_json(&t).unwrap()["member"]["id"].as_str().unwrap().to_string();
    let r = c.records_json(50).to_string();
    assert!(!r.contains(&t) && !r.contains(&id));
    assert!(r.contains(&format!("{}\u{2026}", &id[..6])));
    let v = c.records_json(1);
    assert_eq!(v["checkins"].as_array().unwrap().len(), 1);
    assert_eq!(v["checkins"][0]["number"], "A-002");
    assert_eq!(v["totals"], json!({ "members": 1, "checkins": 2 }));
}

#[test]
fn iso_times_round_trip() {
    for u in [0, 1_796_864_400, 1_800_000_123, 4_102_444_800] {
        assert_eq!(parse_iso(&iso_at(u)), Some(u));
    }
    assert_eq!(parse_iso("nope"), None);
}

#[test]
fn insights_zero_fill_days_and_count_returning_and_kept() {
    let now = clock();
    let mut c = auto(5, 5);
    // a guest who had to wait for the barrier, then entered: kept
    let a = c.check_in(now, guest()).unwrap();
    c.refresh(view(4, 5));
    c.tick(now.plus_s(20));
    c.enter(&a, now.plus_s(30)).unwrap();
    // a member joins and walks straight in (not held), then comes back
    c.refresh(view(0, 5));
    let m = c
        .check_in(
            now.plus_s(60),
            Request {
                join: Some(Some("Aina".into())),
                ..Request::default()
            },
        )
        .unwrap();
    c.enter(&m, now.plus_s(61)).unwrap();
    let id = c.ticket_json(&m).unwrap()["member"]["id"].as_str().unwrap().to_string();
    let r = c
        .check_in(
            now.plus_s(120),
            Request {
                member_id: Some(id),
                ..Request::default()
            },
        )
        .unwrap();
    c.leave(&r, now.plus_s(121)).unwrap();
    c.scan();
    c.scan();
    let v = c.insights_json(3);
    assert_eq!(v["days"].as_array().unwrap().len(), 3);
    let today = &v["days"][2];
    assert_eq!(v["days"][0]["checkins"], 0, "zero-filled");
    assert_eq!(v["days"][1]["scans"], 0);
    assert_eq!(today["scans"], 2);
    assert_eq!(today["checkins"], 3);
    assert_eq!(today["entered"], 2);
    assert_eq!(today["new_members"], 1);
    assert_eq!(today["returning"], 1);
    assert_eq!(v["totals"]["left_or_expired"], 1);
    assert_eq!(v["kept"], 1);
    assert_eq!(v["members"], json!({"total": 1, "returning": 1, "avg_visits": 2.0}));
    let hour = (now.unix.rem_euclid(86_400) / 3600) as u64;
    assert!(v["busiest_hour"].is_u64() && v["by_hour"].as_array().unwrap().len() == 24);
    let _ = hour;
    assert_eq!(v["avg_wait_s"], 16, "mean of 30 s and 1 s, rounded");
    assert_eq!(c.insights_json(1)["days"].as_array().unwrap().len(), 1);
    assert_eq!(Checkin::new(0, now.unix).insights_json(14)["busiest_hour"], Value::Null);
    // changed scan counts are queued as absolute values
    c.tick(now.plus_s(130));
    assert!(
        c.take_writes()
            .iter()
            .any(|w| matches!(w, Write::Scans { scans: 2, .. }))
    );
}

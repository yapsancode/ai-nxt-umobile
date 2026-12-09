//! Rule tests with a fake floor: no clock, network or bot.

use super::*;
use crate::state::Frame;
use proto::{AlertLevel, Los, RecordStatus, WhatIfId};
use sim::Controls;
use space::Space;
use std::time::Duration;

fn floor() -> (Sim, Frame, FloorAlerts) {
    let sim = Sim::new(Space::demo_concourse(), Controls::default());
    let frame = Frame::from_sim(&sim, vec![]);
    (sim, frame, FloorAlerts::default())
}

fn received(alerts: &mut FloorAlerts, sim: &Sim, f: &mut Frame, t: u32) -> Vec<String> {
    f.t = f64::from(t);
    f.clock = sim::clock_of(f.t);
    alerts
        .observe(Some(f), sim, Instant::now())
        .into_iter()
        .map(|n| n.fallback())
        .collect()
}

#[test]
fn forecast_once_per_risk_episode_and_only_from_fresh_counts() {
    let (sim, mut f, mut alerts) = floor();
    f.forecast.spill_in_s = Some(180.0);
    assert!(received(&mut alerts, &sim, &mut f, 1).is_empty());
    f.forecast.spill_in_s = Some(179.0);
    f.records[0].status = RecordStatus::Uncertain;
    assert!(received(&mut alerts, &sim, &mut f, 2).is_empty());
    f.records[0].status = RecordStatus::Ok;
    let first = received(&mut alerts, &sim, &mut f, 3);
    assert_eq!(first.len(), 1);
    assert!(first[0].contains("about 3 minutes") && first[0].contains("walkway and entrance are clear for now"));
    f.forecast.spill_in_s = None;
    assert!(received(&mut alerts, &sim, &mut f, 4).is_empty());
    f.forecast.spill_in_s = Some(0.0);
    assert!(received(&mut alerts, &sim, &mut f, 5).is_empty());
    f.forecast.spill_in_s = None;
    for t in 6..=16 {
        assert!(received(&mut alerts, &sim, &mut f, t).is_empty());
    }
    f.forecast.spill_in_s = Some(0.0);
    let second = received(&mut alerts, &sim, &mut f, 17);
    assert_eq!(second.len(), 1);
    assert!(second[0].contains("at the edge") && !second[0].contains("clear for now"));
}

#[test]
fn blockage_can_shift_to_entrance_and_only_fresh_clear_zones_end_the_incident() {
    let (sim, mut f, mut alerts) = floor();
    f.alert.level = AlertLevel::Review;
    f.passage.los = Los::D;
    assert!(received(&mut alerts, &sim, &mut f, 1).is_empty());
    f.alert.level = AlertLevel::Alert;
    f.alert.overlap_s = 12.0;
    f.passage.los = Los::B;
    f.forecast.spill_in_s = Some(0.0);
    let first = received(&mut alerts, &sim, &mut f, 2);
    assert_eq!(first.len(), 1);
    assert!(first[0].contains("queue is blocking the walkway") && first[0].contains("12 seconds"));
    f.alert.level = AlertLevel::Critical;
    assert!(received(&mut alerts, &sim, &mut f, 3).is_empty());
    f.alert.level = AlertLevel::Ok;
    f.alert.overlap_s = 0.0;
    f.forecast.spill_in_s = None;
    f.entrance.los = Los::D;
    f.records[0].status = RecordStatus::Unknown;
    f.records[0].waiting_est = None;
    let next = received(&mut alerts, &sim, &mut f, 4);
    assert_eq!(next.len(), 2);
    assert!(next[0].contains("The entrance is crowded"));
    assert!(next[1].contains("Please check the floor in person") && !next[1].contains("Nobody is waiting"));
    f.entrance.los = Los::C;
    assert!(received(&mut alerts, &sim, &mut f, 25).is_empty());
    f.records[0].status = RecordStatus::Ok;
    f.records[0].waiting_est = Some(0);
    assert!(received(&mut alerts, &sim, &mut f, 26).is_empty());
    // A replayed Wi-Fi frame cannot change the incident.
    f.alert.level = AlertLevel::Alert;
    assert!(received(&mut alerts, &sim, &mut f, 15).is_empty());
    f.alert.level = AlertLevel::Watch;
    for t in 27..36 {
        assert!(received(&mut alerts, &sim, &mut f, t).is_empty());
    }
    let clear = received(&mut alerts, &sim, &mut f, 36);
    assert_eq!(clear.len(), 1);
    assert!(clear[0].contains("walkway and entrance have both been clear for at least 10 seconds"));
    assert!(received(&mut alerts, &sim, &mut f, 37).is_empty());
    f.entrance.los = Los::E;
    assert!(received(&mut alerts, &sim, &mut f, 38)[0].contains("The entrance is crowded"));
}

#[test]
fn link_loss_requests_one_floor_check_and_brief_delays_are_silent() {
    let (sim, mut f, mut alerts) = floor();
    let start = Instant::now();
    f.link.frame_age_s = 3.0; // Routine crowded Wi-Fi.
    assert!(alerts.observe(Some(&f), &sim, start).is_empty());
    for t in [1, 5, 11] {
        assert!(alerts.observe(None, &sim, start + Duration::from_secs(t)).is_empty());
    }
    let check = alerts.observe(None, &sim, start + Duration::from_secs(12));
    assert_eq!(check.len(), 1);
    assert!(check[0].fallback().contains("15 seconds") && check[0].fallback().contains("simulated connection"));
    assert!(alerts.observe(None, &sim, start + Duration::from_secs(30)).is_empty());
    for t in 31..=41 {
        f.t = t as f64;
        assert!(
            alerts
                .observe(Some(&f), &sim, start + Duration::from_secs(t))
                .is_empty()
        );
    }
    f.t += 1.0;
    f.link.frame_age_s = STALE_S;
    f.forecast.spill_in_s = Some(5.0);
    f.entrance.los = Los::E;
    let stale = alerts.observe(Some(&f), &sim, start + Duration::from_secs(42));
    assert_eq!(stale.len(), 1);
    assert!(
        stale[0].fallback().contains("Please check the floor in person") && stale[0].fallback().contains("Entrance")
    );
}

#[test]
fn camera_outage_continues_aging_through_dropped_frames_and_can_spread_to_entrance() {
    let (sim, mut f, mut alerts) = floor();
    let start = Instant::now();
    for r in &mut f.records[..2] {
        r.status = RecordStatus::Uncertain;
        r.last_obs_age_s = 14.0;
    }
    assert!(alerts.observe(Some(&f), &sim, start).is_empty());
    let partial = alerts.observe(None, &sim, start + Duration::from_secs(1));
    assert_eq!(partial.len(), 1);
    assert!(partial[0].fallback().contains("15 seconds") && !partial[0].fallback().contains("Entrance"));
    let whole = alerts.observe(None, &sim, start + Duration::from_secs(15));
    assert_eq!(whole.len(), 1);
    assert!(whole[0].fallback().contains("Entrance"));
    assert!(alerts.observe(None, &sim, start + Duration::from_secs(16)).is_empty());
}

#[test]
fn an_observation_gap_interrupts_clearance_and_entrance_recovery_allows_a_new_forecast() {
    let (sim, mut f, mut alerts) = floor();
    let start = Instant::now();
    f.entrance.los = Los::D;
    assert_eq!(alerts.observe(Some(&f), &sim, start).len(), 1);
    f.entrance.los = Los::A;
    f.t = 1.0;
    assert!(
        alerts
            .observe(Some(&f), &sim, start + Duration::from_secs(1))
            .is_empty()
    );
    assert!(alerts.observe(None, &sim, start + Duration::from_secs(12)).is_empty());
    for t in 13..23 {
        f.t = t as f64;
        assert!(
            alerts
                .observe(Some(&f), &sim, start + Duration::from_secs(t))
                .is_empty()
        );
    }
    f.t = 23.0;
    let clear = alerts.observe(Some(&f), &sim, start + Duration::from_secs(23));
    assert!(matches!(
        clear.as_slice(),
        [FloorNotice {
            kind: NoticeKind::Clear,
            ..
        }]
    ));
    f.t += 1.0;
    f.forecast.spill_in_s = Some(60.0);
    let forecast = alerts.observe(Some(&f), &sim, start + Duration::from_secs(24));
    assert!(matches!(
        forecast.as_slice(),
        [FloorNotice {
            kind: NoticeKind::Forecast,
            ..
        }]
    ));
}

#[test]
fn fast_playback_uses_actual_scenario_lag_on_wifi() {
    let (mut sim, mut f, mut alerts) = floor();
    let action = WhatIfId::OpenLane2;
    let now = Instant::now();
    assert!(alerts.queue_brief(action, sim.t(), now).is_err());
    f.records[0].waiting_est = Some(7);
    alerts.observe(Some(&f), &sim, now);
    assert_eq!(alerts.queue_brief(action, sim.t(), now).unwrap().waiting, 7);
    assert!(
        alerts
            .queue_brief(action, sim.t(), now + Duration::from_secs(16))
            .is_err()
    );
    for _ in 0..500 {
        sim.step(sim::DT);
    }
    f.link.frame_age_s = 3.0;
    f.forecast.spill_in_s = Some(15.0);
    let notices = alerts.observe(Some(&f), &sim, now);
    assert!(matches!(
        notices.as_slice(),
        [FloorNotice {
            kind: NoticeKind::Check,
            ..
        }]
    ));
    assert!(notices[0].fallback().contains("50 s") && notices[0].fallback().contains(&sim.clock()));
    assert!(alerts.queue_brief(action, sim.t(), now).is_err());
}

#[test]
fn pending_notices_coalesce_and_cannot_cross_a_reset_or_site_switch() {
    use crate::state::Inner;
    let mut floor = Inner::new(Space::demo_concourse());
    let mut f = floor.frame();
    f.forecast.spill_in_s = Some(60.0);
    assert!(floor.floor_alerts.update(Some(&f), &floor.sim, Instant::now()));
    let drafting = floor.floor_alerts.next().unwrap();
    f.alert.level = AlertLevel::Alert;
    assert!(floor.floor_alerts.update(Some(&f), &floor.sim, Instant::now()));
    assert!(!floor.floor_alerts.is_next(&drafting));
    let first = floor.floor_alerts.take_next().unwrap();
    assert!(matches!(first.kind, NoticeKind::Passage));
    assert!(floor.floor_alerts.take_next().is_none());
    f.entrance.los = Los::D;
    assert!(floor.floor_alerts.update(Some(&f), &floor.sim, Instant::now()));
    floor.reset();
    assert!(floor.floor_alerts.take_next().is_none());
    assert!(floor.floor_alerts.update(Some(&f), &floor.sim, Instant::now()));
    let old_floor = floor.floor_alerts.next().unwrap();
    floor.set_site(Space::by_id("mall-supermarket").unwrap());
    assert!(!floor.floor_alerts.is_next(&old_floor));
    assert!(floor.floor_alerts.take_next().is_none());
    let mut fresh_site = floor.frame();
    fresh_site.entrance.los = Los::D;
    assert!(floor.floor_alerts.update(Some(&fresh_site), &floor.sim, Instant::now()));
    assert!(
        floor
            .floor_alerts
            .take_next()
            .unwrap()
            .fallback()
            .contains(&floor.sim.space.name)
    );
}

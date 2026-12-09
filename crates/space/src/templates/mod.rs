//! Built-in venue templates: one file per venue, plus the network layouts of the two older sites.
//! Every size, position and rate here is ASSUMED (typical Malaysian venues; the brief gives none).
//! The templates share one convention so the simulator can build their queue lines: the row of
//! counters (or gates, or kiosks) sits against the back wall, the line forms in front of it and,
//! once full, spills out of the entrance into the walkway.

mod clinic;
mod event;
mod kiosk_hall;
mod legacy;
mod restaurant;

pub(crate) use legacy::{concourse_network, supermarket_network};

use crate::{Camera, Fixture, FixtureKind, Opening, OpeningKind, Wall, Zone, ZoneKind};
use proto::Pt;

pub(crate) fn wall(a: Pt, b: Pt) -> Wall {
    Wall { a, b, thickness_m: 0.2 }
}

pub(crate) fn door(a: Pt, b: Pt, label: &str) -> Opening {
    Opening {
        kind: OpeningKind::Door,
        a,
        b,
        label: Some(label.into()),
    }
}

pub(crate) fn fixture(id: &str, kind: FixtureKind, label: &str, poly: Vec<Pt>) -> Fixture {
    Fixture {
        id: id.into(),
        kind,
        label: label.into(),
        poly,
    }
}

pub(crate) fn zone(id: &str, kind: ZoneKind, label: &str, poly: Vec<Pt>) -> Zone {
    Zone {
        id: id.into(),
        kind,
        label: label.into(),
        poly,
    }
}

/// Direction (degrees, 0 = +x, 90 = +y) from `from` to `to`.
pub(crate) fn aim(from: Pt, to: Pt) -> f64 {
    let d = (to[1] - from[1]).atan2(to[0] - from[0]).to_degrees();
    ((d % 360.0 + 360.0) % 360.0 * 10.0).round() / 10.0
}

/// A camera at `pos` looking at `target`.
pub(crate) fn cam(id: &str, pos: Pt, target: Pt, fov_deg: f64, range_m: f64) -> Camera {
    Camera {
        id: id.into(),
        pos,
        dir_deg: aim(pos, target),
        fov_deg,
        range_m,
    }
}

#[cfg(test)]
/// Is `p` inside the camera's view cone (no occlusion)?
pub(crate) fn sees(c: &Camera, p: Pt) -> bool {
    let (dx, dy) = (p[0] - c.pos[0], p[1] - c.pos[1]);
    if dx.hypot(dy) > c.range_m {
        return false;
    }
    let a = dy.atan2(dx).to_degrees();
    let diff = ((a - c.dir_deg) % 360.0 + 540.0) % 360.0 - 180.0;
    diff.abs() <= c.fov_deg / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DeviceKind, Space, ZoneKind, bbox, check, contains};

    fn templates() -> Vec<Space> {
        Space::SITE_IDS.iter().map(|id| Space::by_id(id).unwrap()).collect()
    }

    /// The four venue templates added with the network layouts (the two older sites keep their
    /// original cameras, which do not see the self-checkout queue).
    fn venues() -> Vec<Space> {
        templates().into_iter().skip(2).collect()
    }

    /// Share of 0.5 m sample points of a zone that some camera sees.
    fn seen_share(s: &Space, z: &crate::Zone) -> f64 {
        let (x0, y0, x1, y1) = bbox(&z.poly);
        let (mut n, mut seen) = (0u32, 0u32);
        let mut y = y0 + 0.25;
        while y < y1 {
            let mut x = x0 + 0.25;
            while x < x1 {
                if contains(&z.poly, [x, y]) {
                    n += 1;
                    seen += u32::from(s.cameras.iter().any(|c| sees(c, [x, y])));
                }
                x += 0.5;
            }
            y += 0.5;
        }
        f64::from(seen) / f64::from(n.max(1))
    }

    #[test]
    fn every_template_passes_the_plan_check_and_the_new_ones_have_no_warnings() {
        for s in templates() {
            let c = check(&s);
            assert!(c.ok, "{}: {:?}", s.id, c.errors);
            if Space::SITE_IDS.iter().position(|i| *i == s.id) >= Some(2) {
                assert!(c.warnings.is_empty(), "{}: {:?}", s.id, c.warnings);
            }
            assert!(s.assumed_dimensions, "{} must say its size is assumed", s.id);
            assert!(s.network.is_some(), "{} has a network layout", s.id);
        }
    }

    #[test]
    fn template_ids_and_lane_ids_are_unique() {
        let ids: Vec<String> = templates().into_iter().map(|s| s.id).collect();
        let mut sorted = ids.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), ids.len());
        for s in templates() {
            assert!(s.checkouts().len() >= 2, "{}", s.id);
        }
    }

    #[test]
    fn cameras_see_the_queue_the_entrance_and_the_passage() {
        for s in venues() {
            for z in &s.zones {
                let need = match z.kind {
                    ZoneKind::Queue | ZoneKind::Entry => 0.7,
                    ZoneKind::Passage => 0.5,
                    _ => continue,
                };
                let share = seen_share(&s, z);
                assert!(
                    share >= need,
                    "{} · {}: cameras see {:.0}%",
                    s.id,
                    z.label,
                    share * 100.0
                );
            }
        }
    }

    #[test]
    fn a_camera_device_covers_only_zones_its_camera_really_sees() {
        for s in templates() {
            let net = s.network.as_ref().unwrap();
            for d in net.devices.iter().filter(|d| d.kind == DeviceKind::Camera) {
                let camera = s.cameras.iter().find(|c| c.id == d.id).unwrap_or_else(|| {
                    panic!("{}: camera device {} has no camera of that id", s.id, d.id);
                });
                assert_eq!(camera.pos, d.pos, "{} {}", s.id, d.id);
                assert!(!d.covers.is_empty(), "{} {} covers something", s.id, d.id);
                for zid in &d.covers {
                    let z = s.zone(zid).unwrap();
                    let (x0, y0, x1, y1) = bbox(&z.poly);
                    let mut any = false;
                    let mut y = y0 + 0.25;
                    while y < y1 {
                        let mut x = x0 + 0.25;
                        while x < x1 {
                            any |= contains(&z.poly, [x, y]) && sees(camera, [x, y]);
                            x += 0.5;
                        }
                        y += 0.5;
                    }
                    assert!(any, "{}: {} claims {zid} but does not see it", s.id, d.id);
                }
            }
        }
    }

    #[test]
    fn json_round_trips_with_and_without_a_network() {
        for s in templates() {
            let text = serde_json::to_string(&s).unwrap();
            assert!(text.contains("\"network\""), "{}", s.id);
            let back: Space = serde_json::from_str(&text).unwrap();
            assert_eq!(back.network, s.network, "{}", s.id);
            assert_eq!(back.service_points[0].lanes.len(), s.service_points[0].lanes.len());
            // an older plan has no `network` key at all
            let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
            v.as_object_mut().unwrap().remove("network");
            let old: Space = serde_json::from_value(v).unwrap();
            assert!(old.network.is_none());
            assert!(!serde_json::to_string(&old).unwrap().contains("network"));
        }
    }

    #[test]
    fn venues_use_their_own_nouns_and_hours() {
        let label = |id: &str| -> Vec<String> {
            Space::by_id(id)
                .unwrap()
                .checkouts()
                .into_iter()
                .map(|c| c.label)
                .collect()
        };
        assert_eq!(label("clinic-outpatient"), ["Counter 1", "Counter 2", "Counter 3"]);
        assert_eq!(label("event-entry")[0], "Gate 1");
        assert_eq!(label("event-entry").len(), 6);
        assert_eq!(
            label("restaurant-qsr"),
            ["Till 1", "Till 2", "Till 3", "Kiosk 1", "Kiosk 2"]
        );
        assert_eq!(label("kiosk-hall").len(), 9);
        assert_eq!(Space::by_id("kiosk-hall").unwrap().till_counts(), (2, 7));
        assert_eq!(Space::by_id("event-entry").unwrap().hours.unwrap().open, "12:00");
        assert!(Space::by_id("event-entry").unwrap().is_open_air());
        assert!(!Space::by_id("clinic-outpatient").unwrap().is_open_air());
    }
}

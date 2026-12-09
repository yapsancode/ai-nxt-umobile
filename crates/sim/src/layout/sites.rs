//! Layout constructors: the hand-made pop-up concourse and the generated layouts.

use super::geometry::*;
use super::*;

impl SimLayout {
    /// The layout for a site: hand-made for the concourse, generated for everything else. The plan
    /// must pass `crate::check_space` (the servers only simulate plans that did).
    pub fn for_space(space: &Space) -> SimLayout {
        match SimLayout::try_for_space(space) {
            Ok(l) => l,
            Err(e) => panic!("floor plan {} cannot be simulated: {e}", space.id),
        }
    }

    pub(super) fn concourse(space: &Space) -> SimLayout {
        let zone = |k: ZoneKind| space.first_zone(k).map(|z| z.poly.clone()).unwrap_or_default();
        let sp = space.service_points.first();
        let lanes: Vec<Pt> = sp.map(|s| s.lanes.iter().map(|l| l.pos).collect()).unwrap_or_default();
        let kinds: Vec<LaneKind> = sp.map(|s| s.lanes.iter().map(|l| l.kind).collect()).unwrap_or_default();
        SimLayout {
            site_id: space.id.clone(),
            n_staffed: lanes.len(),
            staff_posts: lanes.iter().map(|p| [p[0], p[1] - 1.8]).collect(),
            lane_ids: sp
                .map(|s| s.lanes.iter().map(|l| l.id.clone()).collect())
                .unwrap_or_default(),
            lane_labels: space.checkouts().into_iter().map(|c| c.label).collect(),
            lane_opts: sp
                .map(|s| s.lanes.iter().map(|l| l.opts.clone()).collect())
                .unwrap_or_default(),
            has_barriers: true,
            lanes,
            kinds,
            staff_home: [19.3, 5.0],
            entrance: [3.5, 13.6],
            entrance_out: [3.5, 13.95],
            exit_out: [3.5, 13.95],
            exit_p_main: 0.7,
            exit_p_west: 0.15,
            browse_exit: [3.5, 13.95],
            west: ([0.15, 10.8], [0.15, 12.2]),
            east: ([19.85, 10.8], [19.85, 12.2]),
            browse: vec![
                [4.3, 4.0],
                [9.0, 4.0],
                [4.3, 7.0],
                [11.0, 7.2],
                [4.6, 9.7],
                [1.4, 4.0],
                [11.8, 3.6],
                [1.4, 8.5],
                [9.0, 1.2],
                [4.3, 1.2],
            ],
            group_spot: [7.0, 11.4],
            gate_x: 9.0,
            passage_axis: 0,
            entrance_axis: 0,
            robust: false,
            passage: zone(ZoneKind::Passage),
            entry: zone(ZoneKind::Entry),
            queue_zone: zone(ZoneKind::Queue),
            store_zone: zone(ZoneKind::Open),
            queue_zone_id: "checkout_a".into(),
            passage_zone_id: "passage".into(),
            entry_zone_id: "entry".into(),
            queue_name: "Checkout A".into(),
            buyers_in_store: false,
            buyer_dwell_s: (4.0, 12.0),
            browse_dwell_s: (20.0, 60.0),
            browse_per_min: 3.0,
            browse_ref_demand: 0.0,
            browse_hop_p: 0.0,
            initial_browsers: 0,
            self_share: 0.0,
            self_factor: 1.0,
            abandon_fixed: Some(14),
            defaults: SiteDefaults {
                checkout_per_min: 6.0,
                passers_per_min: 18.0,
                service_s: 10.0,
                tills: 1,
            },
            presets: [
                PresetSpec {
                    name: "1 Observe flow: 6/min to checkout, one checkout",
                    checkout_per_min: 6.0,
                    passers_per_min: Some(18.0),
                    tills: 1,
                    reset_layout: true,
                },
                PresetSpec {
                    name: "2 Spot a queue: 12/min to checkout, one checkout serving 6/min",
                    checkout_per_min: 12.0,
                    passers_per_min: Some(18.0),
                    tills: 1,
                    reset_layout: true,
                },
                PresetSpec {
                    name: "3 Respond: checkout 2 opens; rush easing to 8/min",
                    checkout_per_min: 8.0,
                    passers_per_min: None,
                    tills: 2,
                    reset_layout: false,
                },
            ],
            demand_scale: 1.0,
            single_line: false,
            generated: None,
        }
    }

    /// The layout for a site, or why this plan cannot be simulated. Plans that pass `check_space`
    /// always succeed; nothing here panics on editor input.
    pub fn try_for_space(space: &Space) -> Result<SimLayout, String> {
        if space.id == "demo-concourse" {
            Ok(SimLayout::concourse(space))
        } else {
            SimLayout::try_generated(space)
        }
    }

    /// Build a layout from the space: slot paths for N lines from each checkout's position toward
    /// the queue area, the overflow routes from the entrance and along the walkway. Lines run along
    /// one axis (perpendicular to the row of checkouts); a plan whose lines run left or right is
    /// built on the transposed plan and turned back, so there is one set of path rules.
    pub(super) fn try_generated(space: &Space) -> Result<SimLayout, String> {
        let checkouts = space.checkouts();
        if !checkouts.iter().any(|c| c.kind.is_staffed()) {
            return Err("the plan needs at least one staffed checkout".into());
        }
        let passage = space
            .first_zone(ZoneKind::Passage)
            .filter(|z| z.poly.len() >= 3)
            .ok_or("the plan needs a walkway")?;
        let queue = space
            .first_zone(ZoneKind::Queue)
            .filter(|z| z.poly.len() >= 3)
            .ok_or("the plan needs a queue area")?;
        if !(space.width_m.is_finite() && space.depth_m.is_finite()) || space.width_m < 4.0 || space.depth_m < 4.0 {
            return Err("the plan is too small".into());
        }
        let _ = (passage, queue);
        let horizontal = line_dir(space)[0] != 0.0;
        let mut layout = if horizontal {
            let mut l = SimLayout::build(&transposed(space))?;
            l.transpose();
            l
        } else {
            SimLayout::build(space)?
        };
        layout.site_id = space.id.clone();
        Ok(layout)
    }
}

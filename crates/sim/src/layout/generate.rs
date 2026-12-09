//! Generating slot paths, spill routes and spawn points from a space's tills, queue zone and gates.

use super::geometry::*;
use super::presets::*;
use super::*;

impl SimLayout {
    /// The layout for a plan whose lines run along y (the checkouts form a row along x).
    pub(super) fn build(space: &Space) -> Result<SimLayout, String> {
        let zone = |k: ZoneKind| space.first_zone(k).map(|z| z.poly.clone()).unwrap_or_default();
        // the two original sites keep their hand-tuned paths; the venue templates are built like
        // editor plans (people never stand inside a fixture) with their own rates
        let builtin = matches!(space.id.as_str(), "demo-concourse" | "mall-supermarket");
        let venue = venues::profile(&space.id);
        let order = space.checkouts();
        let n_staffed = order.iter().filter(|c| c.kind.is_staffed()).count();
        let lanes: Vec<Pt> = order.iter().map(|c| c.pos).collect();
        let kinds: Vec<LaneKind> = order.iter().map(|c| c.kind).collect();
        let lane_ids: Vec<String> = order.iter().map(|c| c.id.clone()).collect();
        let lane_labels: Vec<String> = order.iter().map(|c| c.label.clone()).collect();
        let lane_opts: Vec<LaneOpts> = order.iter().map(|c| c.opts.clone()).collect();
        if n_staffed == 0 {
            return Err("the plan needs at least one staffed checkout".into());
        }
        let (w, d) = (space.width_m, space.depth_m);
        let in_plan = |p: Pt| [p[0].clamp(0.15, w - 0.15), p[1].clamp(0.15, d - 0.15)];
        let passage = zone(ZoneKind::Passage);
        let (px0, py0, px1, py1) = bbox(&passage);
        let passage_axis = usize::from(py1 - py0 > px1 - px0);
        let queue_zone = zone(ZoneKind::Queue);
        let (qx0, qy0, qx1, qy1) = bbox(&queue_zone);
        let q_c = [(qx0 + qx1) / 2.0, (qy0 + qy1) / 2.0];
        let dir: Pt = line_dir(space);
        if dir[0] != 0.0 {
            return Err("the lines must run along y here".into());
        }
        let staffed: Vec<Pt> = lanes[..n_staffed].to_vec();
        let selfs: Vec<Pt> = lanes[n_staffed..].to_vec();
        let back_y = if dir[1] < 0.0 { qy0 + 0.1 } else { qy1 - 0.1 };
        let lane_len = |p: Pt| ((back_y - p[1]).abs()).clamp(0.6, 40.0);
        // gates: where people come in and go out
        let entry_zone = zone(ZoneKind::Entry);
        let entry_c = if entry_zone.len() >= 3 {
            let (a, b, c, e) = bbox(&entry_zone);
            Some([(a + c) / 2.0, (b + e) / 2.0])
        } else {
            None
        };
        let door_gate = |o: &space::Opening| {
            let c = [(o.a[0] + o.b[0]) / 2.0, (o.a[1] + o.b[1]) / 2.0];
            // the wall runs along x → people cross along y; "out" is away from the queue area
            let n = if (o.a[1] - o.b[1]).abs() <= (o.a[0] - o.b[0]).abs() {
                [0.0, if c[1] >= q_c[1] { 1.0 } else { -1.0 }]
            } else {
                [if c[0] >= q_c[0] { 1.0 } else { -1.0 }, 0.0]
            };
            Gate { c, n }
        };
        let doors: Vec<&space::Opening> = space.openings.iter().filter(|o| o.kind == OpeningKind::Door).collect();
        let labelled = |pred: fn(&str) -> bool| {
            doors
                .iter()
                .find(|o| o.label.as_deref().is_some_and(pred))
                .map(|o| door_gate(o))
        };
        let near = |p: Pt| {
            doors
                .iter()
                .min_by(|a, b| {
                    let dist = |o: &&&space::Opening| {
                        libm::hypot((o.a[0] + o.b[0]) / 2.0 - p[0], (o.a[1] + o.b[1]) / 2.0 - p[1])
                    };
                    dist(a).total_cmp(&dist(b))
                })
                .map(|o| door_gate(o))
        };
        let pass_c = [(px0 + px1) / 2.0, (py0 + py1) / 2.0];
        let entrance_gate = labelled(space::is_entry_label)
            .or_else(|| near(entry_c.unwrap_or(pass_c)))
            .or_else(|| {
                // no door at all: the entrance area itself, "out" is away from the queue area
                entry_c.map(|c| {
                    let (dx, dy) = (c[0] - q_c[0], c[1] - q_c[1]);
                    let n = if dx.abs() > dy.abs() {
                        [dx.signum(), 0.0]
                    } else {
                        [0.0, if dy >= 0.0 { 1.0 } else { -1.0 }]
                    };
                    Gate { c, n }
                })
            })
            .ok_or("the plan needs an entrance")?;
        let exit_gate = labelled(space::is_exit_label).unwrap_or(entrance_gate);
        let entry_c = entrance_gate.c;
        let mid_in = |g: Gate, back: f64| [g.c[0] - g.n[0] * back, g.c[1] - g.n[1] * back];
        let out_of = |g: Gate, ahead: f64| in_plan([g.c[0] + g.n[0] * ahead, g.c[1] + g.n[1] * ahead]);
        // lines
        let mut lane: Vec<[Vec<Pt>; 2]> = vec![];
        for &p in &staffed {
            let len = lane_len(p);
            lane.push([
                polyline(&[p, [p[0] + dir[0] * len, p[1] + dir[1] * len]], 0.6),
                double_file(p, dir, len),
            ]);
        }
        if !selfs.is_empty() {
            let cx = selfs.iter().map(|p| p[0]).sum::<f64>() / selfs.len() as f64;
            let head = [cx, selfs[0][1] + dir[1] * 3.0];
            lane.push([
                polyline(&[head, [head[0], head[1] + dir[1] * 8.0]], 0.6),
                double_file(head, dir, 8.0),
            ]);
        }
        // overflow, first toward the entrance and out into the walkway
        let first_x = staffed.iter().map(|p| p[0]).fold(f64::MAX, f64::min);
        let start = [first_x - 1.9, back_y + dir[1] * 0.7];
        let to_walkway = {
            // the walkway's rows run along its long axis; start on the side the door is on
            let (a0, a1, c0, c1) = if passage_axis == 0 {
                (px0, px1, py0, py1)
            } else {
                (py0, py1, px0, px1)
            };
            let door_a = if passage_axis == 0 { entry_c[0] } else { entry_c[1] };
            let door_c = if passage_axis == 0 { entry_c[1] } else { entry_c[0] };
            let from_low = (door_c - c0).abs() <= (door_c - c1).abs();
            let row = |k: f64| {
                let v = if from_low { c0 + k } else { c1 - k };
                v.clamp(c0 + 0.3_f64.min((c1 - c0) / 2.0), c1 - 0.3_f64.min((c1 - c0) / 2.0))
            };
            let rows = [row(0.9), row(1.7), row(2.5)];
            let (r0, r1) = (
                (door_a - 3.0).clamp(a0 + 0.3, (a1 - 0.3).max(a0 + 0.3)),
                (door_a + 10.5).clamp(a0 + 0.3, (a1 - 0.3).max(a0 + 0.3)),
            );
            let at = |a: f64, c: f64| if passage_axis == 0 { [a, c] } else { [c, a] };
            let mut pts = vec![start];
            if entrance_gate.n[0] == 0.0 {
                // classic: the door is in a wall along x; go across to it and out
                let inner = [entry_c[0], mid_in(entrance_gate, 0.2)[1]];
                pts.extend([[entry_c[0], start[1]], inner]);
            } else {
                let inner = [mid_in(entrance_gate, 0.2)[0], entry_c[1]];
                pts.extend([[start[0], entry_c[1]], inner]);
            }
            pts.extend([
                at(door_a, rows[0]),
                at(r1, rows[0]),
                at(r1, rows[1]),
                at(r0, rows[1]),
                at(r0, rows[2]),
                at(r1, rows[2]),
            ]);
            polyline(&pts, 0.6)
        };
        // ... or into a store aisle: find the free corridor nearest the entrance, then the back aisle
        let cross_y = back_y + dir[1] * 3.6;
        let in_range = |y: f64| y > 1.0 && y < d - 1.0;
        let mut cx = start[0];
        // an aisle: a straight run of at least 8 m of clear floor beyond the cross aisle
        while cx > 1.0 && !(0..32).all(|k| clear(space, [cx, cross_y + dir[1] * k as f64 * 0.25], 0.7)) {
            cx -= 0.25;
        }
        let mut ty = cross_y;
        while in_range(ty) && clear(space, [cx, ty + dir[1] * 0.25], 0.7) {
            ty += dir[1] * 0.25;
        }
        let aisle = polyline(
            &[
                start,
                [start[0], cross_y],
                [cx, cross_y],
                [cx, ty],
                [(px1 * 0.7).min(w - 1.0), ty],
            ],
            0.6,
        );
        // one shared snake line across the cross aisle feeding every staffed checkout
        let (sx0, sx1) = (
            first_x - 0.6,
            staffed.iter().map(|p| p[0]).fold(f64::MIN, f64::max) + 0.6,
        );
        let (hx, y0) = ((sx0 + sx1) / 2.0, back_y + dir[1] * 0.2);
        let ys: Vec<f64> = (0..4).map(|k| y0 + dir[1] * 0.8 * k as f64).collect();
        let snake = polyline(
            &[
                [hx, ys[0]],
                [sx0, ys[0]],
                [sx0, ys[1]],
                [sx1, ys[1]],
                [sx1, ys[2]],
                [sx0, ys[2]],
                [sx0, ys[3]],
                [sx1, ys[3]],
            ],
            0.6,
        );
        // browse spots: a 2 m grid of clear floor in the open zone (or the whole plan when none is
        // marked), plus a spot beside each display
        let marked = zone(ZoneKind::Open);
        let store_zone = if marked.len() >= 3 {
            marked
        } else {
            space::rect(0.0, 0.0, w, d)
        };
        let (ox0, oy0, ox1, oy1) = bbox(&store_zone);
        let mut browse: Vec<Pt> = vec![];
        let mut y = oy0 + 1.0;
        while y < oy1 {
            let mut x = ox0 + 1.0;
            while x < ox1 {
                if contains(&store_zone, [x, y])
                    && clear(space, [x, y], 0.55)
                    && (builtin || !contains(&passage, [x, y]))
                {
                    browse.push([x, y]);
                }
                x += 2.0;
            }
            y += 2.0;
        }
        for f in &space.fixtures {
            let shop = matches!(f.kind, FixtureKind::Table | FixtureKind::Counter)
                && !f.label.starts_with("Checkout")
                && !f.label.starts_with("Self")
                && f.poly.len() >= 3;
            if shop {
                let (a, b, c, e) = bbox(&f.poly);
                for p in [
                    [(a + c) / 2.0, e + 0.9],
                    [c + 0.9, (b + e) / 2.0],
                    [a - 0.9, (b + e) / 2.0],
                ] {
                    if clear(space, p, 0.45) {
                        browse.push(p);
                    }
                }
            }
        }
        if browse.is_empty() {
            // a cramped plan: any clear floor on a finer grid, then the middle of the queue area
            let mut y = 0.5;
            while y < d {
                let mut x = 0.5;
                while x < w {
                    if clear(space, [x, y], 0.4) {
                        browse.push([x, y]);
                    }
                    x += 1.0;
                }
                y += 1.0;
            }
            if browse.is_empty() {
                browse.push(in_plan(q_c));
            }
        }
        let staff_x = staffed.iter().map(|p| p[0]).sum::<f64>() / staffed.len().max(1) as f64;
        // cashier posts and the staff room must be standable places (a post inside a fixture would
        // never let its checkout open)
        let standable = |p: Pt| {
            let p = in_plan(p);
            if !space.solid_at(p) {
                return p;
            }
            let mut best = p;
            'search: for k in 1..=40 {
                let r = 0.25 * k as f64;
                for step in 0..16 {
                    let ang = step as f64 * std::f64::consts::TAU / 16.0;
                    let cand = in_plan([p[0] + r * libm::cos(ang), p[1] + r * libm::sin(ang)]);
                    if !space.solid_at(cand) {
                        best = cand;
                        break 'search;
                    }
                }
            }
            best
        };
        let own_defaults = if let Some(v) = &venue {
            v.defaults.clone()
        } else if builtin {
            SiteDefaults {
                checkout_per_min: 4.0,
                passers_per_min: 30.0,
                service_s: 45.0,
                tills: 3,
            }
        } else {
            custom_defaults(n_staffed, (px1 - px0).max(py1 - py0))
        };
        let shop_area = area(&store_zone);
        let crowd = if let Some(v) = &venue {
            v.crowd
        } else if builtin {
            (55, 5.0)
        } else {
            // a small shop holds fewer browsers
            let k = (shop_area / 660.0).min(1.0);
            (
                ((shop_area / 12.0).round() as usize).clamp(2, 55),
                (5.0_f64 * k).max(1.0),
            )
        };
        let tills = own_defaults.tills;
        let presets = if let Some(v) = &venue {
            v.presets.clone()
        } else if builtin {
            builtin_presets()
        } else {
            custom_presets(&own_defaults, n_staffed)
        };
        let ids = |k: ZoneKind, fallback: &str| {
            space
                .first_zone(k)
                .map(|z| z.id.clone())
                .unwrap_or_else(|| fallback.to_string())
        };
        // a shared snake line needs posts: plans without barriers do not offer it
        let single_line = n_staffed >= 2 && kinds.len() >= 3 && (builtin || space.has_barriers());
        let (wa, wb) = {
            let inset = |ext: f64| 0.5_f64.min(ext * 0.25);
            if passage_axis == 0 {
                let i = inset(py1 - py0);
                (
                    ([px0 + 0.15, py0 + i], [px0 + 0.15, py1 - i]),
                    ([px1 - 0.15, py0 + i], [px1 - 0.15, py1 - i]),
                )
            } else {
                let i = inset(px1 - px0);
                (
                    ([px0 + i, py0 + 0.15], [px1 - i, py0 + 0.15]),
                    ([px0 + i, py1 - 0.15], [px1 - i, py1 - 0.15]),
                )
            }
        };
        let (pa0, pa1, pc0, pc1) = if passage_axis == 0 {
            (px0, px1, py0, py1)
        } else {
            (py0, py1, px0, px1)
        };
        let group_at = |a: f64, c: f64| if passage_axis == 0 { [a, c] } else { [c, a] };
        // route points inside fixtures or outside the plan are dropped (built-in sites are untouched)
        let keep = |v: Vec<Pt>| -> Vec<Pt> {
            if builtin {
                v
            } else {
                v.into_iter().filter(|p| !space.solid_at(*p)).collect()
            }
        };
        let mut generated = Generated {
            lane: lane.into_iter().map(|[a, b]| [keep(a), keep(b)]).collect(),
            snake: keep(snake),
            spill: [keep(to_walkway), keep(aisle)],
        };
        // a line that lost every point still has its head: the checkout's own spot
        for (i, l) in generated.lane.iter_mut().enumerate() {
            let own = lanes.get(i.min(n_staffed)).copied();
            for v in l.iter_mut() {
                if v.is_empty() {
                    v.extend(own);
                }
            }
        }
        if generated.snake.is_empty() {
            generated.snake.push(staffed[0]);
        }
        Ok(SimLayout {
            site_id: space.id.clone(),
            n_staffed,
            staff_posts: staffed.iter().map(|p| standable(staff_post(space, *p, dir))).collect(),
            staff_home: standable([staff_x, lanes[0][1] - dir[1] * 3.5]),
            entrance: in_plan(mid_in(entrance_gate, 0.9)),
            entrance_out: out_of(entrance_gate, 0.7),
            exit_out: out_of(exit_gate, 0.7),
            exit_p_main: 0.9,
            exit_p_west: 0.05,
            browse_exit: out_of(entrance_gate, 0.7),
            west: wa,
            east: wb,
            browse,
            group_spot: group_at(pa0 + (pa1 - pa0) * 0.55, pc0 + 2.4_f64.min((pc1 - pc0 - 0.5).max(0.5))),
            gate_x: (pa0 + pa1) / 2.0,
            passage_axis,
            entrance_axis: usize::from(entrance_gate.n[0] != 0.0),
            robust: !builtin,
            passage,
            entry: zone(ZoneKind::Entry),
            queue_zone,
            store_zone,
            queue_zone_id: ids(ZoneKind::Queue, "checkout_a"),
            passage_zone_id: ids(ZoneKind::Passage, "passage"),
            entry_zone_id: ids(ZoneKind::Entry, "entry"),
            queue_name: venue.as_ref().map_or("Checkout", |v| v.queue_name).into(),
            buyers_in_store: true,
            buyer_dwell_s: (1.0, 4.0),
            browse_dwell_s: (25.0, 70.0),
            browse_per_min: crowd.1,
            browse_ref_demand: 4.0,
            browse_hop_p: 0.93,
            initial_browsers: crowd.0,
            self_share: venue.as_ref().map_or(0.25, |v| v.self_share),
            self_factor: venue.as_ref().map_or(2.0, |v| v.self_factor),
            abandon_fixed: None,
            defaults: SiteDefaults { tills, ..own_defaults },
            presets,
            demand_scale: venue.as_ref().map_or(1.0, |v| v.demand_scale),
            single_line,
            lanes,
            kinds,
            lane_ids,
            lane_labels,
            lane_opts,
            has_barriers: builtin || space.has_barriers(),
            generated: Some(generated),
        })
    }

    /// Turn a layout built on the transposed plan back into the real plan's coordinates.
    pub(super) fn transpose(&mut self) {
        let sw = |p: &mut Pt| p.swap(0, 1);
        let sw_all = |v: &mut Vec<Pt>| v.iter_mut().for_each(|p| p.swap(0, 1));
        sw_all(&mut self.lanes);
        sw_all(&mut self.staff_posts);
        for p in [
            &mut self.staff_home,
            &mut self.entrance,
            &mut self.entrance_out,
            &mut self.exit_out,
            &mut self.browse_exit,
            &mut self.group_spot,
        ] {
            sw(p);
        }
        for seg in [&mut self.west, &mut self.east] {
            sw(&mut seg.0);
            sw(&mut seg.1);
        }
        for v in [
            &mut self.browse,
            &mut self.passage,
            &mut self.entry,
            &mut self.queue_zone,
            &mut self.store_zone,
        ] {
            sw_all(v);
        }
        if let Some(g) = self.generated.as_mut() {
            for l in &mut g.lane {
                for v in l.iter_mut() {
                    sw_all(v);
                }
            }
            sw_all(&mut g.snake);
            for v in g.spill.iter_mut() {
                sw_all(v);
            }
        }
        self.passage_axis = 1 - self.passage_axis;
        self.entrance_axis = 1 - self.entrance_axis;
    }
}

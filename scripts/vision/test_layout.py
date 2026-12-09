"""Unit tests for layout_from_tracks on synthetic tracks (no cv2, no torch)."""

import math
import random

import pytest

import layout_from_tracks as L

W, H, FPS = 1920, 1080, 5.0
F = L.focal_px(W)


def box(tid, t, x, z, rng, height_px=None):
    h = height_px or F * L.PERSON_H_M / z
    cx = W / 2 + x * F / z + rng.uniform(-1, 1)
    cy = H / 2
    h += rng.uniform(-1, 1)
    return {"id": tid, "t": round(t, 2), "x1": cx - h * 0.2, "y1": cy - h / 2, "x2": cx + h * 0.2, "y2": cy + h / 2, "score": 0.9}


def scene(with_cashier=True, line=True, walkers=6, seed=1, dur=48.0):
    rng = random.Random(seed)
    times = [round(i / FPS, 2) for i in range(int(dur * FPS))]
    boxes, tid = [], 0
    if with_cashier:
        tid += 1
        boxes += [box(tid, t, 0.0, 4.4, rng) for t in times]
    # five customers served one after the other at (0, 6): 6 s each, 3 s apart
    for k in range(5):
        tid += 1
        t0 = 2 + k * 9.0
        boxes += [box(tid, t, rng.uniform(-0.05, 0.05), 6.0, rng) for t in times if t0 <= t <= t0 + 6]
    if line:  # four people waiting behind, 1 m apart, along +Z
        for k in range(4):
            tid += 1
            boxes += [box(tid, t, 0.1 * k % 0.3, 7.0 + k, rng) for t in times if 5 <= t <= 35]
    for k in range(walkers):  # cross left to right at 1.3 m/s, Z = 3
        tid += 1
        t0 = 1 + k * 5.5
        boxes += [box(tid, t, -4 + 1.3 * (t - t0), 3.0, rng) for t in times if t0 <= t <= t0 + 6]
    return {"video": "synthetic.mp4", "width": W, "height": H, "processed_fps": FPS, "frame_times": times,
            "boxes": boxes, "detector": "synthetic", "tracker": "synthetic"}


def inside(space, p):
    return -1e-6 <= p[0] <= space["width_m"] + 1e-6 and -1e-6 <= p[1] <= space["depth_m"] + 1e-6


def check_shape(sp):
    assert 8 <= sp["width_m"] <= 40 and 6 <= sp["depth_m"] <= 30
    for w in sp["walls"]:
        assert inside(sp, w["a"]) and inside(sp, w["b"])
    for o in sp["openings"]:
        assert inside(sp, o["a"]) and inside(sp, o["b"])
    for item in sp["zones"] + sp["fixtures"]:
        assert len(item["poly"]) >= 3, item["label"]
        assert all(inside(sp, p) for p in item["poly"]), item["label"]
    lanes = [ln for s in sp["service_points"] for ln in s["lanes"]]
    assert lanes and all(inside(sp, ln["pos"]) for ln in lanes)
    assert inside(sp, sp["cameras"][0]["pos"])
    kinds = {z["kind"] for z in sp["zones"]}
    assert {"queue", "passage", "entry", "service"} <= kinds
    assert any(o["kind"] == "door" and o["label"] == "Entry" for o in sp["openings"])
    assert sp["assumed_dimensions"] is True and sp["id"] == ""
    assert all(abs(w["thickness_m"] - 0.15) < 1e-9 for w in sp["walls"])


def cam_xy(draft, p):
    c = draft["space"]["cameras"][0]["pos"]
    return (p[0] - c[0], p[1] - c[1])


def centroid(poly):
    return (sum(p[0] for p in poly) / len(poly), sum(p[1] for p in poly) / len(poly))


def zone(sp, kind):
    return next(z for z in sp["zones"] if z["kind"] == kind)


def test_serving_point_line_direction_and_shape():
    d = L.analyze(scene(), "synthetic")
    sp = d["space"]
    check_shape(sp)
    lane = sp["service_points"][0]["lanes"][0]
    # serving point found in camera floor metres (the plan itself is rotated and cropped)
    doc = scene()
    tracks, _ = L.floor_tracks(doc)
    L.smooth_and_speed(tracks, FPS)
    spells = L.stationary_spells(tracks, FPS)
    cash = L.find_cashier(spells, 48.0)
    serving = L.find_serving([s for s in spells if s["id"] != cash["id"]], cash)
    assert math.hypot(serving[0] - 0.0, serving[1] - 6.0) < 0.5
    assert abs(cash["pos"][1] - 4.4) < 0.5
    # the line runs away from the serving point towards +Z (where the 4 people wait)
    c = centroid(zone(sp, "queue")["poly"])
    vx, vz = c[0] - lane["pos"][0], c[1] - lane["pos"][1]
    ang = math.degrees(math.atan2(vx, vz))
    assert abs(ang) < 20, ang
    assert [f for f in d["found"] if f["what"].startswith("Cashier")][0]["source"] == "seen"
    assert [f for f in d["found"] if f["what"] == "Line"][0]["source"] == "seen"
    assert d["measured"]["people_tracked"] == 16


def test_walkway_seen_and_not_inside_queue():
    d = L.analyze(scene(), "synthetic")
    sp = d["space"]
    walk, queue = zone(sp, "passage")["poly"], zone(sp, "queue")["poly"]
    assert [f for f in d["found"] if f["what"] == "Walkway"][0]["source"] == "seen"
    assert not all(L.inside_poly(queue, p) for p in walk)
    assert not all(L.inside_poly(walk, p) for p in queue)
    ws = d["measured"]["walk_speed"]
    assert ws["status"] == "measured" and 1.0 < ws["value_m_s"] < 1.7  # walkers move at 1.3 m/s


def test_honesty_not_enough_events_is_null_with_reason():
    d = L.analyze(scene(), "synthetic")
    m = d["measured"]
    assert m["arrivals"]["value_per_min"] is None and m["arrivals"]["why"]
    assert m["service_time"]["status"] == "measured"  # 5 complete 6 s stints
    assert 4.0 < m["service_time"]["value_s"] < 8.0
    short = scene(dur=12.0)
    d2 = L.analyze(short, "synthetic")
    st = d2["measured"]["service_time"]
    assert st["value_s"] is None and st["status"] == "not_measured" and st["why"]


def test_no_cashier_no_line_no_walkers_falls_back_to_assumed():
    d = L.analyze(scene(with_cashier=False, line=False, walkers=0), "synthetic")
    check_shape(d["space"])
    src = {f["what"]: f["source"] for f in d["found"]}
    assert src["Cashier"] == "assumed" and src["Line"] == "assumed" and src["Walkway"] == "assumed"
    assert d["measured"]["observed"]["cashiers_on_duty"] == 0
    assert d["measured"]["walk_speed"]["value_m_s"] is None
    # walkway and line must not coincide
    sp = d["space"]
    assert L.overlap_share(zone(sp, "passage")["poly"], zone(sp, "queue")["poly"]) < 0.5


def test_edge_touching_boxes_use_the_tracks_own_height():
    rng = random.Random(3)
    times = [round(i / FPS, 2) for i in range(60)]
    boxes = [box(1, t, 0.0, 5.0, rng) for t in times[:30]]
    cut = box(1, times[30], 0.0, 5.0, rng)
    cut["y2"] = H  # feet cut off: height would read too small
    boxes.append(cut)
    doc = {"width": W, "height": H, "processed_fps": FPS, "frame_times": times, "boxes": boxes}
    tracks, stats = L.floor_tracks(doc)
    z = [p["z"] for p in tracks[1]]
    assert max(z) - min(z) < 0.3 and stats["touching_edge"] == 1
    # a track made only of cut-off boxes is skipped, not guessed
    only = [dict(box(2, t, 0.0, 2.0, rng), y1=0.0) for t in times[:10]]
    tr2, st2 = L.floor_tracks({"width": W, "height": H, "boxes": only})
    assert tr2 == {} and st2["skipped"] == 10


def test_empty_clip_raises_plain_message():
    with pytest.raises(ValueError, match="No people"):
        L.analyze({"width": W, "height": H, "processed_fps": FPS, "frame_times": [0.0], "boxes": []}, "x")


def test_user_strings_say_checkout_not_till():
    d = L.analyze(scene(), "synthetic")
    text = " ".join(f["what"] + " " + f.get("detail", "") for f in d["found"]) + " ".join(d["assumptions"])
    assert "Till" not in text and "till" not in text.split()


def rects(sp):
    return [(z["label"], z["poly"]) for z in sp["zones"]] + [(f["label"], f["poly"]) for f in sp["fixtures"]]


def bb(poly):
    xs, ys = [p[0] for p in poly], [p[1] for p in poly]
    return min(xs), min(ys), max(xs), max(ys)


def apart(a, b):
    """Rectangles a, b (x0,y0,x1,y1) share no area."""
    return a[2] <= b[0] + 1e-6 or b[2] <= a[0] + 1e-6 or a[3] <= b[1] + 1e-6 or b[3] <= a[1] + 1e-6


@pytest.mark.parametrize("kw", [{}, {"with_cashier": False, "line": False, "walkers": 0}])
def test_everything_is_axis_aligned_and_walkway_clear_of_checkout(kw):
    sp = L.analyze(scene(**kw), "synthetic")["space"]
    for label, poly in rects(sp):
        assert len(poly) == 4, label
        for i in range(4):
            a, b = poly[i], poly[(i + 1) % 4]
            assert abs(a[0] - b[0]) < 1e-9 or abs(a[1] - b[1]) < 1e-9, (label, poly)
    for w in sp["walls"]:
        assert w["a"][0] == w["b"][0] or w["a"][1] == w["b"][1]
    walk = bb(zone(sp, "passage")["poly"])
    assert walk[0] == 0 and abs(walk[2] - sp["width_m"]) < 1e-9 and abs(walk[3] - walk[1] - 2.0) < 0.02
    assert apart(walk, bb(sp["fixtures"][0]["poly"]))
    assert apart(walk, bb(zone(sp, "service")["poly"]))
    assert apart(walk, bb(zone(sp, "entry")["poly"]))
    q = bb(zone(sp, "queue")["poly"])
    assert not (q[0] >= walk[0] and q[2] <= walk[2] and q[1] >= walk[1] and q[3] <= walk[3])  # queue not inside walkway
    assert abs((q[2] - q[0]) - 1.2) < 0.02 and 3.0 - 0.02 <= q[3] - q[1] <= 10.0 + 0.02
    sv = bb(zone(sp, "service")["poly"])
    assert sv[2] - sv[0] >= 2.4 - 0.02 and sv[3] - sv[1] >= 2.0 - 0.02 and sv[2] - sv[0] < 4 and sv[3] - sv[1] < 3
    c = bb(sp["fixtures"][0]["poly"])
    assert abs((c[2] - c[0]) - 1.8) < 0.02 and abs((c[3] - c[1]) - 0.6) < 0.02
    check_shape(sp)
    assert "Drawn square to the line; real angles may differ." in L.analyze(scene(**kw), "s")["assumptions"]


def test_line_runs_along_y_even_when_the_scene_is_rotated():
    # same scene but the line points sideways (swap axes): drawn line is still vertical
    doc = scene()
    rng = random.Random(5)
    rot_boxes = []
    for b in doc["boxes"]:
        cx = (b["x1"] + b["x2"]) / 2
        h = b["y2"] - b["y1"]
        z = F * L.PERSON_H_M / h
        x = (cx - W / 2) * z / F
        # rotate the floor by 60 degrees
        a = math.radians(60)
        xr, zr = x * math.cos(a) - (z - 6) * math.sin(a), x * math.sin(a) + (z - 6) * math.cos(a) + 6
        rot_boxes.append(dict(box(b["id"], b["t"], xr, zr, rng)))
    d = L.analyze(dict(doc, boxes=rot_boxes), "rot")
    q = bb(zone(d["space"], "queue")["poly"])
    assert q[3] - q[1] >= 3.0 and abs((q[2] - q[0]) - 1.2) < 0.02


def test_waiting_count_comes_from_people_in_the_line():
    d = L.analyze(scene(), "synthetic")
    obs = d["measured"]["observed"]
    assert obs["people_waiting_max"] >= 3 and obs["people_waiting_mean"] > 0
    line = [f for f in d["found"] if f["what"] == "Line"][0]
    assert "4 people" in line["detail"] and "up to " in line["detail"]

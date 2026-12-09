"""Draft a floor plan from person tracks (image-space boxes) of one checkout clip.

Pure functions, numpy only (no cv2, no torch). Input is the boxes.json shape written by
detect_clip.py / analyze_clip.py; output is a draft with a `Space` that matches crates/space.

Image -> floor needs no calibration: a pinhole camera with an ASSUMED 70 degree horizontal view and
an ASSUMED person height of 1.70 m. Floor point = (X lateral, Z depth) in metres, camera at (0, 0)
looking along +Z. Sizes are therefore about +-30 %; everything is labelled seen / assumed.
"""

from __future__ import annotations

import math
from collections import defaultdict

import numpy as np

HFOV_DEG = 70.0
PERSON_H_M = 1.70
EDGE_PX = 4  # a box closer than this to the top/bottom frame edge is cut off

STILL_SPEED = 0.35  # m/s, below = standing
MOVE_SPEED = 0.6  # m/s, above = walking
STILL_MIN_S = 3.0
CASHIER_SPREAD_M = 1.0
CELL_M = 0.8
LINE_REACH_M = 6.0
REACH_M = 10.0  # people farther than this from the checkout do not shape the plan
LINE_WIDTH_M = 1.2
LINE_START_M = 0.6
WALKWAY_WIDTH_M = 2.0
COUNTER_LEN_M, COUNTER_DEPTH_M = 1.8, 0.6
DOOR_W_M = 1.6
WALL_T_M = 0.15
MARGIN_M = 1.5
MIN_W, MIN_D, MAX_W, MAX_D = 8.0, 6.0, 40.0, 30.0
MAX_Z_M = 40.0

# same honesty rules as clip_to_sim.py
MIN_SERVICES = 2
MIN_ARRIVALS = 3
MIN_ARRIVAL_SPAN_S = 120.0
MIN_STINT_S = 3.0

SIDES = ("left", "right", "front", "back")


def focal_px(width: int) -> float:
    return width / (2.0 * math.tan(math.radians(HFOV_DEG / 2.0)))


def plural(n: int, one: str, many: str) -> str:
    return f"{n} {one if n == 1 else many}"


# ---------------------------------------------------------------- image -> floor


def floor_tracks(doc: dict) -> tuple[dict[int, list[dict]], dict]:
    """Per track id: time-sorted samples {t, x, z} in metres (camera at 0,0). Plus stats."""
    W, H = doc["width"], doc["height"]
    f = focal_px(W)
    by_id: dict[int, list[dict]] = defaultdict(list)
    for b in doc["boxes"]:
        by_id[int(b["id"])].append(b)
    out: dict[int, list[dict]] = {}
    total = touched = skipped = 0
    for tid, bs in by_id.items():
        bs.sort(key=lambda b: b["t"])
        hs = []
        for b in bs:
            edge = b["y1"] < EDGE_PX or b["y2"] > H - EDGE_PX
            hs.append((b["y2"] - b["y1"], edge))
        free = [h for h, e in hs if not e and h > 1]
        med_h = float(np.median(free)) if free else None
        pts = []
        for b, (h, edge) in zip(bs, hs):
            total += 1
            touched += int(edge)
            use = med_h if edge else h
            if use is None or use < 8:
                skipped += 1
                continue
            z = f * PERSON_H_M / use
            if z > MAX_Z_M:
                skipped += 1
                continue
            cx = (b["x1"] + b["x2"]) / 2.0
            pts.append({"t": float(b["t"]), "x": (cx - W / 2.0) * z / f, "z": z})
        if pts:
            out[tid] = pts
    return out, {"boxes": total, "touching_edge": touched, "skipped": skipped}


def smooth_and_speed(tracks: dict[int, list[dict]], fps: float) -> None:
    """In place: median-of-3 on x/z, then speed and velocity over about +-0.75 s."""
    k = max(1, round(0.75 * fps))
    for pts in tracks.values():
        n = len(pts)
        xs = np.array([p["x"] for p in pts])
        zs = np.array([p["z"] for p in pts])
        sx, sz = xs.copy(), zs.copy()
        for i in range(n):
            lo, hi = max(0, i - 1), min(n, i + 2)
            sx[i], sz[i] = np.median(xs[lo:hi]), np.median(zs[lo:hi])
        for i, p in enumerate(pts):
            p["x"], p["z"] = float(sx[i]), float(sz[i])
        for i, p in enumerate(pts):
            a, b = max(0, i - k), min(n - 1, i + k)
            dt = pts[b]["t"] - pts[a]["t"]
            if b == a or dt <= 0 or dt > 4.0 * k / fps:
                p["vx"] = p["vz"] = None
                p["speed"] = None
            else:
                p["vx"] = (pts[b]["x"] - pts[a]["x"]) / dt
                p["vz"] = (pts[b]["z"] - pts[a]["z"]) / dt
                p["speed"] = math.hypot(p["vx"], p["vz"])


def stationary_spells(tracks: dict[int, list[dict]], fps: float) -> list[dict]:
    gap = 2.0 / fps + 0.5
    spells = []
    for tid, pts in tracks.items():
        def close(run, tid=tid):
            if len(run) >= 2 and run[-1]["t"] - run[0]["t"] >= STILL_MIN_S:
                spells.append({
                    "id": tid, "t0": run[0]["t"], "t1": run[-1]["t"],
                    "x": float(np.median([p["x"] for p in run])), "z": float(np.median([p["z"] for p in run])),
                })

        run: list[dict] = []
        for p in pts:
            still = p["speed"] is not None and p["speed"] < STILL_SPEED
            if still and (not run or p["t"] - run[-1]["t"] <= gap):
                run.append(p)
            else:
                close(run)
                run = [p] if still else []
        close(run)
    return spells


# ---------------------------------------------------------------- geometry helpers


def dist(a, b) -> float:
    return math.hypot(a[0] - b[0], a[1] - b[1])


def rect_poly(c, u, half_len_u, half_len_v):
    """Rotated rectangle: centre c, unit axis u, extents along u and its perpendicular v."""
    v = (-u[1], u[0])
    return [
        [c[0] + u[0] * a + v[0] * b, c[1] + u[1] * a + v[1] * b]
        for a, b in ((-half_len_u, -half_len_v), (half_len_u, -half_len_v), (half_len_u, half_len_v), (-half_len_u, half_len_v))
    ]


def inside_poly(poly, p) -> bool:
    hit = False
    n = len(poly)
    for i in range(n):
        x1, y1 = poly[i]
        x2, y2 = poly[(i + 1) % n]
        if (y1 > p[1]) != (y2 > p[1]) and p[0] < x1 + (p[1] - y1) * (x2 - x1) / (y2 - y1):
            hit = not hit
    return hit


def overlap_share(a, b, n=24) -> float:
    """Share of polygon a's area (sampled) that lies inside polygon b."""
    xs = [p[0] for p in a]
    ys = [p[1] for p in a]
    inn = hit = 0
    for i in range(n):
        for j in range(n):
            p = (min(xs) + (i + 0.5) * (max(xs) - min(xs)) / n, min(ys) + (j + 0.5) * (max(ys) - min(ys)) / n)
            if inside_poly(a, p):
                inn += 1
                hit += int(inside_poly(b, p))
    return hit / inn if inn else 0.0


def unit(v, fallback=(0.0, 1.0)):
    n = math.hypot(v[0], v[1])
    return (v[0] / n, v[1] / n) if n > 1e-9 else fallback


def principal_axis(vecs: np.ndarray, centred: bool) -> tuple[float, float] | None:
    if len(vecs) == 0:
        return None
    m = vecs - vecs.mean(0) if centred else vecs
    w, v = np.linalg.eigh(m.T @ m)
    if w[-1] < 1e-9:
        return None
    return (float(v[0, -1]), float(v[1, -1]))


def stints(times: list[float], gap: float) -> list[tuple[float, float]]:
    out: list[tuple[float, float]] = []
    for t in times:
        if out and t - out[-1][1] <= gap:
            out[-1] = (out[-1][0], t)
        else:
            out.append((t, t))
    return out


# ---------------------------------------------------------------- what the tracks showed


def find_cashier(spells: list[dict], dur: float) -> dict | None:
    by: dict[int, list[dict]] = defaultdict(list)
    for s in spells:
        by[s["id"]].append(s)
    best = None
    for tid, ss in by.items():
        anchor = max(ss, key=lambda s: s["t1"] - s["t0"])
        near = [s for s in ss if dist((s["x"], s["z"]), (anchor["x"], anchor["z"])) <= CASHIER_SPREAD_M]
        total = sum(s["t1"] - s["t0"] for s in near)
        if total >= 0.5 * dur or total >= 20.0:
            if best is None or total > best["still_s"]:
                best = {
                    "id": tid, "still_s": total,
                    "pos": (float(np.median([s["x"] for s in near])), float(np.median([s["z"] for s in near]))),
                }
    return best


def find_serving(spells: list[dict], cashier: dict | None):
    """Cell of CELL_M with the most distinct tracks (3x3 neighbours merged); returns (centre, tracks)."""
    cells: dict[tuple[int, int], list[dict]] = defaultdict(list)
    for s in spells:
        cells[(math.floor(s["x"] / CELL_M), math.floor(s["z"] / CELL_M))].append(s)
    if not cells:
        return None

    def merged(c):
        return [s for dx in (-1, 0, 1) for dz in (-1, 0, 1) for s in cells.get((c[0] + dx, c[1] + dz), [])]

    def near_cashier(c):
        if not cashier:
            return 0.0
        mx, mz = (c[0] + 0.5) * CELL_M, (c[1] + 0.5) * CELL_M
        return dist((mx, mz), cashier["pos"])

    best = max(cells, key=lambda c: (len({s["id"] for s in merged(c)}), -near_cashier(c)))
    nb = [(dx, dz) for dx in (-1, 0, 1) for dz in (-1, 0, 1) if (best[0] + dx, best[1] + dz) in cells]
    core = max(
        ((best[0] + dx, best[1] + dz) for dx, dz in nb),
        key=lambda c: (len({s["id"] for s in cells[c]}), len(cells[c]), -near_cashier(c)),
    )
    ss = cells[core]
    return (float(np.mean([s["x"] for s in ss])), float(np.mean([s["z"] for s in ss])))


def build_line(serving, line_pts, assumed: bool):
    """Direction (away from the serving point) and polygon of the line zone."""
    d = None
    if line_pts:
        arr = np.array([serving] + line_pts, dtype=float)
        d = principal_axis(arr, centred=True)
    if d is None:
        d = (0.0, 1.0)  # away from the camera
    else:
        mean_off = np.mean([(p[0] - serving[0]) * d[0] + (p[1] - serving[1]) * d[1] for p in line_pts])
        if mean_off < 0:
            d = (-d[0], -d[1])
    if line_pts:
        far = max((p[0] - serving[0]) * d[0] + (p[1] - serving[1]) * d[1] for p in line_pts)
        s1 = max(far + 1.0, LINE_START_M + 1.0)
    else:
        s1 = LINE_START_M + 3.0  # 3 m of line when none was seen
    mid = (LINE_START_M + s1) / 2.0
    c = (serving[0] + d[0] * mid, serving[1] + d[1] * mid)
    return d, rect_poly(c, d, (s1 - LINE_START_M) / 2.0, LINE_WIDTH_M / 2.0)


def line_direction(serving, spells) -> tuple[float, float]:
    """Direction from the serving point along which most distinct people wait inside a 1.2 m wide strip
    (0.6 to 6 m out). Ties: more spells, then the straighter strip, then away from the camera (+Z)."""
    best, best_key = (0.0, 1.0), None
    for deg in range(0, 360, 5):
        u = (math.cos(math.radians(deg)), math.sin(math.radians(deg)))
        ids, n, lat = set(), 0, 0.0
        for s in spells:
            dx, dz = s["x"] - serving[0], s["z"] - serving[1]
            a, b = dx * u[0] + dz * u[1], -dx * u[1] + dz * u[0]
            if LINE_START_M <= a <= LINE_REACH_M and abs(b) <= LINE_WIDTH_M / 2:
                ids.add(s["id"])
                n += 1
                lat += abs(b)
        key = (len(ids), n, -lat, -abs(deg - 90))
        if best_key is None or key > best_key:
            best, best_key = u, key
    return best if best_key and best_key[0] > 0 else (0.0, 1.0)


def build_walkway(moving: list[dict], line_poly, serving, d):
    """Walkway polygon, 'seen' flag and its two end points (camera-floor metres)."""
    tracks_moving = {m["id"] for m in moving}
    seen = len(tracks_moving) >= 3
    axis = None
    if seen:
        axis = principal_axis(np.array([[m["vx"], m["vz"]] for m in moving]), centred=False)
        seen = axis is not None
    if seen:
        pts = np.array([[m["x"], m["z"]] for m in moving])
        c = np.median(pts, axis=0)
        proj = (pts - c) @ np.array(axis)
        lo, hi = float(np.percentile(proj, 5)), float(np.percentile(proj, 95))
        half = max((hi - lo) / 2.0, 2.0)
        mid = (hi + lo) / 2.0
        c = (float(c[0] + axis[0] * mid), float(c[1] + axis[1] * mid))
        poly = rect_poly(c, axis, half, WALKWAY_WIDTH_M / 2.0)
        if overlap_share(poly, line_poly) > 0.5 or overlap_share(line_poly, poly) > 0.5:
            seen = False
    if not seen:
        axis = (-d[1], d[0])  # across the line, in front of the checkout
        c = (serving[0] - d[0] * 3.0, serving[1] - d[1] * 3.0)
        half = 3.0
        poly = rect_poly(c, axis, half, WALKWAY_WIDTH_M / 2.0)
    ends = [(c[0] - axis[0] * half, c[1] - axis[1] * half), (c[0] + axis[0] * half, c[1] + axis[1] * half)]
    return poly, seen, ends


# ---------------------------------------------------------------- the draft


def side_of(p, w, d) -> str:
    return min(((p[0], "left"), (w - p[0], "right"), (d - p[1], "front"), (p[1], "back")))[1]


def snap_floor(v: float, step=0.5) -> float:
    return math.floor(v / step) * step


def snap_ceil(v: float, step=0.5) -> float:
    return math.ceil(v / step) * step


def analyze(doc: dict, name: str) -> dict:
    """boxes.json-shaped dict -> draft.json dict. Raises ValueError with a plain message."""
    W = doc["width"]
    fps = float(doc.get("processed_fps") or 5.0)
    times = doc.get("frame_times") or sorted({round(b["t"], 2) for b in doc["boxes"]})
    dt = 1.0 / fps
    dur = (times[-1] + dt) if times else 0.0
    tracks, stats = floor_tracks(doc)
    if not tracks:
        raise ValueError("No people could be found in this clip, so there is nothing to draw. Try a clip where customers are in view.")
    smooth_and_speed(tracks, fps)
    spells = stationary_spells(tracks, fps)
    cashier = find_cashier(spells, dur)
    others = [s for s in spells if not cashier or s["id"] != cashier["id"]]
    cash_id = cashier["id"] if cashier else None

    all_pts = [(p["x"], p["z"]) for pts in tracks.values() for p in pts]
    mid_people = (float(np.median([p[0] for p in all_pts])), float(np.median([p[1] for p in all_pts])))

    # serving point
    serving = find_serving(others, cashier)
    serving_seen = serving is not None
    if serving is None:
        serving = mid_people
    cluster = [s for s in others if dist((s["x"], s["z"]), serving) <= CELL_M]
    customers_served = len({s["id"] for s in cluster}) if serving_seen else 0

    # only people within REACH_M of the checkout shape the plan (the camera also sees other aisles)
    def near(x, z):
        return dist((x, z), serving) <= REACH_M

    all_pts = [q for q in all_pts if near(*q)] or all_pts

    # ---- square up: rotate the floor so the line runs along +y (vertical on the plan)
    d0 = line_direction(serving, [s for s in others if s not in cluster])
    theta = math.pi / 2 - math.atan2(d0[1], d0[0])
    ct, st = math.cos(theta), math.sin(theta)

    def rot(p):
        return (p[0] * ct - p[1] * st, p[0] * st + p[1] * ct)

    for pts in tracks.values():
        for p in pts:
            p["x"], p["z"] = rot((p["x"], p["z"]))
    for s in spells:  # `others` and `cluster` hold the same dicts
        s["x"], s["z"] = rot((s["x"], s["z"]))
    if cashier:
        cashier["pos"] = rot(cashier["pos"])
    serving = rot(serving)
    all_pts = [rot(q) for q in all_pts]
    sx, sy = serving
    hx, hy = rot((0.0, 1.0))
    cam_dir_deg = round(math.degrees(math.atan2(hy, hx)) % 360, 1)

    def rect_pts(r):
        return [[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]]

    def in_rect(r, x, y):
        return r[0] <= x <= r[2] and r[1] <= y <= r[3]

    # line: 1.2 m wide, from 0.6 m behind the serving point to the furthest waiting point + 1 m (3-10 m)
    on_line = [s["z"] - sy for s in others if s not in cluster and abs(s["x"] - sx) <= 1.0 and s["z"] - sy >= 0.3
               and dist((s["x"], s["z"]), serving) <= LINE_REACH_M]
    length = min(max((max(on_line) + 1.0 - LINE_START_M) if on_line else 3.0, 3.0), 10.0)
    line_rect = (sx - LINE_WIDTH_M / 2, sy + LINE_START_M, sx + LINE_WIDTH_M / 2, sy + LINE_START_M + length)
    line_poly = rect_pts(line_rect)
    waiting = [s for s in others if s not in cluster and in_rect(line_rect, s["x"], s["z"])]
    line_seen = bool(waiting)
    line_people = len({s["id"] for s in waiting})

    # counter: 1.8 x 0.6 m, long side across the line, between cashier and serving point
    if cashier:
        t = min(max(dist(cashier["pos"], serving) / 2.0, 0.5), 1.5)
        cx = sx + min(max((cashier["pos"][0] - sx) / 2.0, -0.9), 0.9)
    else:
        t = 0.8 + COUNTER_DEPTH_M / 2.0
        cx = sx
    cy = sy - t
    counter_rect = (cx - COUNTER_LEN_M / 2, cy - COUNTER_DEPTH_M / 2, cx + COUNTER_LEN_M / 2, cy + COUNTER_DEPTH_M / 2)

    # service zone: 2.4 x 2.0 m around counter + serving point
    bx0, by0 = min(counter_rect[0], sx), min(counter_rect[1], sy)
    bx1, by1 = max(counter_rect[2], sx), max(counter_rect[3], sy)
    sw, sh = max(2.4, bx1 - bx0 + 0.2), max(2.0, by1 - by0 + 0.2)
    scx, scy = (bx0 + bx1) / 2, (by0 + by1) / 2
    svc_rect = (scx - sw / 2, scy - sh / 2, scx + sw / 2, scy + sh / 2)

    # walkway: 2 m band across the line, at the median position of the people walking through
    moving = []
    for tid, pts in tracks.items():
        if tid == cash_id:
            continue
        for p in pts:
            if near(p["x"], p["z"]) and p["speed"] is not None and p["speed"] > MOVE_SPEED and not in_rect(line_rect, p["x"], p["z"]):
                moving.append({"id": tid, "x": p["x"], "z": p["z"], "speed": p["speed"]})
    walkers = len({m["id"] for m in moving})
    walk_seen = walkers >= 3
    walk_speed = float(np.median([m["speed"] for m in moving])) if walk_seen else None
    walk_moved = False
    hw = WALKWAY_WIDTH_M / 2
    if walk_seen:
        wc = float(np.median([m["z"] for m in moving]))
        for r in (svc_rect, counter_rect):
            if wc - hw < r[3] and wc + hw > r[1]:
                walk_moved = True
        if walk_moved:
            wc = line_rect[3] + hw
        walk_x = (float(np.percentile([m["x"] for m in moving], 5)), float(np.percentile([m["x"] for m in moving], 95)))
    else:
        wc = line_rect[3] + hw  # where a long line would spill into it
        walk_x = (sx - 3.0, sx + 3.0)
    wy0, wy1 = wc - hw, wc + hw

    # plan rectangle: counter, service zone, line, walkway's centre region + 1.5 m, snapped to 0.5 m
    xs = [counter_rect[0], counter_rect[2], svc_rect[0], svc_rect[2], line_rect[0], line_rect[2], walk_x[0], walk_x[1]]
    ys = [counter_rect[1], svc_rect[1], line_rect[3], wy0, wy1]
    x0, x1 = snap_floor(min(xs) - MARGIN_M), snap_ceil(max(xs) + MARGIN_M)
    z0, z1 = snap_floor(min(ys) - MARGIN_M), snap_ceil(max(ys) + MARGIN_M)
    pw, pd = x1 - x0, z1 - z0
    if pw > MAX_W:
        x0, pw = snap_floor(sx - MAX_W / 2), MAX_W
    if pd > MAX_D:
        z0, pd = snap_floor(sy - MAX_D / 2), MAX_D
    if pw < MIN_W:
        x0, pw = snap_floor((x0 + x1) / 2 - MIN_W / 2), MIN_W
    if pd < MIN_D:
        z0, pd = snap_floor((z0 + z1) / 2 - MIN_D / 2), MIN_D
    PW, PD = pw, pd

    def to_plan(p):
        return [round(min(max(p[0] - x0, 0.0), PW), 2), round(min(max(p[1] - z0, 0.0), PD), 2)]

    def poly_plan(poly):
        return [to_plan(p) for p in poly]

    # entrance side: where most tracks are first seen
    votes = defaultdict(list)
    for tid, pts in tracks.items():
        if tid == cash_id or not near(pts[0]["x"], pts[0]["z"]):
            continue
        q = to_plan((pts[0]["x"], pts[0]["z"]))
        votes[side_of(q, PW, PD)].append(q)
    n_voters = sum(len(v) for v in votes.values())
    ent_side, ent_seen = None, False
    if votes:
        ranked = sorted(votes.items(), key=lambda kv: -len(kv[1]))
        if n_voters >= 3 and len(ranked[0][1]) >= 2 and (len(ranked) == 1 or len(ranked[0][1]) > len(ranked[1][1])):
            ent_side, ent_seen = ranked[0][0], True
    band_y = (round(wy0 - z0, 2), round(wy1 - z0, 2))
    if ent_side is None:
        ent_side = nearest_side_to([to_plan((x0, wc)), to_plan((x1, wc))], PW, PD)
    # door on that wall, entrance zone 3 x 1.5 m inside it, kept off the walkway band when possible
    horiz = ent_side in ("front", "back")  # wall runs along x
    wall_len = PW if horiz else PD
    ref = [q[0] if horiz else q[1] for q in votes.get(ent_side, [])] if ent_seen else []
    c = float(np.median(ref)) if ref else ((sx - x0) if horiz else (band_y[0] + band_y[1]) / 2)
    ez = (3.0, 1.5)
    lo_c, hi_c = ez[0] / 2, wall_len - ez[0] / 2

    def hits_band(cc):
        return (not horiz) and cc - ez[0] / 2 < band_y[1] and cc + ez[0] / 2 > band_y[0]

    c = min(max(c, lo_c), hi_c)
    if hits_band(c):
        alts = [min(max(a, lo_c), hi_c) for a in (band_y[0] - ez[0] / 2, band_y[1] + ez[0] / 2)]
        free = [a for a in alts if not hits_band(a)]
        if free:
            c = min(free, key=lambda a: abs(a - c))
    c = round(c, 2)
    da, db = round(c - DOOR_W_M / 2, 2), round(c + DOOR_W_M / 2, 2)
    wall_line = {"left": ("x", 0.0), "right": ("x", PW), "back": ("y", 0.0), "front": ("y", PD)}
    walls, opening = [], None
    for side in ("back", "front", "left", "right"):
        ax, v = wall_line[side]
        along = PW if ax == "y" else PD
        mk = (lambda s, e, ax=ax, v=v: [[s, v], [e, v]] if ax == "y" else [[v, s], [v, e]])
        if side == ent_side:
            for s, e in ((0.0, da), (db, along)):
                if e - s > 0.05:
                    p = mk(s, e)
                    walls.append({"a": p[0], "b": p[1], "thickness_m": WALL_T_M})
            p = mk(da, db)
            opening = {"kind": "door", "a": p[0], "b": p[1], "label": "Entry"}
        else:
            p = mk(0.0, along)
            walls.append({"a": p[0], "b": p[1], "thickness_m": WALL_T_M})
    lo, hi = round(c - ez[0] / 2, 2), round(c + ez[0] / 2, 2)
    deep = {"left": (0.0, ez[1]), "back": (0.0, ez[1]), "right": (PW - ez[1], PW), "front": (PD - ez[1], PD)}[ent_side]
    if horiz:
        ent_poly = [[lo, deep[0]], [hi, deep[0]], [hi, deep[1]], [lo, deep[1]]]
    else:
        ent_poly = [[deep[0], lo], [deep[1], lo], [deep[1], hi], [deep[0], hi]]
    ent_poly = [[round(a, 2), round(b, 2)] for a, b in ent_poly]

    cam_moved = not (0 <= -x0 <= PW and 0 <= -z0 <= PD)
    lane_pos = to_plan(serving)
    cam_pos = to_plan((0.0, 0.0))
    cam_range = round(max(math.hypot(p[0], p[1]) for p in all_pts), 1)
    space = {
        "id": "",
        "name": f"From video: {name}",
        "width_m": PW,
        "depth_m": PD,
        "assumed_dimensions": True,
        "walls": walls,
        "openings": [opening],
        "fixtures": [{"id": "counter", "kind": "counter", "label": "Checkout counter", "poly": poly_plan(rect_pts(counter_rect))}],
        "zones": [
            {"id": "line", "kind": "queue", "label": "Line", "poly": poly_plan(line_poly)},
            {"id": "walkway", "kind": "passage", "label": "Walkway", "poly": [[0.0, band_y[0]], [PW, band_y[0]], [PW, band_y[1]], [0.0, band_y[1]]]},
            {"id": "entrance", "kind": "entry", "label": "Entrance", "poly": ent_poly},
            {"id": "checkout", "kind": "service", "label": "Checkout", "poly": poly_plan(rect_pts(svc_rect))},
        ],
        "service_points": [{"id": "sp1", "label": "Checkouts", "lanes": [{"id": "c1", "pos": lane_pos, "kind": "staffed", "label": "Checkout 1"}]}],
        "cameras": [{"id": "cam1", "pos": cam_pos, "dir_deg": cam_dir_deg, "fov_deg": HFOV_DEG, "range_m": max(cam_range, 2.0)}],
    }

    # ---- measured numbers (same rules as clip_to_sim.py)
    frame_counts = defaultdict(lambda: {"line": 0, "serving": 0, "cashier": 0})
    serving_times, line_first, staff_n = [], {}, defaultdict(int)
    for tid, pts in tracks.items():
        for p in pts:
            xz = (p["x"], p["z"])
            key = round(p["t"], 2)
            if cashier and dist(xz, cashier["pos"]) <= 1.0:
                staff_n[tid] += 1
                if tid == cash_id:
                    frame_counts[key]["cashier"] = 1
            if tid == cash_id:
                continue
            if dist(xz, serving) <= CELL_M:
                serving_times.append(p["t"])
                frame_counts[key]["serving"] = 1
            if in_rect(line_rect, *xz):
                line_first.setdefault(tid, p["t"])
    t_first, t_last = (times[0], times[-1]) if times else (0.0, 0.0)
    line_series = []
    for s in range(int(dur)):
        vals = [sum(1 for sp in waiting if sp["t0"] <= t <= sp["t1"]) for t in times if s <= t < s + 1]
        line_series.append(int(np.median(vals)) if vals else 0)
    busy = sum(1 for t in times if frame_counts.get(round(t, 2), {}).get("serving"))
    cash_frames = [frame_counts.get(round(t, 2), {}).get("cashier", 0) for t in times]
    occ = stints(sorted(set(round(t, 2) for t in serving_times)), gap=1.5)
    complete = [(s, e) for s, e in occ if s > t_first + 1 and e < t_last - 1 and e - s >= MIN_STINT_S]
    service = {
        "value_s": None, "samples": len(complete), "status": "not_measured",
        "why": f"needs {MIN_SERVICES} complete services in view; the clip shows {len(complete)}",
    }
    if len(complete) >= MIN_SERVICES:
        service = {"value_s": round(float(np.median([e - s for s, e in complete])), 1), "samples": len(complete),
                   "status": "measured", "why": "median of complete stints at the serving spot"}
    joins = sorted(t for t in line_first.values() if t > t_first + 2)
    arrivals = {
        "value_per_min": None, "samples": len(joins), "status": "not_measured",
        "why": f"needs {MIN_ARRIVALS} joins over at least {MIN_ARRIVAL_SPAN_S / 60:.0f} min; the clip is {dur:.0f} s",
    }
    if len(joins) >= MIN_ARRIVALS and dur >= MIN_ARRIVAL_SPAN_S:
        arrivals = {"value_per_min": round(60.0 * len(joins) / dur, 2), "samples": len(joins), "status": "measured",
                    "why": "first sightings in the line zone per minute"}
    if walk_speed is not None:
        walk = {"value_m_s": round(walk_speed, 2), "status": "measured",
                "why": f"median speed of {walkers} walking people; sizes from height and lens, about ±30 %"}
    else:
        walk = {"value_m_s": None, "status": "not_measured", "why": f"needs 3 people walking past; the clip shows {walkers}"}
    measured = {
        "observed": {
            "people_waiting_mean": round(float(np.mean(line_series)), 1) if line_series else 0.0,
            "people_waiting_max": max(line_series) if line_series else 0,
            "checkout_busy_pct": round(100.0 * busy / max(1, len(times))),
            "cashiers_on_duty": int(np.median(cash_frames)) if cash_frames else 0,
            "staff_tracks": sum(1 for n in staff_n.values() if n >= STILL_MIN_S * fps),
        },
        "service_time": service,
        "arrivals": arrivals,
        "walk_speed": walk,
        "people_tracked": len({b["id"] for b in doc["boxes"]}),
        "duration_s": round(dur, 1),
        "processed_fps": fps,
        "detector": doc.get("detector"),
        "tracker": doc.get("tracker"),
    }

    # ---- what we found, in owner words
    found = []
    if serving_seen:
        found.append({"what": "Checkout (where customers pay)", "source": "seen",
                      "detail": f"{plural(customers_served, 'customer', 'customers')} stopped here"})
    else:
        found.append({"what": "Checkout (where customers pay)", "source": "assumed",
                      "detail": "Nobody stood still long enough to show where customers pay; placed in the middle of the people seen"})
    if cashier:
        found.append({"what": "Cashier", "source": "seen",
                      "detail": f"stood behind the counter for {cashier['still_s']:.0f} s of the {dur:.0f} s clip"})
    else:
        found.append({"what": "Cashier", "source": "assumed", "detail": "No one stayed in one place long enough to be the cashier; the counter is placed behind the checkout"})
    found.append({"what": "Checkout counter", "source": "assumed",
                  "detail": f"Size assumed ({COUNTER_LEN_M} × {COUNTER_DEPTH_M} m); " + ("placed between the cashier and the customer" if cashier else "placed behind the checkout")})
    if line_seen:
        found.append({"what": "Line", "source": "seen",
                      "detail": f"{plural(line_people, 'person', 'people')} stopped to wait here" + (f", up to {measured['observed']['people_waiting_max']} at once" if measured["observed"]["people_waiting_max"] else "")})
    else:
        found.append({"what": "Line", "source": "assumed", "detail": "No one was seen waiting; a 3 m line is drawn behind the checkout"})
    if walk_seen and not walk_moved:
        found.append({"what": "Walkway", "source": "seen",
                      "detail": f"{plural(walkers, 'person', 'people')} walked through at about {walk_speed:.1f} m/s"})
    elif walk_seen:
        found.append({"what": "Walkway", "source": "assumed",
                      "detail": f"{plural(walkers, 'person', 'people')} walked through at about {walk_speed:.1f} m/s; drawn just beyond the end of the line so it does not cut through the checkout"})
    else:
        found.append({"what": "Walkway", "source": "assumed", "detail": "Not enough people were seen walking past; a 2 m walkway is drawn just beyond the end of the line"})
    if ent_seen:
        found.append({"what": "Entrance", "source": "seen",
                      "detail": f"{plural(len(votes[ent_side]), 'person', 'people')} first appeared on the {ent_side} side"})
    else:
        found.append({"what": "Entrance", "source": "assumed", "detail": f"No clear way in was seen; a door is placed on the {ent_side} side, near the end of the walkway"})
    found.append({"what": "Floor size", "source": "assumed",
                  "detail": f"{PW:g} × {PD:g} m, drawn around the checkout, line and walkway plus {MARGIN_M:g} m"})

    assumptions = [
        f"Sizes come from people's height ({PERSON_H_M:.2f} m) and a {HFOV_DEG:.0f}° lens: about ±30 %.",
        "The walls, door, counter size and walkway width are assumed; check them before saving.",
        "Drawn square to the line; real angles may differ.",
    ]
    if cam_moved:
        assumptions.append("The camera is drawn at the nearest edge of the plan; it stood outside the area drawn.")
    if stats["boxes"] and stats["touching_edge"]:
        assumptions.append(
            f"{round(100.0 * stats['touching_edge'] / stats['boxes'])} % of the people boxes were cut off by the edge of the picture, so their distance comes from the same person's other frames"
            + (f"; {stats['skipped']} could not be placed." if stats["skipped"] else ".")
        )
    if not ent_seen:
        assumptions.append("The entrance side is a guess: no clear place where people first appeared.")

    return {
        "space": space,
        "found": found,
        "measured": measured,
        "assumptions": assumptions,
        "entrance_side": ent_side,
        "entrance_source": "seen" if ent_seen else "assumed",
        "privacy": "The clip and the still frame are deleted after analysis; only positions and timestamps were kept.",
    }


def min_dist_to_side(side: str, pts, w, d) -> float:
    if not pts:
        return 1e9
    return min({"left": p[0], "right": w - p[0], "front": d - p[1], "back": p[1]}[side] for p in pts)


def nearest_side_to(pts, w, d) -> str:
    return min(SIDES, key=lambda s: min_dist_to_side(s, pts, w, d))

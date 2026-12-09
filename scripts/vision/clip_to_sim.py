"""Stage 2: boxes from detect_clip.py -> measured settings for the simulator + a dot replay.

    uv run python clip_to_sim.py --boxes .cache/clip/boxes.json --calib calib-auckland.json \
        --out ../../docs/results/clip-auckland --web ../../web/src/clips/clip-auckland.json

Input is box coordinates and timestamps only (no frames). Each setting is reported as
"measured" only when the clip shows enough complete events to measure it; otherwise it is null
with the reason, and the app keeps its own value. Nothing here is typed in.

Calibration (image space, pixels of the source video):
  zones.serving : polygon in front of the cashier (the customer being served stands here)
  zones.line    : polygon where this checkout's line stands (the serving spot excluded)
  zones.staff   : polygon behind the counter
  min_box_h     : boxes shorter than this are people at other checkouts / far away; ignored
  homography    : optional {image_points, floor_points} to get walking speed in m/s
"""

from __future__ import annotations

import argparse
import json
from collections import defaultdict
from pathlib import Path

import numpy as np

MIN_SERVICES = 2  # complete serving stints needed before service time counts as measured
MIN_ARRIVALS = 3  # joins at the back of the line needed before arrivals/min counts as measured
MIN_ARRIVAL_SPAN_S = 120.0
MIN_STINT_S = 3.0  # shorter presences at the serving spot are people passing, not a service


def inside(poly: list[list[float]], x: float, y: float) -> bool:
    """Ray-casting point-in-polygon."""
    hit = False
    n = len(poly)
    for i in range(n):
        x1, y1 = poly[i]
        x2, y2 = poly[(i + 1) % n]
        if (y1 > y) != (y2 > y) and x < x1 + (y - y1) * (x2 - x1) / (y2 - y1):
            hit = not hit
    return hit


def plural(n: int, one: str, many: str) -> str:
    return f"{n} {one if n == 1 else many}"


def zone_of(b: dict, calib: dict) -> str | None:
    cx, cy = (b["x1"] + b["x2"]) / 2, (b["y1"] + b["y2"]) / 2
    z = calib["zones"]
    if inside(z["staff"], cx, cy):
        return "staff"
    if b["y2"] - b["y1"] < calib.get("min_box_h", 0):
        return None
    for name in ("serving", "line"):
        if inside(z[name], cx, cy):
            return name
    return None


def stints(times: list[float], gap: float) -> list[tuple[float, float]]:
    """Merge sorted timestamps into continuous stretches (gap = longest allowed hole)."""
    out: list[tuple[float, float]] = []
    for t in times:
        if out and t - out[-1][1] <= gap:
            out[-1] = (out[-1][0], t)
        else:
            out.append((t, t))
    return out


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--boxes", required=True)
    ap.add_argument("--calib", required=True)
    ap.add_argument("--out", required=True, help="results folder (measured.json, line.csv)")
    ap.add_argument("--web", help="also write the app's copy (settings + dot replay)")
    a = ap.parse_args()

    d = json.loads(Path(a.boxes).read_text())
    calib = json.loads(Path(a.calib).read_text())
    times: list[float] = d["frame_times"]
    dt = 1.0 / d["processed_fps"]
    dur = (times[-1] + dt) if times else 0.0
    W, H = d["width"], d["height"]

    per_frame: dict[float, dict[str, int]] = defaultdict(lambda: defaultdict(int))
    serving_times: list[float] = []
    staff_tracks: set[int] = set()
    line_first: dict[int, float] = {}
    for b in d["boxes"]:
        z = zone_of(b, calib)
        if z is None:
            continue
        per_frame[round(b["t"], 2)][z] += 1
        if z == "serving":
            serving_times.append(b["t"])
        elif z == "staff":
            staff_tracks.add(b["id"])
        elif z == "line":
            line_first.setdefault(b["id"], b["t"])

    # people waiting per second (median of the frames in that second; a frame with nobody counts 0)
    line_series = []
    for s in range(int(dur)):
        vals = [per_frame.get(round(t, 2), {}).get("line", 0) for t in times if s <= t < s + 1]
        line_series.append(int(np.median(vals)) if vals else 0)
    serving_frames = sum(1 for t in times if per_frame.get(round(t, 2), {}).get("serving", 0) > 0)
    busy_pct = 100.0 * serving_frames / max(1, len(times))
    staff_frames = [per_frame.get(round(t, 2), {}).get("staff", 0) for t in times]
    cashiers = int(np.median(staff_frames)) if staff_frames else 0

    # service time: complete stints at the serving spot (starts after the clip starts, ends before
    # it ends). Track ids break up under occlusion, so stints come from occupancy, not ids.
    occ = stints(sorted(set(round(t, 2) for t in serving_times)), gap=1.5)
    complete = [(s, e) for s, e in occ if s > times[0] + 1 and e < times[-1] - 1 and e - s >= MIN_STINT_S]
    service = {
        "value_s": None,
        "samples": len(complete),
        "status": "not_measured",
        "why": f"needs {MIN_SERVICES} complete services in view; the clip shows {len(complete)} (the counter is busy the whole {dur:.0f} s)",
    }
    if len(complete) >= MIN_SERVICES:
        service = {
            "value_s": round(float(np.median([e - s for s, e in complete])), 1),
            "samples": len(complete),
            "status": "measured",
            "why": "median of complete stints at the serving spot",
        }

    # arrivals: people first seen in the line after the first few seconds (joins at the back)
    joins = sorted(t for t in line_first.values() if t > times[0] + 2)
    span = dur
    arrivals = {
        "value_per_min": None,
        "samples": len(joins),
        "status": "not_measured",
        "why": f"needs {MIN_ARRIVALS} joins over at least {MIN_ARRIVAL_SPAN_S / 60:.0f} min; the clip is {dur:.0f} s and tracker ids break up when people pass each other",
    }
    if len(joins) >= MIN_ARRIVALS and span >= MIN_ARRIVAL_SPAN_S:
        arrivals = {
            "value_per_min": round(60.0 * len(joins) / span, 2),
            "samples": len(joins),
            "status": "measured",
            "why": "first sightings in the line zone per minute",
        }

    walk = {"value_m_s": None, "status": "not_measured", "why": "no floor calibration: feet are out of frame at this camera angle"}
    if calib.get("homography"):
        walk["why"] = "homography given but walking speed is not implemented for image-only clips yet"

    mean_line = float(np.mean(line_series)) if line_series else 0.0
    measured = {
        "clip": calib.get("name", d["video"]),
        "source": calib.get("source"),
        "licence": calib.get("licence"),
        "duration_s": round(dur, 1),
        "processed_fps": d["processed_fps"],
        "detector": d.get("detector"),
        "tracker": d.get("tracker"),
        "people_tracked": len({b["id"] for b in d["boxes"]}),
        "privacy": "box coordinates and timestamps only; no frame, crop or image kept",
        "observed": {
            "people_waiting_mean": round(mean_line, 1),
            "people_waiting_max": max(line_series) if line_series else 0,
            "checkout_busy_pct": round(busy_pct),
            "cashiers_on_duty": cashiers,
            "staff_tracks": len(staff_tracks),
        },
        "service_time": service,
        "arrivals": arrivals,
        "walk_speed": walk,
        "line_per_second": line_series,
    }

    # what Simulate can start from. Inference, labelled as such: a counter busy all the time with a
    # line that neither grows nor empties means customers arrive about as fast as they are served.
    first = float(np.mean(line_series[:5])) if line_series else 0.0
    last = float(np.mean(line_series[-5:])) if line_series else 0.0
    steady = busy_pct >= 90 and abs(last - first) <= 1.0
    measured["sim_start"] = {
        "checkouts_open": max(1, cashiers),
        "people_in_line": round(mean_line),
        "service_s": service["value_s"],
        "customers_per_min": arrivals["value_per_min"],
        "steady_line": steady,
        "notes": [
            f"{plural(round(mean_line), 'person', 'people')} waiting on average (max {measured['observed']['people_waiting_max']}), counter busy {round(busy_pct)}% of the clip, {plural(max(1, cashiers), 'cashier', 'cashiers')} on duty: measured.",
            "Service time and arrivals were not seen in full in this clip, so Simulate keeps its own values for them."
            if service["value_s"] is None or arrivals["value_per_min"] is None
            else "Service time and arrivals measured from the clip.",
        ]
        + (["The line held steady while the counter stayed busy, so customers were arriving about as fast as one checkout serves (inference, not a measurement)."] if steady else []),
    }

    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    (out / "measured.json").write_text(json.dumps(measured, indent=1))
    (out / "line.csv").write_text("second,people_waiting\n" + "".join(f"{i},{v}\n" for i, v in enumerate(line_series)))
    print(json.dumps({k: v for k, v in measured.items() if k != "line_per_second"}, indent=1))

    if a.web:
        # dot replay in normalised image space (0..1) at the box centre (feet are often out of frame)
        replay = []
        for b in d["boxes"]:
            z = zone_of(b, calib)
            if z is None:
                continue
            replay.append([round(b["t"], 1), b["id"], round((b["x1"] + b["x2"]) / 2 / W, 3), round((b["y1"] + b["y2"]) / 2 / H, 3), {"serving": "p", "line": "l", "staff": "c"}[z]])
        web = {k: measured[k] for k in ("clip", "source", "licence", "duration_s", "people_tracked", "privacy", "observed", "service_time", "arrivals", "walk_speed", "sim_start", "line_per_second")}
        web["zones"] = {k: [[round(x / W, 3), round(y / H, 3)] for x, y in v] for k, v in calib["zones"].items()}
        web["aspect"] = round(W / H, 4)
        web["replay"] = replay
        Path(a.web).parent.mkdir(parents=True, exist_ok=True)
        Path(a.web).write_text(json.dumps(web, separators=(",", ":")))
        print(f"web copy: {a.web} ({len(replay)} points)")


if __name__ == "__main__":
    main()

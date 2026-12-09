"""D2: clip -> person detection -> tracking -> metres -> Flowline zone records.

  uv run python pipeline.py --video clip.mp4 --calib calib.json --out out_dir [--window 60] [--fps 4]

Privacy: frames live only in memory. Output is two JSON files with counts, positions (metres) and
timestamps: `records.json` (Flowline record format) and `tracks.json` ([{id, t, x, y}]), plus
`summary.json` (run facts, counts per sampled frame). No frame, crop or image is ever written.

Calibration JSON (all coordinates in the stated unit, never pixels on the floor side):
  {"image_points": [[px,py] x4], "floor_points": [[x_m,y_m] x4],
   "zones": {"entry": [[x,y]...], "checkout_a": [[x,y]...], "passage": [[x,y]...]},   # metres
   "queue_zone": "checkout_a", "passage_zone": "passage", "entry_zone": "entry",
   "start_clock": "12:05:00", "note": "free text, e.g. which points are assumed"}

Definitions (window = W seconds, scaled to per-minute where named so):
  waiting_est        people inside the zone with speed < 0.25 m/s at the last sample of the window
  arrivals_per_min   tracks whose floor point moved from outside to inside the zone, per minute
  passing_per_min    tracks that were inside the zone while moving >= 0.4 m/s, per minute
  passage_overlap_s  seconds of the window in which a stationary person stands inside the passage zone
  confidence         mean detector score of the detections that fed the window
  status             ok | uncertain (low score or sparse sampling) | unknown (no frames in the window)
"""

import argparse
import json
import time
from collections import defaultdict
from pathlib import Path

import cv2
import numpy as np

PERSON = 1  # COCO id used by RF-DETR
STILL_MPS, MOVING_MPS, SPEED_SPAN_S = 0.25, 0.4, 2.0


def point_in_poly(poly: np.ndarray, x: float, y: float) -> bool:
    return cv2.pointPolygonTest(poly.astype(np.float32), (float(x), float(y)), False) >= 0


def clock(start: str, t: float, with_frac=False) -> str:
    h, m, s = (int(v) for v in start.split(":"))
    tot = h * 3600 + m * 60 + s + t
    h, m = int(tot // 3600) % 24, int(tot % 3600 // 60)
    sec = tot % 60
    return f"{h:02d}:{m:02d}:{sec:04.1f}" if with_frac else f"{h:02d}:{m:02d}"


def build_records(tracks, calib, window_s, t_end, frame_times, frame_scores, fps):
    """tracks: id -> list of (t, x, y). Returns list of record dicts for every zone and window."""
    zones = {k: np.array(v, dtype=np.float32) for k, v in calib["zones"].items()}
    passage = calib.get("passage_zone")
    out = []
    n_win = max(1, int(np.ceil(t_end / window_s)))
    for w in range(n_win):
        t0, t1 = w * window_s, (w + 1) * window_s
        ft = [t for t in frame_times if t0 <= t < t1]
        scores = [s for t, ss in zip(frame_times, frame_scores) if t0 <= t < t1 for s in ss]
        # The brief's sample is "12:05-12:06"; for a short demo window, include seconds so the
        # two ends never read the same (e.g. "12:00:00-12:00:10").
        label = f"{clock(calib['start_clock'], t0, window_s < 60)}-{clock(calib['start_clock'], t1, window_s < 60)}"
        for zname, poly in zones.items():
            if not ft:
                out.append({"window": label, "zone": zname, "waiting_est": None, "arrivals_per_min": None,
                            "passing_per_min": None, "passage_overlap_s": None,
                            "frame_ts": None, "confidence": 0.0, "status": "unknown"})
                continue
            arrivals, passing = 0, 0
            still_at_end = 0
            last_t = ft[-1]
            still_times = set()
            for pts in tracks.values():
                inside_prev = None
                counted_pass = False
                for i, (t, x, y) in enumerate(pts):
                    if not (t0 <= t < t1):
                        inside_prev = point_in_poly(poly, x, y) if t < t0 else inside_prev
                        continue
                    ins = point_in_poly(poly, x, y)
                    # speed over the last ~2 s
                    j = i
                    while j > 0 and t - pts[j - 1][0] <= SPEED_SPAN_S:
                        j -= 1
                    span = t - pts[j][0]
                    v = float(np.hypot(x - pts[j][1], y - pts[j][2]) / span) if span >= 1.0 else None
                    if ins and inside_prev is False:
                        arrivals += 1
                    if ins and v is not None and v >= MOVING_MPS and not counted_pass:
                        passing += 1
                        counted_pass = True
                    if ins and v is not None and v < STILL_MPS:
                        if t >= last_t - 1.0 / fps - 1e-6:
                            still_at_end += 1
                    inside_prev = ins
            # passage overlap: seconds with a stationary person in the passage zone (queue spilling into it)
            if passage and passage in zones:
                pz = zones[passage]
                for pts in tracks.values():
                    for i, (t, x, y) in enumerate(pts):
                        if t0 <= t < t1 and point_in_poly(pz, x, y):
                            j = i
                            while j > 0 and t - pts[j - 1][0] <= SPEED_SPAN_S:
                                j -= 1
                            span = t - pts[j][0]
                            if span >= 1.0 and np.hypot(x - pts[j][1], y - pts[j][2]) / span < STILL_MPS:
                                still_times.add(round(t, 3))
            overlap = len(still_times) / fps
            covered = (ft[-1] - ft[0]) if len(ft) > 1 else 0.0
            conf = float(np.mean(scores)) if scores else 0.0
            sparse = covered < 0.5 * min(window_s, t_end - t0)
            status = "ok" if (conf >= 0.5 and not sparse) else "uncertain"
            scale = 60.0 / min(window_s, max(t_end - t0, 1e-6))
            out.append({"window": label, "zone": zname, "waiting_est": int(still_at_end),
                        "arrivals_per_min": round(arrivals * scale), "passing_per_min": round(passing * scale),
                        "passage_overlap_s": round(overlap), "frame_ts": clock(calib["start_clock"], last_t, True),
                        "confidence": round(conf, 2), "status": status})
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--video", required=True)
    ap.add_argument("--calib", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--window", type=float, default=60.0, help="record window, seconds")
    ap.add_argument("--fps", type=float, default=4.0, help="processed frames per second")
    ap.add_argument("--model", default="nano", choices=["nano", "small", "medium"])
    ap.add_argument("--threshold", type=float, default=0.3)
    ap.add_argument("--max-seconds", type=float, default=0.0)
    ap.add_argument("--threads", type=int, default=2)
    ap.add_argument("--count-at", default="", help="comma list of seconds: save detection COUNTS for those frames")
    a = ap.parse_args()

    import torch

    import count_accuracy as ca
    from tracker import ByteLikeTracker

    torch.set_num_threads(a.threads)
    calib = json.loads(Path(a.calib).read_text())
    H, _ = cv2.findHomography(np.array(calib["image_points"], np.float32), np.array(calib["floor_points"], np.float32))
    model = ca.make_model(a.model)
    cap = cv2.VideoCapture(a.video)
    src_fps = cap.get(cv2.CAP_PROP_FPS) or 25.0
    total = int(cap.get(cv2.CAP_PROP_FRAME_COUNT))
    step = max(1, round(src_fps / a.fps))
    eff_fps = src_fps / step
    tracker = ByteLikeTracker(high=0.5, low=a.threshold, new_min=0.45, max_lost=int(eff_fps * 3))
    tracks = defaultdict(list)
    frame_times, frame_scores, det_counts = [], [], {}
    want = {round(float(s), 1) for s in a.count_at.split(",") if s}
    t_run, n_proc, idx = time.perf_counter(), 0, 0
    while True:
        ok, frame = cap.read()
        if not ok:
            break
        t = idx / src_fps
        if a.max_seconds and t > a.max_seconds:
            break
        if idx % step == 0:
            det = model.predict(cv2.cvtColor(frame, cv2.COLOR_BGR2RGB), threshold=a.threshold)
            keep = det.class_id == PERSON
            boxes, conf = det.xyxy[keep], det.confidence[keep]
            frame_times.append(t)
            frame_scores.append([float(c) for c in conf])
            if any(abs(t - s) < 0.5 / eff_fps for s in want):
                det_counts[f"{t:.1f}"] = int(len(conf))
            ids, tb = tracker.update(boxes, conf)
            if len(ids):
                feet = np.stack([(tb[:, 0] + tb[:, 2]) / 2, tb[:, 3]], 1).astype(np.float32)
                fl = cv2.perspectiveTransform(feet[None], H)[0]
                for tid, (x, y) in zip(ids, fl):
                    tracks[int(tid)].append((round(t, 2), float(x), float(y)))
            n_proc += 1
        idx += 1
    cap.release()
    elapsed = time.perf_counter() - t_run
    t_end = frame_times[-1] + 1.0 / eff_fps if frame_times else 0.0

    records = build_records(tracks, calib, a.window, t_end, frame_times, frame_scores, eff_fps)
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    (out / "records.json").write_text(json.dumps(records, indent=1))
    flat = [{"id": tid, "t": t, "x": round(x, 2), "y": round(y, 2)} for tid, pts in sorted(tracks.items()) for t, x, y in pts]
    (out / "tracks.json").write_text(json.dumps(flat))
    long_tracks = [k for k, v in tracks.items() if len(v) >= 3]
    summary = {
        "video": Path(a.video).name, "src_fps": src_fps, "frames_total": total, "processed_fps": eff_fps,
        "frames_processed": n_proc, "duration_s": round(t_end, 1), "detector": f"RF-DETR {a.model} (Apache-2.0), CPU",
        "tracker": "tracker.py: own ByteTrack-style two-stage IoU tracker (scipy Hungarian)", "threshold": a.threshold,
        "runtime_s": round(elapsed, 1), "runtime_per_processed_frame_s": round(elapsed / max(n_proc, 1), 2),
        "tracks_total": len(tracks), "tracks_ge3_samples": len(long_tracks),
        "max_dets_in_a_frame": max((len(s) for s in frame_scores), default=0),
        "detections_per_frame_median": float(np.median([len(s) for s in frame_scores])) if frame_scores else 0,
        "detection_counts_at_sampled_seconds": det_counts,
        "privacy": "no frames, crops or images written; JSON of counts/metres/timestamps only",
    }
    (out / "summary.json").write_text(json.dumps(summary, indent=1))
    print(json.dumps(summary, indent=1))


if __name__ == "__main__":
    main()

"""Clip -> draft floor plan. Detect + track people, blur one still, write draft.json.

  uv run python analyze_clip.py --video clip.mp4 --out <job_dir> [--fps 3] [--model small] [--max-seconds 120]
  uv run python analyze_clip.py --video clip.mp4 --out <job_dir> --boxes boxes.json   (skip detection)

Writes in <job_dir>: progress.json, boxes.json (box coordinates + timestamps only), draft.json and
still.png (the ONLY image: every person blurred, faces pixelated; the server deletes it after use).
Exit 0 on success (progress stage "done"); on failure progress stage "error" and exit 1.
"""

import argparse
import json
import os
import sys
import time
import traceback
from pathlib import Path

import numpy as np

PERSON = 1  # COCO id used by RF-DETR
MAX_STILL_SIDE = 512  # px, long side of the still sent to the AI
GLOBAL_BLUR_K = 5  # light blur over the whole still: a person the detector missed is not sharp


class Progress:
    def __init__(self, out: Path):
        self.out = out

    def write(self, stage: str, pct: float, message: str) -> None:
        tmp = self.out / "progress.tmp"
        tmp.write_text(json.dumps({"stage": stage, "pct": int(max(0, min(100, round(pct)))), "message": message}))
        os.replace(tmp, self.out / "progress.json")


def finish_still(img):
    """Last step before the still is saved for the AI: downscale so the long side is <= 512 px, then
    blur the whole picture lightly. The box blur only covers people the detector found; this makes a
    missed person small and soft too (no face or text can be read at this size)."""
    import cv2

    h, w = img.shape[:2]
    scale = MAX_STILL_SIDE / max(h, w)
    if scale < 1.0:
        img = cv2.resize(img, (max(1, round(w * scale)), max(1, round(h * scale))), interpolation=cv2.INTER_AREA)
    return cv2.GaussianBlur(img, (GLOBAL_BLUR_K, GLOBAL_BLUR_K), 0)


def blur_people(frame, boxes):
    """Blur every box (+10 %) hard and pixelate its top 30 % (the face) to 12x12 blocks, then
    downscale and lightly blur the whole still (finish_still)."""
    import cv2

    H, W = frame.shape[:2]
    img = frame.copy()
    for x1, y1, x2, y2 in boxes:
        bw, bh = x2 - x1, y2 - y1
        ex1, ey1 = max(0, int(x1 - 0.1 * bw)), max(0, int(y1 - 0.1 * bh))
        ex2, ey2 = min(W, int(x2 + 0.1 * bw)), min(H, int(y2 + 0.1 * bh))
        if ex2 - ex1 < 2 or ey2 - ey1 < 2:
            continue
        k = max(51, int(max(ex2 - ex1, ey2 - ey1) / 3))
        k += 1 - k % 2  # odd
        roi = img[ey1:ey2, ex1:ex2]
        roi = cv2.GaussianBlur(roi, (k, k), 0)
        fh = max(2, int((ey2 - ey1) * 0.3))
        face = roi[:fh]
        small = cv2.resize(face, (12, 12), interpolation=cv2.INTER_AREA)
        roi[:fh] = cv2.resize(small, (face.shape[1], face.shape[0]), interpolation=cv2.INTER_NEAREST)
        img[ey1:ey2, ex1:ex2] = roi
    return finish_still(img)


def detect(a, out: Path, prog: Progress) -> dict:
    import cv2
    import torch

    import count_accuracy as ca
    from tracker import ByteLikeTracker

    cap = cv2.VideoCapture(a.video)
    if not cap.isOpened():
        raise RuntimeError("This video could not be opened. Try an MP4 recorded by a phone or camera.")
    torch.set_num_threads(a.threads)
    prog.write("detect", 0, "Loading the people detector")
    model = ca.make_model(a.model)
    src_fps = cap.get(cv2.CAP_PROP_FPS) or 25.0
    w, h = int(cap.get(cv2.CAP_PROP_FRAME_WIDTH)), int(cap.get(cv2.CAP_PROP_FRAME_HEIGHT))
    n_src = cap.get(cv2.CAP_PROP_FRAME_COUNT) or 0
    limit_s = min(a.max_seconds, n_src / src_fps) if n_src > 0 else a.max_seconds
    step = max(1, round(src_fps / a.fps))
    eff_fps = src_fps / step
    tracker = ByteLikeTracker(high=0.5, low=a.threshold, new_min=0.45, max_lost=int(eff_fps * 2))
    boxes_out, frame_times, idx, t0 = [], [], 0, time.perf_counter()
    best_n, best_frame, best_boxes = -1, None, []
    while True:
        ok, frame = cap.read()
        if not ok or idx / src_fps > a.max_seconds:
            break
        if idx % step == 0:
            t = idx / src_fps
            det = model.predict(cv2.cvtColor(frame, cv2.COLOR_BGR2RGB), threshold=a.threshold)
            keep = det.class_id == PERSON
            dxy, dconf = det.xyxy[keep], det.confidence[keep]
            ids, tb = tracker.update(dxy, dconf)
            for tid, b in zip(ids, tb):
                sc = 0.0
                if len(dconf):
                    c = (dxy[:, :2] + dxy[:, 2:]) / 2
                    bc = (b[:2] + b[2:]) / 2
                    sc = float(dconf[((c - bc) ** 2).sum(1).argmin()])
                boxes_out.append({"id": int(tid), "t": round(t, 2), "x1": round(float(b[0]), 1), "y1": round(float(b[1]), 1),
                                  "x2": round(float(b[2]), 1), "y2": round(float(b[3]), 1), "score": round(sc, 3)})
            frame_times.append(round(t, 2))
            if len(dxy) > best_n:  # most people; ties keep the earliest
                best_n = len(dxy)
                best_frame = frame.copy()
                best_boxes = [list(map(float, r)) for r in dxy] + [list(map(float, r)) for r in tb]
            if len(frame_times) % 10 == 0:
                prog.write("detect", 90.0 * min(1.0, t / max(limit_s, 1e-6)), f"Finding people: {t:.0f} s of {limit_s:.0f} s")
        idx += 1
    cap.release()
    if not frame_times:
        raise RuntimeError("No frames could be read from this video.")
    doc = {
        "video": Path(a.video).name, "width": w, "height": h, "src_fps": src_fps, "processed_fps": round(eff_fps, 3),
        "frame_times": frame_times, "detector": f"RF-DETR {a.model} (Apache-2.0), CPU, threshold {a.threshold}",
        "tracker": "tracker.py (ByteTrack-style two-stage IoU, scipy Hungarian)",
        "runtime_s": round(time.perf_counter() - t0, 1), "boxes": boxes_out,
        "privacy": "box coordinates and timestamps only; no frame, crop or image written",
    }
    if best_frame is not None and best_n > 0:
        import cv2 as _cv2

        _cv2.imwrite(str(out / "still.png"), blur_people(best_frame, best_boxes))
    return doc


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--video", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--fps", type=float, default=3.0)
    ap.add_argument("--model", default="small", choices=["nano", "small", "medium"])
    ap.add_argument("--max-seconds", type=float, default=120.0)
    ap.add_argument("--threshold", type=float, default=0.3)
    ap.add_argument("--threads", type=int, default=4)
    ap.add_argument("--boxes", help="use this boxes.json instead of running detection (no still.png)")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    prog = Progress(out)
    t_start = time.perf_counter()
    try:
        if a.boxes:
            doc = json.loads(Path(a.boxes).read_text())
            print("note: --boxes given, detection skipped, still.png not written")
            prog.write("detect", 90, "Using saved positions")
        else:
            doc = detect(a, out, prog)
        (out / "boxes.json").write_text(json.dumps(doc))
        prog.write("layout", 92, "Drawing the floor plan")
        from layout_from_tracks import analyze

        draft = analyze(doc, Path(a.video).stem)
        (out / "draft.json").write_text(json.dumps(draft, indent=1))
        prog.write("done", 100, "Done")
    except Exception as e:  # plain message for the owner; details on stderr
        traceback.print_exc()
        msg = str(e) if isinstance(e, (ValueError, RuntimeError)) else "Something went wrong while reading this clip."
        prog.write("error", 0, msg)
        return 1
    s = draft["space"]
    print(json.dumps({
        "runtime_s": round(time.perf_counter() - t_start, 1),
        "plan_m": [s["width_m"], s["depth_m"]],
        "found": draft["found"],
        "measured": draft["measured"],
        "assumptions": draft["assumptions"],
        "entrance": [draft["entrance_side"], draft["entrance_source"]],
    }, indent=1))
    return 0


if __name__ == "__main__":
    sys.exit(main())

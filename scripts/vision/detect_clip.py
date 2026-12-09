"""Stage 1 of clip -> simulator: person detection + tracking, image space.

  uv run python detect_clip.py --video clip.mp4 --out .cache/clip/boxes.json [--fps 5] [--model small]

Writes one JSON with the clip facts and every tracked box: [{id, t, x1, y1, x2, y2, score}] in
pixels. It is an intermediate file kept in the git-ignored .cache/: no frame, crop or image is
written, only box coordinates and timestamps. `clip_to_sim.py` turns it into metres and the
measured simulator settings, so the slow detector runs once per clip.
"""

import argparse
import json
import time
from pathlib import Path

import cv2

PERSON = 1  # COCO id used by RF-DETR


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--video", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--fps", type=float, default=5.0, help="processed frames per second")
    ap.add_argument("--model", default="small", choices=["nano", "small", "medium"])
    ap.add_argument("--threshold", type=float, default=0.3)
    ap.add_argument("--threads", type=int, default=4)
    a = ap.parse_args()

    import torch

    import count_accuracy as ca
    from tracker import ByteLikeTracker

    torch.set_num_threads(a.threads)
    model = ca.make_model(a.model)
    cap = cv2.VideoCapture(a.video)
    src_fps = cap.get(cv2.CAP_PROP_FPS) or 25.0
    w, h = int(cap.get(cv2.CAP_PROP_FRAME_WIDTH)), int(cap.get(cv2.CAP_PROP_FRAME_HEIGHT))
    step = max(1, round(src_fps / a.fps))
    eff_fps = src_fps / step
    tracker = ByteLikeTracker(high=0.5, low=a.threshold, new_min=0.45, max_lost=int(eff_fps * 2))
    boxes_out, frame_times, idx, t0 = [], [], 0, time.perf_counter()
    while True:
        ok, frame = cap.read()
        if not ok:
            break
        if idx % step == 0:
            t = idx / src_fps
            det = model.predict(cv2.cvtColor(frame, cv2.COLOR_BGR2RGB), threshold=a.threshold)
            keep = det.class_id == PERSON
            ids, tb = tracker.update(det.xyxy[keep], det.confidence[keep])
            conf = det.confidence[keep]
            for tid, b in zip(ids, tb):
                # score of the detection this box came from (nearest by IoU proxy: centre distance)
                sc = float(conf.max()) if len(conf) else 0.0
                if len(conf):
                    c = (det.xyxy[keep][:, :2] + det.xyxy[keep][:, 2:]) / 2
                    bc = (b[:2] + b[2:]) / 2
                    sc = float(conf[((c - bc) ** 2).sum(1).argmin()])
                boxes_out.append({"id": int(tid), "t": round(t, 2), "x1": round(float(b[0]), 1), "y1": round(float(b[1]), 1),
                                  "x2": round(float(b[2]), 1), "y2": round(float(b[3]), 1), "score": round(sc, 3)})
            frame_times.append(round(t, 2))
            if len(frame_times) % 25 == 0:
                print(f"  {t:5.1f} s  {len(frame_times)} frames  {time.perf_counter() - t0:5.0f} s", flush=True)
        idx += 1
    cap.release()
    out = Path(a.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    doc = {
        "video": Path(a.video).name, "width": w, "height": h, "src_fps": src_fps, "processed_fps": round(eff_fps, 3),
        "frame_times": frame_times, "detector": f"RF-DETR {a.model} (Apache-2.0), CPU, threshold {a.threshold}",
        "tracker": "tracker.py (ByteTrack-style two-stage IoU, scipy Hungarian)",
        "runtime_s": round(time.perf_counter() - t0, 1), "boxes": boxes_out,
        "privacy": "box coordinates and timestamps only; no frame, crop or image written",
    }
    out.write_text(json.dumps(doc))
    print(json.dumps({k: v for k, v in doc.items() if k not in ("boxes", "frame_times")} | {"boxes": len(boxes_out), "frames": len(frame_times), "tracks": len({b["id"] for b in boxes_out})}, indent=1))


if __name__ == "__main__":
    main()

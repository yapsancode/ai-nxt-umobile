"""D1: person-detector count accuracy on the CUHK Mall dataset (inside the dataset ROI).

Ground truth = hand-labelled head points inside the ROI. Prediction = RF-DETR (Apache-2.0)
person boxes whose foot-centre (bottom-middle) OR centre lies inside the ROI mask.
Nothing is written but numbers. Usage:
  uv run python count_accuracy.py --data .cache/mall/mall_dataset --out ../../docs/results \
      [--model small] [--threshold 0.5] [--every 1]
"""

import argparse
import csv
import json
import time
from pathlib import Path

import cv2
import numpy as np
import scipy.io as sio

PERSON = 1  # COCO class id used by RF-DETR




def load_roi(root: Path) -> np.ndarray:
    r = sio.loadmat(str(root / "perspective_roi.mat"))["roi"]
    m = r[0, 0]["mask"]
    while m.dtype == object:
        m = m[0, 0]
    return m.astype(bool)


def make_model(name: str):
    import rfdetr

    cls = {"nano": rfdetr.RFDETRNano, "small": rfdetr.RFDETRSmall, "medium": rfdetr.RFDETRMedium,
           "base": rfdetr.RFDETRBase, "large": rfdetr.RFDETRLarge}[name]
    return cls()


def inside(mask, x, y):
    h, w = mask.shape
    xi, yi = int(round(x)), int(round(y))
    return 0 <= xi < w and 0 <= yi < h and bool(mask[yi, xi])


def band_of(c, edges):
    for i, (lo, hi) in enumerate(edges):
        if lo <= c < hi:
            return i
    return len(edges) - 1


def metrics(gt, pr):
    gt, pr = np.asarray(gt, float), np.asarray(pr, float)
    err = pr - gt
    nz = gt > 0
    return {
        "frames": int(len(gt)),
        "mae": float(np.mean(np.abs(err))),
        "rmse": float(np.sqrt(np.mean(err**2))),
        "mape_pct": float(np.mean(np.abs(err[nz]) / gt[nz]) * 100) if nz.any() else None,
        "bias": float(np.mean(err)),
        "mean_gt": float(gt.mean()),
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--data", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--model", default="small")
    ap.add_argument("--threshold", type=float, default=0.5)
    ap.add_argument("--every", type=int, default=1)
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--shard", type=int, default=0, help="this worker's index (parallel runs)")
    ap.add_argument("--nshards", type=int, default=1)
    ap.add_argument("--threads", type=int, default=1, help="torch threads per worker")
    ap.add_argument("--parts", default="", help="merge mode: dir holding _part*.csv from shard runs")
    a = ap.parse_args()
    root, out = Path(a.data), Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    csv_path = out / "count-accuracy.csv"
    rows, times = [], []

    if a.parts:
        for p in sorted(Path(a.parts).glob("_part*.csv")):
            with open(p) as f:
                r = csv.reader(f)
                next(r)
                rows += [(int(x[0]), int(x[1]), int(x[2]), int(x[3]), float(x[4])) for x in r]
        rows.sort()
        times = [r[4] for r in rows]
        idxs = [r[0] - 1 for r in rows]
    else:
        import torch

        torch.set_num_threads(a.threads)
        roi = load_roi(root)
        gt = sio.loadmat(str(root / "mall_gt.mat"))
        locs = gt["frame"][0]
        model = make_model(a.model)
        idxs = list(range(0, 2000, a.every))
        if a.limit:
            idxs = idxs[: a.limit]
        idxs = idxs[a.shard :: a.nshards]
        if a.nshards > 1:
            csv_path = out / f"_part{a.shard}.csv"
    for n, i in enumerate([] if a.parts else idxs):
        img = cv2.imread(str(root / "frames" / f"seq_{i + 1:06d}.jpg"))
        g = 0
        pts = locs[i]["loc"][0, 0]
        for x, y in pts:
            g += inside(roi, x, y)
        t0 = time.perf_counter()
        det = model.predict(cv2.cvtColor(img, cv2.COLOR_BGR2RGB), threshold=a.threshold)
        dt = time.perf_counter() - t0
        times.append(dt)
        p, raw = 0, 0
        for (x1, y1, x2, y2), cid in zip(det.xyxy, det.class_id):
            if int(cid) != PERSON:
                continue
            raw += 1
            if inside(roi, (x1 + x2) / 2, y2 - 1) or inside(roi, (x1 + x2) / 2, (y1 + y2) / 2):
                p += 1
        rows.append((i + 1, g, p, raw, round(dt, 3)))
        if n % 50 == 0:
            print(f"{n}/{len(idxs)} gt={g} pred={p} {dt:.2f}s", flush=True)

    with open(csv_path, "w", newline="") as f:
        w = csv.writer(f)
        w.writerow(["frame", "gt_in_roi", "pred_in_roi", "pred_all_person", "detector_s"])
        w.writerows(rows)
    if a.nshards > 1 and not a.parts:
        return  # shard worker: merge later with --parts

    gts = np.array([r[1] for r in rows])
    prs = np.array([r[2] for r in rows])
    overall = metrics(gts, prs)
    q = np.quantile(gts, [1 / 3, 2 / 3])  # terciles of the ground-truth count
    edges = [(-1, q[0]), (q[0], q[1]), (q[1], 1e9)]
    names = ["low", "medium", "high"]
    by_band = []
    for k, (lo, hi) in enumerate(edges):
        sel = (gts > lo) & (gts <= hi) if k else (gts <= hi)
        if sel.any():
            m = metrics(gts[sel], prs[sel])
            m.update(band=names[k], gt_range=[int(gts[sel].min()), int(gts[sel].max())])
            by_band.append(m)
    res = {
        "dataset": "CUHK Mall (2000 frames 640x480, head-point labels, perspective ROI)",
        "licence_note": "Research use only. Cite Chen, Loy, Gong, Xiang, 'Feature Mining for Localised Crowd Counting', "
        "BMVC 2012; Chen, Gong, Xiang, Loy, 'Cumulative Attribute Space for Age and Crowd Density Estimation', CVPR 2013. "
        "Dataset not redistributed here; downloaded from the official CUHK page.",
        "detector": f"RF-DETR {a.model} (Apache-2.0, rfdetr package, COCO pretrained, person class), threshold {a.threshold}, CPU",
        "count_rule": "box bottom-centre or centre inside the ROI mask",
        "band_rule": "terciles of ground-truth count per frame",
        "frames": len(rows),
        "frame_selection": "all 2000 frames" if a.every == 1 and not a.limit else f"every {a.every}th frame starting at 1, {len(rows)} frames",
        "mae": overall["mae"],
        "rmse": overall["rmse"],
        "mape": overall["mape_pct"],
        "mape_unit": "percent",
        "bias": overall["bias"],
        "mean_gt_count": overall["mean_gt"],
        "runtime_per_frame_s": {"mean": float(np.mean(times)), "median": float(np.median(times)), "p95": float(np.quantile(times, 0.95))},
        "by_band": by_band,
        "per_frame_csv": "count-accuracy.csv",
    }
    (out / "count-accuracy.json").write_text(json.dumps(res, indent=2))
    print(json.dumps(res, indent=2))


if __name__ == "__main__":
    main()

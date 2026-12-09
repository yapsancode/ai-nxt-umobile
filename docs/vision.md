# Real footage: what we measured, and the video-to-records pipeline

Everything here lives under `scripts/vision/` (Python, managed with `uv`). Downloads, model
weights and the `.venv/` are git-ignored; no video, frame, crop or face is stored in the repo.
Only counts, positions in metres and timestamps are written out.

## Setup

```
cd scripts/vision
uv sync
uv run python count_accuracy.py --out ../../docs/results/count-accuracy.json --frames all
uv run python pipeline.py --video <clip.mp4> --calib calib-meva.json --out ../../docs/results/pipeline-demo --max-seconds 20
```

Python 3.12 is pinned (RF-DETR / torch wheels). CPU only; no GPU is required, but it is slow.

## D1 — Count accuracy against hand labels

Dataset: **CUHK Mall dataset**, 2,000 frames at 640×480 from a public webcam over a mall walkway,
with the head position of every pedestrian labelled (over 60,000 labels). It comes with a
perspective ROI. **Research use only, not commercial**; cite:

- Chen, Loy, Gong, Xiang, *Feature Mining for Localised Crowd Counting*, BMVC 2012.
- Chen, Gong, Xiang, Loy, *Cumulative Attribute Space for Age and Crowd Density Estimation*, CVPR 2013.

Detector: **RF-DETR small** (Apache-2.0, `rfdetr`, COCO-pretrained person class), confidence 0.3,
CPU. A detection counts if its bottom-centre or centre lies inside the ROI mask; the ground truth
is the head dots inside the same ROI. No fine-tuning, no per-camera calibration — this is a plain
off-the-shelf baseline, which is what the brief's "compare estimated counts with the labels" asks
for.

Result on all 2,000 frames (`docs/results/count-accuracy.json`, per-frame
`count-accuracy.csv`):

| Measure | Value |
|---|---|
| MAE | **10.02 people/frame** |
| RMSE | 11.12 |
| MAPE | **30.5%** |
| Bias | −9.98 (it undercounts) |
| Mean ground-truth count | 31.16 |
| Runtime | 2.74 s/frame mean on CPU |

By density: low (13–29 people) MAE 5.69 / 22.9% · medium (29–34) MAE 9.94 / 31.6% ·
high (35–53) MAE 15.30 / 38.5%.

**Honest reading:** the off-the-shelf detector undercounts, and the error gets worse as the crowd
gets denser — the exact case Flowline cares about. So this is a *baseline*, not a claim that our
counting is good. It shows the brief's evaluation method works end to end. The next step is to
threshold-tune and calibrate to the camera, or use a dedicated crowd counter; those numbers would
come from a re-run, never be typed in. For the demo, the live numbers come from the simulator
and are labelled **SCENARIO**.

## D2 — Clip → tracks → metres → Flowline records

`pipeline.py`: video → RF-DETR person detections → a small two-stage IoU tracker
(`tracker.py`, ByteTrack-style with a scipy Hungarian match) → 4-point homography from a
calibration JSON → positions in metres → per-zone records in the brief's record shape.

`calib-meva.json` is an **assumed** 12 × 8 m mapping for a demo clip: four image points, four
floor points, a start clock, and three zone polygons (queue, passage, entry). In a real space the
owner measures two distances and clicks the four points; the calibration is then theirs.

Demo clip: `ex007-embrace-interaction.mp4` from **MEVA** (Kitware / IARPA DIVA, CC BY 4.0,
https://mevadata.org). First 20 s, 2 processed frames/s, RF-DETR nano, threshold 0.3.
Outputs are in `docs/results/pipeline-demo/`: `records.json`, `tracks.json`, `summary.json`.

- 27 frames processed, 22 tracks, 20 with at least 3 samples, 11.3 s runtime (CPU).
- A record looks like `{"window":"12:00:00.0-12:00:10.0","zone":"queue","waiting_est":2,
  "arrivals_per_min":0,"passing_per_min":6,"passage_overlap_s":1,"frame_ts":"12:00:09.6",
  "confidence":0.65,"status":"ok"}`.
- Missing counts are `null` with `"status":"unknown"`, never 0.
- The zones are assumed for the demo; the counts are what the detector actually saw.

Privacy: no frames, crops or images are written; `summary.json` states this explicitly.

## D3 — Can the CodeBuddy CLI see an image?

**Yes.** In headless mode, referring to an image with `@<file>` in the prompt reaches the model as
`input_image`. Test: two synthetic 64×64 PNGs (a red square on blue, a green square on yellow)
were read by the CLI, which answered "Red square, blue background." and "Central square is green;
background is yellow." A missing `@nothere.png` produced "I can't inspect it." The JSON dumps are
in `scripts/vision/.cache/d3/o1.json`–`o3.json` (git-ignored cache).

That means HY4 *could* draft a floor plan from one video frame through the CLI we already use
(no TokenHub key needed). It still cannot know metres from a perspective view: a person must give
two measured distances and fix the draft in the floor-plan editor. This is planned, not built.

## Limits

- Mall-dataset accuracy is on a research-only dataset; do not ship it in a commercial product.
- The MEVA calibration is assumed; the demo output is realistic in shape, not a measured floor.
- CPU detection is ~2.7 s/frame with RF-DETR small — far too slow for live use. A real deployment
  would run a smaller model on an edge device and send counts only.
- The pipeline has not been compared against hand-labelled counts on the MEVA clip.

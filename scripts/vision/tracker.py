"""Small ByteTrack-style IoU tracker (own code, MIT with this repo; no third-party tracker needed).

Two-stage association as in ByteTrack (Zhang et al., ECCV 2022): high-score detections are matched to
existing tracks first, then the remaining tracks get a second chance with low-score detections. Boxes are
matched on IoU with a constant-velocity prediction of the box centre. Only tracks confirmed by
`min_hits` detections are reported.
"""

from dataclasses import dataclass, field

import numpy as np
from scipy.optimize import linear_sum_assignment


def iou_matrix(a: np.ndarray, b: np.ndarray) -> np.ndarray:
    if len(a) == 0 or len(b) == 0:
        return np.zeros((len(a), len(b)))
    x1 = np.maximum(a[:, None, 0], b[None, :, 0])
    y1 = np.maximum(a[:, None, 1], b[None, :, 1])
    x2 = np.minimum(a[:, None, 2], b[None, :, 2])
    y2 = np.minimum(a[:, None, 3], b[None, :, 3])
    inter = np.clip(x2 - x1, 0, None) * np.clip(y2 - y1, 0, None)
    area = lambda r: (r[:, 2] - r[:, 0]) * (r[:, 3] - r[:, 1])  # noqa: E731
    return inter / (area(a)[:, None] + area(b)[None, :] - inter + 1e-9)


@dataclass
class _Track:
    id: int
    box: np.ndarray
    vel: np.ndarray = field(default_factory=lambda: np.zeros(2))
    hits: int = 1
    lost: int = 0

    def predict(self) -> np.ndarray:
        d = np.array([self.vel[0], self.vel[1], self.vel[0], self.vel[1]])
        return self.box + d * (1 + self.lost)

    def update(self, box: np.ndarray):
        c_old = (self.box[:2] + self.box[2:]) / 2
        c_new = (box[:2] + box[2:]) / 2
        self.vel = 0.6 * self.vel + 0.4 * (c_new - c_old) / (1 + self.lost)
        self.box, self.hits, self.lost = box, self.hits + 1, 0


class ByteLikeTracker:
    def __init__(self, high=0.5, low=0.1, new_min=0.45, iou1=0.3, iou2=0.4, max_lost=12, min_hits=2):
        self.high, self.low, self.new_min = high, low, new_min
        self.iou1, self.iou2, self.max_lost, self.min_hits = iou1, iou2, max_lost, min_hits
        self.tracks: list[_Track] = []
        self._next = 1

    def _match(self, tracks, boxes, thr):
        if not tracks or len(boxes) == 0:
            return [], list(range(len(tracks))), list(range(len(boxes)))
        iou = iou_matrix(np.array([t.predict() for t in tracks]), boxes)
        r, c = linear_sum_assignment(1 - iou)
        pairs = [(i, j) for i, j in zip(r, c) if iou[i, j] >= thr]
        mi, mj = {p[0] for p in pairs}, {p[1] for p in pairs}
        return pairs, [i for i in range(len(tracks)) if i not in mi], [j for j in range(len(boxes)) if j not in mj]

    def update(self, xyxy: np.ndarray, score: np.ndarray):
        """Returns (ids, boxes) of confirmed tracks that were matched in this frame."""
        xyxy = np.asarray(xyxy, float).reshape(-1, 4)
        score = np.asarray(score, float)
        hi, lo = score >= self.high, (score >= self.low) & (score < self.high)
        hb, lb = xyxy[hi], xyxy[lo]
        pairs, un_t, un_h = self._match(self.tracks, hb, self.iou1)
        seen = []
        for i, j in pairs:
            self.tracks[i].update(hb[j])
            seen.append(self.tracks[i])
        rest = [self.tracks[i] for i in un_t]
        pairs2, un_t2, _ = self._match(rest, lb, self.iou2)
        for i, j in pairs2:
            rest[i].update(lb[j])
            seen.append(rest[i])
        for i in un_t2:
            rest[i].lost += 1
        for j in un_h:
            if score[hi][j] >= self.new_min:
                self.tracks.append(_Track(self._next, hb[j]))
                self._next += 1
                seen.append(self.tracks[-1])
        self.tracks = [t for t in self.tracks if t.lost <= self.max_lost]
        out = [t for t in seen if t.hits >= self.min_hits]
        return np.array([t.id for t in out], int), (np.array([t.box for t in out]) if out else np.zeros((0, 4)))

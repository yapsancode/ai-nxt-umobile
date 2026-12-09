"""The still sent to the AI is small and softly blurred even where no person was detected."""

import numpy as np
import pytest

cv2 = pytest.importorskip("cv2")
import analyze_clip as A  # noqa: E402  (cv2/numpy only; the detector is imported lazily)


def test_still_is_at_most_512_px_and_globally_blurred():
    rng = np.random.default_rng(0)
    frame = rng.integers(0, 256, (1080, 1920, 3), dtype=np.uint8)  # sharp noise: "a missed person"
    out = A.blur_people(frame, [])  # no detections at all
    assert max(out.shape[:2]) <= 512
    assert out.shape[1] > out.shape[0]  # aspect kept
    # the small version of sharp noise would still be noisy; the global blur flattens it
    small = cv2.resize(frame, (out.shape[1], out.shape[0]), interpolation=cv2.INTER_AREA)
    assert out.astype(float).std() < small.astype(float).std()


def test_small_stills_are_not_enlarged_but_are_still_blurred():
    frame = np.zeros((100, 200, 3), dtype=np.uint8)
    frame[:, 100:] = 255  # a hard edge
    out = A.finish_still(frame)
    assert out.shape[:2] == (100, 200)
    assert 0 < out[50, 100, 0] < 255 or 0 < out[50, 99, 0] < 255  # the edge is softened

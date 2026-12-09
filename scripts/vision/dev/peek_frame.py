"""Dev helper: write ONE downscaled frame of a public-dataset clip to a scratch path for manual inspection
(to place calibration points / count people by eye). Delete it afterwards. Never inside the repo.
  python peek_frame.py clip.mp4 seconds out.jpg [grid]"""
import sys

import cv2

cap = cv2.VideoCapture(sys.argv[1])
cap.set(cv2.CAP_PROP_POS_MSEC, float(sys.argv[2]) * 1000)
ok, f = cap.read()
print("ok", ok, "size", f.shape if ok else None, "fps", cap.get(cv2.CAP_PROP_FPS), "frames", cap.get(cv2.CAP_PROP_FRAME_COUNT))
if ok:
    if len(sys.argv) > 4:  # pixel grid every 100 px to read coordinates
        for x in range(0, f.shape[1], 100):
            cv2.line(f, (x, 0), (x, f.shape[0]), (0, 255, 255), 1)
            cv2.putText(f, str(x), (x + 2, 14), 0, 0.5, (0, 255, 255), 1)
        for y in range(0, f.shape[0], 100):
            cv2.line(f, (0, y), (f.shape[1], y), (0, 255, 255), 1)
            cv2.putText(f, str(y), (2, y - 2), 0, 0.5, (0, 255, 255), 1)
    cv2.imwrite(sys.argv[3], f)

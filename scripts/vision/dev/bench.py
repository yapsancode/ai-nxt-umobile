"""Quick timing probe for the detector on one frame (dev helper)."""
import sys
import time

import cv2
import torch
import torchvision

import count_accuracy as ca

print("threads", torch.get_num_threads())
img = cv2.cvtColor(cv2.imread(".cache/mall/mall_dataset/frames/seq_000001.jpg"), cv2.COLOR_BGR2RGB)
m = ca.make_model(sys.argv[1] if len(sys.argv) > 1 else "small")
for t in (0.5, 0.5, 0.5):
    t0 = time.perf_counter()
    d = m.predict(img, threshold=t)
    print(len(d.xyxy), time.perf_counter() - t0)
w = torchvision.models.detection.fasterrcnn_mobilenet_v3_large_fpn  # noqa: F841 (availability check)

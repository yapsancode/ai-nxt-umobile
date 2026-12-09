"""Timing probe: torchvision detectors (BSD-3) on one Mall frame (dev helper)."""
import sys
import time

import cv2
import torch
from torchvision.models import detection as D

torch.set_num_threads(int(sys.argv[2]) if len(sys.argv) > 2 else 8)
a = torch.randn(2000, 2000)
t0 = time.perf_counter()
for _ in range(5):
    a @ a
print("5x matmul 2000^2 s", round(time.perf_counter() - t0, 2), "threads", torch.get_num_threads())
img = cv2.cvtColor(cv2.imread(".cache/mall/mall_dataset/frames/seq_000001.jpg"), cv2.COLOR_BGR2RGB)
x = torch.from_numpy(img).permute(2, 0, 1).float() / 255
name = sys.argv[1]
m = {"mobile": D.fasterrcnn_mobilenet_v3_large_fpn, "r50": D.fasterrcnn_resnet50_fpn_v2, "retina": D.retinanet_resnet50_fpn_v2}[name](
    weights="DEFAULT", box_score_thresh=0.3).eval()
for _ in range(3):
    t0 = time.perf_counter()
    with torch.no_grad():
        o = m([x])[0]
    print(name, int((o["labels"] == 1).sum()), round(time.perf_counter() - t0, 2))

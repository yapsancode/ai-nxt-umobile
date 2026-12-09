"""Timing probe: RF-DETR (Apache-2.0) on one Mall frame (dev helper). args: model threads threshold"""
import sys
import time

import cv2
import torch

import count_accuracy as ca

torch.set_num_threads(int(sys.argv[2]))
img = cv2.cvtColor(cv2.imread(".cache/mall/mall_dataset/frames/seq_000001.jpg"), cv2.COLOR_BGR2RGB)
m = ca.make_model(sys.argv[1])
for _ in range(3):
    t0 = time.perf_counter()
    d = m.predict(img, threshold=float(sys.argv[3]))
    print("RES", sys.argv[1], len(d.xyxy), round(time.perf_counter() - t0, 2))

import sys

import scipy.io as sio

root = sys.argv[1]
gt = sio.loadmat(root + "/mall_gt.mat")
print({k: type(v) for k, v in gt.items() if not k.startswith("__")})
print(gt["count"].shape, gt["frame"].shape, gt["frame"][0, 0].dtype)
print(gt["frame"][0, 0]["loc"][0, 0][:3, :])
roi = sio.loadmat(root + "/perspective_roi.mat")
print({k: (type(v), getattr(v, "shape", None)) for k, v in roi.items() if not k.startswith("__")})
r = roi["roi"]
print(r.dtype, r[0, 0].dtype if r.dtype == object or r.dtype.names else "")

import rfdetr
import scipy.io as s

print([n for n in dir(rfdetr) if n.startswith("RF")])
r = s.loadmat(".cache/mall/mall_dataset/perspective_roi.mat")["roi"][0, 0]["mask"][0, 0]
print(r.shape, r.dtype, r.sum())

"""Write a tiny synthetic PNG (red square on blue) for the CodeBuddy image-input test. No photo."""
import struct
import sys
import zlib

out = sys.argv[1] if len(sys.argv) > 1 else "test.png"
W = H = 64
rows = b""
for y in range(H):
    rows += b"\x00" + b"".join(
        bytes((255, 0, 0)) if 16 <= x < 48 and 16 <= y < 48 else bytes((0, 0, 255)) for x in range(W)
    )


def chunk(t, d):
    return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)


png = (
    b"\x89PNG\r\n\x1a\n"
    + chunk(b"IHDR", struct.pack(">IIBBBBB", W, H, 8, 2, 0, 0, 0))
    + chunk(b"IDAT", zlib.compress(rows))
    + chunk(b"IEND", b"")
)
open(out, "wb").write(png)

#!/usr/bin/python3 -I
# mkhdr.py OUT.png pq|hlg|sdr2020|p3nclx : a 320x160 chart of 8x4 patches (40 px), 16-bit RGB with a
# cICP chunk. Patches are display light in nits, BT.2020 primaries unless said.
import math, struct, sys, zlib
out, kind = sys.argv[1], sys.argv[2]
S2020 = [[0.6274, 0.3293, 0.0433], [0.0691, 0.9195, 0.0114], [0.0164, 0.0880, 0.8956]]
def lin(v):  # sRGB 8-bit -> linear
    v /= 255
    return v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4
def s(rgb, nits):  # an sRGB colour, its white at `nits`, as linear BT.2020 nits
    l = [lin(c) for c in rgb]
    return [nits * sum(S2020[i][j] * l[j] for j in range(3)) for i in range(3)]
def g(n): return [n, n, n]
W = 203
patches = [
    g(0), g(1), g(10), g(50), g(100), g(203), g(400), g(1000),
    g(2000), g(4000), g(10000), s((255, 0, 0), W), s((0, 255, 0), W), s((0, 0, 255), W), s((200, 100, 50), W), s((230, 180, 150), W),
    s((255, 0, 0), 1000), s((0, 255, 0), 1000), s((0, 0, 255), 1000), s((200, 100, 50), 1000), s((230, 180, 150), 1000), [W, 0, 0], [0, W, 0], [0, 0, W],
    s((64, 64, 64), W), s((128, 128, 128), W), s((192, 192, 192), W), [1000, 0, 0], [0, 1000, 0], [0, 0, 1000], s((255, 255, 0), 4000), s((50, 100, 200), W),
]
def pq(n):
    m1, m2, c1, c2, c3 = 2610 / 16384, 2523 / 4096 * 128, 3424 / 4096, 2413 / 4096 * 32, 2392 / 4096 * 32
    y = max(n, 0) / 10000
    return ((c1 + c2 * y ** m1) / (1 + c3 * y ** m1)) ** m2
def hlg_px(rgb):  # display light (1000-nit display, gamma 1.2) -> HLG signal, BT.2100 inverse OOTF + OETF
    a = 0.17883277; b = 1 - 4 * a; c = 0.5 - a * math.log(4 * a)
    f = [min(max(v, 0) / 1000, 1) for v in rgb]
    yd = 0.2627 * f[0] + 0.6780 * f[1] + 0.0593 * f[2]
    ys = yd ** (1 / 1.2) if yd > 0 else 0
    e = [v / (ys ** 0.2) if ys > 0 else 0 for v in f]
    def oetf(x):
        x = min(max(x, 0), 1)
        return math.sqrt(3 * x) if x <= 1 / 12 else a * math.log(12 * x - b) + c
    return [oetf(x) for x in e]
def bt709(x):  # BT.709/2020 transfer of linear 0..1
    x = min(max(x, 0), 1)
    return 4.5 * x if x < 0.018053968510807 else 1.09929682680944 * x ** 0.45 - 0.09929682680944
def srgb(x):
    x = min(max(x, 0), 1)
    return 12.92 * x if x <= 0.0031308 else 1.055 * x ** (1 / 2.4) - 0.055
P3 = [[0.8225, 0.1774, 0.0], [0.0332, 0.9669, 0.0], [0.0171, 0.0724, 0.9108]]  # linear sRGB -> P3, D65
if kind == "pq":
    vals = [[pq(v) for v in p] for p in patches]; cicp = (9, 16, 0, 1)
elif kind == "hlg":
    vals = [hlg_px(p) for p in patches]; cicp = (9, 18, 0, 1)
elif kind == "sdr2020":  # the same colours, SDR: 203 nits = full, BT.2020 with the BT.709 curve
    vals = [[bt709(v / W) for v in p] for p in patches]; cicp = (9, 1, 0, 1)
elif kind == "p3nclx":  # SDR, Display P3 by code: P3 primaries (12) with the sRGB curve (13)
    # the chart's sRGB colours put into P3; the BT.2020-only ones clip
    inv = [[1.6605, -0.5876, -0.0728], [-0.1246, 1.1329, -0.0083], [-0.0182, -0.1006, 1.1187]]  # 2020 -> 709
    def to_p3(p):
        l709 = [sum(inv[i][j] * p[j] for j in range(3)) / W for i in range(3)]
        return [srgb(sum(P3[i][j] * l709[j] for j in range(3))) for i in range(3)]
    vals = [to_p3(p) for p in patches]; cicp = (12, 13, 0, 1)
w, h = 320, 160
rows = []
for y in range(h):
    r = bytearray([0])
    for x in range(w):
        for v in vals[(y // 40) * 8 + x // 40]:
            r += struct.pack(">H", round(min(max(v, 0), 1) * 65535))
    rows.append(bytes(r))
def chunk(t, d): return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 16, 2, 0, 0, 0)) + chunk(b"cICP", bytes(cicp)) + chunk(b"IDAT", zlib.compress(b"".join(rows), 9)) + chunk(b"IEND", b"")
open(out, "wb").write(png)

"""Make the S12 samples: JPEG XL files with custom primaries.

Converts existing samples into colour spaces that have no CICP code, so a
JPEG XL file can only describe them with custom primaries:

- ProPhoto RGB (SDR): from S6 (Adobe RGB JPEG).
- DaVinci Wide Gamut with PQ (HDR): from S4 (Rec.2100 PQ JPEG XL).

Run from the repository root:
    python -I samples/tools/make_custom_primaries.py
Needs ffmpeg on PATH and the libjxl tools in C:/soft/libjxl/bin (or LIBJXL_BIN).
"""

import os
import struct
import subprocess
import tempfile

JXL_BIN = os.environ.get("LIBJXL_BIN", "C:/soft/libjxl/bin")
OUT_DIR = "samples/generated"

D65 = (0.3127, 0.3290)
D50 = (0.3457, 0.3585)
ADOBE_RGB = ((0.64, 0.33), (0.21, 0.71), (0.15, 0.06))
PROPHOTO = ((0.7347, 0.2653), (0.1596, 0.8404), (0.0366, 0.0001))
BT2020 = ((0.708, 0.292), (0.170, 0.797), (0.131, 0.046))
DAVINCI_WG = ((0.8000, 0.3130), (0.1682, 0.9877), (0.0790, -0.1155))


def mat_mul(a, b):
    return [[sum(a[i][k] * b[k][j] for k in range(3)) for j in range(3)] for i in range(3)]


def mat_inv(m):
    a, b, c = m[0]
    d, e, f = m[1]
    g, h, i = m[2]
    det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g)
    return [
        [(e * i - f * h) / det, (c * h - b * i) / det, (b * f - c * e) / det],
        [(f * g - d * i) / det, (a * i - c * g) / det, (c * d - a * f) / det],
        [(d * h - e * g) / det, (b * g - a * h) / det, (a * e - b * d) / det],
    ]


def xy_to_xyz(xy):
    x, y = xy
    return [x / y, 1.0, (1 - x - y) / y]


def rgb_to_xyz(primaries, white):
    cols = [xy_to_xyz(p) for p in primaries]
    m = [[cols[j][i] for j in range(3)] for i in range(3)]
    s = [sum(row[j] * w for j, w in enumerate(xy_to_xyz(white))) for row in mat_inv(m)]
    return [[m[i][j] * s[j] for j in range(3)] for i in range(3)]


def bradford(src_white, dst_white):
    b = [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]]
    s = [sum(b[i][k] * xy_to_xyz(src_white)[k] for k in range(3)) for i in range(3)]
    d = [sum(b[i][k] * xy_to_xyz(dst_white)[k] for k in range(3)) for i in range(3)]
    scale = [[d[i] / s[i] if i == j else 0.0 for j in range(3)] for i in range(3)]
    return mat_mul(mat_inv(b), mat_mul(scale, b))


def conversion(src, src_white, dst, dst_white):
    m = rgb_to_xyz(src, src_white)
    if src_white != dst_white:
        m = mat_mul(bradford(src_white, dst_white), m)
    return mat_mul(mat_inv(rgb_to_xyz(dst, dst_white)), m)


# PQ (SMPTE ST 2084), on a 0..1 scale where 1.0 = 10000 nits.
M1, M2 = 2610 / 16384, 2523 / 4096 * 128
C1, C2, C3 = 3424 / 4096, 2413 / 4096 * 32, 2392 / 4096 * 32


def pq_decode(v):
    p = v ** (1 / M2)
    return (max(p - C1, 0.0) / (C2 - C3 * p)) ** (1 / M1)


def pq_encode(l):
    p = max(l, 0.0) ** M1
    return ((C1 + C2 * p) / (1 + C3 * p)) ** M2


def read_ppm16(path):
    with open(path, "rb") as f:
        data = f.read()
    fields, pos = [], 0
    while len(fields) < 4:
        while data[pos : pos + 1].isspace():
            pos += 1
        end = pos
        while not data[end : end + 1].isspace():
            end += 1
        fields.append(data[pos:end])
        pos = end
    pos += 1
    magic, w, h, maxval = fields[0], int(fields[1]), int(fields[2]), int(fields[3])
    assert magic == b"P6" and maxval == 65535, (magic, maxval)
    values = struct.unpack(f">{w * h * 3}H", data[pos : pos + w * h * 6])
    return w, h, [v / 65535 for v in values]


def write_ppm16(path, w, h, values):
    clipped = [min(max(round(v * 65535), 0), 65535) for v in values]
    with open(path, "wb") as f:
        f.write(f"P6\n{w} {h}\n65535\n".encode())
        f.write(struct.pack(f">{len(clipped)}H", *clipped))


def convert(values, decode, matrix, encode):
    out = []
    for i in range(0, len(values), 3):
        rgb = [decode(v) for v in values[i : i + 3]]
        for row in matrix:
            out.append(encode(sum(row[k] * rgb[k] for k in range(3))))
    return out


def run(*args):
    subprocess.run(args, check=True)


def describe(primaries, white):
    """libjxl colour description fields for custom primaries and white."""
    p = ";".join(f"{c:.4f}" for xy in primaries for c in xy)
    return p, f"{white[0]:.4f};{white[1]:.4f}"


def main():
    os.makedirs(OUT_DIR, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        # SDR: Adobe RGB (gamma 563/256) -> ProPhoto RGB (gamma 1.8, D50).
        src = os.path.join(tmp, "adobe.ppm")
        run("ffmpeg", "-v", "error", "-y", "-i", "samples/lr/sample-sdr.jpg",
            "-pix_fmt", "rgb48be", "-f", "image2", "-c:v", "ppm", src)
        w, h, px = read_ppm16(src)
        m = conversion(ADOBE_RGB, D65, PROPHOTO, D50)
        out = convert(px, lambda v: v ** (563 / 256), m,
                      lambda l: min(max(l, 0.0), 1.0) ** (1 / 1.8))
        dst = os.path.join(tmp, "prophoto.ppm")
        write_ppm16(dst, w, h, out)
        prim, white = describe(PROPHOTO, D50)
        run(f"{JXL_BIN}/cjxl", dst, f"{OUT_DIR}/prophoto-sdr.jxl", "-d", "0",
            "-x", f"color_space=RGB_{white}_{prim}_Rel_g0.5555556")

        # HDR: Rec.2100 PQ -> DaVinci Wide Gamut with PQ (D65).
        src = os.path.join(tmp, "pq2020.ppm")
        run(f"{JXL_BIN}/djxl", "samples/lr/sample.jxl", src, "--bits_per_sample=16")
        w, h, px = read_ppm16(src)
        m = conversion(BT2020, D65, DAVINCI_WG, D65)
        out = convert(px, pq_decode, m, pq_encode)
        dst = os.path.join(tmp, "pqdwg.ppm")
        write_ppm16(dst, w, h, out)
        prim, white = describe(DAVINCI_WG, D65)
        # Keep S4's intensity target (704 nits), not cjxl's PQ default.
        run(f"{JXL_BIN}/cjxl", dst, f"{OUT_DIR}/davinci-wg-pq.jxl", "-d", "0",
            "--intensity_target=704",
            "-x", f"color_space=RGB_D65_{prim}_Rel_PeQ")


if __name__ == "__main__":
    main()

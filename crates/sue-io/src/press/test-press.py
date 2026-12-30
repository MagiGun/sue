"""How test-press.icc was made: `python test-press.py test-press.icc 7 13`
(needs numpy). A small CMYK output profile from a plain ink model, solid
inks and their overprints mixed by area with some dot gain. Every number
is chosen for the tests; nothing is taken from a vendor's profile."""
import struct, sys, numpy as np
D50 = np.array([0.9642, 1.0, 0.8249])
def lab_xyz(lab):
    lab = np.asarray(lab, float); fy = (lab[..., 0] + 16) / 116
    f = np.stack([fy + lab[..., 1] / 500, fy, fy - lab[..., 2] / 200], -1)
    return np.where(f > 6 / 29, f ** 3, 3 * (6 / 29) ** 2 * (f - 4 / 29)) * D50
def xyz_lab(xyz):
    t = xyz / D50
    f = np.where(t > (6 / 29) ** 3, np.cbrt(np.maximum(t, 0)), t / (3 * (6 / 29) ** 2) + 4 / 29)
    return np.stack([116 * f[..., 1] - 16, 500 * (f[..., 0] - f[..., 1]), 200 * (f[..., 1] - f[..., 2])], -1)
# Solid inks and their overprints, relative to the paper.
SOLID = {0: (100, 0, 0), 1: (56, -36, -50), 2: (49, 74, -4), 4: (90, -5, 92),
         3: (25, 21, -47), 5: (51, -67, 26), 6: (48, 68, 47), 7: (24, 1, 1)}
prim = np.zeros((16, 3))
for i, lab in SOLID.items():
    prim[i] = lab_xyz(lab)
    prim[i + 8] = lab_xyz((16 - 0.10 * (100 - lab[0]), lab[1] * .06, lab[2] * .06))
def press(inks):
    a = inks + 4 * 0.14 * inks * (1 - inks)      # dot gain
    w = np.ones(inks.shape[:-1] + (16,))
    for i in range(16):
        for c in range(4):
            w[..., i] *= a[..., c] if i >> c & 1 else 1 - a[..., c]
    return xyz_lab(w @ prim)
LIMIT = 3.3
def separate(targets):
    g = np.linspace(0, 1, 17); k = np.linspace(0, 1, 17)
    grid = np.stack(np.meshgrid(g, g, g, k, indexing='ij'), -1).reshape(-1, 4)
    grid = grid[grid.sum(-1) <= LIMIT]; labs = press(grid)
    def cost(inks, lab, t):
        chroma = np.hypot(t[..., 1], t[..., 2]); dark = np.clip((62 - t[..., 0]) / 50, 0, 1)
        want = dark ** 1.6 * np.clip(1 - chroma / 90, 0.15, 1) * 0.92
        d = lab - t
        return d[..., 0] ** 2 * 1.5 + d[..., 1] ** 2 + d[..., 2] ** 2 + 60 * (inks[..., 3] - want) ** 2 + 1e4 * np.maximum(inks.sum(-1) - LIMIT, 0) ** 2
    out = np.empty((len(targets), 4))
    for i, t in enumerate(targets): out[i] = grid[np.argmin(cost(grid, labs, t[None]))]
    rng = np.random.default_rng(7); best = cost(out, press(out), targets); step = 0.05
    for _ in range(900):
        trial = np.clip(out + rng.normal(0, step, out.shape) * (rng.random(out.shape) < .6), 0, 1)
        c = cost(trial, press(trial), targets); better = c < best
        out[better] = trial[better]; best = np.where(better, c, best); step = max(step * .994, 5e-4)
    out[targets[:, 0] >= 99.9] *= 0                # paper stays bare
    return out
def lut16(inp, outp, grid, table):
    ramp = struct.pack('>2H', 0, 65535)
    return (b'mft2' + bytes(4) + bytes([inp, outp, grid, 0])
            + struct.pack('>9i', 65536, 0, 0, 0, 65536, 0, 0, 0, 65536) + struct.pack('>2H', 2, 2)
            + ramp * inp + np.round(table).astype('>u2').tobytes() + ramp * outp)
def enc(lab): return np.clip(np.stack([lab[..., 0] * 652.8, (lab[..., 1] + 128) * 256, (lab[..., 2] + 128) * 256], -1), 0, 65535)
def main(path, a, b):
    g = np.linspace(0, 1, a)
    fwd = enc(press(np.stack(np.meshgrid(g, g, g, g, indexing='ij'), -1)))
    v = np.linspace(0, 65535, b)
    labs = np.stack(np.meshgrid(v / 652.8, v / 256 - 128, v / 256 - 128, indexing='ij'), -1).reshape(-1, 3)
    back = separate(np.minimum(labs, [100, 200, 200])) * 65535
    def text(t): return b'text' + bytes(4) + t + b'\0'
    def desc(t): return b'desc' + bytes(4) + struct.pack('>I', len(t) + 1) + t + b'\0' + bytes(4 + 4 + 2 + 1 + 67)
    wt = b'XYZ ' + bytes(4) + struct.pack('>3i', *[round(x * 65536) for x in D50])
    A, B = lut16(4, 3, a, fwd), lut16(3, 4, b, back)
    tags = [(b'desc', desc(b'Sue test press')), (b'cprt', text(b'Made for the tests of Sue. No rights reserved (CC0).')),
            (b'wtpt', wt), (b'A2B0', A), (b'A2B1', A), (b'B2A0', B), (b'B2A1', B)]
    at, body, table, seen = 132 + 12 * len(tags), b'', b'', {}
    for sig, data in tags:
        if data not in seen:
            seen[data] = at + len(body); body += data + bytes(-len(data) % 4)
        table += sig + struct.pack('>2I', seen[data], len(data))
    head = struct.pack('>I4sI4s4s4s', 0, b'\0\0\0\0', 0x02400000, b'prtr', b'CMYK', b'Lab ') + struct.pack('>6H', 2026, 12, 29, 0, 0, 0)
    head += b'acsp' + bytes(4 + 4 + 4 + 4 + 8) + struct.pack('>I', 1) + struct.pack('>3i', 63190, 65536, 54061)
    head = head.ljust(128, b'\0')
    out = bytearray(head + struct.pack('>I', len(tags)) + table + body); out[:4] = struct.pack('>I', len(out))
    open(path, 'wb').write(out); print(path, len(out))
main(sys.argv[1], int(sys.argv[2]), int(sys.argv[3]))

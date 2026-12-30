"""Seamless pixel-art night lake, 480x270 upscaled 4x. Pipes raw RGB to ffmpeg."""
import subprocess, sys
import numpy as np
W, H, FPS, SEC = 480, 270, 20, 16
N = FPS * SEC
TAU = 2 * np.pi
rng = np.random.default_rng(7)
HOR = 178
X = np.arange(W)
yy, xx = np.mgrid[0:H, 0:W]
bayer = np.array([[0,8,2,10],[12,4,14,6],[3,11,1,9],[15,7,13,5]]) / 16 - 0.5
D = np.tile(bayer, (H // 4 + 1, W // 4 + 1))[:H, :W]

def ridge(base, amp, seed, rough):
    r = np.random.default_rng(seed); y = np.zeros(W)
    for k in range(1, rough):
        y += np.sin(X / W * TAU * k + r.uniform(0, TAU)) * r.uniform(.5, 1) / k ** .9
    return (base - amp * (y - y.min()) / np.ptp(y)).astype(int)

# sky: dithered bands
stops = np.array([[10,10,32],[22,20,58],[48,34,92],[98,54,120],[176,92,126],[240,150,124]], float)
pos = np.array([0, .3, .55, .76, .92, 1])
t = np.clip(yy[:HOR] / HOR + D[:HOR] * .06, 0, 1)
t = np.round(t * 22) / 22
sky = np.stack([np.interp(t, pos, stops[:, c]) for c in range(3)], -1)
# moon with glow
mx, my, mr = 352, 52, 15
d = np.hypot(xx[:HOR] - mx, yy[:HOR] - my)
glow = np.round(np.clip(1 - d / 80 + D[:HOR] * .12, 0, 1) ** 2 * 8) / 8
sky += glow[..., None] * np.array([60, 58, 70])
moon = d < mr
sky[moon] = (250, 240, 214)
for cx, cy, r in ((-5, -3, 3.4), (4, 4, 4.2), (5, -6, 2.2), (-4, 7, 2.2)):
    sky[np.hypot(xx[:HOR] - mx - cx, yy[:HOR] - my - cy) < r] = (226, 212, 190)

stars = [(rng.integers(0, W), rng.integers(0, 125), rng.integers(1, 5), rng.uniform(0, TAU), rng.uniform(.4, 1)) for _ in range(150)]
stars = [s for s in stars if np.hypot(s[0] - mx, s[1] - my) > 24]

# clouds: periodic noise, drifts exactly one tile per loop is too fast -> integer slow drift on short tile
def cloud(seed, y0, h, tile):
    r = np.random.default_rng(seed); f = np.zeros((H, W))
    for k in range(1, 6):
        f += np.sin(xx * TAU * k / tile + r.uniform(0, TAU) + np.sin(yy / 5 + k) * .6) / k
    return f / 2 - ((yy - y0) / h) ** 2
TILE = 80
cl = [(cloud(3, 112, 9, TILE), (128, 74, 128)), (cloud(11, 136, 8, TILE), (190, 104, 132))]

layers = [(ridge(150, 46, 21, 9), (74, 50, 104)), (ridge(166, 34, 5, 14), (46, 36, 82)), (ridge(176, 18, 9, 24), (26, 26, 60))]

def pines(img, base, step, hmin, hmax, col, seed):
    r = np.random.default_rng(seed); x = -4
    while x < W + 6:
        h = r.integers(hmin, hmax)
        for i in range(h):
            w = int((i % 6) * .45 + i * .20)
            y = base - h + i
            if 0 <= y < H: img[y, max(0, x - w):max(0, x + w + 1)] = col
        x += r.integers(*step)

land = np.zeros((HOR, W, 3)); mask = np.zeros((HOR, W), bool)
for y, c in layers:
    m = yy[:HOR] >= y; land[m] = c; mask |= m
tmp = np.full((H, W, 3), -1.); pines(tmp, HOR, (4, 9), 9, 22, (15, 18, 44), 4)
m = tmp[:HOR, :, 0] >= 0; land[m] = tmp[:HOR][m]; mask |= m

# foreground: shore, big pines at the sides, cabin
fg = np.full((H, W, 3), -1.)
shore = 246 + (5 * np.sin(X / 37) + 3 * np.sin(X / 13 + 1) - 16 * np.abs(X / W - .5) ** 1.4 * 2).astype(int)
fg[yy >= shore] = (8, 10, 26)
for x, h, b in ((14,112,250),(44,88,250),(74,60,248),(-6,140,256),(462,120,250),(434,84,250),(484,150,256),(408,54,248)):
    for i in range(h):
        w = int((i % 9) * .55 + i * .17); y = b - h + i
        if 0 <= y < H: fg[y, max(0, x - w):max(0, x + w + 1)] = (8, 10, 26)
cx, cy = 118, 232
fg[cy:cy+18, cx:cx+34] = (20, 16, 34)
for i in range(13): fg[cy-12+i, cx+16-i-4:cx+18+i+4] = (12, 11, 28)
fg[cy-15:cy-5, cx+25:cx+29] = (12, 11, 28)
wins = [(cy+5, cx+5), (cy+5, cx+21)]
fgm = fg[..., 0] >= 0

flies = [(rng.integers(20, 460), rng.integers(200, 246), rng.integers(3, 14), rng.integers(2, 8), rng.integers(1, 3), rng.integers(1, 3), rng.integers(2, 6), rng.uniform(0, TAU)) for _ in range(26)]
smoke = [(i / 14, rng.uniform(0, TAU)) for i in range(14)]
WH = H - HOR; wy = np.arange(WH)

def frame(n):
    p = n / N; a = TAU * p
    s = sky.copy()
    for x, y, k, ph, b in stars:
        v = b * (.55 + .45 * np.sin(a * k + ph)); s[y, x] += (np.array([255, 246, 230]) - s[y, x]) * v
        if b > .93:
            for dx, dy in ((1,0),(-1,0),(0,1),(0,-1)): s[y+dy if y+dy >= 0 else 0, (x+dx) % W] += 60 * v
    if .30 < p < .345:                                   # shooting star
        q = (p - .30) / .045
        for i in range(22):
            X0, Y0 = int(90 + q * 130 - i), int(18 + q * 48 - i * .37)
            if 0 <= Y0 < HOR: s[Y0, X0] = s[Y0, X0] * (i / 22) + np.array([255, 250, 240]) * (1 - i / 22)
    for f, c in cl:
        g = np.roll(f, int(p * TILE), 1)[:HOR] + D[:HOR] * .35
        s[g > .12] = s[g > .12] * .55 + np.array(c) * .45
    s[mask] = land[mask]
    out = np.zeros((H, W, 3)); out[:HOR] = s
    # mirrored water with row-wise ripples
    src = np.clip(HOR - 1 - (wy * 1.75).astype(int), 0, HOR - 1)
    sh = np.round((1 + wy / 22) * np.sin(wy * .9 - a * 6) + .8 * np.sin(wy * .37 + a * 4)).astype(int)
    for i in range(WH): out[HOR + i] = np.roll(s[src[i]], sh[i], 0)
    out[HOR:] = out[HOR:] * np.array([.62, .66, .84]) + np.array([4, 8, 20])
    gl = np.abs(xx[HOR:] - mx - 5 * np.sin(wy[:, None] * .7 + a * 5)) < (3 + wy[:, None] * .16)
    gl &= np.sin(wy[:, None] * 1.9 - a * 8 + xx[HOR:] * .12) > .15
    out[HOR:][gl] = out[HOR:][gl] * .45 + np.array([250, 226, 200]) * .55
    out[HOR] = out[HOR] * .6 + np.array([150, 110, 150]) * .4
    out[fgm] = fg[fgm]
    fl = 1 + .10 * np.sin(a * 9) + .07 * np.sin(a * 23 + 1)
    r = np.hypot((xx - cx - 17) / 1.5, yy - cy - 9)
    out += (np.round(np.clip(1 - r / 36 + D * .15, 0, 1) ** 2 * 6) / 6 * 60 * fl)[..., None] * np.array([1, .6, .22])
    for y, x in wins:
        out[y:y+8, x:x+8] = np.array([255, 190, 92]) * min(fl, 1.08); out[y:y+8, x+4] = (60, 34, 30); out[y+4, x:x+8] = (60, 34, 30)
    for o, ph in smoke:
        q = (p * 2 + o) % 1; x = int(cx + 27 + q * 12 + 3 * np.sin(q * 7 + ph)); y = int(cy - 16 - q * 38); z = 1 + int(q * 3)
        out[y:y+z, x:x+z] = out[y:y+z, x:x+z] * (.6 + .4 * q) + np.array([150, 140, 170]) * .4 * (1 - q)
    for x, y, ax, ay, kx, ky, kb, ph in flies:
        v = max(0, np.sin(a * kb + ph)) ** 1.5
        fx = int(x + ax * np.sin(a * kx + ph)) % (W - 2) + 1; fy = int(y + ay * np.cos(a * ky + ph))
        out[fy-1:fy+2, fx-1:fx+2] += np.array([90, 100, 20]) * v; out[fy, fx] += (np.array([236, 255, 130]) - out[fy, fx]) * v
    return np.clip(out, 0, 255).astype(np.uint8)

ff = subprocess.Popen(["ffmpeg","-v","error","-y","-f","rawvideo","-pix_fmt","rgb24","-s",f"{W}x{H}","-r",str(FPS),"-i","-",
  "-vf","scale=1920:1080:flags=neighbor:out_color_matrix=bt709:out_range=tv,format=yuv420p","-c:v","libx264","-preset","medium","-crf","17",
  "-bf","0","-colorspace","bt709","-color_primaries","bt709","-color_trc","bt709","-movflags","+faststart",sys.argv[1]], stdin=subprocess.PIPE)
for n in range(N): ff.stdin.write(frame(n).tobytes())
ff.stdin.close(); sys.exit(ff.wait())

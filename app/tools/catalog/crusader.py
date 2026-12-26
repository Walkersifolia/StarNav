"""十字军静态云图：同一经纬云场的全球图与奥里森局部图，不表示实况气象。"""

from pathlib import Path

import numpy as np
from PIL import Image


DATA = Path(__file__).resolve().parents[2] / 'data'
N = 1024

# 自南向北的色带剖面。先沿气流回溯到源纬度，再取深层的玫瑰色和珠光云量。
BELTS = (
    (-90, .48), (-81, .61), (-74, .33), (-68, .65), (-63, .47), (-59, .76),
    (-55, .40), (-51, .13), (-48, .38), (-45, .70), (-42, .86), (-39, .54),
    (-37, .60), (-35, .15), (-33, .32), (-29, .08), (-27, .24), (-24, .60),
    (-23, .46), (-21, .79), (-17, .88), (-14, .72), (-11, .43), (-8, .65),
    (-5, .88), (-2, .81), (1, .42), (3, .17), (6, .33), (9, .42), (12, .24),
    (14, .12), (16, .37), (18, .78), (20, .91), (23, .66), (25, .49),
    (28, .58), (31, .84), (34, .89), (36, .56), (38, .22), (40, .39),
    (42, .21), (43.7, .11), (45.1, .78), (47, .86), (51, .57), (55, .44),
    (58, .70), (62, .73), (65, .36), (68, .45), (71, .67), (78, .35),
    (84, .64), (90, .50),
)

# 同一云量下的暖、冷两组颜色，取色方向与 ui/sky/crusader.svg 一致。
PIGMENT = (
    (-.50, (119,  81, 111), ( 96,  78, 116)),
    (-.23, (170, 108, 133), (135, 110, 145)),
    (-.04, (202, 132, 147), (168, 134, 163)),
    ( .13, (227, 154, 161), (191, 144, 158)),
    ( .29, (243, 181, 181), (212, 168, 184)),
    ( .49, (249, 210, 201), (226, 201, 208)),
    ( .70, (252, 233, 217), (242, 230, 222)),
    ( .92, (255, 249, 236), (250, 245, 239)),
    (1.25, (255, 255, 249), (255, 255, 252)),
)

# 涡心东经、北纬，外缘半轴（度），中心回转弧度，云眼明暗。
STORMS = (
    (  3, -13, 15,  7, -6.7,  .27), ( 27, -48, 18,  9,  8.0,  .44),
    ( 40,   7, 10,  5, -6.2, -.14), ( 67,  11, 31, 15,  9.6,  .57),
    ( 95,  17, 13,  6, -5.4,  .16), (111, -32, 16,  8, -8.6,  .43),
    (127, -34,  9,  5, -7.2,  .40), (140, -33,  7,  4, -5.7,  .36),
    (131,  57, 20,  9,  7.4, -.20), (168,  -8, 19, 11, -8.1, -.38),
    (179,  39, 23, 11, -9.0,  .47), (211,  43, 11,  6,  6.7, -.16),
    (233, -26, 29, 14, -9.8,  .45), (265, -30, 12,  6,  7.7,  .31),
    (272, -62, 24, 10, -8.6,  .36), (293,  22, 23,  9,  7.2, -.30),
    (312,   9, 14,  7, -6.5,  .28), (328, -38, 18,  8,  7.8, -.23),
)
ORISON_EDDIES = (
    (350.24, 44.56, 1.96, 1.01, -8.3,  .27),
    (352.72, 44.86, 1.08,  .56,  6.6, -.14),
)


def smooth(t):
    t = np.clip(t, 0, 1)
    return t*t*(3 - 2*t)


def periodic(a):
    return np.pad(a.astype('complex64'), ((0, 1), (0, 1)), mode='wrap').ravel()


def sample(tile, u, v):
    """周期平面双线性取样；实部、虚部分别存两个标量或一对位移。"""
    x, y = u*N, v*N
    i, j = np.floor(x).astype('i4'), np.floor(y).astype('i4')
    x -= i
    y -= j
    k = (j % N)*(N + 1) + i % N
    a, b = tile[k], tile[k + N + 1]
    a += x*(tile[k + 1] - a)
    b += x*(tile[k + N + 2] - b)
    return a + y*(b - a)


def atmosphere():
    rng = np.random.default_rng(3510445)
    k = np.fft.fftfreq(N, 1/N)
    k2 = k[None, :]**2 + k[:, None]**2

    def clouds(spectrum):
        spectrum[0, 0] = 0
        z = rng.standard_normal((N, N)) + 1j*rng.standard_normal((N, N))
        z = np.fft.ifft2(z*spectrum)
        return periodic(z/z.real.std())

    # 大气团与多尺度凝结云絮分别合成；高频端平滑衰减，不叠像素噪点。
    air = clouds(np.exp(-k2/(4*4.6**2)))
    fleece = clouds((1 + k2/12**2)**-.83 * np.exp(-k2/(2*118**2)))

    # 流函数的旋转梯度给出无散度风场。沿流线做中点积分，保留拧卷的位移。
    psi = np.fft.fft2(rng.standard_normal((N, N))) * np.exp(-k2/(4*9**2))
    wind = np.fft.ifft2(psi*(k[None, :] + 1j*k[:, None]))
    steps = 6
    velocity = periodic(wind*(.91/(2*np.pi*9*steps*wind.real.std())))
    axis = np.arange(N, dtype='f')/N
    origin = axis[None, :] + 1j*axis[:, None]
    p = origin.copy()
    for _ in range(steps):
        mid = p + .5*sample(velocity, p.real, p.imag)
        p += sample(velocity, mid.real, mid.imag)
    return air, fleece, periodic(p - origin)


def twist(x, y, storms):
    """椭圆流涡的角速度从中心至外缘连续降至零，外层丝带绕过云眼。"""
    eye = np.zeros_like(y)
    for lon, lat, rx, ry, spin, tint in storms:
        rows = np.abs(y - lat) < ry
        u = x[rows] - (lon - 360)
        u = (u - 360*np.rint(u/360))/rx
        v = (y[rows] - lat)/ry
        core = np.maximum(1 - u*u - v*v, 0)
        angle = spin*core**3
        c, s = np.cos(angle) - 1, np.sin(angle)
        x[rows] += rx*(c*u - s*v)
        y[rows] += ry*(s*u + c*v)
        eye[rows] += tint*core**13
    return eye


def weather(lon, lat, fields, local):
    air, fleece, flow = fields
    drift = sample(air, lon/360 + .32, lat/210 - .18)

    # 东西方向只取整数个周期。用缓变的风切变打散不同尺度的重复相位。
    def roll(x, y, east, north, phase):
        u = (x + 1.6*drift.real)*(east/360) + phase
        v = (y + .85*drift.imag)*(north/360) - phase
        d = sample(flow, u, v)
        return x + d.real*(360/east), y + d.imag*(360/north)

    # 从小涡向大气团逐层回溯。不同高度的云絮随各自所在的气流铺展。
    x, y = roll(lon, lat, 29, -43, .36)
    eye = twist(x, y, ORISON_EDDIES)
    tufts = sample(fleece, (x + drift.real)/36, (y + .6*drift.imag)/18)
    if local:
        # 延续原云层的细小涡流，不移动全球图的云眼、锋面和色带。
        a, b = roll(x, y, 137, 208, .61)
        tufts += .63*sample(fleece, a*(53/360), b*(92/360))
        a, b = roll(a, b, 647, -954, .19)
        tufts += .40*sample(fleece, a*(269/360), b*(487/360))

    # 北温带急流在奥里森一带斜穿玫瑰色带，全球图和局部图都按这条锋面着色。
    dx = x + 9
    dx -= 360*np.rint(dx/360)
    front = np.exp(-(dx/15)**2 - ((y - 44.5)/8)**2)
    jet = y - .28*dx
    x, y = roll(x, y, 6, 10, .73)
    eye += twist(x, y, STORMS)
    deck = sample(fleece, x/180 + .28, y/60 - .37)
    jet = .83*jet + .17*y
    x, y = roll(x, y, 1, -3.2, .09)
    mass = sample(air, x/360, y/255)
    source = (y + 1.9*mass.real)*(1 - front) + jet*front
    bands = np.interp(source, *zip(*BELTS)).astype('f')
    ribbons = sample(air, x/180 + .47, source/30)
    silk = sample(air, x/120 - .23, source/10 + .26)
    bands += eye + .10*mass.imag + .085*ribbons.real + .052*silk.real

    # 低层色带之上是半透云幕和翻起的奶油白云顶；较薄的空隙露出冷色下层。
    vapor = .64*deck.real + .43*tufts.real + .23*(.80 - np.abs(tufts.imag))
    tops = smooth(.83*(vapor + .43*ribbons.imag + .24*silk.imag - .35))
    tone = bands + .12*vapor + .045*deck.imag
    tone += (.99 - tone)*(.62*tops)
    cool = np.clip(.20 + .15*drift.imag + .14*deck.imag - .09*vapor
                   + .52*smooth((np.abs(lat) - 52)/28), 0, 1)
    cap = smooth((90 - np.abs(lat))/9)
    tone = .52 + (tone - .52)*cap
    cool = .76 + (cool - .76)*cap
    depth = (vapor + .38*tops + .28*tufts.imag + .85*tone)*cap
    return tone, cool, depth


def paint(lon, lat, fields, local):
    tone, cool, depth = weather(lon, lat, fields, local)
    # 云层自身的散射与短阴影。左、上各多取八个像素，跨绘图分带和零度接缝。
    light = (depth[8:, 8:] - .50*depth[7:-1, 7:-1] - .32*depth[5:-3, 6:-2]
             - .18*depth[:-8, 2:-6])
    light = 15*np.tanh(1.35*light)
    tone, cool = tone[8:, 8:], cool[8:, 8:]
    rgb = np.empty((*tone.shape, 3), dtype='uint8')
    levels, warm, cold = zip(*PIGMENT)
    for channel, (a, b) in enumerate(zip(zip(*warm), zip(*cold))):
        base = np.interp(tone, levels, a)
        base += cool*(np.interp(tone, levels, b) - base)
        rgb[..., channel] = np.rint(np.clip(base + light*(1.06, 1, .83)[channel], 0, 255))
    return Image.fromarray(rgb)


def feather(size):
    i = np.arange(size, dtype='f')
    return smooth(np.minimum(i, size - 1 - i)/(.07*(size - 1)))


def render(name, width, west, north, span, fields, local=False):
    height = width//2
    step = span/width
    lon = (west - 360) + (np.arange(-8, width, dtype='f')[None, :] + .5)*step
    image = Image.new('RGB', (width, height))
    for top in range(0, height, 64):
        lat = north - (np.arange(top - 8, top + 64, dtype='f')[:, None] + .5)*step
        image.paste(paint(lon, lat, fields, local), (0, top))
    if local:
        alpha = feather(height)[:, None]*feather(width)[None, :]
        image.putalpha(Image.fromarray(np.rint(255*alpha).astype('uint8')))
    image.save(DATA / f'{name}.png', compress_level=4)


if __name__ == '__main__':
    atmosphere_fields = atmosphere()
    render('crusader', 8192, 0, 90, 360, atmosphere_fields)
    render('orison', 4096, 348, 46, 6, atmosphere_fields, local=True)

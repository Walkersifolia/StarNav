"""从本机 LIVE 的 ArcCorp 城区与材质数值层绘制无字等距经纬图。"""
from io import BytesIO
import mmap
import re
import struct

import numpy as np
from PIL import Image

from terrain import DATA, LIVE, read_member


WIDTH = 8192
HEIGHT = WIDTH // 2

# stanton3.ale 的 uniqueEcoSystemsGUIDs 顺序，对应各 .eco 的 ecoSystemClimateTexture。
# 四角设色为冷暗、冷亮、暖暗、暖亮；颜色表达材质分区，不表示高程或水域。
DISTRICTS = {
    'industrial_plating_01': '142940 65bed2 712f36 f19b5b',
    'industrial_plating_02': '1a2443 769edb 822e29 ff8655',
    'industrial_plating_03': '123747 64c5b9 714337 edbd73',
    'industrial_plating_04': '262546 af98cb 763847 ee8467',
    'suburb_01':             '0e414e 74dbcd 764635 f9cb87',
    'downtown_01':           '302653 b9b2ed a84032 ffd46e',
    'area_18':               '632843 f99b67 a34926 fff1a6',
}


def city_fields():
    # 只读本星的独立 R8 分区图、BC5 头和最高分辨率数据块。
    tiles = b'|'.join(key.encode() for key in DISTRICTS)
    pattern = re.compile(
        rb'Data[\\/]Textures[\\/]planets[\\/](?:global[\\/]stanton[\\/]stanton3[\\/]'
        rb'stanton3_(?:clim|splat)|terrain[\\/]arccorp_\w+[\\/]arccorp_(?:'
        + tiles + rb')_clim)\.dds(?:\.6)?(?![\w.])', re.I)
    with LIVE.open('rb') as source:
        source.seek(-65536, 2)
        tail = source.read()
        record, = struct.unpack_from('<Q', tail, tail.rindex(b'PK\x06\x07') + 8)
        source.seek(record + 40)
        length, start = struct.unpack('<QQ', source.read(16))
        base = start - start % mmap.ALLOCATIONGRANULARITY
        parts = {}
        with mmap.mmap(source.fileno(), start + length - base,
                       access=mmap.ACCESS_READ, offset=base) as index:
            for match in pattern.finditer(index, start - base):
                flags, method = struct.unpack_from('<HH', index, match.start() - 38)
                if flags & 1 or index[match.end() + 168] or method not in (0, 8, 100):
                    continue
                name = match[0].decode().lower().replace('\\', '/').split('/')[-1]
                sizes = struct.unpack_from('<QQQ', index, match.end() + 4)
                parts[name] = read_member(source, (*sizes, method, name))

    def material(name):
        header = parts[name]
        end = 148 if header[84:88] == b'DX10' else 128
        with Image.open(BytesIO(header[:end] + parts[name + '.6']), formats=['DDS']) as dds:
            return np.asarray(dds)[..., :2]

    district = np.frombuffer(parts['stanton3_splat.dds'], 'u1', offset=148).reshape(1024, 1024) >> 4
    global_rg = material('stanton3_clim.dds')
    tiles_rg = []
    for key in DISTRICTS:
        rg = material(f'arccorp_{key}_clim.dds')
        # 各材质每圈重复采样，先对完整主层做面积积分，保留板材的明暗结构。
        tile = rg.reshape(256, 4, 256, 4, 2).mean(axis=(1, 3)).round().astype('u1')
        tiles_rg.append(levels(tile) - .5)
    return district, levels(global_rg), np.stack(tiles_rg)


def levels(rg):
    """按各通道实际占比分配色阶，让窄值域的材质变化也能看清。"""
    out = np.empty(rg.shape, dtype='f4')
    for i in range(2):
        src = rg[..., i]
        count = np.bincount(src.ravel(), minlength=256)
        rank = (count.cumsum() - count * .5) / src.size
        out[..., i] = (.78 * rank + .22 * np.arange(256) / 255)[src]
    return out


def render():
    district, global_rg, plates = city_fields()
    ink = np.frombuffer(bytes.fromhex(' '.join(DISTRICTS.values())), 'u1').astype('f4')
    ink = ink.reshape(-1, 4, 3)
    out = np.empty((HEIGHT, WIDTH, 3), dtype='u1')
    step = 2 * np.pi / WIDTH
    lon = (np.arange(WIDTH, dtype='f4') + .5) * step
    east, north = np.cos(lon), np.sin(lon)
    for row in range(0, HEIGHT, 64):
        colat = (row + np.arange(64, dtype='f4')[:, None] + .5) * step
        # ArcCorp 极射投影：南北共用一个圆盘；左边 +X、向右 +Y，图像 Y 向下。
        r = np.tan(.5 * np.minimum(colat, np.pi - colat))
        u = ((1 + r * east) * 512).astype('i4')
        v = ((1 + r * north) * 512).astype('i4')
        zone = district[v, u]
        material = global_rg[v, u]

        # 局部板材按球面主轴展开，取该城区自己的纹理。fFractalScale=16，偏移表全零。
        x, y, z = np.sin(colat) * east, np.sin(colat) * north, np.cos(colat)
        xy = np.maximum(abs(x), abs(y))
        s = np.where((abs(x) >= abs(y)) & (abs(x) > abs(z)), y, x)
        t = np.where(abs(z) >= xy, y, z)
        s, t = s * (16 * 256) - .5, t * (16 * 256) - .5
        i, j = np.floor(s).astype('i4'), np.floor(t).astype('i4')
        detail = np.zeros_like(material)
        for di, wx in ((0, 1 - (s - i)), (1, s - i)):
            for dj, wy in ((0, 1 - (t - j)), (1, t - j)):
                detail += plates[zone, (j + dj) % 256, (i + di) % 256] * (wx * wy)[..., None]

        warm = np.clip(material[..., 0] + .45 * detail[..., 0], 0, 1)[..., None]
        light = np.clip(material[..., 1] + .75 * detail[..., 1] + .2 * detail[..., 0], 0, 1)[..., None]
        cool = ink[zone, 0] * (1 - light) + ink[zone, 1] * light
        copper = ink[zone, 2] * (1 - light) + ink[zone, 3] * light
        out[row:row + 64] = np.rint(cool * (1 - warm) + copper * warm)
    Image.fromarray(out).save(DATA / 'arccorp.png')
    print(f'arccorp.png {WIDTH}x{HEIGHT} RGB: stanton3_splat + stanton3_clim + {len(plates)} district materials')


if __name__ == '__main__':
    render()

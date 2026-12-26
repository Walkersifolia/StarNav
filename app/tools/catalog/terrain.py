"""从本机 LIVE 的 PlanetTech v4 数值层绘制北向上、左边 0° 的彩色地表图。"""
from io import BytesIO
import json
from math import isqrt
import mmap
from pathlib import Path
import re
import struct
import subprocess
import sys
from zipfile import ZipFile
import zlib

import numpy as np
from PIL import Image
import zstandard


LIVE = Path(r'D:\Roberts Space Industries\StarCitizen\LIVE\Data.p4k')
STARBREAKER = Path(r'D:\StarBreaker\cli\starbreaker.exe')
DATA = Path(__file__).resolve().parents[2] / 'data'

# 自绘地貌色带，从低到高。色彩取意于各地岩土、植被和冰雪，不划定真实群系边界。
PALETTES = {
    'hurston':   '142e39 2c4847 575d49 816b43 9b825a b7a58a',  # 水域、旱草原与矿土
    'arial':     '30262b 573635 804639 99633d ad8954 c3ae83',  # 红原、黄脊
    'aberdeen':  '242924 444632 676036 89804a a09962 beaf83',  # 硫黄、枯草
    'magda':     '142a34 204851 326765 5d7d73 8b907e b4af97',  # 蓝绿土
    'ita':       '2a282d 503936 784a3c 8a6456 90827b b3aba0',  # 红砂、灰岩
    'cellin':    '22242a 36393e 545352 726b64 928b80 b6afa1',  # 火山灰
    'daymar':    '242832 302d34 3b3235 463737 513d38 5c433a 674a3c 71513f '
                 '7a5943 836249 8c6c51 95765b 9d8267 a69076 b19f87 beaf9b',
    'yela':      '1b2c3c 35495b 53687a 758a96 9baeb3 c6d1d0',  # 冰壳、雪原
    'lyria':     '172e42 2c5065 437688 6998a8 99b8c5 c7d6d9',  # 冰火山
    'wala':      '202735 374458 4e6075 727888 948e91 b9ada3',  # 晶岩、裸地
    'microtech': '142c38 294b50 456862 6a8588 9baeb8 ced8dd',  # 林地、雪峰
    'calliope':  '1a212e 333e50 475973 667b90 8d9fae bbc8cd',  # 暗色冰岩
    'clio':      '102d37 1c514f 33736c 63958c 95b4ac cad9d3',  # 翡翠海、积雪
    'euterpe':   '1c314c 345674 527b9c 799db5 a7bccc cfd9df',  # 冻海与冰盖
    'pyro-i':    '132233 203b55 305e7c 517c90 818e99 b2acaa',  # 蓝黑曜岩
    'monox':     '302326 55352d 804935 9f6944 b18d63 c5b08d',  # 荒漠、矿区
    'bloom':     '152f43 2d505c 536d66 7d8b76 a2a99a c8d0cf',  # 盐湖、冻原
    'pyro-iv':   '122c39 244c51 446448 717d4c 928c67 b5a891',  # 湖盆、苔绿色丘陵
    'ignis':     '2b232a 553433 78443a 935949 ad7859 c1a086',  # 干河谷与红岩
    'vatra':     '161820 2c2d39 48434d 67565a 8a7066 ad9481',  # 暗色火山岩
    'adir':      '171c26 333743 50515c 6f6c71 8f8581 b3a698',  # 黑曜岩、陨坑
    'fairo':     '282231 513543 78464a 996051 b18261 c8ab85',  # 棕红石坡
    'fuego':     '202523 3c4930 655b30 905f34 ac793e c5a061',  # 暗黄土、橙红林地
    'vuur':      '25262b 47423d 6a5b39 917638 ad995d bdb697',  # 黄土与暗岩
    'terminus':  '112739 234453 3e605e 636f6b 898987 b2aba4',  # 寒冷海岸、裸岩
}

def read_member(source, member):
    raw_size, size, local, method, _ = member
    source.seek(local + 26)
    name_len, extra_len = struct.unpack('<HH', source.read(4))
    source.seek(name_len + extra_len, 1)
    raw = source.read(size)
    if method == 100:
        return zstandard.ZstdDecompressor().decompress(raw, max_output_size=raw_size)
    if method == 8:
        return zlib.decompress(raw, -15)
    return raw


def live_layers(codes, layer):
    # 按天体与图层分别寻址，DDS 只读头和最高采样，所有源数据留在内存。
    with LIVE.open('rb') as source:
        source.seek(-65536, 2)
        tail = source.read()
        record, = struct.unpack_from('<Q', tail, tail.rindex(b'PK\x06\x07') + 8)
        source.seek(record + 40)
        length, start = struct.unpack('<QQ', source.read(16))
        base = start - start % mmap.ALLOCATIONGRANULARITY
        entries = {code: {} for code in codes}
        headers = {}
        with mmap.mmap(source.fileno(), start + length - base,
                       access=mmap.ACCESS_READ, offset=base) as index:
            for m in layer.finditer(index, start - base):
                code = next(g for g in m.groups() if g).lower().split(b'_', 1)[0]
                flags, method = struct.unpack_from('<HH', index, m.start() - 46 + 8)
                if flags & 1 or method not in (0, 8, 100):
                    continue
                raw_size, size, local = struct.unpack_from('<QQQ', index, m.end() + 4)
                name = m[0].decode('ascii').replace('\\', '/').split('/')[-1]
                stem = name.lower().partition('.dds')[0]
                member = raw_size, size, local, method, name
                if name.lower().endswith('.dds'):
                    headers[code, stem] = member
                if stem not in entries[code] or raw_size > entries[code][stem][0]:
                    entries[code][stem] = member
        for code, key in codes.items():
            for stem, member in entries[code].items():
                if '.dds.' in member[-1].lower():
                    if (code, stem) not in headers:
                        continue
                    header = read_member(source, headers[code, stem])
                    length = 148 if header[84:88] == b'DX10' else 128
                    raw = header[:length] + read_member(source, member)
                else:
                    raw = read_member(source, member)
                yield key, member[-1], raw


def planet_data(pack, code):
    # 只读取该天体同名的地表定义，不展开对象容器、地标或其他记录。
    planet = re.compile(rb'(?:^|[\\/])' + code + rb'\.(?:ale|pla)$', re.I)
    with ZipFile(BytesIO(pack)) as soc:
        for item in soc.infolist():
            if not planet.search(item.filename.encode()) or item.flag_bits & 1:
                continue
            if item.compress_type in (0, 8, 100):
                blob = read_member(soc.fp, (item.file_size, item.compress_size, item.header_offset,
                                             item.compress_type, item.filename))
                start = re.search(rb'\{\s*"[\w ]+"\s*:', blob)
                if start:
                    return json.JSONDecoder().raw_decode(blob[start.start():].decode('latin1'))[0]


def collect(ids):
    bodies = json.loads((DATA / 'starmap.json').read_text(encoding='utf-8-sig'))['bodies']
    codes = {bodies[key]['raw_oc']['InternalName'].lower().encode('ascii'): key
             for key in PALETTES if key in ids}
    target = b'(' + b'|'.join(codes) + b')'
    system = rb'(?:stanton|pyro)[\\/]'
    texture = rb'(?:clim(?:_skyl)?|hum_temp|splat|geo_soil_type|soil_amount|soil_color|normals?|norm|ddna?|vegetation|water_mask|ocean_mask|frozen_ocean_mask)'
    layer = re.compile(rb'Data[\\/](?:Textures[\\/]planets[\\/]global[\\/]' + system + target
                       + rb'[\\/][\w.-]*(?:displ\.r16|_' + texture + rb'\.dds(?:\.\d+)?)'
                       + rb'|Textures[\\/](?:[\w. -]+[\\/])*' + target + rb'_frozen_ocean_mask\.dds(?:\.\d+)?'
                       + rb'|ObjectContainers[\\/]pu[\\/]system[\\/]' + system + target
                       + rb'\.socpak)(?![\w.])', re.I)
    sources = {key: {} for key in codes.values()}
    for key, name, raw in live_layers(codes, layer):
        name = name.lower()
        if name.endswith('.socpak'):
            planet = planet_data(raw, name.split('.')[0].encode('ascii'))
            if planet is not None:
                sources[key]['planet'] = planet
        elif name.endswith('.r16'):
            side = isqrt(len(raw) // 2)
            sources[key]['height'] = np.frombuffer(raw, dtype='>u2').reshape(side, side)
        else:
            sources[key][name.partition('.dds')[0]] = raw
    # A standalone Terminus update needs Yela's ice mask, not another Yela map.
    if 'terminus' in sources and 'yela' not in sources:
        mask = re.compile(rb'Data[\\/]Textures[\\/]planets[\\/]global[\\/]stanton[\\/]'
                          rb'(stanton2c)[\\/][\w.-]*_ocean_mask\.dds(?:\.\d+)?(?![\w.])', re.I)
        for _, _, raw in live_layers({b'stanton2c':'yela'},mask):
            sources['terminus']['pyro6_ocean_mask'] = raw
    return sources



def material_inputs(fields):
    textures = {}
    for name, raw in fields.items():
        if not isinstance(raw, bytes):
            continue
        role = name.split('_', 1)[1].removeprefix('global_')
        # 不把城市局部材质图当成全球经纬纹理。
        if role in ('clim', 'clim_skyl', 'splat', 'ddn', 'ocean_mask', 'frozen_ocean_mask'):
            textures[role] = raw
    return fields['height'], textures, fields['planet']['data']


def ecosystem_files(source, planets):
    """StarBreaker 只列生态定义；按行星的 GUID 取相应地形与气候，不导出数据包。"""
    listing = subprocess.check_output([
        str(STARBREAKER), 'p4k', 'list', '--p4k', str(LIVE), '--filter',
        'Data/Libs/EcoSystems/PU/system/planet_techv4/*.eco',
    ], encoding='utf-8-sig')
    names = {line.partition('\t')[0].replace('\\', '/').lower() for line in listing.splitlines()}
    wanted = {guid.lower() for _, _, planet in planets.values()
              for guid in planet['General']['uniqueEcoSystemsGUIDs']}
    source.seek(-65536, 2)
    tail = source.read()
    start, = struct.unpack_from('<Q', tail, tail.rindex(b'PK\x06\x07') + 8)
    source.seek(start + 40)
    size, index_pos = struct.unpack('<QQ', source.read(16))
    base = index_pos - index_pos % mmap.ALLOCATIONGRANULARITY

    def members(pattern, wanted_names):
        for match in re.finditer(pattern, directory, re.I):
            name = match[0].decode('ascii').replace('\\', '/').lower()
            key = re.sub(r'(?<=\.dds)\.\d+$', '', name)
            if key not in wanted_names:
                continue
            flags, method = struct.unpack_from('<HH', directory, match.start()-38)
            if flags & 1 or method not in (0, 8, 100):
                continue
            yield key, (*struct.unpack_from('<QQQ', directory, match.end()+4), method, name)

    definitions, textures, headers = {}, {}, {}
    with mmap.mmap(source.fileno(), index_pos+size-base, access=mmap.ACCESS_READ, offset=base) as directory:
        for _, entry in members(rb'Data[\\/]Libs[\\/]EcoSystems[\\/][\w. \\/-]+\.eco(?![\w.])', names):
            eco = json.loads(read_member(source, entry).decode('utf-8-sig'))
            guid = eco['GUID'].lower()
            if guid in wanted:
                definitions[guid] = tuple('data/textures/planets/terrain/' +
                    eco['Textures'][field].lower().replace('\\', '/').replace('.tif', '.dds')
                    for field in ('elevationTexture', 'ecoSystemClimateTexture'))
        paths = {name for pair in definitions.values() for name in pair}
        pattern = rb'Data[\\/]Textures[\\/]planets[\\/]terrain[\\/][\w. \\/-]+\.(?:r16|dds(?:\.\d+)?)(?![\w.])'
        for path, entry in members(pattern, paths):
            if entry[-1].endswith('.dds'):
                headers[path] = entry
            if path not in textures or entry[0] > textures[path][0]:
                textures[path] = entry
    return definitions, textures, headers


def texture_grid(source, library, data, width):
    """把一格气候区实际覆盖的局部地形放入同一个采样网格。"""
    definitions, textures, headers = library
    params = data['General']
    sphere = params['tSphere']
    nx, ny = data['globalSplatXY']
    repeat = ny / sphere['fFractalScale']
    # 16 分之一圈的材质偏移落在整格上。面积缩采样取自原始纹理，不添加噪声。
    pitch = width / (2*repeat)
    side = int(np.ceil(pitch/16))*16
    tiles = np.zeros((16, side, side, 3), dtype='f')
    placement = np.asarray(data['splatMap'], dtype='u1').reshape(ny, nx, 4)[..., 2] >> 4
    for k, guid in enumerate(params['uniqueEcoSystemsGUIDs']):
        if guid.lower() not in definitions or not np.any(placement == k):
            continue
        elev, clim = definitions[guid.lower()]
        raw = read_member(source, textures[elev])
        n = isqrt(len(raw)//2)
        heights = np.frombuffer(raw, '>u2').reshape(n, n).astype('f')
        heights = (heights - 32767) * (1000*sphere['fGScale']/32767)
        pixels = read_member(source, textures[clim])
        if textures[clim] != headers[clim]:
            header = read_member(source, headers[clim])
            pixels = header[:148 if header[84:88] == b'DX10' else 128] + pixels
        climate = dds_plane(pixels)
        # 高程样点在格点，气候样点在格心。循环取边，避免拼接缝。
        for channel, values in enumerate((heights, climate[..., 0]*2-1, climate[..., 1]*2-1)):
            pad = int(np.ceil(max(values.shape)*3/side))+1
            padded = Image.fromarray(np.pad(values.astype('f'), pad, mode='wrap'))
            edge = pad + (0.5 if channel == 0 else 0)
            box = edge, edge, edge+values.shape[1], edge+values.shape[0]
            tiles[k, ..., channel] = np.asarray(padded.resize((side, side), Image.Resampling.LANCZOS, box=box))
    ow, oh = data['randomOffsetXY']
    shifts = np.asarray(data['randomOffset'][:ow*oh], dtype='u1').reshape(oh, ow)
    packed = shifts[np.arange(ny)[:, None]*oh//ny, np.arange(nx)*ow//nx].astype('i4')
    if sphere['bRandomOffsetsIn2D']:
        u, v = (packed & 15)*(side//16), (packed >> 4)*(side//16)
    else:
        u = v = np.rint(packed*(side/256)).astype('i4')
    return tiles, placement.astype('i4'), u, v, repeat


def local_field(grid, longitude, colatitude, blend):
    """以地表位置取样四个相邻的生态格。高纬区切到半球投影以免纹理被挤成条。"""
    tiles, slots, ox, oy, repeat = grid
    ny, nx = slots.shape
    side = tiles.shape[1]
    def axis(coords):
        left = np.floor(coords).astype('i4')
        f = coords - left.astype('f')
        t = f*f*f*(10+f*(6*f-15))
        return ((left, 1-t), (left+1, t)) if blend else ((left, 1),)

    xs, ys = axis(longitude*nx), axis(colatitude*ny)
    def sample(u, v):
        x = u*(side*repeat) - 0.5
        y = v*(side*repeat) - 0.5
        i, j = np.floor(x).astype('i4'), np.floor(y).astype('i4')
        fx, fy = (x-i.astype('f'))[..., None], (y-j.astype('f'))[..., None]
        out = np.zeros((colatitude.size, longitude.size, 3), 'f')
        for cx, wx in xs:
            for cy, wy in ys:
                cell = cy.clip(0,ny-1), cx % nx
                layer = slots[cell]
                left, top = (i+ox[cell])%side, (j+oy[cell])%side
                right, bottom = (left+1)%side, (top+1)%side
                a = tiles[layer,top,left]*(1-fx) + tiles[layer,top,right]*fx
                b = tiles[layer,bottom,left]*(1-fx) + tiles[layer,bottom,right]*fx
                out += (a+(b-a)*fy)*np.asarray(wx*wy, dtype='f')[...,None]
        return out

    z = np.cos(colatitude*np.pi)
    polar = np.clip(10*z*z-1.5,0,1)[...,None]
    if polar.max()==0:
        return sample(2*longitude, colatitude)
    radius = np.sin(colatitude*np.pi)/(1+abs(z))
    theta = longitude * (2*np.pi)
    caps = sample((1+radius*np.cos(theta))*0.555, (1+radius*np.sin(theta))*0.555)
    if polar.min()==1:
        return caps
    return caps*polar + sample(2*longitude,colatitude)*(1-polar)


# 配色只用于已启用海洋且低于该天体零面的区域。三色分别为深水、浅水、岸线。
WATER = {
    'hurston':   '0c2636 28736e 75b5a3', 'yela':      '335472 8fb7c5 d6ebed',
    'microtech': '23465c 7dafc2 ccecf2', 'clio':      '082e38 239a83 8ae4ca',
    'euterpe':   '2c527e 87badb d3eef7', 'monox':     '272638 6b6577 c6aa91',
    'bloom':     '132a46 3a8194 9cc4c5', 'pyro-iv':   '0c2b34 2f756e 8ab9a5',
    'fairo':     '231d30 604654 b88c84', 'fuego':     '153134 506a54 baba82',
    'terminus':  '28404f 7c9ea3 c3d8ce',
}


def dds_plane(raw):
    # 本批全球层的 DX10 数值格式：R8、BC4、BC5、带符号的 BC5 法线。
    h, w = struct.unpack_from('<II', raw, 12)
    fmt, = struct.unpack_from('<I', raw, 128)
    if fmt == 61:
        return np.frombuffer(raw, 'u1', count=w*h, offset=148).reshape(h, w)
    channels = 1 if fmt == 80 else 2
    blocks = np.frombuffer(raw, '<u8', count=w*h*channels//16, offset=148)
    ends = blocks.view('i1' if fmt == 84 else 'u1').reshape(-1, 8)[:, :2].astype('f')
    if fmt == 84:
        ends = np.maximum(ends / 127, -1)
    else:
        ends /= 255
    a, b = ends.T
    table = np.empty((len(blocks), 8), dtype='f')
    table[:, :2] = ends
    for i in range(1, 7):
        short = a + (b-a)*(i/5) if i < 5 else (1 if i == 6 else (-1 if fmt == 84 else 0))
        table[:, i+1] = np.where(a > b, a + (b-a)*(i/7), short)
    indices = ((blocks[:, None] >> np.arange(16, 64, 3, dtype='uint64')) & 7).astype('intp')
    values = np.take_along_axis(table, indices, axis=1)
    pixels = values.reshape(h//4, w//4, channels, 4, 4).transpose(0, 3, 1, 4, 2)
    return pixels.reshape(h, w, channels).squeeze()


def colors(spec):
    return np.frombuffer(bytes.fromhex(spec), dtype='uint8').reshape(-1, 3).astype('f')


def grade(key):
    tones = colors(PALETTES[key])
    stops = np.linspace(0, 255, len(tones))
    return np.column_stack([np.interp(np.arange(256), stops, c) for c in tones.T]).astype('f')


def groups(labels, shades):
    # 同一材质组合使用本天体实际色表的区域均值，不为编号任意分配群系或颜色。
    ids = np.unique(labels, return_inverse=True)[1].ravel()
    counts = np.bincount(ids)
    means = np.column_stack([np.bincount(ids, c) / counts for c in shades.reshape(-1, 3).T])
    return ids.reshape(shades.shape[:2]), means[ids].reshape(shades.shape).astype('f')


def material_table(data):
    def albedo(name):
        linear = np.asarray(data[name]['mip0'], dtype='f')[..., :3] / 255
        return 255*np.where(linear <= .0031308, linear*12.92, 1.055*linear**(1/2.4)-.055)
    near = albedo('nearColorGlossLUT')
    rock = albedo('bedrockColorGlossLUT')
    # 地表材质、散布物和植被笔刷以不同 ID 组合区分，不用 ID 数值代替植被密度。
    keys = np.stack([np.asarray(data[k], dtype='int64') for k in
                     ('groundTexIDLUT', 'brushIDLUT', 'objectPresetLUT')], axis=-1)
    classes = np.unique(keys.reshape(-1, 3), axis=0, return_inverse=True)[1].reshape(128, 128)
    labels, regional = groups(classes, near)
    # Pick a distinct colour for each material/brush family, retaining the
    # variation within it. Saturation changes do not move the class boundaries.
    base = regional*.60 + near*.40
    grey = (base[..., 0]*.21 + base[..., 1]*.72 + base[..., 2]*.07)[..., None]
    return grey + (base-grey)*1.55, rock, labels


def smooth(z, d):
    east = (.5*z + .25*(np.roll(z, d, 1) + np.roll(z, -d, 1)))
    north = np.pad(east, ((d, d), (0, 0)), mode='edge')
    return .5*east + .25*(north[2*d:] + north[:-2*d])


def plane(values):
    # 全球图首列是 +X，沿 +Y 增加。南北止于极点，东西循环取样。
    border = np.pad(values.astype('f'), ((2, 2), (0, 0)), mode='edge')
    return Image.fromarray(np.pad(border, ((0, 0), (2, 2)), mode='wrap'))


def uv(channel):
    return np.clip(channel*128, 0, 127).astype('uint8')


def boundaries(x):
    center = x[1:-1]
    return (center != x[:-2]) | (center != np.roll(center, 1, axis=1))


def river_lines(image, rivers, color):
    from PIL import ImageDraw
    draw = ImageDraw.Draw(image)
    width, height = image.size
    for river in rivers:
        nodes = river['value']['nodes']
        if len(nodes) < 2:
            continue
        x,y,z = np.asarray([n['position'] for n in nodes]).T
        u = np.unwrap(np.arctan2(y,x)) * (width / (2*np.pi))
        v = height * (.5 - np.arctan2(z, np.hypot(x,y))/np.pi)
        for offset in (-width, 0, width):
            draw.line(list(zip((u+offset).tolist(), v.tolist())), fill=tuple(map(int,color)), width=2)


def draw_planet(key, terrain, fields, data, source, library):
    sphere = data['General']['tSphere']
    ocean = data['oceanParams']['General']
    scale = sphere['fScaleH']
    z = (terrain.astype('f')/65535 - sphere['fNegativeOffsetWorld'])*scale
    n = z.shape[0]
    width = 8192
    height = width//2
    detail = texture_grid(source, library, data, width)
    local = data['General']['textureLayers']
    mix = not data['General']['bDisableEcoBlending']
    u = (np.arange(width, dtype='f')[None, :]+.5)/width
    result = Image.new('RGB', (width, height))
    step = np.pi*sphere['fPlanetTerrainRadius']/n
    low, high = np.percentile(z, [.5, 99.5]).astype('f')
    tones = grade(key)
    ground, rock, districts = material_table(data)
    # v4 R=湿度 G=温度。先插值物理场，再查本天体 128×128 色表，保留分区边界。
    climate = dds_plane(fields['clim'])
    humidity, temperature = climate[...,0], climate[...,1]
    if 'clim_skyl' in fields:
        # Hurston 使用分离的湿度数据；温度沿用普通全球气候层。
        humidity = dds_plane(fields['clim_skyl'])[...,0]
    wet, heat = plane(humidity), plane(temperature)

    # 高程曲率、宽山脊和坡向均按每颗天体自己的原始采样距离、起伏幅度计算。
    broad = smooth(smooth(z, 1), 3)
    relief = z - broad
    unit = scale / 65535
    ridges = plane(np.tanh(relief / (relief.std() + unit)))
    gx = (np.roll(z, -1, 1)-np.roll(z, 1, 1))/(4*step)
    gy = np.gradient(z, axis=0)/step
    slope_unit = np.hypot(gx, gy).mean() + unit/step
    macro = (np.roll(broad, -1, 1)-np.roll(broad, 1, 1))*.25 + np.gradient(broad, axis=0)
    macro_light = plane(np.tanh(macro / (macro.std()+unit)))
    normals = None
    if 'ddn' in fields:
        normal = dds_plane(fields['ddn'])
        tilt = np.hypot(normal[...,0], normal[...,1])
        normals = plane(tilt / (tilt + tilt.mean() + 1/127))
    elevation = plane(z)
    pixel_m = np.pi*sphere['fPlanetTerrainRadius']/height
    if ocean['Enabled']:
        deep, shallow, shore = colors(WATER[key])
        mask = fields.get('frozen_ocean_mask', fields.get('ocean_mask'))
        ice = plane(dds_plane(mask)) if mask is not None and ocean['Frozen'] else None

    for top in range(0, height, 128):
        bottom = min(top+128, height)
        def sample(img, halo=0, method=Image.Resampling.BICUBIC):
            w,h = img.size
            box = (2.5, 2.5+(top-halo)*(h-4)/height, w-1.5, 2.5+(bottom+halo)*(h-4)/height)
            return np.asarray(img.resize((width, bottom-top+2*halo), method, box=box))

        v = np.clip((np.arange(top-1,bottom+1,dtype='f')[:,None]+.5)/height, 0, 1)
        patch = local_field(detail, u, v, mix)
        heights = sample(elevation, 1) + patch[...,0]
        h = heights[1:-1]
        # The equirectangular chart is 2:1, but a longitude pixel on the
        # ground is cos(latitude) times the length of a latitude pixel.
        parallel = np.sin(np.pi*v[1:-1])
        stride = np.rint(1/parallel).astype('i4')
        col = np.arange(width, dtype='i4')
        east = np.take_along_axis(h,(col+stride)%width,axis=1)
        west = np.take_along_axis(h,(col-stride)%width,axis=1)
        dx = (east-west)/(2*pixel_m*parallel*stride.astype('f'))
        dy = (heights[2:]-heights[:-2])/(2*pixel_m)
        slope = np.hypot(dx,dy)
        cutoff = sphere['fBedrockSlopeCutoff']
        exposure = np.clip((slope-cutoff*.5)/(cutoff+slope_unit), 0, 1)
        if normals is not None:
            exposure = exposure*.82 + sample(normals)*.18
        fine = (dx+dy)/np.sqrt(slope*slope+(slope_unit+.07)**2)
        light = 1 + np.clip(.32*fine + .13*sample(macro_light) + .085*sample(ridges), -.43,.38)
        # The ecosystem climate is a signed correction in LUT steps, not a
        # second global climate. Preserve the local contrast at map scale.
        a = uv(sample(wet,1,Image.Resampling.BILINEAR) +
               patch[...,2]*(.20*local['localHumidityInfluence']/127.5))
        b = uv(sample(heat,1,Image.Resampling.BILINEAR) +
               patch[...,1]*(.20*local['localTemperatureInfluence']/127.5))
        edge = boundaries(districts[b, a])
        a, b = a[1:-1], b[1:-1]
        material = ground[b,a]
        material += (rock[b,a]-material)*exposure[...,None]
        index = np.clip((h-low)*(255/(high-low+unit)), 0, 255).astype('uint8')
        # Let the local material determine colour; elevation supplies an
        # accent, not a continuous gradient painted over half the image.
        rgb = .18*tones[index] + .82*material
        light[edge] *= .94
        rgb *= light[...,None]
        if ocean['Enabled']:
            # 海陆使用双线性高程，避免三次插值过冲凭空画出小岛或湖泊。
            level = (sample(elevation, 1, Image.Resampling.BILINEAR) + patch[...,0]
                     - data['oceanParams']['Geometry']['OceanRadius'])
            sea = level < 0
            water = sea[1:-1]
            coast = water & (~sea[2:] | ~sea[:-2] | ~np.roll(water,1,1) | ~np.roll(water,-1,1))
            tint = np.exp(np.minimum(level[1:-1][water],0)/(scale*.065))
            if ocean['Frozen']:
                tint = .47 + .50*tint if ice is None else .21 + .32*tint + .46*sample(ice)[water]
            rgb[water] = (deep + (shallow-deep)*tint[:,None])*(.83+.17*light[water,None])
            rgb[coast] = shore
        result.paste(Image.fromarray(rgb.clip(0,255).astype('uint8')), (0,top))
    rivers = data['riverParams']['data']
    if rivers:
        river_lines(result, rivers, colors(WATER[key])[1])
    result.save(DATA / f'{key}.png', compress_level=4)
    print(f'{key}.png {width}x{height} RGB · {n}×{n} global + {len(data["General"]["uniqueEcoSystemsGUIDs"])} local slots', flush=True)


def paint(inputs):
    # Terminus 使用 Yela 同一张冰面材质遮罩，海岸仍由 Terminus 自身高程决定。
    if 'terminus' in inputs and 'yela' in inputs:
        inputs['terminus'][1]['ocean_mask'] = inputs['yela'][1]['ocean_mask']
    with LIVE.open('rb') as source:
        library = ecosystem_files(source, inputs)
        for key, fields in inputs.items():
            draw_planet(key, *fields, source, library)


def render_batch(sources):
    paint({key:material_inputs(fields) for key,fields in sources.items()})


if __name__ == '__main__':
    render_batch(collect(sys.argv[1:] or ['daymar']))

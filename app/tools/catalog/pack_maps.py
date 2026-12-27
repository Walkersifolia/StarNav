"""从制图母版直接生成玩家版贴图；Nyx I 原图和湿地层不转码。"""
from pathlib import Path
import sys

from PIL import Image


APP = Path(__file__).resolve().parents[2]
DEST = APP.parent / 'StarNav' / 'data'
QUALITY = {'arccorp': 93, 'crusader': 88, 'orison': 90}


def pack(names):
    source_bytes = packed_bytes = 0
    for name in names:
        source = APP / 'data' / f'{name}.png'
        target = DEST / f'{name}.webp'
        with Image.open(source) as image:
            image.save(target, quality=QUALITY.get(name, 89), method=5, alpha_quality=100)
        source_bytes += source.stat().st_size
        packed_bytes += target.stat().st_size
    print(f'{len(names)} 张：{source_bytes:,} → {packed_bytes:,} 字节')


if __name__ == '__main__':
    pack(sys.argv[1:])

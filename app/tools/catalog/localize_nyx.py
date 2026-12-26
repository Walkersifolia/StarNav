"""离线制备 Nyx I 或 StarMap 地名。只读本机 LIVE 的中英词条，不提取整包、不改坐标库。"""
import argparse
from collections import defaultdict, Counter
import json
import mmap
from pathlib import Path
import re
import struct
import zlib


def english_ini(path):
    # Read just the English localization member from the ZIP64 directory.
    name = b'Data\\Localization\\english\\global.ini'
    with path.open('rb') as f:
        f.seek(-65536, 2)
        tail = f.read()
        f.seek(struct.unpack_from('<Q', tail, tail.rindex(b'PK\x06\x07') + 8)[0])
        size, offset = struct.unpack_from('<QQ', f.read(56), 40)
        base = offset - offset % mmap.ALLOCATIONGRANULARITY
        with mmap.mmap(f.fileno(), size + offset - base, access=mmap.ACCESS_READ, offset=base) as cd:
            pos = cd.find(name, offset - base)
            while pos != -1:
                header = cd.rfind(b'PK\x01\x02', max(0, pos-2048), pos)
                length = struct.unpack_from('<H', cd, header + 28)[0]
                end = header + 46 + length
                if pos + len(name) == end:
                    raw_size, size, start = struct.unpack_from('<QQQ', cd, end+4)
                    break
                pos = cd.find(name, pos + 1)
            else:
                raise KeyError(name)
        f.seek(start)
        hdr = f.read(30)
        method = struct.unpack_from('<H', hdr, 8)[0]
        f.seek(sum(struct.unpack_from('<HH', hdr, 26)), 1)
        data = f.read(size)
    if method == 0:
        return data
    if method == 8:
        return zlib.decompress(data, -15)
    if method == 100 and data.startswith(b'\x28\xb5\x2f\xfd'):
        import zstandard
        return zstandard.ZstdDecompressor().decompress(data, max_output_size=raw_size)
    raise ValueError(f'英文词条存储方式不支持：{method}')


def terms(data):
    return {k: v.strip() for line in data.decode('utf-8-sig').splitlines()
            if line.startswith('Starchitect_Location_') for k, v in [line.split('=', 1)]}


def vocabulary(english, chinese):
    prefixes, suffixes, kinds = [], defaultdict(dict), defaultdict(list)
    for key, word in english.items():
        if not word or not chinese.get(key):
            continue
        m = re.fullmatch(r'Starchitect_Location_Faction_(\w+?)_(Prefix|Suffix)_\d+', key)
        if m:
            group, role = m.groups()
            if role == 'Prefix':
                prefixes.append((word, group, key))
            else:
                suffixes[group][word] = key
        elif key.startswith('Starchitect_Location_Archtype_'):
            kinds[word].append(key)
    prefixes.sort(key=lambda p: -len(p[0]))
    return prefixes, suffixes, kinds


def match_keys(row, tokens, chinese):
    prefixes, suffixes, kinds = tokens
    full = row['en']
    template = row['template'].split('_')
    # A complete prefix can be several words, e.g. Rayari + surname. The suffix
    # belongs to that faction, and can itself contain a phrase and a Roman numeral.
    heads = [(full[len(p)+1:], group, key) for p, group, key in prefixes if full.startswith(p+' ')]
    heads.append((full, '', ''))
    for rest, group, head in heads:
        # Liberated + Criminal 人名（含所有格）+ FirstLegion 后缀。
        if group == 'FirstLegion':
            for person, faction, key in prefixes:
                if faction == 'Criminal' and rest.startswith(person + ' '):
                    suffix = suffixes[group].get(rest[len(person)+1:])
                    if suffix:
                        return [head, key, suffix]
        for word, choices in kinds.items():
            if rest != word and not rest.startswith(word + ' '):
                continue
            tail = rest[len(word):].strip()
            suffix = suffixes[group].get(tail)
            if tail and not suffix:
                continue
            criminal = '_outlaw_' in row['template'] or '_criminal' in row['template']
            preferred = [k for k in choices if ('_Criminal_' in k) == criminal] or choices
            # Archtype_<类型>_…：同为 Stash，按实例区分 SupplyCache 和 Logistics。
            by_type = [k for k in preferred if k.split('_')[3].lower() in template]
            if by_type:
                preferred = by_type
            if row['preset'] == 'Hub':
                preferred = [k for k in preferred if '_Hub_' in k] or preferred
            if len({chinese[k] for k in preferred}) != 1:
                continue
            return [k for k in (head, preferred[0], suffix) if k]
    return []


# 地名键限定来源，英文全名再限定到本批地点。星体只走自己的专用键。
PLACE_KEYS = re.compile(
    rb'(?im)^((?:(?:Stanton[1-4][a-d]?|Pyro[1-6][a-f]?)_[\w-]+'
    rb'|(?:Stanton|Pyro|Nyx)_\w+_JPStation|Delamar_Levski|Pyro_ruinstation'
    rb'|Nyx_(?:Transit|SocialStation|OutlawStation|MoraineBase|Glaciem|Keeger)_\w+'
    rb'|RR_(?:ARC|CRU|MIC|HUR|P\d)(?:_L\d)?|ExecutiveHangar_\w+'
    rb'|AsteroidCluster_(?:\dBase|MiningBase)_\w+|Collector_Station_\d+_Name'
    rb'|ab_mine_pyro_region[a-z]+_(?:med|sml)_\d+|AsteroidBase_P\d_L\d|Pyro_asteroidbelt[A-Z]'
    rb'|Starchitect_Location_Archtype_Cave_\d+'
    rb'|\w+_Starmap_Name|FOB_Abandoned_\w+|AbandonedOutpost_\d+'
    rb'|mission_location_(?:(?:Stanton|Pyro|Nyx)_?)?\d+|ui_pregame_port_\w+_name'
    rb'|Stanton(?:Star|[1-4][a-d]?)?|Pyro(?:Star|[1-6])?|Nyx(?:_Star|[1-3])?|Delamar'
    rb')(?:,P)?)=([^\r\n]*)')


def canonical(name):
    return ' '.join(name.replace('’', "'").casefold().split())


def celestial_keys(bodies):
    public = {'pyro-i': 'Pyro I', 'pyro-iv': 'Pyro IV', 'pyro-v': 'Pyro V',
              'nyx1': 'Nyx I'}
    keys = {}
    for body_id, body in bodies.items():
        oc = body['raw_oc']
        if oc:
            code = oc['InternalName'].lower()
            label = public.get(body_id, oc['ObjectContainer'])
            names = {canonical(label), canonical(oc['ObjectContainer']), code}
            # Pyro V 的卫星键带有卫星名，例如 Pyro5a_Ignis。
            candidates = (code + '_' + label.lower(), code)
        else:
            names = {body_id}
            candidates = (body_id + ('_star' if body_id == 'nyx' else 'star'), body_id)
        for priority, key in enumerate(candidates):
            keys[key] = (body_id, priority, names)
    return keys


def place_forms(row):
    # 先完整匹配；只有可独立保留的编号才与整段地名分开。
    for name in dict.fromkeys([row['en'], row['title'], *row['aliases']]):
        yield (canonical(name),), ''
    name = row['en']
    numbered = re.fullmatch(r'(.+?)( #+\d+(?: \[F\])?)', name)
    if numbered:
        base, number = numbered.groups()
        yield (canonical(base),), number
        if base == 'a Private Landing Pad':
            yield ('private landing pad',), number
    elif re.fullmatch(r'.+ PAF I{1,3}', name):
        yield (canonical(name.replace(' PAF ', ' PAF-')),), ''
    elif name.startswith('Orison - '):
        yield tuple(map(canonical, name.split(' - '))), ''


def display_name(en, zh):
    # 本机词条常以换行或括号重复英文；segments 仍保存未裁剪的同键值。
    label = re.split(r'\\n|/n', zh, maxsplit=1)[0].strip()
    if en in ('Brushwood Platform', 'Hartmoore Platform'):
        return label.partition(' (')[0]
    for match in re.finditer(r'\s*[(（]([^()（）]+)[)）]', label):
        echo = canonical(match[1])
        if echo == canonical(en) or canonical(en).endswith('-' + echo):
            return (label[:match.start()] + label[match.end():]).strip()
    return label


def place_terms(ini, targets, sky):
    english = {}
    for match in PLACE_KEYS.finditer(english_ini(ini.parents[3] / 'Data.p4k')):
        key = match[1].decode('ascii').split(',')[0].lower()
        if key.endswith(('_desc', '_add', '_clinic', '_address')):
            continue
        en = match[2].decode('utf-8').strip()
        if canonical(en) in (sky[key][2] if key in sky else targets):
            english[match[1]] = (key, en)
    with ini.open('rb') as f:
        for line in f:
            raw_key, _, value = line.partition(b'=')
            if raw_key not in english:
                continue
            key, en = english[raw_key]
            zh = value.decode('utf-8').strip()
            label = display_name(en, zh)
            if re.search(r'[\u3400-\u9fff]', label):
                yield key, label, dict(key=raw_key.decode('ascii'), en=en, zh=zh)


def place_priority(key, system, code):
    owner = re.search(r'(stanton|pyro|nyx)([1-6][a-f]?)?(?:_|$)', key)
    if owner:
        if owner[1] != system:
            return None
        if owner[2] and code != system:
            # 卫星的通信阵列等也使用母星键。
            scope = owner[1] + owner[2]
            if not code.startswith(scope):
                return None
            return 0 if scope == code else 1
    if key.startswith('mission_location_'):
        return 3
    if key.startswith('ui_pregame_port_'):
        return 4
    return 2


def select_place(choices, system, code):
    ranked = defaultdict(list)
    for key, label, segment in choices:
        priority = place_priority(key, system, code)
        if priority is not None:
            ranked[priority].append((label, segment))
    if ranked:
        best = ranked[min(ranked)]
        if len({label for label, _ in best}) == 1:
            return best[0]


def prepare_starmap(root, ini):
    bodies = json.loads((root / 'starmap.json').read_text(encoding='utf-8'))['bodies']
    sky = celestial_keys(bodies)
    places = []
    targets = set()
    for body_id, body in bodies.items():
        if body_id == 'nyx1':
            continue  # 地点沿用独立的 Starchitect_Location_ 拼接表。
        oc = body['raw_oc']
        system = oc['System'].lower() if oc else body_id
        code = oc['InternalName'].lower() if oc else system
        for row in body['locations'] + body['records']:
            forms = list(place_forms(row))
            places.append((row, system, code, forms))
            for words, _ in forms:
                targets.update(words)

    index, stars = defaultdict(list), defaultdict(list)
    for key, label, segment in place_terms(ini, targets, sky):
        if key in sky:
            body_id, priority, _ = sky[key]
            stars[body_id].append((priority, label, segment))
        else:
            index[canonical(segment['en'])].append((key, label, segment))

    celestials, celestial_entries = {}, {}
    for body_id, choices in stars.items():
        _, label, segment = min(choices, key=lambda c: c[0])
        celestials[body_id] = label
        celestial_entries[body_id] = dict(en=segment['en'], segments=[segment])

    names, entries = {}, {}
    for row, system, code, forms in places:
        for words, number in forms:
            parts = [select_place(index[word], system, code) for word in words]
            if all(parts):
                names[row['id']] = ' - '.join(label for label, _ in parts) + number
                entries[row['id']] = dict(en=row['en'], segments=[seg for _, seg in parts])
                break
    result = dict(names=names, entries=entries, celestials=celestials, celestial_entries=celestial_entries)
    (root / 'starmap-names.json').write_text(
        json.dumps(result, ensure_ascii=False, separators=(',', ':')) + '\n', encoding='utf-8')
    print(f'天体 {len(celestials)}/{len(bodies)}，地点 {len(names)}/{len(places)}（不含 Nyx I 地点）')


def community_forms(row):
    """只拆有明确边界的地名、附注和编号。编号、站名均须对应，不近似匹配专名。"""
    en, typ = row['en'], row['Type']
    yield (canonical(en),), '', ''
    if typ == 'RestStop':
        station = re.fullmatch(r'((?:ARC|MIC|CRU|HUR)-L\d)-A (.+ Station)', en)
        if station:
            code, name = station.groups()
            yield (canonical(f'{code} {name}'),), '', f' · {code}-A'
        elif row['Planet'].lower() == 'jumppoint_nyx_pyro' and en == 'Gateway Station Pyro':
            yield ('pyro gateway',), '', ''
    if typ in ('Derelict Settlement', 'Forward Operating Base') and en.endswith(')'):
        name, _, note = en.rpartition(' (')
        if name:
            yield (canonical(name),), '', ' (' + note
    if typ == 'Asteroid Belt' and en.startswith('Akiro Cluster, '):
        yield ('akiro cluster',), '', en[len('Akiro Cluster'):]
    if typ == 'Cave':
        cave = re.fullmatch(r'Cave (\d+(?:\.\d+)?(?: #\d+| \(\d+\.\d+\))?)', en)
        if cave:
            yield ('cave',), '', ' ' + cave[1]
        if en == 'Whistlers Crypt':
            yield ("whistler's crypt",), '', ''
    if typ == 'Derelict Outpost':
        site = re.fullmatch(r'Derelict Outpost (#[0-9]+|[0-9]+)( \(.*\))?', en)
        if site:
            yield ('derelict outpost',), '', ' ' + site[1] + (site[2] or '')
    if typ == 'Security Outpost' and en == 'Security Pos tHasik':
        yield ('security post hasik',), '', ''
    if typ == 'Racetrack' and en == 'XGR - Snake Pit':
        yield ('the snake pit',), 'XGR - ', ''
    if typ == 'Underground Facility':
        if en == 'SPMC-1':
            yield ('shubin processing facility spmc-1',), '', ''
        elif en == 'Orison - Admin Center Platform':
            yield ('orison', 'admin center'), '', '平台'


def community_description(row):
    """类别释义不写入同键词段。只有通用类别模板才省去重复的英文类别词。"""
    en, kind = row['en'], row['kind']
    if kind == '未分类':
        return None
    generic = re.fullmatch(
        r'(Rock ?Cave|Sand Cave|Acidic Cave|Cave|Colonial Outpost|Colonial Bunker|'
        r'Derelict Outpost|Remote Outpost|Mining Tower|River)( XS)? (#?\d+(?:\.\d+)?)(.*)', en)
    if generic:
        base, size, number, note = generic.groups()
        kind = {'Rock Cave': '岩石洞穴', 'RockCave': '岩石洞穴', 'Sand Cave': '沙地洞穴',
                'Acidic Cave': '酸性洞穴', 'Remote Outpost': '偏远前哨站',
                'Colonial Outpost': '殖民地前哨站'}.get(base, kind)
        if base == 'Cave' and '[Acidic,' in note:
            kind = '酸性洞穴'
        note = {' (Fauna)': ' · 动物出没', ', Fauna': ' · 动物出没',
                ' (occupied)': ' · 已占用', ', Occupied': ' · 已占用',
                ' (unoccupied)': ' · 未占用', ' [Foot]': ' · 徒步'}.get(note, note)
        return f'〔类别：{kind}〕{size or ""} {number}{note}', kind
    if en.startswith(('Sand Cave Size ', 'Sand Cave, Abandoned,')):
        kind = '废弃沙地洞穴' if 'Abandoned' in en else '沙地洞穴'
        return f'〔类别：{kind}〕尺寸 {en.split("Size ")[1]}', kind
    if en.startswith('Frontier Fighters Hideout #'):
        kind = '地下藏身处'
    elif en.startswith('Kopion Lab #'):
        kind = '实验室'
    elif en.startswith(('OC_EscortMissionMarkup-', 'EscortMission ')):
        kind = '护送任务区域'
    elif en.startswith('AsteroidArena '):
        kind = '小行星竞技场'
    elif en.endswith(' Start'):
        kind += '起点'
    elif en.endswith(' Finish'):
        kind += '终点'
    return f'{en}〔类别：{kind}〕', kind


def extend_starmap(root, ini):
    path = root / 'starmap-names.json'
    result = json.loads(path.read_text(encoding='utf-8'))
    names, entries = result['names'], result['entries']
    bodies = json.loads((root / 'starmap.json').read_text(encoding='utf-8'))['bodies']
    pending, targets = [], set()
    for body_id, body in bodies.items():
        if body_id == 'nyx1':
            continue
        oc = body['raw_oc']
        system = oc['System'].lower() if oc else body_id
        code = oc['InternalName'].lower() if oc else system
        for row in body['locations'] + body['records']:
            if row['id'] in names:
                continue
            forms = list(community_forms(row))
            pending.append((row, system, code, forms))
            for words, _, _ in forms:
                targets.update(words)

    index = defaultdict(list)
    for key, label, segment in place_terms(ini, targets, {}):
        index[canonical(segment['en'])].append((key, label, segment))
    counts, missing = Counter(), []
    for row, system, code, forms in pending:
        place_id, en = row['id'], row['en']
        for words, prefix, suffix in forms:
            parts = []
            for word in words:
                options = index[word]
                if row['Type'] == 'Distribution Center':
                    options = [x for x in options if '_distributioncenter_' in x[0]]
                parts.append(select_place(options, system, code))
            if all(parts):
                match = 'same_key' if words == (canonical(en),) else 'composed'
                names[place_id] = prefix + ' - '.join(label for label, _ in parts) + suffix
                entries[place_id] = dict(en=en, match=match, segments=[seg for _, seg in parts])
                break
        else:
            description = community_description(row)
            if description is None:
                missing.append((place_id, en))
                continue
            label, category = description
            match = 'description'
            names[place_id] = label
            entries[place_id] = dict(en=en, match=match, category=category, segments=[])
        counts[match] += 1

    path.write_text(json.dumps(result, ensure_ascii=False, separators=(',', ':')) + '\n', encoding='utf-8')
    print(f"本批 {len(pending)}：同键 {counts['same_key']}，词段组合 {counts['composed']}，"
          f"类别释义 {counts['description']}，未处理 {len(missing)}；名称表共 {len(names)} 项")
    for place_id, en in missing:
        print(place_id, en)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('global_ini', type=Path, help='LIVE/data/Localization/chinese_(simplified)/global.ini')
    parser.add_argument('--dictionary-build', help='制备采用的 LIVE 构建号，不另读游戏清单')
    parser.add_argument('--starmap', action='store_true', help='仅制备 StarMap 地名及天体名')
    parser.add_argument('--extend-starmap', action='store_true', help='仅补充 StarMap 名称表中尚未覆盖的地点')
    args = parser.parse_args()
    ini = args.global_ini
    live = ini.parents[3]
    root = Path(__file__).resolve().parents[2] / 'data'
    if args.extend_starmap:
        return extend_starmap(root, ini)
    if args.starmap:
        return prepare_starmap(root, ini)
    snapshot = json.loads((root / 'nyx1.json').read_text(encoding='utf-8-sig'))
    build = args.dictionary_build
    en = terms(english_ini(live/'Data.p4k'))
    zh = terms(ini.read_bytes())
    tokens = vocabulary(en, zh)
    names, entries, missing = {}, {}, Counter()
    for row in snapshot['locations']:
        if not row['has_name']:
            continue
        keys = match_keys(row, tokens, zh)
        entries[row['id']] = {
            'en': row['en'], 'number': row['number'], 'aliases': row['aliases'],
            'segments': [{'key': k, 'en': en[k], 'zh': zh[k]} for k in keys],
        }
        if keys:
            names[row['id']] = ' '.join(zh[k] for k in keys)
        else:
            missing[row['en']] += 1
    result = {'game_build': snapshot['game_build'], 'dictionary_build': build,
              'names': names, 'entries': entries}
    (root/'nyx1-names.json').write_text(json.dumps(result, ensure_ascii=False, indent=1)+'\n', encoding='utf-8')
    print(f'地点 {snapshot["game_build"]} / 词条 {build}，已拼接 {len(names)}，未匹配 {sum(missing.values())}（{len(missing)} 种）')
    for name, count in missing.most_common(16):
        print(f'{count} × {name}')


if __name__ == '__main__':
    main()

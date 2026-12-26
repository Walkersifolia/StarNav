"""离线制备：--starmap 原位转换项目内裁选表；原 Nyx I 表和图层仍输出到新目录。"""
from pathlib import Path
import sys, csv, json, math
from collections import Counter
from datetime import datetime,timezone

HUB = '87a20324-f4a7-49f3-af6a-8d680db9a7a6'
GENERAL = '03632929-8e1c-448b-b31e-da360fc9d31f'
PRESETS = {'Hub': (HUB,True),'General':(GENERAL,False),'无 NavPoint':('',None)}
SECTOR = dict(alpine='高山',arctic='极地',beach='海岸',desert='沙漠',forest='森林',grass='草地',mountains='山地',swamp='沼泽')
KINDS = {'聚落':('habitation','compound'), '工农业':('agriculture','extraction','moisture','construction'),
         '安保':('securitypost',),'科研勘测':('science','surveyance'),'物流通信':('communications','logistics'),
         '补给点':('supplycache',),'营地':('campsite',),'洞穴':('cave',),'探测器':('probe',),
         '陨石':('meteorite',),'任务点':('game_logic',)}


def classify(template):
    for kind,tags in KINDS.items():
        if any('_'+tag+'_' in template for tag in tags):
            return kind
    raise ValueError(template)


def prepare(table, layers, output):
    from PIL import Image

    params=json.loads((layers/'nyx.json').read_text(encoding='utf8'))
    assert str(params['build'])=='13468618' and params['left_shift_px']==1252
    rows=[]
    with table.open(encoding='utf-8-sig',newline='') as f:
        for i,r in enumerate(csv.DictReader(f),2):
            eid=r['实体文件编号']
            name,template=r['地名或模板'],r['模板']
            xyz=tuple(float(r['局部'+k+'_m']) for k in 'XYZ')
            preset=r['星图预设']
            guid,qt=PRESETS[preset]
            assert r['禁用表命中']=='0' and r['StarMapRecordGUID']==guid and len(r['地点GUID'])==36
            assert abs(math.hypot(*xyz)-1e6-float(r['相对半径高度m']))<.0011
            sector=r['Starchitect分区']
            number=int(r['图号'] or 0)
            aliases=[]
            zh=''
            if qt:
                h=min(params['hubs'],key=lambda h:math.dist(xyz,h['xyz_m']))
                assert math.dist(xyz,h['xyz_m']) < .1
                x,y,z=xyz
                u=(math.atan2(y,x)*4096/math.tau-1252)%4096
                v=2048*(.5-math.atan2(z,math.hypot(x,y))/math.pi)
                assert math.dist([u,v],h['map_px'])<.01
                zh=h['zh']
                if h['en']!=name:
                    aliases.append(h['en'])
                if name=="Nam's Hub":
                    aliases.extend(["Ortega's Square",'南枢纽'])
            kind='枢纽' if qt else classify(template)
            status='设施标记 · 未逐站实飞' if qt else '动态实例 · 是否生成待核'
            if kind=='洞穴':
                status='洞穴地表参考 · 入口待实飞核对'
            if kind in ('任务点','陨石','探测器'):
                status='任务或生成参考坐标 · 不保证有实体'
            rows.append(dict(id='nyx1:'+eid,entity_id=eid,guid=r['地点GUID'],en=name,zh=zh,kind=kind,
                             xyz_m=xyz,qt=qt,aliases=aliases,status=status,number=number,template=template,
                             has_name=name!=template,sector=sector,sector_zh=SECTOR[sector],preset=preset,
                             star_map_record_guid=guid,disabled=False,source_line=i))
    assert len(rows)==1614 and len({r['id'] for r in rows})==len(rows)
    assert Counter(r['qt'] for r in rows)=={True:25,False:1421,None:168}
    terrain=Image.open(layers/'terrain.png')
    wet=Image.open(layers/'sadaryx.png').convert('L')
    assert terrain.size==wet.size==(4096,2048) and terrain.mode=='P'
    # 保留地貌轮廓和海上切口。只变调色板，压低滩涂高光和原有明暗对比。
    pal=terrain.getpalette()
    for i in range(0,len(pal),3):
        a,b,c=pal[i:i+3]
        if a<60 and b>120 and c>95:
            a,b,c=50,113,115
        pal[i:i+3]=[int(8+.50*a),int(20+.55*b),int(28+.56*c)]
    terrain.putpalette(pal)
    wet=wet.point(lambda x: 1 if x else 0)
    assert wet.histogram()[1]==27419
    wet.putpalette([0,0,0,48,255,214]+[0]*762)
    manifest=dict(source='NyxI-13468618/地表地点.csv',game_build='13468618',system='Nyx',body='nyx1',
                  generated_utc=datetime.now(timezone.utc).isoformat(),basis=1,units='body-fixed m',radius_m=1000000,
                  map=dict(width=4096,height=2048,left_shift_px=1252,projection='equirectangular'),
                  rights='仅限本地研究与验收，未核实再分发权',locations=rows)
    output.mkdir(exist_ok=False)
    (output/'nyx1.json').write_text(json.dumps(manifest,ensure_ascii=False,indent=1),encoding='utf8')
    terrain.save(output/'terrain.png')
    wet.save(output/'wetland.png',transparency=0,bits=1)
    print('instances',len(rows),'named',sum(r['has_name'] for r in rows),'zh',sum(bool(r['zh']) for r in rows))
    print(Counter(r['kind'] for r in rows),Counter(r['qt'] for r in rows))
    print('25 hub XYZ and pixels cross-checked; wetland pixels',wet.histogram()[1])


SURFACE_TYPES = {
    'Abandoned Outpost': '废弃前哨站', 'Animal Area': '动物活动区', 'Campsite': '营地',
    'Cave': '洞穴', 'Colonial Bunker': '殖民地掩体', 'Colonial Outpost': '殖民地前哨站',
    'Derelict Outpost': '前哨站遗址', 'Derelict Settlement': '聚落遗址',
    'Distribution Center': '配送中心', 'Drug Lab': '制毒实验室', 'Druglab': '制毒实验室',
    'Easteregg': '彩蛋', 'Forward Operating Base': '前线基地',
    'Ground Activation Platform': '地面启动平台', 'Landing Zone': '着陆区',
    'Meteorite': '陨石', 'Mining Base': '采矿基地', 'Onyx Facility': '地面设施',
    'Outlaw Supply Cache': '非法补给点', 'Outpost': '前哨站',
    'Planetary Alignment Facility': '行星校准设施', 'Prison': '监狱', 'Probe': '探测器',
    'Racetrack': '赛道', 'Racetrack (Community)': '社区赛道', 'River': '河流',
    'Scrapyard': '废料场', 'Security Outpost': '安保哨站', 'Spaceport': '太空港',
    'Survey Site': '勘测点', 'Underground Facility': '地下设施',
    'Unoccupied Territory': '无人区', 'Wreck': '残骸',
}
RECORD_TYPES = {
    'Asteroid': '小行星', 'Asteroid Belt': '小行星带', 'AsteroidBase': '小行星基地',
    'Comm Array': '通信阵列', 'Event': '活动地点', 'LandingZone': '着陆区',
    'Location': '中转点', 'Misc': '其他地点', 'Mission Area': '任务区域',
    'Object Container': '物件容器', 'Orbital Laser Platform': '轨道激光平台',
    'Orbital Station': '轨道站', 'RestStop': '空间站', 'Unknown': '未分类',
}


def surface_kind(poi):
    typ = poi.get('Type')
    detail = poi.get('Classification', '')
    archetype = poi.get('Archetype', '')
    # The source groups the four Orison platforms under Underground Facility.
    if poi['Planet'] == 'Crusader' and poi['PoiName'].startswith('Orison - ') and poi['PoiName'].endswith(' Platform'):
        return '平台'
    # Nyx I 的地面通信设施与轨道通信阵列共用 Type。
    if typ == 'Comm Array' and '_communications_' in archetype:
        return '通信设施'
    if typ == 'Misc' and '_moisture_' in archetype:
        return '水分采集场'
    if typ == 'Misc' and 'memorial' in poi['PoiName'].lower():
        return '纪念地'
    if detail.startswith('Mining Tower,'):
        return '采矿塔'
    if detail.startswith('Rooftop,'):
        return '屋顶停机坪'
    if 'STMGN_shuttle' in detail:
        return '穿梭站'
    if poi.get('POI_Subtype') == 'Platform':
        return '平台'
    return SURFACE_TYPES.get(typ)


def on_surface(poi, body, kind):
    xyz = poi.get('xyz_km')
    if not kind or not body['raw_oc'] or poi.get('Lifecycle') != 'active':
        return False
    if not xyz or None in xyz or not any(xyz):
        return False
    labels = {part.strip().lower() for part in poi.get('Classification', '').split(',')}
    labels.add(poi.get('POI_Subtype', '').lower())
    if labels & {'coordinates missing', 'indoor', 'interior', 'orbital station', 'retired'}:
        return False
    name = poi['PoiName'].strip().lower()
    if any(tag in name for tag in ('(old)', '(missing)', '(maybe at ', 'test entry #', '???')):
        return False
    # Yela 环带上的空间地点并非卫星地面；不按离球面多少公里猜测。
    if poi['Planet'] == 'Yela' and name in {
        'grim hex', 'bennyhenge', 'abandoned hab entry (grimhex)', "miner's lament"
    }:
        return False
    return math.hypot(*xyz) * 1000 <= body['grid_m']


def starmap_place(poi, body_id, local, kind):
    name = poi['PoiName'].strip()
    eid = local['entity_id'] if local else str(poi['item_id'])
    en = local['en'] if local and local['has_name'] else name
    aliases = list(local['aliases']) if local else []
    if name != en and name not in aliases:
        aliases.append(name)
    # 只取原分类明确列出的其他目录名，不把自由描述当作译名或别名。
    for part in poi.get('Classification', '').split(','):
        catalog, _, alias = part.strip().partition(': ')
        if catalog in ('CStone', 'VerseGuide', 'DSC') and alias and alias.lower() != 'unknown':
            aliases.append(alias)
    marker = poi.get('QTMarker')
    return dict(id=local['id'] if local else f'{body_id}:{eid}', entity_id=eid,
                en=en, title=poi['PoiName'], aliases=aliases, kind=kind,
                guid=poi.get('GUID'), item_id=poi['item_id'], Planet=poi['Planet'],
                Type=poi.get('Type'), QTMarker=marker, QuantumTarget=poi.get('QuantumTarget'),
                qt={1: True, 0: False}.get(marker))


def prepare_starmap():
    root = Path(__file__).resolve().parents[2] / 'data'
    target = root / 'starmap.json'
    data = json.loads(target.read_text(encoding='utf-8-sig'))
    nyx = json.loads((root / 'nyx1.json').read_text(encoding='utf-8-sig'))
    by_guid = {r['guid'].lower(): r for r in nyx['locations']}
    ids = {'pyro1': 'pyro-i', 'pyro4': 'pyro-iv', 'pyro5': 'pyro-v', 'nyx i': 'nyx1'}
    bodies, containers = {}, {}
    for oc in data['worlds']:
        system = oc['System'].lower()
        if system not in bodies:
            # 星系只承载检索记录，原点和零半径不是恒星的实测参数。
            bodies[system] = dict(center_m=[0, 0, 0], radius_m=0, grid_m=0, om_m=None,
                                  period_h=None, phase_deg=0, raw_oc=None, locations=[], records=[])
        container = oc['ObjectContainer'].lower()
        body_id = ids.get(container, container)
        if system == 'nyx' and body_id != 'nyx1':
            continue
        containers[system, container] = body_id
        radius, grid, om = oc['BodyRadius'], oc['GRIDRadius'], oc['OrbitalMarkerRadius']
        rotation = tuple(oc['RotQuat' + axis] for axis in 'WXYZ')
        period = oc['RotationSpeedX']
        bodies[body_id] = dict(
            center_m=oc['center_m'], radius_m=radius, grid_m=grid,
            om_m=om if om and radius < om <= grid else None,
            period_h=period if rotation == (1, 0, 0, 0) and period and grid > radius else None,
            phase_deg=oc['RotationAdjustmentX'], raw_oc=oc, locations=[], records=[])
    containers['pyro', 'pyro v'] = 'pyro-v'

    totals = Counter()
    for poi in data['locations']:
        system = poi['System'].lower()
        body_id = containers.get((system, poi['Planet'].lower()), system)
        body = bodies[body_id]
        local = by_guid.get(poi.get('GUID', '').lower()) if body_id == 'nyx1' else None
        kind = surface_kind(poi)
        row = starmap_place(poi, body_id, local, kind or RECORD_TYPES.get(poi.get('Type'), '未分类'))
        if on_surface(poi, body, kind):
            row['xyz_m'] = [v * 1000 for v in poi['xyz_km']]
            body['locations'].append(row)
            totals['地表'] += 1
        else:
            body['records'].append(row)
            totals['仅检索'] += 1
        if local:
            totals['Nyx I 共享 GUID'] += 1

    source = (f"{data['source']} (oc: m; pois: body-local km -> m); "
              f"Nyx I GUID: nyx1.json build {nyx['game_build']}")
    target.write_text(json.dumps(dict(source=source, bodies=bodies), ensure_ascii=False,
                                 separators=(',', ':')) + '\n', encoding='utf-8')
    print(f"星系及天体 {len(bodies)}，地表 {totals['地表']}，仅检索 {totals['仅检索']}，"
          f"Nyx I 共享 GUID {totals['Nyx I 共享 GUID']}")


if __name__=='__main__':
    if sys.argv[1:] == ['--starmap']:
        prepare_starmap()
    else:
        prepare(*map(Path,sys.argv[1:]))

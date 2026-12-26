//! The selection chart and the surface catalogue share identities, not coordinates.
use crate::timing::SEC;
use serde_json::Value;
use std::{f64::consts::TAU, sync::LazyLock};

pub struct Body {
    pub id: &'static str,
    pub parent: &'static str,
    pub title: &'static str,
    pub alias: &'static str,
    pub code: u16,
    pub art: &'static [u8],
}

// SC1 uses the high byte for the system. Nyx I keeps its original 03 01.
macro_rules! body {
    ($code:literal,$id:literal,$parent:literal,$title:literal,$alias:literal)=>{
        body!($code,$id,$parent,$title,$alias,$id)
    };
    ($code:literal,$id:literal,$parent:literal,$title:literal,$alias:literal,$art:literal)=>{
        Body{code:$code,id:$id,parent:$parent,title:$title,alias:$alias,
            art:include_bytes!(concat!("../ui/sky/",$art,".svg"))}
    };
}
pub static BODIES: &[Body] = &[
    body!(0x0100,"stanton","","斯坦顿 / Stanton",""),
    body!(0x0101,"hurston","stanton","赫斯顿 / Hurston","Stanton 1"),
    body!(0x0111,"arial","hurston","Arial","Stanton 1a"),
    body!(0x0112,"aberdeen","hurston","Aberdeen","Stanton 1b"),
    body!(0x0113,"magda","hurston","Magda","Stanton 1c"),
    body!(0x0114,"ita","hurston","Ita","Stanton 1d"),
    body!(0x0102,"crusader","stanton","十字军 / Crusader","Stanton 2"),
    body!(0x0121,"cellin","crusader","Cellin","Stanton 2a"),
    body!(0x0122,"daymar","crusader","Daymar","Stanton 2b"),
    body!(0x0123,"yela","crusader","Yela","Stanton 2c"),
    body!(0x0103,"arccorp","stanton","ArcCorp","Stanton 3"),
    body!(0x0131,"lyria","arccorp","Lyria","Stanton 3a"),
    body!(0x0132,"wala","arccorp","Wala","Stanton 3b"),
    body!(0x0104,"microtech","stanton","微科 / microTech","Stanton 4"),
    body!(0x0141,"calliope","microtech","Calliope","Stanton 4a"),
    body!(0x0142,"clio","microtech","Clio","Stanton 4b"),
    body!(0x0143,"euterpe","microtech","Euterpe","Stanton 4c"),
    body!(0x0200,"pyro","","派罗 / Pyro",""),
    body!(0x0201,"pyro-i","pyro","Pyro I","Pyro 1"),
    body!(0x0202,"monox","pyro","Monox","Pyro 2"),
    body!(0x0203,"bloom","pyro","Bloom","Pyro 3"),
    body!(0x0205,"pyro-v","pyro","Pyro V","Pyro 5"),
    body!(0x0204,"pyro-iv","pyro-v","Pyro IV","Pyro 4"),
    body!(0x0251,"ignis","pyro-v","Ignis","Pyro 5a"),
    body!(0x0252,"vatra","pyro-v","Vatra","Pyro 5b"),
    body!(0x0253,"adir","pyro-v","Adir","Pyro 5c"),
    body!(0x0254,"fairo","pyro-v","Fairo","Pyro 5d"),
    body!(0x0255,"fuego","pyro-v","Fuego","Pyro 5e"),
    body!(0x0256,"vuur","pyro-v","Vuur","Pyro 5f"),
    body!(0x0206,"terminus","pyro","Terminus","Pyro 6"),
    body!(0x0300,"nyx","","尼克斯 / Nyx",""),
    body!(0x0301,"nyx1","nyx","尼克斯 I / Nyx I","尼克斯1|尼克斯一","nyx-i"),
];
pub fn find(id:&str)->Option<&'static Body>{BODIES.iter().find(|b|b.id==id)}
pub fn named_zone(token:&str)->&'static str{
    if token=="nyx" {return "nyx";}
    BODIES.iter().find(|b| !b.parent.is_empty() &&
        STARMAP["bodies"][b.id]["raw_oc"]["InternalName"].as_str().is_some_and(|s|s.eq_ignore_ascii_case(token)))
        .map_or("",|b|b.id)
}
pub fn children(id:&str)->impl Iterator<Item=&'static Body> + '_ {
    BODIES.iter().filter(move|b| b.parent==id)
}
impl Body {
    pub fn system(&self)->&'static Body {
        BODIES.iter().find(|b|b.code==(self.code & 0xff00)).unwrap()
    }
    pub fn short(&self)->&'static str {self.title.rsplit(" / ").next().unwrap()}
    pub fn chart_xy(&self)->[f64;2] {
        // StarMap's Stanton star is not the origin of the system frame.
        match self.id {
            "stanton"=>[136049870.,1294427400.],
            "nyx"|"pyro"=>[0.,0.],
            _=>std::array::from_fn(|i|STARMAP["bodies"][self.id]["center_m"][i].as_f64().unwrap()),
        }
    }
    pub fn label(&self)->String {
        match NAMES["celestials"][self.id].as_str(){
            Some(zh) if !zh.is_empty() && zh!=self.short()=>format!("{zh} / {}",self.short()),
            _=>self.title.into(),
        }
    }
    pub fn path(&self)->String {
        let mut path=self.short().to_owned();
        let mut parent=self.parent;
        while let Some(p)=find(parent) {
            path=format!("{} › {path}",p.short());parent=p.parent;
        }
        path
    }
    pub fn has_children(&self)->bool {children(self.id).next().is_some()}
    pub fn info(&self)->&'static str {
        if self.parent.is_empty() {"星系"}
        else if self.has_children() {"查看卫星"}
        else if let Some(s)=surface(self.id) {if s.terrain.is_some() {"地表地图"} else {"参考经纬网"}}
        else {"仅展示"}
    }
}

pub struct Spin {
    pub center:[f64;3], pub grid:f64, pub period:i64, pub phase:f64,
}
pub struct Surface {
    pub body:&'static Body, pub radius:f64, pub seam:f64, pub om:Option<f64>,
    pub spin:Option<Spin>, pub terrain:Option<String>,
}
pub static STARMAP:LazyLock<Value>=LazyLock::new(||serde_json::from_str(include_str!("../data/starmap.json")).unwrap());
pub static NAMES:LazyLock<Value>=LazyLock::new(||serde_json::from_str(include_str!("../data/starmap-names.json")).unwrap());
pub static SURFACES:LazyLock<Vec<Surface>>=LazyLock::new(||{
    let mut list=vec![Surface{
        body:find("nyx1").unwrap(),radius:1_000_000.,seam:1252.*TAU/4096.,
        om:Some(1439593.),terrain:Some("terrain.png".into()),
        spin:Some(Spin{center:[6469339219.762925,-3794425469.167467,0.],grid:2_000_000.,
                       period:8928*SEC,phase:117.37874734}),
    }];
    for b in BODIES.iter().filter(|b|!b.parent.is_empty() && b.id!="nyx1") {
        let row=&STARMAP["bodies"][b.id];
        let Some(radius)=row["radius_m"].as_f64() else {continue};
        // Eureka's clipboard conversion uses the period and epoch phase directly
        // in Pyro's XY plane. Its RotQuat fields are not used for this operation.
        let period=if b.system().id=="pyro" {
            // Fuego is stationary. Keep StarMap's own phase, labelled as an
            // estimate, rather than combining it with another source's epoch.
            row["raw_oc"]["RotationSpeedX"].as_f64()
        } else {row["period_h"].as_f64()};
        let spin=period.map(|hours|Spin{
            center:std::array::from_fn(|i|row["center_m"][i].as_f64().unwrap()),
            grid:row["grid_m"].as_f64().unwrap(),period:(hours*3600.*SEC as f64).round() as i64,
            phase:row["phase_deg"].as_f64().unwrap(),
        });
        let terrain=match b.id {"crusader"|"pyro-v"=>None,_=>Some(format!("{}.png",b.id))};
        let om=match b.id {
            "pyro-v"=>row["raw_oc"]["OrbitalMarkerRadius"].as_f64(),
            _=>row["om_m"].as_f64(),
        };
        list.push(Surface{body:b,radius,seam:0.,om,spin,terrain});
    }
    list
});
pub fn surface(id:&str)->Option<&'static Surface>{SURFACES.iter().find(|s|s.body.id==id)}

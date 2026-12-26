//! Fixed XY chart. Zooming changes the frame, never an object's bearing.
use crate::{bodies::{self,Body,BODIES},model,Item,Navigation,Orb,SURFACE};
use slint::{ComponentHandle,Image,Model};
use std::time::Instant;

fn plate(bytes:&'static [u8])->Result<Image,slint::PlatformError>{
    // Rasterize at the artwork's native resolution, not at each camera size.
    let svg=Image::load_from_svg_data(bytes).map_err(|_|"星图矢量图加载失败".to_owned())?;
    let pixels=svg.to_rgba8_premultiplied().ok_or("无法绘制星图矢量图")?;
    Ok(Image::from_rgba8_premultiplied(pixels))
}

pub fn load(w: &Navigation) -> Result<(), slint::PlatformError> {
    w.set_sight(plate(include_bytes!("../ui/sky/sight.svg"))?);
    w.set_stars(plate(include_bytes!("../ui/sky/field.svg"))?);
    scene(w,"")?;
    directory(w,"",0);
    Ok(())
}

fn family(b:&'static Body)->Option<&'static Body> {
    if b.parent.is_empty() {None}
    else if b.has_children(){Some(b)}
    else if b.parent!=b.system().id{bodies::find(b.parent)}
    else{None}
}

pub fn parent(id:&str,page:i32)->&'static str {
    let Some(b)=bodies::find(id) else{return ""};
    if page==SURFACE && b.has_children(){b.id}else{b.parent}
}

pub fn directory(w:&Navigation,id:&str,page:i32){
    let mut rows=vec![Item{id:"overview".into(),name:"星系总览".into(),selected:page==0,..Default::default()}];
    for b in BODIES {
        let level=if b.parent.is_empty(){"0"}else if b.parent==b.system().id{"1"}else{"2"};
        let family=b.has_children() && level=="1";
        let selected=b.id==id && !(page==SURFACE && family);
        rows.push(Item{id:format!("fly:{}",b.id).into(),name:b.label().into(),detail:b.info().into(),
            tag:level.into(),selected,..Default::default()});
        if family && bodies::surface(b.id).is_some() {
            rows.push(Item{id:format!("land:{}",b.id).into(),name:format!("{} 本星",b.short()).into(),
                detail:"打开地图".into(),tag:"2".into(),selected:page==SURFACE && b.id==id,..Default::default()});
        }
    }
    w.set_directory(model(rows));
    let back=parent(id,page);
    w.set_back_label(if back.is_empty(){"返回总览"}else if bodies::find(back).unwrap().parent.is_empty(){"返回星系"}else{"返回行星系"}.into());
}

#[derive(Clone,Copy,Default)]
struct Disc {x:f32,y:f32,size:f32,r:f32}

fn positions(nodes:&[&Body],overview:bool,width:f32,height:f32)->Vec<Disc>{
    let span=height.min(width * 0.78);
    if overview {
        return nodes.iter().enumerate().map(|(i,b)|{
            let r=span * 0.078;
            Disc{x:(i as f32-1.) * width * 0.285, y:-height*0.058,
                 size:r*if b.id=="nyx" {4.}else{3.01},r}
        }).collect();
    }
    let [cx,cy]=nodes[0].chart_xy();
    let xy:Vec<_>=nodes.iter().map(|b|{let [x,y]=b.chart_xy(); [x-cx,cy-y]}).collect();
    // A single scalar for both axes preserves angles, distance ratios and circular orbits.
    let extent=|axis:usize|xy.iter().map(|p|p[axis].abs()).fold(0.,f64::max);
    let scale=(((width/2.-85.) as f64/extent(0)).min((height/2.-108.) as f64/extent(1))) as f32;
    let points:Vec<_>=xy.into_iter().map(|[x,y]|[x as f32*scale,y as f32*scale]).collect();
    points.iter().enumerate().map(|(i,&[x,y])|{
        let near=points.iter().enumerate().filter(|(j,_)|*j!=i)
            .map(|(_,[a,b])|(a-x).hypot(b-y)).fold(f32::INFINITY,f32::min);
        let b=nodes[i];
        let fraction=if i==0 {0.077} else if b.has_children(){0.052} else {0.042};
        // Only the marker diameter yields when neighbours are close, never the coordinates.
        let r=(span*fraction).min(near*0.37);
        let ratio=match b.id {"nyx"=>4.,"stanton"|"pyro"=>3.01,"nyx1"=>2.05,_=>2.42};
        Disc{x,y,size:r*ratio,r}
    }).collect()
}

// Put both language lines in a single label. Prefer the outside of the orbit;
// move the label, not a planet, when two satellites are nearly aligned.
fn label(d:Disc,discs:&[Disc],used:&[[f32;2]],width:f32,height:f32)->[f32;2]{
    let side=if d.x<0.{-1.}else{1.};
    let fits=|x:f32,y:f32|{
        x.abs()+62.<=width/2. && y.abs()+95.<=height/2.
            && !used.iter().any(|&[a,b]|(a-x).abs()<120. && (b-y).abs()<64.)
            && discs.iter().all(|p|((p.x-x).abs()-56.).max(0.).hypot(((p.y-y).abs()-29.).max(0.))>=p.r+4.)
    };
    let mut best=[d.x,d.y+d.r+36.];let mut cost=f32::INFINITY;
    for n in 0..=(width.max(height)/12.) as i32 {
        let reach=d.r+6.+12.*n as f32;
        let (dx,dy)=(side*(reach+56.),reach+29.);
        for (ax,ay) in [(0.,dy),(dx,0.),(0.,-dy),(-dx,0.),(dx,dy),(dx,-dy),(-dx,dy),(-dx,-dy)] {
            let (x,y)=(d.x+ax,d.y+ay);
            let length=ax.hypot(ay);
            if length<cost && fits(x,y){best=[x,y];cost=length;}
        }
        if dy>=cost {break;}
    }
    best
}

pub fn scene(w:&Navigation,id:&str)->Result<(),slint::PlatformError>{
    let target=bodies::find(id);
    let system=target.map(|b|b.system().id);
    let family=target.and_then(family).map(|b|b.id);
    let layers=[Some(""),system,family];
    let last=if family.is_some(){3}else{2};
    let size=w.window().size();let dpi=w.window().scale_factor();
    let (width,height)=(size.width as f32/dpi,size.height as f32/dpi);
    let previous=w.get_orbs();let mut orbs:Vec<Orb>=vec![];
    let mut anchor=Disc::default();
    for (level,parent) in layers.into_iter().enumerate(){
        let Some(parent)=parent else{continue};
        let nodes:Vec<_>=bodies::find(parent).into_iter().chain(bodies::children(parent)).collect();
        let discs=positions(&nodes,level==0,width,height);
        let next=if level==0{system}else if level==1{family}else{None};
        let goal=next.unwrap_or(id);
        let selected=nodes.iter().position(|b|b.id==goal).map(|i|discs[i]).unwrap_or_default();
        let mut used=vec![];
        for (&b,&d) in nodes.iter().zip(&discs){
            let center=b.id==parent;
            let landing=level as i32==last-1 && b.id==id;
            let art=match orbs.iter().find(|o|o.id.as_str()==b.id).cloned().or_else(||previous.iter().find(|o|o.id.as_str()==b.id)) {
                Some(existing)=>existing.art,None=>plate(b.art)?,
            };
            if landing {w.set_arrival_x(d.x);w.set_arrival_y(d.y);w.set_arrival_size(d.r*2.);}
            let [lx,ly]=if level==0 {[d.x,d.y+d.r+71.]}else{label(d,&discs,&used,width,height)};
            used.push([lx,ly]);
            let display=b.label();let (title,english)=display.split_once(" / ").unwrap_or((&display,""));
            let caption=match (level,center){(0,_)=>"进入星系",(1,true)=>"",(2,true)=>"查看本星",_=>b.info()};
            orbs.push(Orb{id:b.id.into(),title:title.into(),english:english.into(),caption:caption.into(),art,
                level:level as i32,center,forward:Some(b.id)==next,landing,
                px:d.x,py:d.y,diameter:d.size,radius:d.r,lx,ly,
                origin_x:anchor.x,origin_y:anchor.y,origin_size:anchor.size,
                target_x:selected.x,target_y:selected.y});
        }
        anchor=selected;
    }
    w.set_orbs(model(orbs));w.set_landing_level(last);
    Ok(())
}

// A planet with moons is both the centre of its own view and a landing target.
pub fn path(id:&str,page:i32)->Vec<&'static str>{
    let Some(b)=bodies::find(id) else{return vec![]};
    let mut levels=vec![b.system().id];
    if let Some(p)=family(b){levels.push(p.id);}
    if page==SURFACE {levels.push(b.id);}
    levels
}

struct Flight {
    from:f32, target:f32, seconds:f32,
    start:Option<Instant>, then:Option<(&'static str,i32)>,
}

#[derive(Default)]
pub struct Lens {flight:Option<Flight>}

impl Lens {
    pub fn jump(&mut self,w:&Navigation,to:i32){
        self.flight=None;
        w.set_depth(to as f32);
    }
    pub fn fly(&mut self,w:&Navigation,to:i32,then:Option<(&'static str,i32)>){
        let from=w.get_depth();
        let target=to as f32;
        let distance=(target-from).abs();
        if distance==0. {self.flight=None;return;}
        let seconds=if w.get_motion(){0.9*distance.min(1.).sqrt()+0.45*(distance-1.).max(0.)}else{0.15};
        self.flight=Some(Flight{from,target,seconds,start:None,then});
        w.window().request_redraw();
    }
    pub fn moving(&self)->bool {self.flight.is_some()}
    pub fn frame(&mut self,w:&Navigation)->Option<(&'static str,i32)>{
        let f=self.flight.as_mut()?;
        // Initial map layout happens before the first redraw, outside the camera track.
        let t=f.start.get_or_insert_with(Instant::now).elapsed().as_secs_f32()/f.seconds;
        if t>=1. {
            w.set_depth(f.target);
            let then=f.then;
            self.flight=None;
            return then;
        }
        let progress=0.5-0.5*(std::f32::consts::PI*t).cos();
        w.set_depth(f.from+(f.target-f.from)*progress);
        None
    }
}

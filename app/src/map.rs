use crate::canvas::{Canvas, Rect, XY};
use serde_json::{json, Value};
use std::collections::{HashMap,HashSet};
use std::f64::consts::{PI,TAU};

pub const OVERVIEW:i32=0;
pub const SYSTEM:i32=1;
pub const SURFACE:i32=2;
const ROUTE:u32=0xffffb65c;
const COMPARE:u32=0xff72e5cf;
const GOLD:u32=0xffffdf9b;
const WHITE:u32=0xfffff8eb;
const DARK:u32=0xf51c1b18;
pub const GLYPHS:[&str;5]=["◆","★","▲","●","■"];
pub fn color(k:&str)->u32 {
    match k {
        "枢纽"|"太空港"|"着陆区"=>GOLD,
        "聚落"|"前哨站"|"殖民前哨站"|"平台"|"屋顶停机坪"=>0xffb4d8ea,
        "工农业"|"采矿基地"|"采矿塔"|"废料场"|"水分采集场"=>0xffdea475,
        "科研勘测"|"勘测点"|"行星校准设施"=>0xffc2b1e1,
        "物流通信"|"配送中心"|"通信设施"|"穿梭站"=>0xff83c6c8,
        "安保"|"安保哨站"|"前线基地"|"监狱"|"地堡"|"地下设施"=>0xffe88779,
        "陨石"|"残骸"|"前哨站遗址"|"聚落遗址"|"废弃前哨站"=>0xffc7aa86,
        "洞穴"=>0xffeee6d6,"营地"|"动物活动区"|"无人区"=>0xffbcce94,
        "补给点"|"非法补给点"=>0xff95b5d9,"探测器"|"河流"=>0xff8fbea7,
        "赛道"|"社区赛道"=>0xffffdc6b,"制毒实验室"=>0xffd795db,"个人"=>0xffff79b7,
        _=>0xffb9bcbd,
    }
}
pub fn string<'a>(v:&'a Value,k:&str)->&'a str { v[k].as_str().unwrap_or("") }
pub fn items<'a>(v:&'a Value,k:&str)->&'a [Value] {v[k].as_array().map(Vec::as_slice).unwrap_or(&[])}
pub type UV=[f64;2];
fn uv(v:&Value)->UV {[v[0].as_f64().unwrap(),v[1].as_f64().unwrap()]}
pub fn position(s:&Value)->UV { uv(&s["uv"]) }
fn diff(x:f64)->f64 {(x+0.5).rem_euclid(1.)-0.5}
fn distance(a:XY,b:XY)->f32 {(a[0]-b[0]).hypot(a[1]-b[1])}
fn inside([x,y]:XY,[l,t,w,h]:Rect)->bool{x>=l && x<=l+w && y>=t && y<=t+h}
fn intersects(a:Rect,b:Rect)->bool {a[0]<b[0]+b[2] && a[0]+a[2]>b[0] && a[1]<b[1]+b[3] && a[1]+a[3]>b[1]}
fn around([x,y]:XY,r:f32)->Rect {[x-r,y-r,r*2.,r*2.]}
fn access(s:&Value)->&'static str {match s["qt"].as_bool(){Some(true)=>"可量子", Some(false)=>"不可量子",None=>"量子待核"}}
fn hit_radius(s:&Value)->f32 {if s["qt"]==true || s["kind"]=="个人"{10.}else{5.}}

// Unwrap each route from its own destination before aligning the two map copies.
fn route_bounds(target:&Value,path:&[Value])->[f64;4] {
    let [mut u,v]=position(target);
    let (mut left,mut right,mut top,mut bottom)=(u,u,v,v);
    for node in path.iter().rev(){
        let [x,y]=uv(node);
        u+=diff(x-u);
        left=left.min(u); right=right.max(u); top=top.min(y); bottom=bottom.max(y);
    }
    [left,top,right,bottom]
}

struct LabelSpace {
    size:XY,
    boxes:Vec<Rect>,
    lines:Vec<(XY,XY,f32)>,
}
impl LabelSpace {
    fn crosses(&self,[l,t,w,h]:Rect)->bool {
        // Test the padded box on both screen axes and the segment normal. A long
        // diagonal must not reserve its entire bounding rectangle.
        self.lines.iter().any(|&([x1,y1],[x2,y2],pad)|{
            let (dx,dy)=(x2-x1,y2-y1);
            let (x,y)=(l+(w-x1-x2)*0.5,t+(h-y1-y2)*0.5);
            let (rx,ry)=(w*0.5+pad,h*0.5+pad);
            x.abs()<=rx+dx.abs()*0.5 && y.abs()<=ry+dy.abs()*0.5
                && (x*dy-y*dx).abs()<=rx*dy.abs()+ry*dx.abs()
        })
    }
    fn place(&mut self,[x,y]:XY,[w,h]:XY,gap:f32,preferred:Option<usize>)->Option<(usize,Rect)> {
        let [width,height]=self.size;
        let corner=gap-2.;
        let slots=[[gap,-h*0.5],[-w-gap,-h*0.5],[-w*0.5,-h-gap],[-w*0.5,gap],
                   [corner,corner],[-w-corner,corner],[corner,-h-corner],[-w-corner,-h-corner]];
        for slot in preferred.into_iter().chain(0..slots.len()){
            let [dx,dy]=slots[slot];
            let (l,t)=((x+dx).round(),(y+dy).round());
            let rect=[l,t,w,h];
            if l<5. || t<5. || l+w>width-5. || t+h>height-5. {continue;}
            if self.boxes.iter().any(|&p|intersects(p,rect)) || self.crosses(rect){continue;}
            self.boxes.push([l-2.,t-2.,w+4.,h+4.]);
            return Some((slot,rect));
        }
        None
    }
}

// Resolve the world position at mouse-up. The double-click timer only defers the action.
pub enum Pick {
    Point(Value),
    Overlap(Vec<String>),
    Outside,
}

#[derive(Clone, Copy)]
pub struct Camera { pub center:UV, pub zoom:f64, pub follow:bool }
impl Default for Camera {
    fn default()->Self{Self{center:[0.5,0.5],zoom:1.,follow:false}}
}

pub struct Map {
    pub body:&'static str,
    pub page:i32, pub camera:Camera, pub before:Option<Camera>, pub mini:bool, pub size:XY,
    pub terrain_ready:bool, pub disabled:HashSet<String>,
    pub sites:Vec<Value>, pub marks:Vec<Value>, pub flight:Value, pub radius:f64, pub seam:f64,
    pub spread:Vec<(usize,XY,XY)>, pub browsed:bool,
    hits:Vec<(usize,XY)>, labels:Vec<(usize,Rect)>, slots:HashMap<usize,usize>,
    widths:HashMap<usize,f32>, painted_center:UV,
}
impl Map {
    pub fn new()->Self {
        Self{body:"nyx1",page:OVERVIEW, camera:Camera::default(),before:None, mini:false,size:[1280.,800.],
             terrain_ready:false,disabled:["经纬网","湿地推测区"].into_iter().map(String::from).collect(),
             sites:vec![],marks:vec![],flight:json!({}),radius:1e6,seam:0.,spread:vec![],browsed:false,
             hits:vec![],labels:vec![],slots:HashMap::new(),widths:HashMap::new(),
             painted_center:Camera::default().center}
    }
    pub fn clear_names(&mut self){
        self.widths.clear(); self.slots.clear(); self.spread.clear(); self.hits.clear(); self.labels.clear();
    }
    pub fn active(&self)->bool { self.flight["active"].is_object() }
    pub fn preview(&self)->bool { self.flight["preview"].is_object() }
    fn local(&self,key:&str)->Option<&Value>{
        let point=&self.flight[key];
        (point["body"]==self.body && (key!="preview" || !self.mini)).then_some(point)
    }
    fn target_radius(&self,key:&str)->f32 {
        if key=="preview" && self.local("active").is_some(){15.}else{10.}
    }
    pub fn player(&self)->Option<UV>{self.local("player").map(position)}
    pub fn live_player(&self)->Option<UV>{self.player().filter(|_|self.flight["live"]==true)}
    pub fn span(&self)->f64 { self.size[0].min(self.size[1]*2.) as f64*self.camera.zoom }
    fn bounds(&self)->Rect {
        let [w,h]=self.size;
        let span=self.span() as f32;
        let width=w.min(span);
        let height=h.min(span*0.5);
        [(w-width)*0.5,(h-height)*0.5,width,height]
    }
    pub fn limit(&mut self){
        let pad=(self.size[1] as f64/self.span()).min(0.5);
        self.camera.center[0]=self.camera.center[0].rem_euclid(1.);
        self.camera.center[1]=self.camera.center[1].clamp(pad,1.-pad);
    }
    fn screen(&self,[u,v]:UV)->XY {
        let [a,b]=self.camera.center;
        [self.size[0]*0.5+(diff(u-a)*self.span()) as f32,self.size[1]*0.5+((v-b)*self.span()*0.5) as f32]
    }
    pub fn unproject(&self,[x,y]:XY)->UV {
        let [w,h]=self.size;
        [(self.camera.center[0]+(x-w*0.5) as f64/self.span()).rem_euclid(1.),self.camera.center[1]+(y-h*0.5) as f64*2./self.span()]
    }
    pub fn pan(&mut self,start:UV,dx:f32,dy:f32){
        self.camera.follow=false;
        self.camera.center=[start[0]-dx as f64/self.span(),start[1]-dy as f64*2./self.span()];
        self.spread.clear(); self.limit();
    }
    // The pointer stays anchored to mouse-down, but each new image has its own origin.
    pub fn pan_offset(&self)->XY {
        let [u,v]=self.camera.center;
        [(diff(self.painted_center[0]-u)*self.span()) as f32,
         ((self.painted_center[1]-v)*self.span()*0.5) as f32]
    }
    pub fn terrain_origin(&self)->XY {
        let [u,v]=self.camera.center;
        let span=self.span();
        let left=(self.size[0] as f64).min(span)*0.5-u*span;
        [-(-left).rem_euclid(span) as f32,(self.size[1] as f64*0.5-v*span*0.5) as f32]
    }
    pub fn zoom(&mut self,by:f64,at:Option<XY>){
        let old=self.span();
        self.camera.zoom=(self.camera.zoom*by).clamp(1.,1024.);
        if self.camera.zoom==1. { self.camera=Camera::default(); }
        else if self.camera.follow { if let Some(q)=self.live_player(){ self.camera.center=q; } }
        else if let Some([x,y])=at.filter(|_|!self.mini) {
            let delta=1./old-1./self.span();
            self.camera.center[0]+=(x-self.size[0]*0.5) as f64*delta;
            self.camera.center[1]+=(y-self.size[1]*0.5) as f64*2.*delta;
        }
        self.spread.clear(); self.limit();
    }
    pub fn follow(&mut self){
        self.camera.follow=!self.flight["player"].is_object() || self.local("player").is_some();
        if let Some(p)=self.live_player(){
            self.spread.clear();
            self.camera.center=p;
            if self.camera.zoom==1.{ self.camera.zoom=8.; }
        }
        self.limit();
    }
    pub fn driving_view(&mut self){
        if self.live_player().is_none(){self.focus("line",self.active());}
        self.follow();
    }
    pub fn cancel(&mut self){
        if let Some(prev)=self.before.take(){self.camera=prev; if prev.follow {self.follow();}}
    }
    fn selected(&self)->&Value {
        items(&self.flight,"options").iter().find(|r| r["mode"]==self.flight["selected"]).unwrap_or(&Value::Null)
    }
    pub fn focus(&mut self,what:&str,driving:bool){
        let f=&self.flight;
        let Some(target)=self.local(if driving {"active"} else {"preview"}) else {return;};
        let r=if driving {&f["guidance"]} else {self.selected()};
        let [w,h]=self.size;
        let left=if self.mini {30.} else if self.local("preview").is_some(){400.} else {330.};
        let top=if self.mini {114.} else {108.};
        let right=w-if self.mini {66.}else{94.}; let bottom=h-if self.mini {85.}else{76.};
        let mut point=position(target);
        let mut scale=self.camera.zoom.max(12.);
        let path=items(r,"path");
        if what=="origin" && r.is_object(){point=path.first().map(uv).unwrap_or_else(||uv(&r["origin"]));}
        let current=if driving {None} else {self.local("active")};
        if what=="line" && (!path.is_empty() || current.is_some()){
            let [mut a,mut c,mut b,mut d]=route_bounds(target,path);
            if let Some(active)=current {
                let [x1,y1,x2,y2]=route_bounds(active,items(&f["guidance"],"path"));
                let shift=((a+b-x1-x2)*0.5).round();
                a=a.min(x1+shift); b=b.max(x2+shift); c=c.min(y1); d=d.max(y2);
            }
            let base=w.min(2.*h) as f64;
            scale=(((right-left) as f64/(base*(b-a))).min((bottom-top) as f64*2./(base*(d-c)))).clamp(1.,48.);
            point=[(a+b)*0.5,(c+d)*0.5];
        }
        self.camera.zoom=scale;
        self.camera.center=[point[0]-(left+right-w) as f64*0.5/self.span(), point[1]-(top+bottom-h) as f64/self.span()];
        self.camera.follow=false; self.spread.clear(); self.limit();
    }
    fn orison_uv(&self)->Option<UV>{
        if self.body!="crusader"{return None;}
        self.sites.iter().find(|s|s["id"]=="crusader:465").map(position)
    }
    pub fn orison(&mut self){
        let Some([u,v])=self.orison_uv() else{return;};
        let (mut west,mut east,mut north,mut south)=(u,u,v,v);
        for site in &self.sites {
            if !matches!(string(site,"id"),"crusader:148"|"crusader:149"|"crusader:150"|
                "crusader:151"|"crusader:187"|"crusader:466"){continue;}
            let [x,y]=position(site);
            let x=u+diff(x-u);
            west=west.min(x); east=east.max(x); north=north.min(y); south=south.max(y);
        }
        let [w,h]=self.size.map(f64::from);
        let left=if self.preview() && !self.mini{380.}else{0.};
        let right=74.;
        let width=w-left-right;
        let label=(width*0.23).min(230.);
        let top=if self.active(){180.}else{112.};
        let bottom=112.;
        let span=((width-2.*label)/(east-west)).min(2.*(h-top-bottom)/(south-north));
        self.camera.zoom=(span/w.min(2.*h)).clamp(1.,1024.);
        self.camera.center=[(west+east)*0.5+(right-left)*0.5/self.span(),
                            (north+south)*0.5+(bottom-top)/self.span()];
        self.camera.follow=false; self.spread.clear(); self.limit();
    }
    pub fn base_layer(&self)->&'static str {if self.body=="crusader"{"云层"}else{"地形"}}
    pub fn show_terrain(&self)->bool {self.terrain_ready && !self.disabled.contains(self.base_layer())}
    fn grid(&self,c:&Canvas){
        let [w,h]=self.size; let span=self.span() as f32;
        let [uc,vc]=self.camera.center;
        let top=h*0.5-vc as f32*span*0.5;
        let y=top.max(0.); let th=(top+span*0.5).min(h)-y;
        let terrain=self.show_terrain();
        if !terrain || !self.disabled.contains("经纬网") {
            let step=[0.01,0.025,0.05,0.1,0.25,0.5,1.,2.,5.,10.,15.,30.,45.,90.].into_iter().find(|n|n*span>=24000.).unwrap_or(90.);
            let d=span*step/360.;
            let mut x=(w*0.5-(uc+self.seam/TAU) as f32*span).rem_euclid(d);
            while x<w{c.line(&[[x,y],[x,y+th]],0x44c1dfeb,1.,false);x+=d;}
            let mut t=y+(top+span*0.25-y).rem_euclid(d);
            while t<y+th{c.line(&[[0.,t],[w,t]],0x44c1dfeb,1.,false);t+=d;}
        }
    }
    fn orison_rings(&self,c:&Canvas)->Vec<(&'static str,[XY;8])>{
        let mut labels=Vec::new();
        let Some(origin)=self.orison_uv() else{return labels;};
        let [x,y]=self.screen(origin);
        let scale=self.span()/TAU;
        let px_per_km=1000.*scale/self.radius;
        if px_per_km<1. || !inside([x,y],self.bounds()){return labels;}
        let [w,h]=self.size;
        let far=x.max(w-x).hypot(y.max(h-y)) as f64;
        let lat=(0.5-origin[1])*PI;
        let (s,cos)=lat.sin_cos();
        for (km,text) in [(10.,"10 km"),(25.,"25 km"),(50.,"50 km"),(100.,"100 km")] {
            if km*px_per_km<44. || km*px_per_km>far{continue;}
            let (sd,cd)=(km*1000./self.radius).sin_cos();
            // Spherical destinations, all on the same unwrapped map copy as Orison.
            let ring:[XY;129]=std::array::from_fn(|i|{
                let (east,north)=(TAU*i as f64/128.).sin_cos();
                let phi=(s*cd+cos*sd*north).asin();
                let dl=(sd*east).atan2(cos*cd-s*sd*north);
                [x+(dl*scale) as f32,y-((phi-lat)*scale) as f32]
            });
            c.line(&ring,if self.show_terrain(){0x91603e64}else{0x59add5e2},1.,false);
            labels.push((text,[0,64,16,112,48,80,32,96].map(|i|ring[i])));
        }
        labels
    }
    fn site(&self,i:usize)->&Value {if i<self.sites.len(){&self.sites[i]}else{&self.marks[i-self.sites.len()]}}
    fn symbol(&self,c:&Canvas,pos:XY,i:usize,spread:bool){
        let s=self.site(i); let kind=string(s,"kind"); let tint=color(kind);
        let [x,y]=pos;
        if kind=="个人" {
            c.disc(pos,9.,DARK,tint,1.6);
            c.center(pos,GLYPHS[s["icon"].as_u64().unwrap() as usize-1],12.,tint,true);
        } else if s["qt"]==true {
            let p=[[x,y-6.],[x+6.,y],[x,y+6.],[x-6.,y],[x,y-6.]];
            c.disc(pos,7.,DARK,0,0.); c.line(&p,tint,2.,false); c.disc(pos,1.8,tint,0,0.);
        } else {
            let r=if spread {6.} else {2.6};
            if s["qt"].is_null(){c.rect(around(pos,r+1.),1.,DARK); c.rect(around(pos,r),0.,tint);}
            else{c.disc(pos,r,tint,0xe31b1b19,1.2);}
        }
    }
    fn names(&mut self,c:&Canvas,space:&mut LabelSpace){
        let size=if self.mini{11.}else{12.};
        let mut old=std::mem::take(&mut self.slots);
        for &(i,pos) in &self.hits {
            let s=if i<self.sites.len(){&self.sites[i]}else{&self.marks[i-self.sites.len()]};
            let hub=s["qt"]==true;
            if self.camera.zoom==1. && !hub {continue;}
            let name=string(s,"name"); let lines:Vec<_>=name.splitn(2," / ").collect();
            let a=*self.widths.entry(i).or_insert_with(||lines.iter().map(|line|c.width(line,size,hub)).fold(0.,f32::max)+16.);
            let b=8.+lines.len() as f32*(size+4.);
            if let Some((slot,rect))=space.place(pos,[a,b],12.,old.remove(&i)){
                let [l,t,_,_]=rect;
                c.rect(rect,4.,0xe21c1b18);
                for (j,line) in lines.iter().enumerate(){c.text([l+8.,t+4.+(j as f32+0.5)*(size+4.)],line,size,if hub{GOLD}else{WHITE},hub);}
                self.labels.push((i,rect)); self.slots.insert(i,slot);
            }
        }
    }
    fn path(&self,c:&Canvas,list:&[Value],ink:u32,width:f32,dash:bool,space:&mut LabelSpace){
        let span=self.span() as f32;
        let mut points=Vec::<XY>::new();
        for v in list {
            let mut xy=self.screen(uv(v));
            if let Some(last)=points.last(){xy[0]+=((last[0]-xy[0])/span).round()*span;}
            points.push(xy);
        }
        let min=points.iter().map(|q|q[0]).fold(f32::MAX,f32::min);
        let max=points.iter().map(|q|q[0]).fold(f32::MIN,f32::max);
        if points.len()<2{return;}
        let [left,_,width_px,_]=self.bounds();
        c.clip_rect(self.bounds());
        for k in ((left-max)/span).ceil() as i32..=((left+width_px-min)/span).floor() as i32 {
            let segment:Vec<XY>=points.iter().map(|[x,y]|[x+k as f32*span,*y]).collect();
            c.line(&segment,0xcc161511,width+2.5,dash);c.line(&segment,ink,width,dash);
            space.lines.extend(segment.windows(2).map(|p|(p[0],p[1],width*0.5+2.)));
        }
        c.reset_clip();
    }
    fn draw_routes(&self,c:&Canvas,space:&mut LabelSpace){
        let f=&self.flight;
        let player=self.player();
        let active=self.local("active");
        let preview=self.local("preview");
        let comparing=active.is_some() && preview.is_some();
        let preview_ink=if comparing {COMPARE} else {GOLD};
        if player.is_some() && !self.disabled.contains("航迹"){
            self.path(c,items(f,"track"),0xff92c9fc,1.6,true,space);
        }

        // Paint alternatives first. The live guidance stays on top during comparison.
        let mut routes=Vec::new();
        if preview.is_some(){
            for r in items(f,"options"){
                if r["mode"]!=f["selected"]{routes.push((r,WHITE,1.5,true));}
            }
            let selected=self.selected();
            if selected.is_object(){routes.push((selected,preview_ink,if comparing {3.} else {3.5},false));}
        }
        if active.is_some() && f["guidance"].is_object(){
            routes.push((&f["guidance"],ROUTE,if comparing {4.} else {3.5},false));
        }
        for &(r,ink,width,dash) in &routes {
            self.path(c,items(r,"path"),ink,width,dash,space);
        }

        let mut badges=Vec::new();
        for (r,ink,_,dash) in routes {
            if r["mode"]=="player" {continue;}
            let Some(origin)=items(r,"path").first() else {continue;};
            let pos=self.screen(uv(origin));
            if !inside(pos,self.bounds()){continue;}
            c.rect(around(pos,8.),3.,DARK);c.rect(around(pos,5.5),1.5,ink);
            c.rect(around(pos,2.5),1.,DARK);
            space.boxes.push(around(pos,8.));
            if r["mode"]=="om" {badges.push((pos,string(r,"name"),ink,true));}
            else if !dash {badges.push((pos,if ink==COMPARE {"预览起点"} else {"起点"},ink,true));}
        }
        for (key,target,name,ink) in [("preview",preview,"预览",preview_ink),("active",active,"目的地",ROUTE)] {
            let Some(target)=target else {continue;};
            let pos=self.screen(position(target));
            if !inside(pos,self.bounds()){continue;}
            let radius=self.target_radius(key);
            c.disc(pos,radius+3.5,DARK,0,0.); c.disc(pos,radius,DARK,ink,3.);
            c.disc(pos,4.5,ink,0,0.);
            space.boxes.push(around(pos,radius+3.5));
            badges.push((pos,name,ink,false));
        }
        if let Some(player)=player{
            let p=self.screen(player); let ink=if f["stale"]==true{0xff929593}else{0xff3196fe};
            c.disc(p,17.,if f["stale"]==true{0x408b8c89}else{0x5c459cff},0,0.);
            c.disc(p,10.,DARK,0,0.);c.disc(p,7.5,ink,WHITE,2.5);
            space.boxes.push(around(p,17.));
        }
        for (pos,label,ink,start) in badges.into_iter().rev(){
            let w=c.width(label,12.,true)+16.;
            let (gap,slot)=if start {(12.,3)} else {(21.,2)};
            if let Some((_,rect))=space.place(pos,[w,22.],gap,Some(slot)){
                c.rect(rect,6.,DARK);
                c.center([rect[0]+w*0.5,rect[1]+11.],label,12.,ink,true);
            }
        }
    }
    pub fn paint(&mut self,c:&Canvas,taken:Vec<Rect>){
        self.hits.clear(); self.labels.clear();
        self.limit();
        self.painted_center=self.camera.center;
        let bounds=self.bounds();
        c.clip_rect(bounds);
        self.grid(c);
        let rings=self.orison_rings(c);
        c.reset_clip();
        for (i,s) in self.sites.iter().chain(self.marks.iter()).enumerate() {
            if s["body"]!=self.body {continue;}
            let kind=string(s,"kind");
            if self.disabled.contains(kind) || (kind!="个人" && self.disabled.contains(access(s))) {continue;}
            let pos=self.screen(position(s)); if inside(pos,bounds){self.hits.push((i,pos));}
        }
        let sites=&self.sites;
        self.hits.sort_by_key(|(i,_)| if *i>=sites.len(){1}else if sites[*i]["qt"]==true{0}else{2});
        let mut space=LabelSpace{size:self.size,boxes:taken,lines:Vec::new()};
        for &(i,p) in self.hits.iter().rev(){
            self.symbol(c,p,i,false);
            space.boxes.push(around(p,hit_radius(self.site(i))));
        }
        for &(_,pos,base) in &self.spread{
            space.boxes.push(around(pos,12.));
            space.lines.push((pos,base,1.5));
        }
        self.draw_routes(c,&mut space);
        if !self.disabled.contains("地名"){self.names(c,&mut space);}
        for (text,anchors) in rings {
            let width=c.width(text,11.,false)+8.;
            for p in anchors {
                if !inside(p,bounds){continue;}
                if let Some((_,rect))=space.place(p,[width,16.],4.,Some(2)){
                    c.rect(rect,3.,0xc51c1b18);
                    c.center([rect[0]+width*0.5,rect[1]+8.],text,11.,0xbfc1dfe9,false);
                    break;
                }
            }
        }
        for (_,pos,base) in &self.spread{c.line(&[*pos,*base],WHITE,1.,false);}
        for &(i,pos,_) in &self.spread{self.symbol(c,pos,i,true);}
    }
    pub fn scale_bar(&self)->(String,f32){
        let res=self.radius*2.*PI/self.span(); let power=10_f64.powf((70.*res).log10().floor());
        let dist=if 5.*power<=70.*res{5.*power}else if 2.*power<=70.*res{2.*power}else{power};
        let label=if dist<1000.{format!("{dist:.0} m")}else{format!("{} km",dist/1000.)};
        (label,(dist/res) as f32)
    }
    fn hit(&self,pos:XY)->Vec<(usize,XY)>{
        for &(i,q,_) in &self.spread {if distance(pos,q)<12.{return vec![(i,q)];}}
        let mut hits:Vec<_>=self.hits.iter().copied().filter(|(i,q)|distance(pos,*q)<=hit_radius(self.site(*i))).collect();
        hits.sort_by(|a,b| distance(a.1,pos).total_cmp(&distance(b.1,pos)));
        if hits.is_empty(){for &(i,r) in &self.labels{if inside(pos,r){hits.push((i,self.screen(position(self.site(i)))));break;}}}
        hits
    }
    pub fn tip(&self,pos:XY)->String {
        if self.mini || self.page!=SURFACE {return String::new();}
        let hits=self.hit(pos);
        if let Some(&(i,_))=hits.first(){
            let s=self.site(i);
            let sub=if hits.len()>1{format!("重叠 {} 处 · 点击展开",hits.len())}else if s["kind"]=="个人"{"我的标点".to_string()}else{format!("{} · {}",string(s,"kind"),access(s))};
            return format!("{}\n{}",string(s,"name").replacen(" / ","\n",1),sub);
        }
        String::new()
    }
    pub fn pick(&self,pos:XY,right:bool,land:bool)->Pick{
        let op=if right{"context"}else{"inspect"};
        if right && self.player().is_some_and(|p|distance(self.screen(p),pos)<=10.) {return Pick::Point(json!({"op":op,"id":"player"}));}
        let hits=if land {vec![]}else{self.hit(pos)};
        if hits.len()>1 {
            return Pick::Overlap(hits.iter().map(|(i,_)|string(self.site(*i),"id").to_owned()).collect());
        }
        if let Some(&(i,_))=hits.first(){return Pick::Point(json!({"op":op,"id":self.site(i)["id"]}));}
        if right {
            for key in ["active","preview"]{
                if let Some(target)=self.local(key){
                    if distance(pos,self.screen(position(target)))<=self.target_radius(key)+2. {
                        return Pick::Point(json!({"op":op,"id":key}));
                    }
                }
            }
        }
        if !inside(pos,self.bounds()){return Pick::Outside;}
        let [u,v]=self.unproject(pos);
        Pick::Point(json!({"op":op,"body":self.body,"u":u,"v":v}))
    }
    pub fn commit_pick(&mut self,pos:XY,pick:&Pick)->Option<Value>{
        self.spread.clear();
        if let Pick::Point(action)=pick{return Some(action.clone());}
        if let Pick::Overlap(ids)=pick {
            let hits:Vec<_>=ids.iter().filter_map(|id|self.hits.iter().find(|(i,_)|string(self.site(*i),"id")==id).copied()).collect();
            let mut first=0;let mut ring=1;
            for (j,&(i,base)) in hits.iter().enumerate() {
                if j>=first+8*ring {first+=8*ring;ring+=1;}
                let a=std::f32::consts::TAU*(j-first) as f32/((8*ring).min(hits.len()-first)) as f32;
                let r=ring as f32*32.;
                let x=pos[0].max(15.+r).min(self.size[0]-r-15.);
                let y=pos[1].max(15.+r).min(self.size[1]-r-15.);
                self.spread.push((i,[x+r*a.cos(),y+r*a.sin()],base));
            }
        }
        None
    }
}

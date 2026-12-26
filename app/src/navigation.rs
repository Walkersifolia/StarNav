//! 角度用弧度，距离用米；每个点属于一张天体地图，自转只用原采样 UTC。
use serde_json::{json, Value};
use std::f64::consts::{PI, TAU};
use std::collections::VecDeque;
use crate::timing::{Fix, SEC};
use crate::bodies::{Surface, SURFACES};

const EPOCH:i64 = 1577836800*SEC;
// 与已验收链路共用原 Demo 的显示参数，不代表定位精度。
pub const STALE:i64 = 120*SEC;
const NEAR:f64 = 60.;
const FARTHER:f64 = 150.;

#[derive(Clone,Copy)]
pub struct Point { pub map:&'static Surface, pub lat:f64, pub lon:f64, pub alt:Option<f64> }
impl Point {
    pub fn local(map:&'static Surface,[x,y,z]:[f64;3])->Self {
        let xy=x.hypot(y);
        Self{map,lat:z.atan2(xy),lon:y.atan2(x),alt:Some(xy.hypot(z)-map.radius)}
    }
    pub fn candidates(xyz:[f64;3],scope:&str)->Vec<&'static Surface>{
        SURFACES.iter().filter(|m|{
            if !scope.is_empty() && scope!=m.body.system().id && scope!=m.body.id {return false;}
            let Some(spin)=&m.spin else{return false};
            // Pyro V's GRIDRadius is smaller than the planet. Use a named
            // container or the pilot's explicit selection, not a made-up extent.
            if m.body.id=="pyro-v" {return scope=="pyro-v";}
            let [x,y,z]=std::array::from_fn(|i|xyz[i]-spin.center[i]);
            let d=x.hypot(y).hypot(z);
            d<=spin.grid && (m.body.id!="nyx1" || d>=0.98*m.radius)
        }).collect()
    }
    pub fn locate(map:&'static Surface,xyz:[f64;3],utc:i64)->Self{
        let spin=map.spin.as_ref().unwrap();
        let [x,y,z]=std::array::from_fn(|i|xyz[i]-spin.center[i]);
        let angle=if spin.period==0 {spin.phase} else {
            (spin.phase+360.*(utc-EPOCH).rem_euclid(spin.period.abs()) as f64/spin.period as f64).rem_euclid(360.)
        };
        let (s,c)=angle.to_radians().sin_cos();
        Self::local(map,[x*c+y*s,y*c-x*s,z])
    }
    pub fn from_uv(map:&'static Surface,u:f64,v:f64)->Self {
        Self{map,lat:PI*(0.5-v.clamp(0.,1.)),lon:(map.seam+TAU*u+PI).rem_euclid(TAU)-PI,alt:None}
    }
    pub fn uv(self)->[f64;2]{[(self.lon-self.map.seam).rem_euclid(TAU)/TAU,0.5-self.lat/PI]}
    pub fn coords(self)->String {
        let lon=if self.lat.cos().abs()<1e-12 {"极点".to_owned()} else {format!("{:.5}°{}",self.lon.to_degrees().abs(),if self.lon>=0.{"E"}else{"W"})};
        format!("{:.5}°{}  {lon}",self.lat.to_degrees().abs(),if self.lat>=0.{"N"}else{"S"})
    }
    fn unit(self)->[f64;3]{let (s,c)=self.lat.sin_cos();[c*self.lon.cos(),c*self.lon.sin(),s]}
    fn inverse(self,to:Self)->(f64,Option<f64>){
        let (s,c)=self.lat.sin_cos();let (t,d)=to.lat.sin_cos();let (sin,cos)=(to.lon-self.lon).sin_cos();
        let (east,north)=(d*sin,c*t-s*d*cos);let cross=east.hypot(north);
        let angle=cross.atan2(s*t+c*d*cos);
        let bearing=(cross>1e-12 && c.abs()>1e-12).then(||east.atan2(north).to_degrees().rem_euclid(360.));
        (angle,bearing)
    }
    fn arc(self,to:Self)->Vec<[f64;2]>{
        let (angle,_)=self.inverse(to);
        if angle<1e-12 || PI-angle<1e-12 {return vec![];}
        let (a,b)=(self.unit(),to.unit());let n=((angle*128.).ceil() as usize).max(2);
        (0..=n).map(|i|{
            let u=(angle*(n-i) as f64/n as f64).sin();let v=(angle*i as f64/n as f64).sin();
            let mut p=Self::local(self.map,std::array::from_fn(|k|u*a[k]+v*b[k]));
            if i==0 && self.lat.cos().abs()<1e-12 {p.lon=to.lon;}
            if i==n && to.lat.cos().abs()<1e-12 {p.lon=self.lon;}
            p.uv()
        }).collect()
    }
}

#[derive(Clone)]
pub struct Site {
    pub id:String, pub title:String, pub kind:String, pub p:Point, pub qt:Option<bool>, pub icon:u8,
}
impl Site {
    pub fn new(id:&str,title:&str,kind:&str,p:Point)->Self{
        Self{id:id.into(),title:title.into(),kind:kind.into(),p,qt:None,icon:1}
    }
    pub fn display(&self)->Value {
        json!({"body":self.p.map.body.id,"id":self.id,"name":self.title,"kind":self.kind,"qt":self.qt,"icon":self.icon,"uv":self.p.uv(),"coords":self.p.coords()})
    }
    pub fn access(&self)->&'static str{match self.qt {Some(true)=>"可量子",Some(false)=>"不可量子 · 手飞",None=>"量子待核 · 手飞"}}
}

pub fn metres(d:f64)->String {
    if d>0. && d<0.5 {"< 1 m".into()}else if d<1000.{format!("{d:.0} m")}else{format!("{:.2} km",d/1000.)}
}
#[derive(Clone)]
pub struct Route {
    origin:Site, target:Site, mode:&'static str, horizontal:f64, delta:Option<f64>,
    distance:f64, bearing:Option<f64>, metric:&'static str,
}
impl Route {
    fn new(from:&Site,target:&Site,mode:&'static str)->Option<Self>{
        let (p,q)=(from.p,target.p);
        if p.map.body.id!=q.map.body.id{return None;}
        let radius=q.map.radius;
        let (angle,bearing)=p.inverse(q); let horizontal=angle*radius;
        let delta=p.alt.zip(q.alt).map(|(a,b)|b-a);
        let (distance,metric)=if mode=="ground" || p.alt.is_none(){(horizontal,"地表弧长")}else{
            let (ra,rb)=(radius+p.alt.unwrap(),radius+q.alt.unwrap_or(0.));
            let horizon=(radius/ra).min(1.).acos()+(radius/rb).min(1.).acos();
            if angle<=horizon+1e-12 && ra.min(rb)>=radius-1e-5 {
                ((ra-rb).hypot(2.*(ra*rb).sqrt()*(angle*0.5).sin()),if delta.is_some(){"三维直距"}else{"参考球估距"})
            }else if mode=="om" {return None;}else{(horizontal,"地表弧长 · 直线受阻")}
        };
        Some(Self{origin:from.clone(),target:target.clone(),mode,horizontal,delta,distance,bearing,metric})
    }
    fn same(&self)->bool {self.mode=="ground" && self.origin.id==self.target.id}
    fn display(&self)->Value {
        let heading=if self.horizontal<1e-6 && self.delta.is_some_and(|h|h < -1e-5){"正下方".to_owned()}
            else if let Some(d)=self.bearing {format!("{:05.1}°",(d*10.).round_ties_even().rem_euclid(3600.)/10.)}
            else {"方位不定".to_owned()};
        let height=self.delta.map_or_else(||"高差未知".into(),|h|format!("高差 {h:+.0} m"));
        json!({"mode":self.mode,"name":self.origin.title,"origin":self.origin.p.uv(),"path":self.origin.p.arc(self.target.p),
            "heading":heading,"distance":metres(self.distance),"horizontal":metres(self.horizontal),"metric":self.metric,"height":height,"same":self.same()})
    }
}

pub struct Flight {
    pub active:Option<Site>, pub preview:Option<Site>, pub fix:Option<Fix>, pub problem:String,
    pub include_om:bool, pub stale:bool, pub manual:String,
    departure:Option<Route>, guidance:Option<Route>, ground:Option<Route>, om:Option<Route>,
    options:Vec<Route>, track:VecDeque<[f64;2]>,
}
impl Flight {
    pub fn new()->Self{
        Self{active:None,preview:None,fix:None,problem:String::new(),stale:false,include_om:true,manual:String::new(),
            departure:None,guidance:None,ground:None,om:None,options:vec![],track:VecDeque::new()}
    }
    pub fn live(&self)->Option<&Fix>{self.fix.as_ref().filter(|_|!self.stale && self.problem.is_empty())}
    pub fn inspect(&mut self,target:Site,sites:&[Site]){
        self.ground=sites.iter().filter(|s|s.qt==Some(true)).filter_map(|s|Route::new(s,&target,"ground"))
            .min_by(|a,b|a.distance.total_cmp(&b.distance));
        self.om=target.p.map.om.and_then(|r|{
            [[0.,0.,r],[0.,0.,-r],[0.,r,0.],[0.,-r,0.],[r,0.,0.],[-r,0.,0.]].into_iter().enumerate()
                .filter_map(|(i,xyz)|{let name=format!("OM-{}",i+1);Route::new(&Site::new(&name,&name,"轨道投影",Point::local(target.p.map,xyz)),&target,"om")})
                .min_by(|a,b|a.distance.total_cmp(&b.distance))
        });
        self.preview=Some(target);self.manual.clear();self.compare();
    }
    pub fn compare(&mut self){
        let Some(t)=&self.preview else{return};
        let player=self.live().and_then(|p|Route::new(&p.site,t,"player"));
        let mut om=self.om.clone().filter(|_|self.include_om);
        if let (Some(g),Some(o),Some(p))=(&self.ground,&om,&player){
            if o.distance>g.distance.max(p.distance){om=None;}
        }
        self.options=[self.ground.clone(),om,player].into_iter().flatten().collect();
        if !self.options.iter().any(|r|r.mode==self.manual){self.manual.clear();}
    }
    fn selected(&self)->Option<&Route>{self.options.iter().find(|r|r.mode==self.manual)
        .or_else(||self.options.iter().min_by(|a,b|a.distance.total_cmp(&b.distance)))}
    pub fn dismiss(&mut self){self.preview=None;self.manual.clear();self.options.clear();self.ground=None;self.om=None;}
    pub fn start(&mut self,confirmed:bool){
        if self.preview.is_none() || (self.active.is_some() && !confirmed){return;}
        self.departure=self.selected().cloned();self.active=self.preview.take();self.dismiss();self.recalculate();
    }
    pub fn end(&mut self){self.active=None;self.departure=None;self.guidance=None;}
    fn recalculate(&mut self){
        self.guidance=self.active.as_ref().and_then(|t|match self.live().filter(|f|f.site.p.map.body.id==t.p.map.body.id){
            Some(f)=>Route::new(&f.site,t,"player"),None=>self.departure.clone().filter(|r|r.mode!="player")});
        self.compare();
    }
    pub fn lost(&mut self,text:String){self.problem=text;self.track.clear();self.recalculate();}
    pub fn expire(&mut self,now:i64)->bool{
        if !self.stale && self.fix.as_ref().is_some_and(|fix|now-fix.sample.tick>=STALE){self.stale=true;self.compare();true}else{false}
    }
    pub fn accept(&mut self,fix:Fix,correction:bool,now:i64)->Option<String>{
        let continuous=self.live().is_some_and(|old|{
            let dt=fix.sample.tick-old.sample.tick;
            !correction && old.site.p.map.body.id==fix.site.p.map.body.id && old.sample.kind==fix.sample.kind && old.source==fix.source && dt>0 && dt<STALE && (fix.utc-old.utc-dt).abs()<SEC/2
        });
        let previous=self.guidance.as_ref().filter(|r|r.mode=="player").map(|r|r.horizontal);
        if !continuous{self.track.clear();}
        if self.track.len()==128{self.track.pop_front();}
        self.track.push_back(fix.site.p.uv());self.fix=Some(fix);self.stale=false;self.problem.clear();self.recalculate();
        if self.expire(now) || !continuous{return None;}
        let d=self.guidance.as_ref()?.horizontal;
        let delta=d-previous?;
        (d>NEAR && delta>FARTHER).then(||format!("比上次远了 {}",metres(delta)))
    }
    fn hint(&self)->String{
        let Some(r)=self.guidance.as_ref().filter(|r|r.mode=="player" && self.live().is_some()) else{return String::new()};
        let mut hints=vec![];
        if r.horizontal<=NEAR && r.delta.is_none_or(|d|d.abs()<=NEAR){hints.push(if r.delta.is_some(){"已到附近"}else{"水平已到附近 · 高程未知"});}
        if r.horizontal<=5000. {if let Some(h)=r.delta.filter(|h|h.abs()>0.1){hints.push(if h>0.{"目标比你高"}else{"目标比你低"});}}
        hints.join(" · ")
    }
    pub fn display(&self,now:i64,new_fix:bool,manual:bool)->Value{
        let fix=self.fix.as_ref().filter(|_|self.problem.is_empty());
        let mut source=match (&self.guidance,fix){
            (Some(r),Some(f)) if r.mode=="player"=>{
                let mut text=if f.sample.kind=="补录"{"补录"}else{"实测"}.to_owned();
                if f.site.p.map.body.id=="fuego" {text.push_str(" · 固定相位估算");}
                if f.source=="启动临时预览"{text.push_str(" · 校时中");}
                if self.stale{text.push_str(" · 已过期");}text
            },
            (Some(r),_) if !r.same()=>format!("从 {} 预览 · 等待定位",r.origin.title),
            _=>"等待定位".into(),
        };
        if !self.problem.is_empty(){source.push_str(" · ");source.push_str(&self.problem);}
        let mut missing=vec![];
        if self.preview.is_some(){if self.ground.is_none(){missing.push("没有可用地面设施");} if self.include_om && self.om.is_none(){missing.push("没有可直达的 OM");}}
        json!({"event":"flight","active":self.active.as_ref().map(Site::display),"preview":self.preview.as_ref().map(Site::display),
            "player":fix.map(|f|f.site.display()),"guidance":self.guidance.as_ref().map(Route::display),
            "options":self.options.iter().map(Route::display).collect::<Vec<_>>(),"selected":self.selected().map(|r|r.mode),
            "automatic":self.manual.is_empty(),"track":self.track,"include_om":self.include_om,"source":source,"stale":self.stale,
            "missing":missing.join(" · "),"hint":self.hint(),"age":fix.map(|f|(now-f.sample.tick).max(0)/SEC),
            "new_fix":new_fix,"move":manual,"live":self.live().is_some()})
    }
}

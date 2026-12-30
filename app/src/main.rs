#![windows_subsystem = "windows"]
mod canvas;
mod bodies;
mod atlas;
mod map;
mod service;
mod actions;
mod navigation;
mod timing;
mod places;
mod search;
mod reader;
mod releases;

use std::{cell::RefCell,rc::Rc,time::Duration};
use slint::{Color, ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};
use slint::winit_030::{WinitWindowAccessor,EventResult,winit::event::WindowEvent};
use base64::{engine::general_purpose::STANDARD,Engine};
use serde_json::{Value,json};
use raw_window_handle::{HasWindowHandle,RawWindowHandle};
use canvas::{Canvas,XY,Raster};
use map::{Map, Camera, UV, string, items, color, GLYPHS, SURFACE};
use service::Service;
slint::include_modules!();

extern "C" {
    fn attach_window(handle:isize);
    fn remember_window();
    fn resize_window(small:i32);
    fn window_effects(pin:i32,opacity:i32);
    fn double_click_ms()->i32;
    fn shift_down()->i32;
    fn client_animations()->i32;
}

struct App {
    map:Map, service:Option<Service>,
    lens:atlas::Lens,
    view:&'static str, charts:std::collections::HashMap<String,Vec<Value>>,
    buttons:Vec<String>, categories:Vec<String>,
    start:Option<(XY,UV)>, dragging:bool, refill_queued:bool,
    click:Timer, toast:Timer, alert:Timer,
    positions:[(bool,i32);2],
    frame_after_pick:bool, release_page:String,
}
thread_local! {static APP:RefCell<Option<App>>=const { RefCell::new(None) };}
fn with_app(f:impl FnOnce(&mut App)) {
    APP.with(|state|{if let Some(app)=state.borrow_mut().as_mut(){f(app);}});
}
fn model<T:'static+Clone>(v:Vec<T>)->ModelRc<T>{Rc::new(VecModel::from(v)).into()}
fn ink(k:&str)->Color{Color::from_argb_encoded(color(k))}
fn name(v:&Value)->slint::SharedString{string(v,"name").into()}
fn seconds(w:&Navigation,age:&Value,source:&str){
    w.set_age(if source.starts_with('实')||source.starts_with('补') {age.as_i64().map(|s|format!("{s} 秒前")).unwrap_or_default().into()}else{"".into()});
}

impl App {
    fn send(&mut self,w:&Navigation,data:Value){
        if let Some(service)=&mut self.service {if let Err(e)=service.send(data){w.set_error(e.to_string().into());}}
    }
    fn notify(&self,w:&Navigation,text:&str,ms:u64){
        w.set_notice(text.into());
        let weak=w.as_weak();
        self.toast.start(TimerMode::SingleShot,Duration::from_millis(ms),move||{if let Some(w)=weak.upgrade(){w.set_notice("".into());}});
    }
    fn draw(&mut self,w:&Navigation){
        let size=w.window().size();let dpi=w.window().scale_factor();
        if size.width==0 || size.height==0 || w.window().is_minimized(){return;}
        let (width,height)=(size.width as f32/dpi,size.height as f32/dpi);
        let m=&mut self.map;
        if m.page!=SURFACE && m.size!=[width,height] && w.get_orbs().row_count()!=0 {
            if let Err(e)=atlas::scene(w,self.view){w.set_error(e.to_string().into());}
        }
        m.size=[width,height];
        w.set_page(m.page);
        if m.page!=SURFACE {return;}
        let mini=m.mini;
        let mut used=if mini {
            vec![[0.,height-48.,234.,48.],[width-138.,0.,138.,64.],[width-121.,height-90.,121.,90.]]
        }else{
            vec![[0.,height-64.,370.,64.],[width-132.,height-60.,132.,60.],
                [width-74.,height*0.5-60.,74.,120.],[0.,0.,372.,64.],[width-460.,0.,460.,64.]]
        };
        if m.active(){used.push([0.,0.,if mini{min_width(width)}else{365.},w.get_cover_height()]);}
        if m.preview(){used.push([0.,w.get_cover_height(),380.,480.]);}
        let c=Canvas::new(size.width,size.height,dpi);
        m.paint(&c,used);
        w.set_canvas(c.finish());w.set_following(m.camera.follow);
        self.sync_pan(w);
    }
    fn layers(&self,w:&Navigation){
        w.set_layers(model(self.buttons.iter().map(|name|Item{
            id:name.as_str().into(),name:match (self.map.body,name.as_str()){
                ("arccorp","地形")=>"城区分布",(_,s)=>s,
            }.into(),selected:!self.map.disabled.contains(name),
            tint:if self.categories.contains(name)||name=="个人"{ink(name)}else{Color::from_rgb_u8(255,248,235)},..Default::default()
        }).collect()));
    }
    fn chart_layers(&mut self,w:&Navigation){
        let map=bodies::surface(self.map.body).unwrap();
        self.map.radius=map.radius;self.map.seam=map.seam;
        let mut buttons=vec!["地名","航迹"];
        w.set_crusader(self.map.body=="crusader");
        if map.terrain.is_some(){buttons.splice(0..0,[self.map.base_layer(),"经纬网"]);}
        if self.map.body=="nyx1"{buttons.push("湿地推测区");}
        buttons.extend(["可量子","不可量子","量子待核","个人"]);
        self.buttons=buttons.into_iter().map(String::from).collect();
        self.buttons.extend(self.categories.iter().filter(|k|self.map.sites.iter().any(|v|string(v,"kind")==k.as_str())).cloned());
        let mut caption=map.body.label();
        caption.push_str(match map.body.id{
            "arccorp"=>" · 城区分布",
            "crusader"=>" · 平台航图",
            "fuego"=>" · 定位按固定相位估算",
            _ if map.terrain.is_none()=>" · 参考经纬网", _=>"",
        });
        if map.spin.is_none(){caption.push_str(" · 仅预览");}
        w.set_map_caption(caption.into());
        self.layers(w);
    }
    fn view(&mut self,w:&Navigation,id:&'static str,page:i32,animate:bool){
        let old=atlas::path(self.view,self.map.page);
        let new=atlas::path(id,page);
        let common=old.iter().zip(&new).take_while(|(a,b)|a==b).count();
        // A directory change to a different branch first pulls back on the old
        // chart. Only replace its discs and terrain once the shared view is visible.
        if animate && common<new.len() && common<old.len() && w.get_depth()>common as f32 {
            self.lens.fly(w,common as i32,Some((id,page)));
            return;
        }
        if !animate || common<new.len(){
            if let Err(e)=atlas::scene(w,id){w.set_error(e.to_string().into());return;}
        }
        self.view=id;
        self.map.page=page;
        if page==SURFACE && self.map.body!=id {
            let map=bodies::surface(id).unwrap();
            self.charts.insert(self.map.body.to_owned(),std::mem::take(&mut self.map.sites));
            self.map.sites=self.charts.remove(id).unwrap_or_default();
            self.map.body=id;self.map.clear_names();self.map.camera=Camera::default();
            self.map.terrain_ready=false;
            w.set_tip("".into());w.set_terrain(Default::default());w.set_orison_clouds(Default::default());
            self.chart_layers(w);
            if id=="crusader"{load_map(w,id,"orison.webp");}
            if let Some(image)=map.terrain.as_deref(){load_map(w,id,image);}
        }
        if animate && page==SURFACE && id=="crusader"{self.map.orison();}
        atlas::directory(w,id,page);
        let depth=new.len() as i32;
        if animate {self.lens.fly(w,depth,None);}else{self.lens.jump(w,depth);}
    }
    fn scopes(&self,w:&Navigation,v:&Value){
        let chosen=string(v,"scope");
        let name=bodies::find(chosen).map_or("自动识别",|b|b.short());
        w.set_confirmed(!chosen.is_empty());w.set_scope_name(name.into());
        let mut rows=vec![Item{id:"scope:auto".into(),name:"自动识别".into(),detail:"读屏命名区域".into(),
            selected:chosen.is_empty(),..Default::default()}];
        for system in bodies::children("") {
            let possible:Vec<_>=items(v,"candidates").iter().filter_map(|key|bodies::find(key.as_str()?))
                .filter(|b|b.system().id==system.id).collect();
            let detail=match possible.as_slice(){
                [one]=>format!("附近：{}",one.short()),
                []=>"星系内认星".into(),
                _=>"选择具体天体".into(),
            };
            rows.push(Item{id:format!("scope:{}",system.id).into(),name:system.label().into(),detail:detail.into(),
                selected:system.id==chosen,..Default::default()});
            if system.id=="pyro" {
                rows.push(Item{id:"scope:pyro-v".into(),name:"Pyro V".into(),detail:"指定气态巨行星".into(),
                    selected:chosen=="pyro-v",..Default::default()});
            }
            if possible.len()>1 {
                for b in possible {rows.push(Item{id:format!("scope:{}",b.id).into(),name:b.label().into(),
                    selected:chosen==b.id,..Default::default()});}
            }
        }
        w.set_scopes(model(rows));
    }
    fn flight(&mut self,w:&Navigation,v:Value){
        // Renaming a bookmark should update its label without moving the camera.
        let changed=|key:&str|{
            let old=&self.map.flight[key];let next=&v[key];
            if next["kind"]=="个人" {old["id"]!=next["id"]}else{old!=next}
        };
        let new_active=changed("active");
        let f=&v;
        let first_location = self.map.page==map::OVERVIEW && !self.map.browsed && f["new_fix"]==true && f["live"]==true;
        let move_player=first_location || (f["move"]==true && !self.map.mini && !self.map.preview());
        let focus=if new_active && f["active"].is_object(){Some(&f["active"])}
            else if f["preview"].is_object() && (changed("preview") || self.frame_after_pick && f["new_fix"]!=true){Some(&f["preview"])}
            else if move_player{Some(&f["player"])}else{None};
        if let Some(b)=focus.and_then(|p|bodies::find(string(p,"body"))){
            if self.view!=b.id || self.map.page!=SURFACE {self.view(w,b.id,SURFACE,false);}
        }
        let m=&mut self.map;
        w.set_active(name(&f["active"]));w.set_preview(name(&f["preview"]));
        let t=&f["preview"];
        let sub=match string(t,"kind"){
            "自由标点"|"个人"=>"",
            _=>match t["qt"].as_bool(){Some(true)=>"可量子抵达",Some(false)=>"需手飞",None=>"量子待核"},
        };
        w.set_summary(sub.into()); w.set_auto_route(f["automatic"]==true); w.set_with_om(f["include_om"]==true);
        w.set_missing(string(f,"missing").into()); w.set_hint(string(f,"hint").into());
        let r=&f["guidance"];
        let valid=r.is_object() && r["same"]!=true;
        w.set_course(if valid{string(r,"heading")}else{""}.into());
        w.set_distance(if valid{string(r,"horizontal")}else{""}.into());
        w.set_basis(string(f,"source").into()); seconds(w,&f["age"],string(f,"source"));
        w.set_routes(model(items(f,"options").iter().map(|row|{
            let mode=string(row,"mode"); let origin=string(row,"name");
            let label=match mode{"player"=>"当前位置".to_string(),"om"=>origin.to_owned(),_=>format!("从 {origin} 出发")};
            let how=match mode{"om"=>"需目视寻找，星图不可设线", "ground" if row["same"]!=true=>"从设施标记算",_=>""};
            let text=if row["same"]==true{"可直接量子抵达".to_owned()}else{format!("{}   {}   {}",string(row,"heading"),string(row,"distance"),string(row,"height"))};
            let text=if row["same"]==true{text}else{format!("{text} · {}",match string(row,"metric"){"参考球估距"=>"估算","地表弧长"=>"沿地表","三维直距"=>"直线",_=>"直线受阻"})};
            Item{id:mode.into(),name:label.into(),detail:how.into(),tag:text.into(),selected:row["mode"]==f["selected"],..Default::default()}
        }).collect()));
        if new_active {w.set_alert("".into());m.before=None;}
        if move_player {m.camera.follow=true;}
        m.flight=v;
        if new_active && m.active(){
            m.driving_view();
        }
        if m.preview() && self.frame_after_pick && m.flight["new_fix"]!=true {
            m.focus("line",false);
            self.frame_after_pick=false;
        }
        if m.camera.follow && m.live_player().is_some() && self.start.is_none() && m.spread.is_empty() && !self.click.running(){m.follow();}
        self.draw(w);
    }
    fn message(&mut self,w:&Navigation,mut v:Value){
        match string(&v,"event") {
            "sites"=>{
                for site in v["items"].take().as_array_mut().unwrap().drain(..) {
                    self.charts.entry(string(&site,"body").to_owned()).or_default().push(site);
                }
                self.map.sites=self.charts.remove(self.map.body).unwrap_or_default();
                self.categories=v["kinds"].as_object().unwrap().keys().cloned().collect();
                self.chart_layers(w);self.draw(w);
            }
            "marks"=>{self.map.marks=items(&v,"items").to_vec();self.map.clear_names();self.draw(w);if w.get_sheet()=="search"{self.search(w);}}
            "flight"=>self.flight(w,v),
            "source"=>{
                w.set_ocr(v["ocr"]==true);w.set_received(v["pending"]==true);self.scopes(w,&v);w.set_listening(v["receiver"]==true);
                let state=if !string(&v,"problem").is_empty(){string(&v,"problem")}else{string(&v,"status")};
                w.set_status(state.into());
            }
            "age"=>seconds(w,&v["seconds"],w.get_basis().as_str()),
            "found"=>{
                let mut rows=Vec::new();
                for r in items(&v,"items"){
                    let id=string(r,"id"); let k=string(r,"kind");
                    let tag=if k=="个人"{GLYPHS[r["icon"].as_u64().unwrap() as usize-1]}else if k.is_empty(){"◎"}else if k=="资料"{"·"}else{match r["qt"].as_bool(){Some(true)=>"◆",Some(false)=>"●",_=>"■"}};
                    rows.push(SearchPlace{id:id.into(),name:name(r),detail:string(r,"detail").into(),tag:tag.into(),tint:ink(k),matched:string(r,"matches").into()});
                }
                w.set_direct_count(v["direct"].as_i64().unwrap() as i32);
                w.set_suggestion(string(&v,"suggestion").into());
                w.set_fold_near(v["fold"]==true);w.set_expand_near(false);
                w.set_places(model(rows));
            }
            "context"=>{w.set_at_name(name(&v));w.set_at_coord(string(&v,"coords").into());w.set_mark_id(string(&v,"mark").into());w.set_mark_icon(v["icon"].as_i64().unwrap() as i32);self.sheet(w,"context");}
            "inbox"=>{
                w.set_inbox(model(items(&v,"items").iter().map(|m|Item{name:name(m),detail:string(m,"detail").into(),selected:m["saved"]==true,
                    tag:GLYPHS[m["icon"].as_u64().unwrap() as usize-1].into(),id:m["icon"].to_string().into(),..Default::default()}).collect()));
                if v["fresh"]==true && self.map.mini{self.notify(w,&format!("收到航标 ×{}",w.get_inbox().row_count()),3200);}
            }
            "toast"=>self.notify(w,string(&v,"text"),v["duration"].as_u64().unwrap()),
            "hint"=>{
                w.set_alert(string(&v,"text").into());let weak=w.as_weak();
                self.alert.start(TimerMode::SingleShot,Duration::from_millis(3600),move||{if let Some(w)=weak.upgrade(){w.set_alert("".into());}});
            }
            "details"=>{
                w.set_details(string(&v,"text").into());
                if let Ok(bytes)=STANDARD.decode(string(&v,"panel")){
                    if let Ok(img)=image::load_from_memory(&bytes){let img=img.into_rgba8();w.set_panel(slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(img.as_raw(),img.width(),img.height())));}
                    else{w.set_panel(Default::default());}
                }
            }
            "done"=>self.sheet(w,""),
            "update-options"=>w.set_auto_update(v["auto"]==true),
            "update-status"=>{
                w.set_update_status(string(&v,"text").into());
                if let Some(notes)=v["current"].as_str(){w.set_current_notes(notes.into());}
                if v["show"]==true && w.get_sheet()=="about" {self.sheet(w,"");}
            }
            "release"=>{
                self.release_page=string(&v,"page").into();w.set_release(string(&v,"title").into()); w.set_notes(string(&v,"notes").into());
                let size=v["size"].as_f64().unwrap();
                let action=if v["install"]==true{format!("{} {:.1} MiB · 安装后重启星纬",string(&v,"package"),size/1048576.)}else{"仅可查看发布页".into()};
                w.set_download(format!("{action}\n{}",std::env::current_exe().unwrap().display()).into());
                w.set_installable(v["install"]==true);w.set_downloading(false);w.set_progress("".into());self.sheet(w,"update");
            }
            "progress"=>{w.set_downloading(v["finished"]!=true);w.set_progress(string(&v,"text").into());}
            "exit"=>{let _=slint::quit_event_loop();}
            _=>{}
        }
    }
}
fn min_width(w:f32)->f32{(w-166.).min(244.)+16.}
fn receive(w:&Navigation,v:Value){with_app(|app|app.message(w,v));}
fn load_map(w:&Navigation,body:&'static str,name:&'static str){
    let weak=w.as_weak();
    std::thread::spawn(move||{
        let terrain=name!="wetland.png";
        let result=Raster::read(&service::bin().join("data").join(name),name=="terrain.png");
        let _=weak.upgrade_in_event_loop(move |w|with_app(|a|{
            match result {
                Ok(_) if terrain && a.map.body!=body=>return,
                Ok(pixels) if name=="orison.webp"=>{
                    w.set_orison_clouds(pixels.image());
                    return;
                }
                Ok(pixels) if terrain=>{
                    w.set_terrain(pixels.image());
                    a.map.terrain_ready=true;
                }
                Ok(wet)=>w.set_wetland(wet.image()),
                Err(e)=>a.notify(&w,&format!("{name}：{e}"),4500),
            }
            a.draw(&w);
        }));
    });
}

fn main()->Result<(),slint::PlatformError>{
    let mut args=std::env::args_os().skip(1);
    match args.next().as_deref().and_then(|a|a.to_str()){
        Some("--ocr-rows")=>std::process::exit(reader::worker()),
        Some("--finish-update")=>{
            if let Some(pid)=args.next().and_then(|n|n.to_str()?.parse().ok()){releases::finish_update(pid);}
        }
        _=>{}
    }
    run_ui()
}

// show() 只登记显示请求。等 Winit 创建主窗口后，才把它的 HWND 交给 Win32。
async fn start_window(w: &Navigation) -> Result<(), slint::PlatformError> {
    w.set_version(env!("CARGO_PKG_VERSION").into());
    w.set_current_notes(include_str!("../release.md").trim().into());
    let native = w.window().winit_window().await?;
    let handle = native.window_handle().map_err(|e| format!("无法获取窗口句柄：{e}"))?;
    let RawWindowHandle::Win32(win) = handle.as_raw() else {
        return Err("未取得 Windows 主窗口".to_string().into());
    };
    unsafe { attach_window(win.hwnd.get()); }
    w.set_motion(unsafe{client_animations()!=0});
    let weak=w.as_weak();
    w.window().on_winit_window_event(move |_,event| {
        if matches!(event,WindowEvent::RedrawRequested){
            if let Some(w)=weak.upgrade(){with_app(|a|{
                if let Some((id,page))=a.lens.frame(&w){
                    a.view(&w,id,page,true);
                    a.draw(&w);
                }
                // Slint still has the current redraw pending inside this event filter.
                if a.lens.moving(){native.request_redraw();}
                a.pan_frame(&w);
            });}
        }
        EventResult::Propagate
    });
    with_app(|a| {
        a.service = Some(Service::launch(w));
        a.draw(w);
    });
    atlas::load(w)?;
    load_map(w,"nyx1","terrain.png");
    load_map(w,"nyx1","wetland.png");
    Ok(())
}

fn run_ui()->Result<(),slint::PlatformError>{
    let w=Navigation::new()?;
    w.on_name_lines(|title,matched,width|search::name_lines(&title,&matched,width));
    APP.with(|state|*state.borrow_mut()=Some(App{map:Map::new(),service:None,lens:atlas::Lens::default(),view:"",charts:Default::default(),buttons:vec![],categories:vec![],start:None,
        dragging:false,refill_queued:false,click:Timer::default(),toast:Timer::default(),alert:Timer::default(),positions:[(false,100),(true,100)],
        frame_after_pick:false,release_page:String::new()}));
    let weak=w.as_weak();
    w.on_action(move|s|if let Some(w)=weak.upgrade(){with_app(|a|a.action(&w,s.as_str()));});
    let weak=w.as_weak();
    w.on_point(move|k,x,y,delta|if let Some(w)=weak.upgrade(){with_app(|a|a.point(&w,k.as_str(),[x,y],delta));});
    let weak=w.as_weak();
    w.on_resized(move|| {let _=weak.upgrade_in_event_loop(|w|with_app(|a|a.draw(&w)));});
    w.show()?;
    let weak = w.as_weak();
    let _startup = slint::spawn_local(async move {
        let Some(w) = weak.upgrade() else { return; };
        if let Err(e) = start_window(&w).await {
            w.set_error(format!("窗口初始化失败：{e}").into());
        }
    }).map_err(|e| e.to_string())?;
    slint::run_event_loop()?;
    APP.with(|s|{if let Some(service)=s.borrow_mut().take().and_then(|a|a.service){service.close();}});
    Ok(())
}

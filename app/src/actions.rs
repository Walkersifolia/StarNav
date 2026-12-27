use super::*;
use map::{SYSTEM,OVERVIEW};

fn cycle(list:&[String],current:&str)->String {
    let i=list.iter().position(|k|k==current).map_or(0,|i|i+1);
    list.get(i).cloned().unwrap_or_default()
}
impl App {
    // Translate the last chart without running GDI+ for each pointer event.
    fn offset_pan(&self,w:&Navigation){
        let [dx,dy]=self.map.pan_offset();
        let [x,y]=self.map.terrain_origin();
        w.set_pan_x(dx);w.set_pan_y(dy);
        w.set_terrain_x(x);w.set_terrain_y(y);
    }
    pub(super) fn sync_pan(&self,w:&Navigation){
        self.offset_pan(w);
        w.set_pan_span(self.map.span() as f32);
        w.set_show_terrain(self.map.show_terrain());
        w.set_show_wetland(self.map.body=="nyx1" && !self.map.disabled.contains("湿地推测区"));
        let (label,length)=self.map.scale_bar();
        w.set_scale_label(label.into());w.set_scale_width(length);
    }
    fn shifted(&self,w:&Navigation)->bool {
        self.map.page==SURFACE && (w.get_pan_x()!=0. || w.get_pan_y()!=0.)
    }
    pub(super) fn pan_frame(&mut self,w:&Navigation){
        if !self.shifted(w) || self.refill_queued {return;}
        self.refill_queued=true;
        let _=w.as_weak().upgrade_in_event_loop(|w|with_app(|a|{
            a.refill_queued=false;
            if a.shifted(&w){a.draw(&w);}
        }));
    }
    pub(super) fn sheet(&mut self,w:&Navigation,s:&str){
        let old=w.get_sheet();
        let s=if old=="rename-list" && s.is_empty() {"search"}else{s};
        if old==s{return;}
        self.click.stop();self.start=None;
        if old=="details" || s=="details" {
            self.send(w,json!({"op":"details","value":s=="details"}));
            if old=="details" {w.set_panel(Default::default());w.set_details("".into());}
        }
        if old=="update" {self.send(w,json!({"op":"later"}));}
        if old=="licenses" {w.set_licenses(ModelRc::default());}
        if old.is_empty()!=s.is_empty() {
            self.send(w,json!({"op":"panel","open":!s.is_empty()}));
        }
        w.set_tip("".into()); w.set_sheet(s.into());
    }
    pub(super) fn search(&mut self,w:&Navigation){
        self.send(w,json!({"op":"search","scope":w.get_scope().as_str(),"q":w.get_query().as_str(),
            "kind":w.get_kind().as_str(),"access":w.get_access().as_str(),"body":self.view}));
    }
    fn select(&mut self,w:&Navigation,v:Value,frame:bool){
        if self.map.active() && !self.map.preview() && self.map.flight["active"]["body"]==self.map.body{
            self.map.before=Some(self.map.camera);
        }
        self.map.browsed=true;self.map.camera.follow=false;
        self.frame_after_pick=frame;
        self.sheet(w,"");w.set_query("".into());
        self.send(w,v);
    }
    fn browse(&mut self,w:&Navigation,id:&str,land:bool,animate:bool){
        let body=bodies::find(id);
        let id=body.map_or("",|b|b.id);
        let page=match body {
            None=>OVERVIEW,
            Some(b) if b.parent.is_empty() || b.has_children() && !land=>SYSTEM,
            Some(b) if bodies::surface(b.id).is_some()=>SURFACE,
            Some(b)=>{
                self.sheet(w,"");
                self.notify(w,&format!("{} · 暂无地表资料",b.title),3200);return;
            }
        };
        self.click.stop();self.start=None;self.frame_after_pick=false;
        self.sheet(w,"");self.map.browsed=true;w.set_query("".into());w.set_tip("".into());
        self.map.before=None;self.map.camera=Camera::default();self.map.spread.clear();
        if self.map.preview(){self.send(w,json!({"op":"dismiss"}));}
        self.view(w,id,page,animate);self.draw(w);
    }
    fn show_target(&mut self,w:&Navigation,key:&str){
        if let Some(b)=bodies::find(string(&self.map.flight[key],"body")){
            if self.view!=b.id || self.map.page!=SURFACE {self.view(w,b.id,SURFACE,false);}
        }
    }
    fn switch(&mut self,w:&Navigation,mini:bool){
        unsafe {remember_window();}
        self.show_target(w,if self.map.active(){"active"}else{"preview"});
        self.lens.jump(w,w.get_landing_level());
        self.click.stop();
        self.start=None;
        self.sheet(w,"");
        let m=&mut self.map;
        m.before=None;m.page=SURFACE;m.mini=mini;m.clear_names();
        if mini {m.driving_view();}
        w.set_mini(mini);
        let (pinned,alpha)=self.positions[mini as usize];
        w.set_pinned(pinned);w.set_alpha(alpha);
        self.send(w,json!({"op":"mini","value":mini}));
        // Let Slint finish applying the new minimum size before changing the frame.
        let weak=w.as_weak();
        let _=weak.upgrade_in_event_loop(move |win|{
            unsafe{resize_window(mini as i32);}
            with_app(|a|{
                let size=win.window().size();
                let dpi=win.window().scale_factor();
                let m=&mut a.map;
                m.size=[size.width as f32/dpi,size.height as f32/dpi];
                if mini {m.driving_view();}
                a.draw(&win);
            });
        });
    }
    pub(super) fn action(&mut self,w:&Navigation,action:&str){
        let (k,arg)=action.split_once(':').unwrap_or((action,""));
        match k {
            "close"=>{self.sheet(w,"");}
            "hide-notice"=>w.set_notice("".into()),
            "more"|"position"|"window"|"guide"|"about"|"atlas"|"locate"|"layers"|"details"|"enable"|"rename"|"rename-list"=>
                self.sheet(w,if w.get_sheet()==k{""}else{k}),
            "overview"=>self.browse(w,"",false,true),
            "fly"|"land"=>self.browse(w,arg,k=="land",true),
            "back"=>self.browse(w,atlas::parent(self.view,self.map.page),false,true),
            "scope"=>{self.sheet(w,"");self.send(w,json!({"op":"scope","id":arg}));}
            "marks"|"sites"|"search"=>{
                if k!="search"{w.set_query("".into());w.set_access("".into());w.set_kind("".into());w.set_scope(k.into());}
                else if w.get_sheet()!="search"{w.set_scope("search".into());}
                self.sheet(w,"search");self.search(w);
            }
            "kind"=>{w.set_kind(cycle(&self.categories,w.get_kind().as_str()).into());self.search(w);}
            "access"=>{
                let list=["可量子".into(),"不可量子 · 手飞".into(),"量子待核 · 手飞".into()];
                w.set_access(cycle(&list,w.get_access().as_str()).into());self.search(w);
            }
            "enter"=>{let rows=w.get_places();if rows.row_count()==1{self.action(w,&format!("pick:{}",rows.row_data(0).unwrap().id));}}
            "pick" if bodies::find(arg).is_some()=>self.browse(w,arg,true,false),
            "pick" if arg.starts_with("info:")=>self.notify(w,"仅供检索，没有可用的地表落点",2800),
            "pick"=>self.select(w,json!({"op":"inspect","id":arg}),true),
            "layer"=>{
                if !self.map.disabled.remove(arg){self.map.disabled.insert(arg.to_owned());}
                self.map.spread.clear();self.layers(w);self.draw(w);
            }
            "plus"|"minus"=>{self.map.zoom(if k=="plus" {1.6}else{1./1.6},None);self.draw(w);}
            "fit"=>{self.map.camera=Camera::default(); self.map.spread.clear();self.draw(w);}
            "orison"=>{self.map.orison();self.draw(w);}
            "follow"|"center"=>{
                if k=="follow" && self.map.camera.follow {self.map.camera.follow=false;}
                else{
                    if !self.map.active() && !self.map.preview() && self.map.flight["live"]==true {self.show_target(w,"player");}
                    self.map.driving_view();
                    if self.map.live_player().is_none(){self.notify(w,"等待定位",2400);}
                }
                self.draw(w);
            }
            "drive-line"|"drive-goal"|"line"|"origin"|"goal"=>{
                self.show_target(w,if k.starts_with("drive-"){"active"}else{"preview"});
                self.map.focus(k.trim_start_matches("drive-"),k.starts_with("drive-"));self.draw(w);
            }
            "choose"|"auto"=>{
                self.frame_after_pick=true;
                self.send(w,json!({"op":"choose","mode":arg}));
            }
            "start" if self.map.active()=>self.sheet(w,"replace"),
            "dismiss"=>{
                self.frame_after_pick=false;
                if self.map.active(){
                    self.show_target(w,"active");
                    if self.map.before.is_some(){self.map.cancel();}else{self.map.driving_view();}
                }
                self.send(w,json!({"op":"dismiss"}));
            }
            "mini"|"full"=>self.switch(w,k=="mini"),
            "end"=>{
                if self.map.mini {self.switch(w,false);}
                self.send(w,json!({"op":"end"}));
            }
            "listen"=>self.send(w,json!({"op":"listen","enabled":!w.get_listening()})),
            "auto-update"=>self.send(w,json!({"op":"auto-update","enabled":!w.get_auto_update()})),
            "skip-update"=>{self.send(w,json!({"op":"skip-update"}));self.sheet(w,"");}
            "licenses"=>{
                let text=concat!(include_str!("../native/components.txt"),"\n\n",include_str!("../../LICENSE"),"\n\n",
                    include_str!("../third_party/onnxruntime-1.23.2/LICENSE"),"\n\n",
                    include_str!("../third_party/onnxruntime-1.23.2/ThirdPartyNotices.txt"));
                w.set_licenses(model(text.lines().map(slint::SharedString::from).collect()));
                self.sheet(w,"licenses");
            }
            "update"=>{w.set_update_status("正在检查更新…".into());self.send(w,json!({"op":k}));}
            "start"|"replace"|"om"|"ocr"|"stop"|"share"|"clear-inbox"=>{
                if k=="ocr" && !self.map.browsed{self.map.camera.follow=true;}
                if k!="clear-inbox"{self.sheet(w,"");}
                self.send(w,json!({"op":k}));
            }
            "pin"|"alpha"=>{
                let (pin,alpha)=&mut self.positions[self.map.mini as usize];
                if k=="pin" {*pin=!*pin;}else{*alpha=if *alpha==60 {100}else{*alpha-10};}
                w.set_pinned(*pin);w.set_alpha(*alpha);
                unsafe{window_effects(*pin as i32,*alpha);}
            }
            "save"=>{w.set_mark_name("".into());w.set_mark_note("".into());w.set_mark_category("".into());self.sheet(w,"save");}
            "rename-mark"=>self.send(w,json!({"op":k,"id":w.get_mark_id().as_str(),"name":w.get_mark_name().as_str()})),
            "delete-mark"=>{
                if w.get_sheet()=="context"{self.sheet(w,"");}
                self.send(w,json!({"op":k,"id":arg}));
            }
            "save-point"=>self.send(w,json!({"op":"save","name":w.get_mark_name().as_str(),"icon":w.get_mark_icon(),
                "category":w.get_mark_category().as_str(),"note":w.get_mark_note().as_str()})),
            "collect"=>self.send(w,json!({"op":"collect","index":arg.parse::<i32>().unwrap()})),
            "icon"=>{
                let index=arg.parse::<usize>().unwrap();let entry=w.get_inbox().row_data(index).unwrap();
                if !entry.selected {let next=entry.id.parse::<u8>().unwrap()%5+1;self.send(w,json!({"op":"receive-icon","index":index,"icon":next}));}
            }
            "manual"=>self.send(w,json!({"op":"manual","coord":w.get_xyz().as_str(),"time":w.get_stamp().as_str()})),
            "page"|"current-page"=>{
                let url=if k=="current-page"{releases::current_page()}else{self.release_page.clone()};
                unsafe{open_page(url.encode_utf16().chain([0]).collect::<Vec<_>>().as_ptr());}
            }
            "install"=>{w.set_installable(false);w.set_downloading(true);self.send(w,json!({"op":"install"}));}
            "exit"=>{let _=slint::quit_event_loop();}
            _=>{}
        }
    }
    pub(super) fn point(&mut self,w:&Navigation,k:&str,pos:XY,delta:f32){
        if k=="cancel"{self.start=None;self.dragging=false;if self.shifted(w){self.draw(w);}return;}
        if w.get_sheet()!="" && matches!(k,"down"|"menu"){self.sheet(w,"");self.start=None;return;}
        if self.map.page!=SURFACE {return;}
        let [x,y]=pos;
        match k {
            "move"=>{
                if let Some(([a,b],base))=self.start{
                    let dx=x-a;let dy=y-b;
                    if self.dragging || dx.abs()+dy.abs()>=5. {
                        let had_spread=!self.map.spread.is_empty();
                        self.dragging=true;
                        self.map.pan(base,dx,dy);
                        w.set_following(false);
                        if had_spread {self.draw(w);}else{self.offset_pan(w);}
                    }
                }else{
                    w.set_tip(self.map.tip(pos).into());
                }
            }
            "down"=>{self.click.stop();w.set_tip("".into());self.dragging=false;self.start=Some((pos,self.map.camera.center));}
            "menu" if !self.map.mini=>{
                self.click.stop(); w.set_tip("".into()); w.set_at_x(x);w.set_at_y(y);
                let pick=self.map.pick(pos,true,false);
                if let Some(v)=self.map.commit_pick(pos,&pick){self.send(w,v);}
                self.draw(w);
            }
            "up"=>{
                let Some(([a,b],base))=self.start.take() else{return;};
                if self.dragging {
                    self.dragging=false;
                    self.map.pan(base,x-a,y-b);
                    if self.map.pan_offset()!=[0.,0.] || self.shifted(w){self.draw(w);}
                    return;
                }
                if self.map.mini{return;}
                let land=unsafe{shift_down()!=0};
                let pick=self.map.pick(pos,false,land);
                let weak=w.as_weak();
                self.click.start(TimerMode::SingleShot,Duration::from_millis(unsafe{double_click_ms()} as u64),move||{
                    if let Some(w)=weak.upgrade(){with_app(|a|{
                        if let Some(v)=a.map.commit_pick(pos,&pick){a.select(&w,v,pos[0]<390. && pos[1]<w.get_cover_height()+485.);}
                        else {a.draw(&w);}
                    });}
                });
            }
            "double"|"wheel"=>{
                self.click.stop();self.start=None;w.set_tip("".into());
                self.map.zoom(if k=="double"{2.}else if delta>0.{1.3}else{1./1.3},Some(pos)); self.draw(w);
            }
            _=>{}
        }
    }
}
extern "C" { fn open_page(url:*const u16); }

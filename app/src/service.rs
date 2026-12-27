//! In-process navigation session. The map and overlay share one state, not a script subprocess.
use crate::{bodies, map::string, navigation::{Flight, Site, Point}, places::{Places,encode,decode},
    timing::{self, Clock, Sample, SEC, tick}, reader::Reader, Navigation, with_app};
use serde_json::{json,Value};
use slint::ComponentHandle;
use crate::releases::{Check,Updates,discard};
use std::{ffi::{c_char,CStr},io,path::PathBuf,sync::mpsc::{self,Sender,Receiver,RecvTimeoutError},thread,time::Duration};

pub fn bin()->PathBuf {std::env::current_exe().unwrap().parent().unwrap().to_path_buf()}
extern "C" {fn clipboard_listen(enabled:i32)->i32; fn clipboard_share(text:*const u16)->i32;}

// The Win32 subclass never calls back into layout or the state machine synchronously.
#[no_mangle]
extern "C" fn new_text(text:*const c_char,t:i64,wall:i64){
    let line=unsafe{CStr::from_ptr(text)}.to_string_lossy().into_owned();
    let _=slint::invoke_from_event_loop(move||with_app(|a|{
        if let Some(s)=&a.service {let _=s.tx.send(Event::Clipboard(line,t,wall));}
    }));
}
#[no_mangle]
extern "C" fn press_escape(){
    let _=slint::invoke_from_event_loop(||with_app(|a|{
        if let Some(w)=a.service.as_ref().and_then(|s|s.ui.upgrade()){
            if !w.get_sheet().is_empty(){a.sheet(&w,"");}
            else if !a.map.spread.is_empty(){a.map.spread.clear();a.draw(&w);}
            else if a.map.preview(){a.action(&w,"dismiss");}
        }
    }));
}

pub enum Event {
    Command(Value), Clipboard(String,i64,i64), Calibration(Result<Clock,String>),
    Frame(u64,String), Stopped(u64,bool), Quit,
    Checked(Result<Check,String>), Progress(String), Downloaded(Result<(),String>),
}
pub struct Service {tx:Sender<Event>,ui:slint::Weak<Navigation>,thread:thread::JoinHandle<()>}
impl Service {
    pub fn launch(w:&Navigation)->Self {
        let (tx,rx)=mpsc::channel();let sender=tx.clone();let ui=w.as_weak();let owner=ui.clone();
        let listening=unsafe{clipboard_listen(1)!=0};
        let task=thread::spawn(move||{
            let mut session=match Session::open(owner.clone(),sender,listening){Ok(s)=>s,Err(e)=>{
                let _=owner.upgrade_in_event_loop(move|w|w.set_error(format!("无法打开地点目录：{e}").into()));return;
            }};
            session.run(rx);
        });
        Self{tx,ui,thread:task}
    }
    pub fn send(&mut self,mut v:Value)->io::Result<()> {
        if v["op"]=="listen" {
            let enabled=v["enabled"]==true;
            if unsafe{clipboard_listen(enabled as i32)}==0{return Err(io::Error::last_os_error());}
            v["value"]=enabled.into();
        }
        self.tx.send(Event::Command(v)).map_err(|_|io::Error::other("导航会话已结束"))
    }
    pub fn close(self){unsafe{clipboard_listen(0);};let _=self.tx.send(Event::Quit);let _=self.thread.join();}
}

struct Session {
    ui:slint::Weak<Navigation>,tx:Sender<Event>,places:Places,flight:Flight,reader:Reader,clock:Clock,
    scope:&'static str,waiting:Option<Sample>,latest:i64,details:bool,mini:bool,listening:bool,
    updates:Updates,panel_open:bool,
}
impl Session {
    fn open(ui:slint::Weak<Navigation>,tx:Sender<Event>,listening:bool)->Result<Self,String>{
        Ok(Self{ui,tx,places:Places::open(bin())?,flight:Flight::new(),reader:Reader::default(),clock:Clock::Waiting,
            scope:"",waiting:None,latest:-1,details:false,mini:false,listening,updates:Updates::default(),panel_open:false})
    }
    fn emit(&self,v:Value){let _=self.ui.upgrade_in_event_loop(move|w|crate::receive(&w,v));}
    fn toast(&self,text:&str){self.emit(json!({"event":"toast","text":text,"duration":3600}));}
    fn source(&self){
        let candidates=self.waiting.map(|s|Point::candidates(s.xyz,"").into_iter().map(|m|m.body.id).collect::<Vec<_>>());
        self.emit(json!({"event":"source","scope":self.scope,"candidates":candidates,"pending":self.waiting.is_some(),"receiver":self.listening,
            "ocr":self.reader.running(),"status":self.reader.status,"problem":self.flight.problem}));
        if self.details {
            let fix=self.flight.fix.as_ref().filter(|_|self.flight.problem.is_empty());
            let mut text=self.clock.details(fix);let ocr=self.reader.summary();
            if !ocr.is_empty(){text.push('\n');text.push_str(&ocr);}
            let panel=self.reader.details.as_ref().map(|d|string(d,"panel")).unwrap_or("");
            self.emit(json!({"event":"details","text":text,"panel":panel}));
        }
    }
    fn render(&self){self.emit(self.flight.display(tick(),false,false));self.source();}
    fn run(&mut self,rx:Receiver<Event>){
        let sender=self.tx.clone();
        thread::spawn(move||{let _=sender.send(Event::Calibration(timing::sync()));});
        self.emit(self.places.catalogue());
        match self.places.load(){Ok(m)=>self.emit(m),Err(e)=>self.toast(&e)}
        if !self.listening {self.toast("无法接收游戏定位和航标");}
        if let Err(e)=self.updates.startup(self.tx.clone(),&self.places){self.toast(&e);}
        self.emit(json!({"event":"update-options","auto":self.updates.options["auto"]}));
        self.source();
        let mut last_age=None;
        loop {
            let mut wait=None;
            if let Some(fix)=self.flight.fix.as_ref().filter(|_|self.flight.problem.is_empty()){
                let now=tick();let elapsed=(now-fix.sample.tick).max(0);let age=elapsed/SEC;
                if self.flight.expire(now){self.render();}
                if last_age!=Some(age){self.emit(json!({"event":"age","seconds":age}));last_age=Some(age);}
                wait=Some(Duration::from_nanos((SEC-elapsed%SEC) as u64));
            }
            let evt=if let Some(delay)=wait {match rx.recv_timeout(delay){Ok(e)=>e,Err(RecvTimeoutError::Timeout)=>continue,Err(_)=>break}}
                else if let Ok(e)=rx.recv(){e}else{break};
            let result=match evt {
                Event::Quit=>break,
                Event::Command(v)=>self.command(&v),
                Event::Clipboard(line,stamp,utc)=>{if self.listening{self.clipboard(line,stamp,utc);}Ok(())},
                Event::Calibration(result)=>{if matches!(self.clock,Clock::Waiting){self.calibrate(result);}Ok(())},
                Event::Frame(g,line) if self.reader.current(g)=>{self.frame(&line);Ok(())},
                Event::Stopped(g,success) if self.reader.current(g)=>{
                    self.reader.stop();self.source();if !success{self.toast("连续定位已停止");}Ok(())
                }
                Event::Checked(result)=>{
                    self.updates.busy=false;
                    let manual=std::mem::take(&mut self.updates.manual);
                    match result {
                        Ok(Check::New(offer)) if manual || (self.updates.options["auto"]==true && self.updates.options["skip"]!=offer.version.as_str())=>{
                            self.updates.pending=Some(offer);
                            if manual {
                                let show=self.flight.active.is_none() && !self.mini;
                                self.emit(json!({"event":"update-status","show":show,
                                    "text":if show{"发现新版本"}else{"结束导航后查看新版"}}));
                            }
                        }
                        Ok(Check::Current(notes))=>self.emit(json!({"event":"update-status","text":"已是最新版",
                            "current":(!notes.is_empty()).then_some(notes)})),
                        Ok(Check::Ahead(v)) if manual=>self.emit(json!({"event":"update-status","text":format!("当前版本比已发布的 v{v} 更新")})),
                        Err(e) if manual=>self.emit(json!({"event":"update-status","text":e})),_=>{}
                    } Ok(())
                }
                Event::Progress(text)=>{if self.updates.shown.is_some(){self.emit(json!({"event":"progress","text":text}));}Ok(())}
                Event::Downloaded(result)=>{self.downloaded(result);Ok(())}
                _=>Ok(()),
            };
            if let Err(e)=result{self.toast(&e);}
            if self.flight.active.is_none() && !self.mini && !self.panel_open && self.updates.shown.is_none(){
                if let Some(offer)=self.updates.pending.take(){self.emit(offer.message());self.updates.shown=Some(offer);}
            }
        }
        self.reader.stop();self.updates.close();
    }
    fn downloaded(&mut self,result:Result<(),String>){
        let path=self.updates.finish_download();
        if self.updates.shown.is_none(){
            discard(&path);
            return;
        }
        let result=result.and_then(|()|{
            if self.mini || self.flight.active.is_some(){
                return Err("请结束导航后重新检查更新".into());
            }
            let exe=std::env::current_exe().map_err(|e|e.to_string())?;
            std::process::Command::new(&path).arg("--update").arg(std::process::id().to_string())
                .arg(exe.file_name().unwrap()).current_dir(exe.parent().unwrap()).spawn().map_err(|e|e.to_string())
        });
        match result{
            Ok(_)=>{self.reader.finish_for_update();self.emit(json!({"event":"exit"}));}
            Err(e)=>{discard(&path);self.emit(json!({"event":"progress","text":e,"finished":true}));}
        }
    }
    fn calibrate(&mut self,result:Result<Clock,String>){
        self.clock=result.unwrap_or_else(Clock::Local);
        if let Some(f)=self.flight.live().filter(|f|f.source=="启动临时预览"){
            self.apply(f.sample,true);
        }else{self.source();}
        if matches!(self.clock,Clock::Local(_)){
            self.emit(json!({"event":"toast","duration":12000,"text":"已用本机时间。时间不准会导致定位偏移。请到 Windows 设置 → 日期和时间 → 立即同步，再发 /showlocation。"}));
        }
    }
    fn apply(&mut self,s:Sample,correction:bool){
        // Neither a SolarSystem instance number nor the open map identifies a system.
        // Keep the original sample while the player supplies the missing reference.
        let scope=if s.system.is_empty(){self.scope}else{s.system};
        let candidates=Point::candidates(s.xyz,scope);
        if scope.is_empty() || candidates.len()!=1 {
            self.waiting=Some(s);
            let reason=if scope.is_empty() {"请确认所在星系"}
                else if !candidates.is_empty() {"请确认所在天体"}
                else if scope=="pyro" {"未认出天体，Pyro V 可在定位范围中指定"}
                else {"不在所选范围内已支持的天体附近"};
            self.flight.lost(reason.into());self.render();return;
        }
        self.waiting=None;
        let fix=self.clock.resolve(s,candidates[0]);
        let now=tick();let msg=self.flight.accept(fix,correction,now);
        self.emit(self.flight.display(now,true,s.manual.is_some() && !correction));
        if let Some(text)=msg{self.emit(json!({"event":"hint","text":text}));}
        self.source();
    }
    fn sample(&mut self,s:Sample){
        if s.tick<=self.latest{return;}
        self.latest=s.tick;
        self.apply(s,false);
    }
    fn clipboard(&mut self,line:String,stamp:i64,utc:i64){
        if line=="BUSY"{self.toast("剪贴板忙，请重新复制");}
        else if line.starts_with("SC1-") {
            if let Some(s)=decode(&line){
                if !self.places.pending.iter().any(|(k,_)|k==&line){self.places.pending.push((line,s));self.emit(self.places.inbox(true));}
            }
        }else if let Some(xyz)=timing::parse(&line){self.sample(Sample{xyz,system:"",tick:stamp,wall:utc,kind:"游戏定位",manual:None});}
    }
    fn frame(&mut self,line:&str){
        match self.reader.frame(line,self.details){
            Ok((Some(s),_))=>{self.sample(s);return;}
            Ok((_,true)) if self.flight.active.is_some()=>self.emit(json!({"event":"hint","text":"定位存疑，可用 /showlocation 核对"})),
            Err(e)=>{self.reader.stop();self.toast(&e);}
            _=>{}
        }
        self.source();
    }
    fn site(&self,a:&Value)->Result<Site,String>{
        match string(a,"id"){
            "player"=>self.flight.live().map(|f|f.site.clone()),"active"=>self.flight.active.clone(),"preview"=>self.flight.preview.clone(),
            ""=>bodies::surface(string(a,"body")).map(|m|Site::new("free","临时标点","自由标点",Point::from_uv(m,a["u"].as_f64().unwrap(),a["v"].as_f64().unwrap()))),
            id=>self.places.lookup(id),
        }.ok_or_else(||"位置已过期，请重新定位".into())
    }
    fn refresh_marks(&mut self)->Result<(),String>{let rows=self.places.load()?;self.emit(rows);self.emit(self.places.inbox(false));Ok(())}
    fn command(&mut self,a:&Value)->Result<(),String>{
        let op=string(a,"op");
        match op {
            "search"=>self.emit(self.places.search(a)),
            "inspect"=>{let site=self.site(a)?;self.flight.inspect(site,&self.places.sites);self.render();}
            "choose"=>{self.flight.manual=string(a,"mode").into();self.flight.compare();self.render();}
            "om"=>{self.flight.include_om=!self.flight.include_om;self.flight.compare();self.render();}
            "dismiss"=>{self.flight.dismiss();self.render();}
            "start"|"replace"=>{self.flight.start(op=="replace");self.render();}
            "end"=>{self.flight.end();self.render();}
            "mini"=>{
                self.mini=a["value"]==true;
                if self.mini {if self.flight.active.is_none(){self.flight.start(false);}self.flight.dismiss();}
                self.render();
            }
            "context"=>{
                let s=self.site(a)?;
                let mut coords=s.p.coords();
                if matches!(s.kind.as_str(),"玩家"|"个人"){
                    if let Some(h)=s.p.alt {coords.push_str(&format!("\n基准高度 {h:.0} m"));}
                }
                let mark=if s.kind=="个人" && self.places.lookup(&s.id).is_some(){s.id.as_str()}else{""};
                self.emit(json!({"event":"context","mark":mark,"name":if s.kind=="玩家"{"我的位置"}else{&s.title},"coords":coords,"icon":s.icon}));
                self.places.context=Some(s);
            }
            "share"=>{
                let site=self.places.context.as_ref().ok_or("请选择位置")?;
                let code:Vec<u16>=encode(site)?.encode_utf16().chain([0]).collect();
                let _=self.ui.upgrade_in_event_loop(move|w|with_app(|a|{
                    let done=unsafe{clipboard_share(code.as_ptr())!=0};a.notify(&w,if done{"已复制航标码"}else{"剪贴板忙，未复制"},3200);
                }));
            }
            "save"=>{
                let s=self.places.context.as_ref().ok_or("请选择位置")?;
                let added=self.places.save(s,string(a,"name"),a["icon"].as_u64().unwrap() as u8,string(a,"note"),string(a,"category"))?;
                self.refresh_marks()?;self.emit(json!({"event":"done","form":"mark"}));self.toast(if added{"已收藏"}else{"这个位置已收藏"});
            }
            "rename-mark"=>{
                let id=string(a,"id");let title=string(a,"name").trim();
                self.places.edit_mark(id,Some(title))?;
                for s in [&mut self.flight.active,&mut self.flight.preview].into_iter().flatten(){
                    if s.id==id {s.title=title.into();}
                }
                self.emit(json!({"event":"done","form":"rename"}));
                self.refresh_marks()?;self.render();self.toast("已改名");
            }
            "delete-mark"=>{
                self.places.edit_mark(string(a,"id"),None)?;
                self.refresh_marks()?;self.toast("已删除收藏");
            }
            "receive-icon"=>{
                let i=a["index"].as_u64().unwrap() as usize;
                if let Some((_,s))=self.places.pending.get_mut(i){s.icon=a["icon"].as_u64().unwrap() as u8;}
                self.emit(self.places.inbox(false));
            }
            "collect"=>{
                let n=a["index"].as_i64().unwrap();let mut failed=None;
                for (i,(_,s)) in self.places.pending.iter().enumerate(){
                    if n==-1 || n==i as i64 {if let Err(e)=self.places.save(s,&s.title,s.icon,"",""){failed=Some(e);break;}}
                }
                self.refresh_marks()?;if let Some(err)=failed{return Err(err);}
            }
            "clear-inbox"=>{self.places.pending.clear();self.emit(self.places.inbox(false));}
            "listen"=>{self.listening=a["value"]==true;self.source();}
            "scope"=>{
                self.scope=bodies::find(string(a,"id")).map_or("",|b|b.id);
                if let Some(s)=self.waiting.take(){self.apply(s,false);}
                else if self.flight.fix.as_ref().is_some_and(|f|{
                    let b=f.site.p.map.body; self.scope!=b.id && self.scope!=b.system().id
                }){self.flight.lost("等待新定位".into());self.render();}
                else {self.source();}
            }
            "ocr"=>{self.reader.start(self.tx.clone())?;self.source();}
            "stop"=>{self.reader.stop();self.source();}
            "details"=>{self.details=a["value"]==true;self.reader.inspect(self.details)?;self.source();}
            "manual"=>{
                let s=timing::manual(string(a,"coord"),string(a,"time"),&self.clock)?;
                if self.flight.live().is_some_and(|f|f.sample.manual.is_none()) && s.tick<=self.latest {return Err("这份坐标比当前定位早".into());}
                self.latest=self.latest.max(s.tick);self.apply(s,false);
                self.emit(json!({"event":"done","form":"manual"}));
            }
            "panel"=>self.panel_open=a["open"]==true,
            "auto-update"=>{
                let mut options=self.updates.options.clone();
                options["auto"]=a["enabled"].clone();
                self.places.save_update_options(&options)?;
                self.updates.options=options;
                self.emit(json!({"event":"update-options","auto":self.updates.options["auto"]}));
            }
            "skip-update"=>{
                if let Some(offer)=&self.updates.shown{
                    self.updates.options["skip"]=offer.version.clone().into();
                    self.places.save_update_options(&self.updates.options)?;
                }
            }
            "update"=>if let Err(e)=self.updates.check(self.tx.clone(),true){
                self.emit(json!({"event":"update-status","text":e}));
            },
            "later"=>self.updates.dismiss(),
            "install"=>self.updates.install(self.tx.clone()),
            _=>{}
        }
        Ok(())
    }
}

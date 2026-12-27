//! GitHub Releases. The build script selects the repository and optional signer.
use crate::{map::{items,string},places::Places,service::{bin,Event}};
use base64::{engine::general_purpose::STANDARD,Engine};
use serde_json::{Value,json};
use std::{ffi::c_void,fs::{self,File},io::Write,os::windows::ffi::OsStrExt,path::{Path,PathBuf},sync::{Arc,atomic::{AtomicBool,Ordering},mpsc::Sender},thread};

const REPOSITORY:&str=match option_env!("STARNAV_RELEASE_REPOSITORY"){Some(repo)=>repo,None=>""};
const PUBLISHER:&str=match option_env!("STARNAV_PUBLISHER_SHA256"){Some(cert)=>cert,None=>""};
const PROJECT_CERT:&str=match option_env!("STARNAV_PROJECT_CERT"){Some(cert)=>cert,None=>""};
const VERSION:&str=env!("CARGO_PKG_VERSION");

extern "C" {
    fn release_get(host:*const u16,path:*const u16,context:*mut c_void,sink:extern "C" fn(*mut c_void,*const u8,usize)->i32)->i32;
    fn release_verify(path:*const u16,sha:*const u8,signer:*const u8,cert:*const u8,len:u32)->i32;
    fn wait_for_setup(pid:u32);
}
pub enum Check { New(Offer), Current, Ahead(String) }
#[derive(Clone)]
pub struct Offer { tag:String,pub version:String,notes:String,asset:u64,size:u64,path:String,digest:String }
impl Offer {
    fn installable(&self)->bool{
        let hex=|s:&str|s.len()==64 && s.bytes().all(|b|b.is_ascii_hexdigit());
        !self.notes.is_empty() && self.asset!=0 && hex(&self.digest) && hex(PUBLISHER)
    }
    pub fn message(&self)->Value {
        json!({"event":"release","title":format!("{VERSION} → {}",self.version),"page":format!("https://github.com/{REPOSITORY}/releases/tag/{}",self.tag),
               "notes":if self.notes.is_empty(){"没有更新说明"}else{&self.notes},"repository":REPOSITORY,"size":self.size,
               "package":if self.path.ends_with("-Setup.exe"){"完整安装包"}else{"增量更新"},"install":self.installable()})
    }
}
struct Download<'a>{to:&'a mut dyn Write,progress:Option<(&'a Sender<Event>,&'a AtomicBool,u64)>,received:u64,error:Option<String>}
extern "C" fn write_chunk(ctx:*mut c_void,p:*const u8,n:usize)->i32{
    let d=unsafe{&mut *(ctx as *mut Download<'_>)};
    if let Some((_,cancel,_))=d.progress {if cancel.load(Ordering::Relaxed){return 0;}}
    if let Err(e)=d.to.write_all(unsafe{std::slice::from_raw_parts(p,n)}){d.error=Some(e.to_string());return 0;}
    d.received+=n as u64;
    if let Some((tx,_,size))=d.progress {let _=tx.send(Event::Progress(format!("下载中  {:.0}%",d.received as f64*100./size as f64)));}
    1
}
fn get(host:&str,path:&str,to:&mut dyn Write,progress:Option<(&Sender<Event>,&AtomicBool,u64)>)->Result<u64,String>{
    let wide=|s:&str|s.encode_utf16().chain([0]).collect::<Vec<_>>();
    let mut d=Download{to,progress,received:0,error:None};
    let code=unsafe{release_get(wide(host).as_ptr(),wide(path).as_ptr(),(&mut d as *mut Download<'_>).cast(),write_chunk)};
    if let Some(err)=d.error{return Err(err);}
    match code{
        200=>Ok(d.received),-1=>Err("无法连接 GitHub".into()),-2=>Err("已取消".into()),
        404 if d.progress.is_none()=>Err("暂时没有可公开读取的正式版".into()),
        _ if d.progress.is_none()=>Err(format!("检查更新失败（HTTP {code}）")),
        _=>Err(format!("下载失败（HTTP {code}）")),
    }
}
fn version(v:&str)->Option<[u32;3]>{v.split('.').map(str::parse).collect::<Result<Vec<_>,_>>().ok()?.try_into().ok()}
fn latest()->Result<Check,String>{
    let mut bytes=Vec::new();get("api.github.com",&format!("/repos/{REPOSITORY}/releases/latest"),&mut bytes,None)?;
    let data:Value=serde_json::from_slice(&bytes).map_err(|e|e.to_string())?;
    let tag=string(&data,"tag_name");let number=tag.strip_prefix('v').unwrap_or(tag);
    if data["draft"]!=false || data["prerelease"]!=false {return Err("暂时没有正式版".into());}
    let published=version(number).ok_or("无法识别正式版版本号")?;
    match Some(published).cmp(&version(VERSION)){
        std::cmp::Ordering::Equal=>return Ok(Check::Current),
        std::cmp::Ordering::Less=>return Ok(Check::Ahead(number.into())),
        std::cmp::Ordering::Greater=>{}
    }
    // Pick the exact installed-version patch or the full package before asking.
    let assets=items(&data,"assets");
    let patch=format!("StarNav-{number}-from-{VERSION}.exe");
    let name=if assets.iter().any(|a|a["name"]==patch && a["state"]=="uploaded"){
        patch
    }else{format!("StarNav-{number}-Setup.exe")};
    let path=format!("/{REPOSITORY}/releases/download/{tag}/{name}");
    let mut result=Offer{tag:tag.into(),version:number.into(),
        notes:string(&data,"body").trim().into(),asset:0,size:0,path,digest:String::new()};
    for entry in assets{
        if entry["name"]==name && entry["state"]=="uploaded" && entry["browser_download_url"]==format!("https://github.com{}",result.path){
            result.asset=entry["id"].as_u64().unwrap_or_default();result.size=entry["size"].as_u64().unwrap_or_default();
            result.digest=string(entry,"digest").strip_prefix("sha256:").unwrap_or("").to_owned();break;
        }
    }
    Ok(Check::New(result))
}
fn package(version:&str)->PathBuf {bin().join("updates").join(format!("StarNav-{version}.exe"))}

pub fn discard(path:&Path){
    let _=fs::remove_file(path);
    let _=fs::remove_dir(path.parent().unwrap());
}

pub fn finish_update(pid:u32){
    unsafe{wait_for_setup(pid);}
    discard(&package(VERSION));
}

fn download(offer:&Offer,path:&Path,tx:&Sender<Event>,cancel:&AtomicBool)->Result<(),String>{
    // The offer already names the exact tag and installer the player chose.
    fs::create_dir_all(path.parent().unwrap()).map_err(|e|e.to_string())?;
    let mut file=File::create(path).map_err(|e|e.to_string())?;
    let n=get("github.com",&offer.path,&mut file,Some((tx,cancel,offer.size)))?;
    drop(file);
    if cancel.load(Ordering::Relaxed){return Err("已取消".into());}
    let _=tx.send(Event::Progress("正在准备安装…".into()));
    let name:Vec<_>=path.as_os_str().encode_wide().chain([0]).collect();
    let cert=STANDARD.decode(PROJECT_CERT).map_err(|e|e.to_string())?;
    if n!=offer.size || unsafe{release_verify(name.as_ptr(),offer.digest.to_ascii_lowercase().as_ptr(),
        PUBLISHER.to_ascii_lowercase().as_ptr(),cert.as_ptr(),cert.len() as u32)}==0{
        return Err("安装包或签名不匹配，未安装".into());
    }
    Ok(())
}
struct Transfer {cancel:Arc<AtomicBool>,worker:thread::JoinHandle<()>,path:PathBuf}
#[derive(Default)]
pub struct Updates {
    pub pending:Option<Offer>,pub shown:Option<Offer>,pub busy:bool,pub manual:bool,
    pub options:Value,transfer:Option<Transfer>,
}
impl Updates {
    pub fn startup(&mut self,tx:Sender<Event>,places:&Places)->Result<(),String>{
        self.options=places.update_options()?;
        let now=chrono::Utc::now().timestamp();
        if self.options["auto"]==true && now-self.options["last"].as_i64().unwrap()>=86400 {
            self.options["last"]=now.into();
            places.save_update_options(&self.options)?;
            self.check(tx,false)?;
        }
        Ok(())
    }
    pub fn check(&mut self,tx:Sender<Event>,manual:bool)->Result<(),String>{
        if REPOSITORY.is_empty(){return if manual{Err("开发版暂未开放更新".into())}else{Ok(())};}
        if self.transfer.is_some(){return Err("正在取消下载…".into());}
        // A manual click during the startup request should also get its result.
        self.manual|=manual;
        if !self.busy && self.shown.is_none(){self.busy=true;thread::spawn(move||{let _=tx.send(Event::Checked(latest()));});} Ok(())
    }
    pub fn install(&mut self,tx:Sender<Event>){
        if let Some(offer)=self.shown.clone().filter(|v|v.installable() && !self.busy){
            let cancel=Arc::new(AtomicBool::new(false));
            let path=package(&offer.version);
            let stop=cancel.clone();let target=path.clone();self.busy=true;
            let worker=thread::spawn(move||{
                let result=download(&offer,&target,&tx,&stop);
                let _=tx.send(Event::Downloaded(result));
            });
            self.transfer=Some(Transfer{cancel,worker,path});
        }
    }
    pub fn dismiss(&mut self){
        self.shown=None;
        if let Some(task)=&self.transfer{task.cancel.store(true,Ordering::Relaxed);}
    }
    pub fn finish_download(&mut self)->PathBuf{
        self.busy=false;
        let task=self.transfer.take().unwrap();
        let _=task.worker.join();
        task.path
    }
    pub fn close(&mut self){
        self.dismiss();
        if self.transfer.is_some(){discard(&self.finish_download());}
    }
}

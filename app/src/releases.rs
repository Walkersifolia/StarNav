//! GitHub Releases. The build script selects the repository and optional signer.
use crate::{map::{items,string},places::Places,service::{bin,Event}};
use base64::{engine::general_purpose::STANDARD,Engine};
use serde_json::{Value,json};
use std::{ffi::c_void,fs::{self,File},io::Write,os::windows::ffi::OsStrExt,path::{Path,PathBuf},sync::{Arc,atomic::{AtomicBool,Ordering},mpsc::Sender},thread};

const REPOSITORY:&str=match option_env!("STARNAV_RELEASE_REPOSITORY"){Some(repo)=>repo,None=>""};
const PUBLISHER:&str=match option_env!("STARNAV_PUBLISHER_SHA256"){Some(cert)=>cert,None=>""};
const PROJECT_CERT:&str=match option_env!("STARNAV_PROJECT_CERT"){Some(cert)=>cert,None=>""};
const VERSION:&str=env!("CARGO_PKG_VERSION");
const RESOURCE_IDS:&str=match option_env!("STARNAV_RESOURCE_IDS"){Some(ids)=>ids,None=>"{}"};

extern "C" {
    fn release_request(host:*const u16,path:*const u16,head:i32,start:u64,len:u64,context:*mut c_void,sink:extern "C" fn(*mut c_void,*const u8,usize)->i32)->i32;
    fn release_verify(path:*const u16,sha:*const u8,signer:*const u8,cert:*const u8,len:u32)->i32;
    fn wait_for_setup(pid:u32);
}
pub fn current_page()->String {format!("https://github.com/{REPOSITORY}/releases/tag/v{VERSION}")}
pub enum Check { New(Offer), Current(String), Ahead(String) }
#[derive(Clone,Copy)]
struct Slice {start:u64,len:u64}
#[derive(Clone)]
struct Part {index:u32,bytes:Slice}
#[derive(Clone)]
pub struct Offer {
    tag:String,pub version:String,notes:String,has_asset:bool,size:u64,path:String,digest:String,
    installer:Slice,parts:Vec<Part>,summary:String,
}
impl Offer {
    fn installable(&self)->bool{
        let hex=|s:&str|s.len()==64 && s.bytes().all(|b|b.is_ascii_hexdigit());
        !self.notes.is_empty() && self.has_asset && hex(&self.digest) && hex(PUBLISHER)
    }
    pub fn message(&self)->Value {
        json!({"event":"release","title":format!("{VERSION} → {}",self.version),"page":format!("https://github.com/{REPOSITORY}/releases/tag/{}",self.tag),
               "notes":if self.notes.is_empty(){"没有更新说明"}else{&self.notes},"repository":REPOSITORY,"size":self.size,
               "package":self.summary,"install":self.installable()})
    }
}
struct Download<'a>{to:&'a mut dyn Write,progress:Option<(&'a Sender<Event>,&'a AtomicBool,u64,u64)>,received:u64,error:Option<String>}
extern "C" fn write_chunk(ctx:*mut c_void,p:*const u8,n:usize)->i32{
    let d=unsafe{&mut *(ctx as *mut Download<'_>)};
    if let Some((_,cancel,_,_))=d.progress {if cancel.load(Ordering::Relaxed){return 0;}}
    if let Err(e)=d.to.write_all(unsafe{std::slice::from_raw_parts(p,n)}){d.error=Some(e.to_string());return 0;}
    d.received+=n as u64;
    if let Some((tx,_,done,size))=d.progress {let _=tx.send(Event::Progress(format!("下载中  {:.0}%",(done+d.received) as f64*100./size as f64)));}
    1
}
enum Request<'a>{Get,Head,Range(Slice,&'a Sender<Event>,&'a AtomicBool,u64,u64)}
fn request(host:&str,path:&str,to:&mut dyn Write,method:Request<'_>)->Result<(),String>{
    let wide=|s:&str|s.encode_utf16().chain([0]).collect::<Vec<_>>();
    let head=matches!(method,Request::Head);
    let (range,progress)=match method{
        Request::Range(bytes,tx,cancel,done,size)=>(bytes,Some((tx,cancel,done,size))),
        _=>(Slice{start:0,len:0},None),
    };
    let mut d=Download{to,progress,received:0,error:None};
    let code=unsafe{release_request(wide(host).as_ptr(),wide(path).as_ptr(),head as i32,range.start,range.len,(&mut d as *mut Download<'_>).cast(),write_chunk)};
    if let Some(err)=d.error{return Err(err);}
    match code{
        200 if progress.is_some() && d.received!=range.len=>Err("更新下载未完成".into()),
        200=>Ok(()),-1=>Err("无法连接 GitHub".into()),-2=>Err("已取消".into()),
        -3=>Err("当前连接无法分段下载，请从发布页安装".into()),
        404 if d.progress.is_none()=>Err("暂时没有可公开读取的正式版".into()),
        _ if d.progress.is_none()=>Err(format!("检查更新失败（HTTP {code}）")),
        _=>Err(format!("下载失败（HTTP {code}）")),
    }
}
fn metadata(host:&str,path:&str,method:Request<'_>)->Result<String,String>{
    let mut bytes=Vec::new();
    request(host,path,&mut bytes,method)?;
    String::from_utf8(bytes).map_err(|e|e.to_string())
}
fn version(v:&str)->Option<[u32;3]>{v.split('.').map(str::parse).collect::<Result<Vec<_>,_>>().ok()?.try_into().ok()}

// The feed includes prereleases. Only /releases/latest selects the version.
fn feed_notes(tag:&str)->Option<String>{
    let xml=metadata("github.com",&format!("/{REPOSITORY}/releases.atom"),Request::Get).ok()?;
    let feed=roxmltree::Document::parse(&xml).ok()?;
    let page=format!("https://github.com/{REPOSITORY}/releases/tag/{tag}");
    let mut entries=feed.root_element().children().filter(|e|e.has_tag_name("entry") &&
        e.children().any(|l|l.has_tag_name("link") && l.attribute("href")==Some(page.as_str())));
    let entry=entries.next()?;
    if entries.next().is_some(){return None;}
    let content=entry.children().find(|n|n.has_tag_name("content"))?;
    let text=content.text()?.trim();
    if content.attribute("type")!=Some("html"){return Some(text.into());}
    let lines=text.replace("<li>","\n- ").replace("<p>","\n").replace("<br>","\n").replace("<br/>","\n");
    let plain=regex::Regex::new("<[^>]*>").unwrap().replace_all(&lines,"");
    Some(plain.lines().map(str::trim).filter(|s|!s.is_empty()).collect::<Vec<_>>().join("\n")
        .replace("&lt;","<").replace("&gt;",">").replace("&quot;","\"").replace("&#39;","'").replace("&amp;","&"))
}
fn latest()->Result<Check,String>{
    let api=metadata("api.github.com",&format!("/repos/{REPOSITORY}/releases/latest"),Request::Get)
        .ok().and_then(|json|serde_json::from_str::<Value>(&json).ok());
    let tag=if let Some(data)=&api{
        if data["draft"]!=false || data["prerelease"]!=false {return Err("暂时没有正式版".into());}
        string(data,"tag_name").to_owned()
    }else{
        let location=metadata("github.com",&format!("/{REPOSITORY}/releases/latest"),Request::Head)?;
        let path=location.strip_prefix("https://github.com").unwrap_or(&location);
        path.strip_prefix(&format!("/{REPOSITORY}/releases/tag/")).ok_or("无法读取正式版地址")?.to_owned()
    };
    let number=tag.strip_prefix('v').ok_or("无法识别正式版版本号")?;
    let published=version(number).ok_or("无法识别正式版版本号")?;
    let notes=match &api{
        Some(data)=>string(data,"body").trim().to_owned(),
        None=>feed_notes(&tag).unwrap_or_default(),
    };
    match Some(published).cmp(&version(VERSION)){
        std::cmp::Ordering::Equal=>return Ok(Check::Current(notes)),
        std::cmp::Ordering::Less=>return Ok(Check::Ahead(number.into())),
        std::cmp::Ordering::Greater=>{}
    }
    // The tag holds the byte index for the single installer attached to this release.
    let name=format!("StarNav-{number}-Setup.exe");
    let path=format!("/{REPOSITORY}/releases/download/{tag}/{name}");
    let has_asset=match &api{
        Some(data)=>items(data,"assets").iter().any(|a|a["name"]==name && a["state"]=="uploaded"
            && a["browser_download_url"]==format!("https://github.com{path}") && a["id"].as_u64().is_some_and(|id|id!=0)),
        None=>metadata("github.com",&path,Request::Head)?.starts_with("https://release-assets.githubusercontent.com/"),
    };
    let mut index=Vec::new();
    request("raw.githubusercontent.com",&format!("/{REPOSITORY}/refs/tags/{tag}/app/update.json"),&mut index,Request::Get)?;
    let catalogue:Value=serde_json::from_slice(&index).map_err(|e|e.to_string())?;
    let installed:Value=serde_json::from_str(RESOURCE_IDS).map_err(|e|e.to_string())?;
    let field=|v:&Value,k:&str|v[k].as_u64().ok_or("无法读取更新目录");
    let payload=field(&catalogue,"payload")?;
    let installer=Slice{start:field(&catalogue,"offset")?,len:field(&catalogue,"length")?};
    let mut size=installer.len;
    let mut parts=Vec::new();
    let (mut maps,mut model,mut libraries)=(0,false,false);
    for (i,file) in items(&catalogue,"files").iter().enumerate(){
        let relative=string(file,"name");
        if installed[relative]==file["id"] {continue;}
        if relative.starts_with("data/"){maps+=1;}
        else if relative.starts_with("ocr/"){model=true;}
        else if relative.ends_with(".dll"){libraries=true;}
        let bytes=Slice{start:payload+field(file,"offset")?,len:field(file,"packed")?};
        parts.push(Part{index:i as u32,bytes});
        size+=bytes.len;
    }
    let mut summary=String::from("程序");
    if maps>0{summary.push_str(&format!("、{maps} 项地图数据"));}
    if model{summary.push_str("、定位组件");}
    if libraries{summary.push_str("、运行库");}
    Ok(Check::New(Offer{version:number.into(),tag,notes,has_asset,size,path,
        digest:string(&catalogue,"digest").into(),installer,parts,summary}))
}
fn package(version:&str)->PathBuf {bin().join("updates").join(format!("StarNav-{version}.exe"))}

pub fn discard(path:&Path){
    let _=fs::remove_file(path);
    let _=fs::remove_file(path.with_extension("parts"));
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
    request("github.com",&offer.path,&mut file,Request::Range(offer.installer,tx,cancel,0,offer.size))?;
    drop(file);
    if cancel.load(Ordering::Relaxed){return Err("已取消".into());}
    let name:Vec<_>=path.as_os_str().encode_wide().chain([0]).collect();
    let cert=STANDARD.decode(PROJECT_CERT).map_err(|e|e.to_string())?;
    if unsafe{release_verify(name.as_ptr(),offer.digest.to_ascii_lowercase().as_ptr(),
        PUBLISHER.to_ascii_lowercase().as_ptr(),cert.as_ptr(),cert.len() as u32)}==0{
        return Err("安装包或签名不匹配，未安装".into());
    }
    let mut data=File::create(path.with_extension("parts")).map_err(|e|e.to_string())?;
    let mut done=offer.installer.len;
    for part in &offer.parts{
        if cancel.load(Ordering::Relaxed){return Err("已取消".into());}
        data.write_all(&part.index.to_le_bytes()).map_err(|e|e.to_string())?;
        request("github.com",&offer.path,&mut data,Request::Range(part.bytes,tx,cancel,done,offer.size))?;
        done+=part.bytes.len;
    }
    let _=tx.send(Event::Progress("正在准备安装…".into()));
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

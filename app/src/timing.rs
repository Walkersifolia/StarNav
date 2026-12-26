//! Process-local UTC anchor. All ticks, including the C# frame stamps, are on Windows QPC.
use crate::navigation::{Point,Site};
use chrono::{DateTime,Local,SecondsFormat};
use std::{net::UdpSocket,sync::{mpsc,LazyLock},thread,time::{Duration,Instant}};
use regex::Regex;

pub const SEC:i64=1_000_000_000;
extern "C" {fn clock_tick()->i64;fn clock_utc()->i64;}
pub fn tick()->i64{unsafe{clock_tick()}}
pub fn wall()->i64{unsafe{clock_utc()}}
const NTP_SOURCES:[&str;4]=["ntp.tencent.com","ntp.ntsc.ac.cn","time.cloudflare.com","time.windows.com"];
const SOURCE_TIMEOUT:Duration=Duration::from_secs(2);
#[derive(Clone, Copy)]
pub struct Sample {pub xyz:[f64;3],pub system:&'static str,pub tick:i64,pub wall:i64,pub kind:&'static str,pub manual:Option<i64>}
pub struct Fix {pub site:Site,pub sample:Sample,pub utc:i64,pub source:&'static str}
pub enum Clock { Waiting, Synced{utc:i64,counter:i64,source:&'static str}, Local(String) }
impl Clock {
    pub fn at(&self,t:i64,w:i64)->(i64,&'static str){match self{
        Self::Synced{utc,counter,source}=>(*utc+(t-*counter),*source),Self::Waiting=>(w,"启动临时预览"),Self::Local(_)=>(w,"本机回退")
    }}
    pub fn resolve(&self,s:Sample,map:&'static crate::bodies::Surface)->Fix{
        let (utc,source)=s.manual.map(|v|(v,"手动补录")).unwrap_or_else(||self.at(s.tick,s.wall));
        let site=Site::new("player","分享时的位置","玩家",Point::locate(map,s.xyz,utc));
        Fix{site,sample:s,utc,source}
    }
    pub fn details(&self,fix:Option<&Fix>)->String{
        let Some(f)=fix else{return match self{
            Self::Waiting=>"等待定位\n时间来源  本机时间（校时中）".into(),
            Self::Synced{source,..}=>format!("等待定位\n时间来源  {source}"),
            Self::Local(e)=>format!("等待定位\n时间来源  本机回退 · {e}"),
        }};
        let date=DateTime::from_timestamp_nanos(f.utc);
        let source=if f.source=="启动临时预览"{"本机时间（启动临时预览）"}else{f.source};
        let mut s=format!("{}\n{} · {} · 基准高度 {:.0} m\n采样 UTC  {}\n当地时间  {}\n时间来源  {source}",f.site.p.map.body.path(),f.sample.kind,f.site.p.coords(),f.site.p.alt.unwrap(),
            date.to_rfc3339_opts(SecondsFormat::Millis,true),date.with_timezone(&Local).to_rfc3339_opts(SecondsFormat::Millis,false));
        if f.site.p.map.body.id=="fuego"{s+="\nFuego：按 StarMap 固定相位估算，经度未经实飞确认";}
        if f.sample.manual.is_none(){
            s+=&format!("\n本机 UTC  {}",DateTime::from_timestamp_nanos(f.sample.wall).to_rfc3339_opts(SecondsFormat::Millis,true));
            if NTP_SOURCES.contains(&f.source) {s+=&format!("\n校时差值 {:+.3} ms",(f.utc-f.sample.wall) as f64/1e6);}
            else{s+="\n校时差值未知";}
        }
        s
    }
}
fn ntp_ns(buf:&[u8],now:i64)->i64 {
    const OFFSET:i64=2208988800;
    let s=u32::from_be_bytes(buf[..4].try_into().unwrap()) as i64;
    let part=u32::from_be_bytes(buf[4..8].try_into().unwrap()) as i64;
    let era=(now/SEC+OFFSET-s+(1i64<<31))>>32;
    (s+(era<<32)-OFFSET)*SEC+((part*SEC)>>32)
}
pub fn sync()->Result<Clock,String>{
    let mut last_error=String::new();
    for source in NTP_SOURCES {
        // UDP connect resolves the host synchronously; bound the whole attempt, including DNS.
        let deadline=Instant::now()+SOURCE_TIMEOUT;
        let (tx,rx)=mpsc::channel();
        thread::spawn(move||{let _=tx.send(sync_from(source,deadline));});
        last_error=match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())){
            Ok(Ok(clock))=>return Ok(clock),
            Ok(Err(e))=>e,
            Err(_)=>"校时超时".into(),
        };
    }
    Err(format!("所有时源均失败，最后一次：{last_error}"))
}
fn sync_from(source:&'static str,deadline:Instant)->Result<Clock,String>{
    let sock=UdpSocket::bind("0.0.0.0:0").map_err(|e|e.to_string())?;
    sock.connect((source,123)).map_err(|e|e.to_string())?;
    let remaining=||deadline.checked_duration_since(Instant::now()).filter(|d|!d.is_zero()).ok_or("校时超时");
    sock.set_write_timeout(Some(remaining()?)).map_err(|e|e.to_string())?;
    let mut request=[0u8;48];request[0]=0x23;
    request[40..].copy_from_slice(&tick().to_be_bytes());
    if Instant::now()>=deadline{return Err("校时超时".into());}
    let start=tick();sock.send(&request).map_err(|e|e.to_string())?;
    sock.set_read_timeout(Some(remaining()?)).map_err(|e|e.to_string())?;
    let mut reply=[0u8;512];let n=sock.recv(&mut reply).map_err(|e|e.to_string())?;let end=tick();
    if Instant::now()>deadline{return Err("校时超时".into());}
    if n<48 || reply[0]&7!=4 || reply[0]>>6==3 || !matches!((reply[0]>>3)&7,3|4) || !(1..=15).contains(&reply[1]) ||
        reply[24..32]!=request[40..] || reply[32..40]==[0;8] || reply[40..48]==[0;8]{return Err("授时应答无效".to_owned());}
    let now=wall();let got=ntp_ns(&reply[32..40],now);let sent=ntp_ns(&reply[40..48],now);
    let rtt=end-start-(sent-got);if sent<got || rtt < -1_000_000 {return Err("校时失败".to_owned());}
    Ok(Clock::Synced{utc:sent+rtt.max(0)/2,counter:end,source})
}
pub fn parse(s:&str)->Option<[f64;3]>{
    static COORD:LazyLock<Regex>=LazyLock::new(||{
        let v=r"([+-]?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[Ee][+-]?[0-9]{1,3})?)";
        Regex::new(&format!(r"(?i-u)^Coordinates:[ \t]*x:[ \t]*{v}[ \t]+y:[ \t]*{v}[ \t]+z:[ \t]*{v}$")).unwrap()
    });
    let cap=COORD.captures(s.trim())?;
    let xyz:[f64;3]=[cap[1].parse().ok()?,cap[2].parse().ok()?,cap[3].parse().ok()?];
    xyz.iter().all(|x|x.is_finite()).then_some(xyz)
}
pub fn manual(line:&str,stamp:&str,clock:&Clock)->Result<Sample,String>{
    let xyz=parse(line).ok_or("请粘贴完整坐标行")?;
    let utc=DateTime::parse_from_rfc3339(stamp.trim()).ok().and_then(|s|s.timestamp_nanos_opt()).ok_or("请填写采样时间，带 Z 或 ±HH:MM")?;
    let (t,w)=(tick(),wall());let age=clock.at(t,w).0-utc;
    if age < -SEC {return Err("采样时间在未来，请检查时区".into());}
    Ok(Sample{xyz,system:"",tick:t-age.max(0),wall:w,kind:"补录",manual:Some(utc)})
}

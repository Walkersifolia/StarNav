//! Pipe adapter for PanelReader. Frame stamps are QPC/100 ns, not OCR finish times.
use std::{io::{BufReader,BufRead,Write},os::windows::{ffi::OsStrExt,process::CommandExt},process::{ChildStdin,Command,Stdio},sync::mpsc::Sender,thread};
use crate::{service::{Event,bin},timing::{Sample,SEC,tick,wall}};
use serde_json::Value;

extern "C" {fn ocr_rows(folder:*const u16)->i32;}

pub fn worker()->i32 {
    let dir=bin().join("ocr");
    let path=dir.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    unsafe {ocr_rows(path.as_ptr())}
}

#[derive(Default)]
pub struct Reader {
    command:Option<ChildStdin>, generation:u64, previous:i64, suspect:bool,
    worker:Option<thread::JoinHandle<()>>,
    pub status:String, model:String, pub details:Option<Value>,
}
impl Reader {
    pub fn running(&self)->bool{self.command.is_some()}
    pub fn current(&self,generation:u64)->bool{self.running() && generation==self.generation}
    pub fn start(&mut self,tx:Sender<Event>)->Result<(),String>{
        if self.running(){return Ok(())}
        let folder=bin().join("capture");
        let mut child=Command::new(folder.join("PanelReader.exe"))
            .arg(std::env::current_exe().map_err(|e|e.to_string())?).current_dir(&folder)
            .env("TEMP",&folder).env("TMP",&folder).creation_flags(0x08000000)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
            .spawn().map_err(|e|format!("无法启动连续定位：{e}"))?;
        let mut commands=child.stdin.take().unwrap();
        commands.write_all(b"starnav-opt-in\n").map_err(|e|e.to_string())?;
        self.command=Some(commands);self.generation+=1;
        self.suspect=false;self.model.clear();self.status="正在开启定位".into();
        let generation=self.generation;
        let out=child.stdout.take().unwrap();
        self.worker=Some(thread::spawn(move||{
            for line in BufReader::new(out).lines(){
                match line {
                    Ok(line)=>if tx.send(Event::Frame(generation,line)).is_err(){break},
                    Err(e)=>{let _=tx.send(Event::Frame(generation,format!("MODEL_ERROR {e}")));break;}
                }
            }
            let result=child.wait().map(|s|s.success()).unwrap_or(false);
            let _=tx.send(Event::Stopped(generation,result));
        }));
        Ok(())
    }
    pub fn inspect(&mut self,enabled:bool)->Result<(),String>{
        if !enabled {self.details=None;}
        if let Some(input)=&mut self.command{
            input.write_all(if enabled{b"DETAIL ON\n"}else{b"DETAIL OFF\n"}).map_err(|e|e.to_string())?;
        }
        Ok(())
    }
    pub fn stop(&mut self){self.command=None;self.details=None;self.model.clear();self.status.clear();}
    pub fn finish_for_update(&mut self){
        // PanelReader closes the OCR process (also StarNav.exe) before it exits.
        self.stop();
        if let Some(worker)=self.worker.take(){let _=worker.join();}
    }
    pub fn summary(&self)->String{
        let mut s=self.model.clone();
        if let Some(d)=&self.details{
            for t in crate::map::items(d,"text").iter().filter_map(|v|v.as_str()){
                s.push('\n');s.push_str(t);
            }
        }
        s
    }
    pub fn frame(&mut self,line:&str,inspect:bool)->Result<(Option<Sample>,bool),String>{
        if let Some(json)=line.strip_prefix("DETAIL "){
            if inspect {self.details=Some(serde_json::from_str(json).map_err(|e|e.to_string())?);}
        }else if let Some(model)=line.strip_prefix("MODEL "){
            self.model=format!("PP-OCRv6 Medium · {model}");self.status="等待游戏画面".into();
        }else if let Some(err)=line.strip_prefix("MODEL_ERROR "){
            return Err(format!("无法使用定位模型：{err}"));
        }else if line=="NO_GAME"{return Err("请先打开星际公民".into());}
        else if line=="CLIENT_RECT"{return Err("无法获取游戏窗口大小".into());}
        else if line=="SIZE"{return Err("游戏窗口太小，请放大后再开启定位".into());}
        else if line=="AWAY"{self.status="游戏在后台，暂停定位".into();}
        else if line=="READY"{self.status="等待坐标".into();}
        else {
            let mut parts=line.split_ascii_whitespace();
            let recognition=parts.next().and_then(|s|s.parse::<i64>().ok()).ok_or("识别耗时缺失")?*100;
            let stamp=parts.next().and_then(|s|s.parse::<i64>().ok()).ok_or("采样时间缺失")?*100;
            let age=tick()-stamp;
            if age<0 || age-recognition>SEC/4 || stamp<=self.previous{return Ok((None,false));}
            self.previous=stamp;
            let state=parts.next().unwrap_or("");
            if state=="XYZ" {
                let mut xyz=[0.;3];
                for v in &mut xyz { *v=parts.next().and_then(|n|n.parse::<f64>().ok()).filter(|n|n.is_finite()).ok_or("坐标未读全")?; }
                self.suspect=false;self.status="已定位".into();
                let system=parts.next().map_or("",crate::bodies::named_zone);
                return Ok((Some(Sample{xyz,system,tick:stamp,wall:wall()-age,kind:"连续定位",manual:None}),false));
            }
            self.status=match state {
                "CONFLICT"=>"两行坐标不同", "BLACK"=>"画面全黑", "LAYOUT"=>"没找到坐标行",
                "REGION"|"NO_DC"|"ORIGIN"|"DENIED"=>{self.details=None;"无法读取游戏画面"},
                "WIDTH"|"SOLAR"|"ROOT"|"PRECISION"|"REJECT"=>"坐标未读全",_=>"等待坐标",
            }.into();
            if state=="CONFLICT" && !self.suspect {self.suspect=true;return Ok((None,true));}
        }
        Ok((None,false))
    }
}

//! Local surface catalogue, bookmarks and the existing SC1 wire format.
use crate::navigation::{Site,Point};
use crate::map::{string,items};
use crate::bodies::{self, BODIES, NAMES, STARMAP, SURFACES};
use crate::search::{Keys, Query, REGIONS};
use serde_json::{Value,json};
use std::{collections::{BTreeMap,HashMap},ffi::{c_char,c_void,CStr,CString},os::windows::ffi::OsStrExt,path::{Path,PathBuf},fs};

pub struct Entry {pub site:Site, keys:Keys, detail:String}
pub struct Places {
    pub sites:Vec<Site>, index:Vec<Entry>, marks:Vec<Entry>, file:PathBuf,
    pub pending:Vec<(String,Site)>,pub context:Option<Site>,
}
fn text(p:*const c_char)->String {unsafe{CStr::from_ptr(p)}.to_string_lossy().into_owned()}
fn cs(v:&str)->CString{CString::new(v).unwrap()}
fn personal_file(root:&Path)->Result<PathBuf,String>{
    const DB:&str="personal/bookmarks.sqlite3";
    let file=PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("找不到当前用户的应用数据目录")?).join("StarNav").join(DB);
    let old=root.join(DB);
    if old.is_file() && !file.exists(){
        fs::create_dir_all(file.parent().unwrap()).map_err(|e|e.to_string())?;
        // A game tool is often installed on a different drive from the Windows profile.
        extern "system" {fn MoveFileExW(from:*const u16,to:*const u16,flags:u32)->i32;}
        const MOVEFILE_COPY_ALLOWED:u32=2;
        let wide=|p:&Path|p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        if unsafe{MoveFileExW(wide(&old).as_ptr(),wide(&file).as_ptr(),MOVEFILE_COPY_ALLOWED)}==0{
            return Err(std::io::Error::last_os_error().to_string());
        }
        let _=fs::remove_dir(old.parent().unwrap());
    }
    Ok(file)
}
type Row=extern "C" fn(*mut c_void,*const c_char,*const c_char,i32,f64,f64,i32,f64,*const c_char,*const c_char,*const c_char);
extern "C" {
    fn read_update_options(path:*const c_char,data:*mut *const c_char)->*const c_char;
    fn write_update_options(path:*const c_char,data:*const c_char)->*const c_char;
    fn get_marks(path:*const c_char,ctx:*mut c_void,row:Row)->*const c_char;
    fn edit_mark(path:*const c_char,id:*const c_char,name:*const c_char)->*const c_char;
    fn add_mark(path:*const c_char,name:*const c_char,icon:i32,lat7:i32,lon7:i32,lat:f64,lon:f64,known:i32,alt:f64,note:*const c_char,cat:*const c_char,origin:*const c_char,body:*const c_char,added:*mut i32)->*const c_char;
}
extern "C" fn record(ctx:*mut c_void,id:*const c_char,name:*const c_char,icon:i32,lat:f64,lon:f64,known:i32,alt:f64,category:*const c_char,note:*const c_char,body:*const c_char){
    let marks=unsafe{&mut *(ctx as *mut Vec<Entry>)};
    let Some(map)=bodies::surface(&text(body)) else{return};
    let mut s=Site::new(&text(id),&text(name),"个人",Point{map,lat,lon,alt:(known!=0).then_some(alt)});
    s.icon=icon as u8;
    let cat=text(category);let note=text(note);
    let detail=match (cat.is_empty(),note.is_empty()) {
        (true,true)=>s.p.coords(), (true,false)=>note.clone(),
        (false,true)=>cat.clone(), (false,false)=>format!("{cat} · {note}"),
    };
    let mut keys=Keys::default();
    keys.name(&s.title);keys.alias(&cat);keys.alias(&note);
    marks.push(Entry{keys,site:s,detail:format!("{} · {detail}",map.body.path())});
}
impl Places {
    pub fn open(root:PathBuf)->Result<Self,String>{
        let data=fs::read(root.join("data/nyx1.json")).map_err(|e|e.to_string())?;
        let doc:Value=serde_json::from_slice(data.strip_prefix(&[239,187,191]).unwrap_or(&data)).map_err(|e|e.to_string())?;
        let names:Value=serde_json::from_str(include_str!("../data/nyx1-names.json")).map_err(|e|e.to_string())?;
        let local=doc["locations"].as_array().ok_or("找不到地点目录")?;
        let nyx:HashMap<_,_>=local.iter().map(|v|(string(v,"id"),v)).collect();
        let mut index=vec![];
        for map in SURFACES.iter(){
            let rows=items(&STARMAP["bodies"][map.body.id],"locations");
            let path=map.body.path();
            let mut remaining=if map.body.id=="nyx1" {nyx.clone()} else {HashMap::new()};
            let mut add=|r:&Value, meta:&Value|{
                let id=string(r,"id");let code=string(r,"entity_id");
                let dict=if names["names"][id].is_string(){&names}else{&*NAMES};
                let entry=&dict["entries"][id];
                let en=entry["en"].as_str().unwrap_or_else(||string(r,"en"));
                let zh=dict["names"][id].as_str().or_else(||r["zh"].as_str()).unwrap_or_else(||string(meta,"zh"));
                let kind=meta["kind"].as_str().unwrap_or_else(||string(r,"kind"));
                let title=if meta["has_name"]==false || en.is_empty() {format!("{kind} · {code}")}
                    else if zh.is_empty() || en==zh {en.into()}else{format!("{zh} / {en}")};
                let xyz=std::array::from_fn(|i|r["xyz_m"][i].as_f64().unwrap());
                let mut site=Site::new(id,&title,kind,Point::local(map,xyz));
                site.qt=r["qt"].as_bool();
                let mut keys=Keys::default();
                keys.name(en);keys.name(zh);keys.name(code);keys.tag(id);
                keys.features(&title,kind,site.access());
                if let Some(n)=entry["number"].as_u64().or_else(||meta["number"].as_u64()).filter(|v|*v>0){
                    keys.name(&n.to_string());keys.name(&format!("{n:02}"));keys.name(&format!("hub{n:02}"));
                }
                for seg in items(entry,"segments"){keys.alias(string(seg,"en"));keys.alias(string(seg,"zh"));}
                for src in [entry,r,meta]{
                    for alias in items(src,"aliases"){keys.alias(alias.as_str().unwrap());}
                }
                keys.tag(string(r,"guid"));keys.alias(string(r,"en"));keys.alias(string(meta,"zh"));
                keys.alias(string(meta,"template"));keys.alias(string(meta,"sector_zh"));
                let detail=format!("{path} › {kind} · {} · #{code}",site.access());
                index.push(Entry{site,keys,detail});
            };
            for r in rows{
                let meta=remaining.remove(string(r,"id")).unwrap_or(r);
                add(r,meta);
            }
            if !remaining.is_empty(){
                for r in local.iter().filter(|r|remaining.contains_key(string(r,"id"))){add(r,r);}
            }
        }
        let sites=index.iter().map(|e|e.site.clone()).collect();
        Ok(Self{sites,index,marks:vec![],file:personal_file(&root)?,pending:vec![],context:None})
    }
    pub fn catalogue(&self)->Value{
        let mut counts=BTreeMap::new();for s in &self.sites{*counts.entry(&s.kind).or_insert(0)+=1;}
        json!({"event":"sites","kinds":counts,"items":self.sites.iter().map(Site::display).collect::<Vec<_>>()})
    }
    pub fn lookup(&self,id:&str)->Option<Site>{self.marks.iter().chain(&self.index).find(|e|e.site.id==id).map(|e|e.site.clone())}
    pub fn search(&self,a:&Value)->Value {
        let q=Query::new(string(a,"q"));let kind=string(a,"kind");let access=string(a,"access");let scope=string(a,"scope");
        let mut hits=vec![];let current=string(a,"body");
        let mut add=|rank:crate::search::Match,other:bool,mut row:Value|{
            row["matches"]=rank.highlights.into();
            hits.push(((rank.approximate,!rank.complete,rank.cost,other),row));
        };
        if scope=="search" && !q.empty() {
            for (b,keys) in REGIONS.iter(){
                if let Some(rank)=q.rank(keys,b,false){
                    add(rank,false,json!({"id":b.id,"name":b.label(),"detail":format!("{} · {}",b.path(),b.info())}));
                }
            }
        }
        if scope!="search" || !q.empty(){
            for e in self.marks.iter().filter(|_|scope!="sites").chain(self.index.iter().filter(|_|scope!="marks")){
                let s=&e.site;
                if scope=="sites" && ((!kind.is_empty() && kind!=s.kind) || (!access.is_empty() && access!=s.access())){continue;}
                let Some(rank)=q.rank(&e.keys,s.p.map.body,scope!="search") else{continue};
                add(rank,s.p.map.body.id!=current,json!({"id":s.id,"body":s.p.map.body.id,"kind":s.kind,"qt":s.qt,"icon":s.icon,"name":s.title,"detail":e.detail}));
            }
            if scope!="marks" && !q.empty() && kind.is_empty() && access.is_empty(){
                for b in BODIES {
                    for row in items(&STARMAP["bodies"][b.id],"records"){
                        let en=string(row,"en");let id=string(row,"id");
                        let zh=NAMES["names"][id].as_str().unwrap_or("");
                        let mut keys=Keys::default();
                        keys.name(en);keys.name(zh);keys.name(string(row,"entity_id"));keys.alias(string(row,"kind"));
                        for alias in items(row,"aliases"){keys.alias(alias.as_str().unwrap());}
                        let Some(rank)=q.rank(&keys,b,scope=="sites") else{continue};
                        let name=if zh.is_empty() || zh==en {en.to_owned()}else{format!("{zh} / {en}")};
                        add(rank,b.id!=current,json!({"id":format!("info:{}",b.id),"name":name,"kind":"资料",
                            "detail":format!("{} › {} · 仅可查",b.path(),string(row,"kind"))}));
                    }
                }
            }
        }
        hits.sort_by_key(|h|h.0);
        let direct=hits.partition_point(|((approx,..),_)|*approx==0);
        let exact=hits.first().is_some_and(|((_,partial,..),_)|!*partial);
        let suggestion=hits.first().filter(|_|direct==0).map(|(_,r)|string(r,"matches"))
            .filter(|key|!key.contains(' ') && hits.iter().all(|(_,r)|string(r,"matches")==*key))
            .map(str::to_ascii_uppercase);
        json!({"event":"found","direct":direct,"suggestion":suggestion,"fold":exact || direct>=4,
            "items":hits.into_iter().map(|h|h.1).collect::<Vec<_>>()})
    }
    pub fn update_options(&self)->Result<Value,String>{
        let mut data=std::ptr::null();
        if self.file.exists(){
            let err=unsafe{read_update_options(cs(&self.file.to_string_lossy()).as_ptr(),&mut data)};
            if !err.is_null(){return Err(text(err));}
        }
        if data.is_null(){return Ok(json!({"auto":false,"last":0,"skip":""}));}
        serde_json::from_str(&text(data)).map_err(|e|e.to_string())
    }
    pub fn save_update_options(&self,options:&Value)->Result<(),String>{
        fs::create_dir_all(self.file.parent().unwrap()).map_err(|e|e.to_string())?;
        let err=unsafe{write_update_options(cs(&self.file.to_string_lossy()).as_ptr(),cs(&options.to_string()).as_ptr())};
        if !err.is_null(){return Err(text(err));}
        Ok(())
    }
    pub fn load(&mut self)->Result<Value,String>{
        if self.file.exists(){
            let mut rows=Vec::<Entry>::new();
            let err=unsafe{get_marks(cs(&self.file.to_string_lossy()).as_ptr(),(&mut rows as *mut Vec<Entry>).cast(),record)};
            if !err.is_null(){return Err(text(err));}
            self.marks=rows;
        }
        Ok(json!({"event":"marks","items":self.marks.iter().map(|e|e.site.display()).collect::<Vec<_>>()}))
    }
    pub fn edit_mark(&self,id:&str,name:Option<&str>)->Result<(),String>{
        let name=name.map(mark_name).transpose()?;
        let err=unsafe{edit_mark(cs(&self.file.to_string_lossy()).as_ptr(),cs(id).as_ptr(),
            name.as_ref().map_or(std::ptr::null(),|s|s.as_ptr()))};
        if !err.is_null(){return Err(text(err));}Ok(())
    }
    pub fn save(&self,site:&Site,title:&str,icon:u8,note:&str,category:&str)->Result<bool,String>{
        let title=mark_name(title)?;
        fs::create_dir_all(self.file.parent().unwrap()).map_err(|e|e.to_string())?;
        // A free map point has no height. A player bookmark keeps the sampled one.
        let mut added=0;let (lat,lon)=key(site);let alt=site.p.alt;
        let err=unsafe{add_mark(cs(&self.file.to_string_lossy()).as_ptr(),title.as_ptr(),icon.into(),lat,lon,site.p.lat,site.p.lon,alt.is_some() as i32,alt.unwrap_or(0.),cs(note).as_ptr(),cs(category).as_ptr(),cs(&site.id).as_ptr(),cs(site.p.map.body.id).as_ptr(),&mut added)};
        if !err.is_null(){return Err(text(err));}Ok(added!=0)
    }
    pub fn inbox(&self,fresh:bool)->Value{
        let rows:Vec<_>=self.pending.iter().map(|(_,s)|json!({"name":s.title,"icon":s.icon,"detail":s.p.map.body.path(),
            "saved":self.marks.iter().any(|e|e.site.p.map.body.id==s.p.map.body.id && key(&e.site)==key(s))})).collect();
        json!({"event":"inbox","fresh":fresh,"items":rows})
    }
}

const SCALE:f64=1e7;
const ALPHABET:&[u8;32]=b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
fn key(s:&Site)->(i32,i32){
    let lat=(s.p.lat.to_degrees()*SCALE).round_ties_even() as i32;
    let mut lon=(s.p.lon.to_degrees()*SCALE).round_ties_even() as i32;
    if lon==1_800_000_000{lon=-lon;}if lat.abs()==900_000_000{lon=0;}(lat,lon)
}
fn valid_name(t:&str)->bool{!t.is_empty() && t==t.trim() && t.len()<=160 && t.chars().count()<=72 && !t.chars().any(char::is_control)}
fn mark_name(title:&str)->Result<CString,String>{
    let title=title.trim();
    if !valid_name(title){return Err("请填写地点名称，最多 72 个字符、160 字节".into());}
    Ok(cs(title))
}
fn crc(data:&[u8])->u16 {
    let mut r=0xffff;for &byte in data{r^=(byte as u16)<<8; for _ in 0..8 {r=if r&0x8000!=0{(r<<1)^0x1021}else{r<<1};}}r
}
fn base32(bytes:&[u8])->String{
    let mut out=String::from("SC1-");let mut bits=0u32;let mut n=0;
    for &v in bytes {bits=(bits<<8)|v as u32;n+=8;while n>=5 {n-=5;out.push(ALPHABET[((bits>>n)&31) as usize] as char);}}
    if n!=0 {out.push(ALPHABET[((bits<<(5-n))&31) as usize] as char);}
    for i in (10..out.len()).step_by(6).rev(){out.insert(i,'-');}out
}
pub fn encode(s:&Site)->Result<String,String>{
    if !valid_name(&s.title){return Err("名称太长，无法分享".into());}
    let (lat,lon)=key(s);let alt=s.p.alt.filter(|_|s.kind!="玩家");
    let mut data=s.p.map.body.code.to_be_bytes().to_vec();
    data.extend([1,alt.is_some() as u8,s.icon]);data.extend(lat.to_be_bytes());data.extend(lon.to_be_bytes());
    if let Some(z)=alt {data.extend(((z*1000.).round_ties_even() as i32).to_be_bytes());}
    data.extend(s.title.as_bytes());data.extend(crc(&data).to_be_bytes());Ok(base32(&data))
}
pub fn decode(code:&str)->Option<Site>{
    if !(31..=360).contains(&code.len()){return None;}
    let mut data=vec![];let mut bits=0u32;let mut n=0;
    for b in code.strip_prefix("SC1-")?.bytes().filter(|b|*b!=b'-') {
        bits=(bits<<5)|ALPHABET.iter().position(|v|*v==b)? as u32;n+=5;
        if n>=8 {n-=8;data.push((bits>>n) as u8);}
    }
    if data.len()<16 || data[2]!=1 || data[3]>1 || base32(&data)!=code{return None;}
    let code=u16::from_be_bytes([data[0],data[1]]);
    let map=SURFACES.iter().find(|m|m.body.code==code)?;
    let end=data.len()-2;if crc(&data[..end]).to_be_bytes()!=data[end..]{return None;}
    let get=|i:usize|Some(i32::from_be_bytes(data.get(i..i+4)?.try_into().ok()?) as f64);
    let lat=get(5)?/SCALE;let lon=get(9)?/SCALE;
    if lat.abs()>90. || !(-180.0..180.).contains(&lon){return None;}
    let alt=if data[3]==1{Some(get(13)?/1000.)}else{None};if alt.is_some_and(|z|z.abs()>10_000.){return None;}
    let title=std::str::from_utf8(data.get(13+data[3] as usize*4..end)?).ok()?;if !valid_name(title){return None;}
    let mut s=Site::new("beacon",title,"个人",Point{map,lat:lat.to_radians(),lon:lon.to_radians(),alt});
    if (1..=5).contains(&data[4]){s.icon=data[4];}Some(s)
}

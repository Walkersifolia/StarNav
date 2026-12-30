//! 地名检索。每个地点只取一次最佳匹配，原文和跳转 ID 始终来自目录。
use crate::bodies::{self, Body, BODIES};
use pinyin::ToPinyin;
use std::sync::LazyLock;

fn fold(s:&str)->String {
    s.chars().flat_map(lower).collect()
}
fn lower(c:char)->std::char::ToLowercase {
    let ascii=if ('！'..='～').contains(&c){char::from_u32(c as u32-0xfee0).unwrap()}else{c};
    ascii.to_lowercase()
}
fn script(c:char)->u8 {
    if c.is_ascii_digit(){1}
    else if matches!(c,'㐀'..='鿿'|'豈'..='﫿'){2}
    else if c.is_alphanumeric(){3}else{0}
}
fn words(s:&str)->Vec<&str>{
    let (mut start,mut last)=(0,0);
    let mut out=vec![];
    for (i,c) in s.char_indices(){
        let next=script(c);
        if next!=last {
            if last!=0 {out.push(&s[start..i]);}
            start=i;last=next;
        }
    }
    if last!=0 {out.push(&s[start..]);}
    out
}

// Slint 1.13 的 Text 只能用一种颜色。按可见行的实际宽度断行，仍用原生文本绘制各段。
pub fn name_lines(title:&str,matched:&str,width:f32)->slint::ModelRc<crate::NameLine>{
    use crate::{Canvas,NameLine,NameRun,model};
    let mut offsets=vec![];
    let mut compact=String::new();
    for (i,c) in title.char_indices(){
        for ch in lower(c).filter(|&ch|script(ch)!=0){
            compact.push(ch);
            offsets.extend(std::iter::repeat_n((i,i+c.len_utf8()),ch.len_utf8()));
        }
    }
    let mut lit=vec![false;title.len()];
    for key in matched.split_whitespace(){
        for (i,_) in compact.match_indices(key){
            let (a,b)=(offsets[i].0,offsets[i+key.len()-1].1);
            if key.as_bytes()[0].is_ascii_digit() &&
                (title[..a].ends_with(|c:char|c.is_ascii_digit()) || title[b..].starts_with(|c:char|c.is_ascii_digit())) {continue;}
            lit[a..b].fill(true);
        }
    }
    let font=Canvas::new(1,1,1.);
    let breaks:Vec<_>=title.char_indices().map(|(i,c)|i+c.len_utf8()).collect();
    let mut lines=vec![];
    let mut start=0;
    while start<title.len(){
        let ends=&breaks[breaks.partition_point(|&b|b<=start)..];
        let fit=ends.partition_point(|&b|font.width(&title[start..b],14.,true)<=width);
        let mut end=ends[fit.max(1)-1];
        if end<title.len() && title[end..].starts_with(|c:char|c.is_ascii_alphanumeric()){
            if let Some(i)=title[start..end].rfind(char::is_whitespace){if i>0 {end=start+i;}}
        }
        let mut runs=vec![];
        while start<end{
            let hit=lit[start];
            let n=lit[start..end].iter().position(|&v|v!=hit).unwrap_or(end-start);
            runs.push(NameRun{text:title[start..start+n].replace(' ',"\u{a0}").into(),hit});
            start+=n;
        }
        lines.push(NameLine{runs:model(runs)});
        start=title.len()-title[start..].trim_start().len();
    }
    font.finish();
    model(lines)
}

struct Word {
    text:String, class:u8, weight:u32,
    // 字音只用于搜索，命中的音节映射回原来的汉字。
    sounds:Vec<&'static str>,
}
impl Word {
    fn new(text:&str,weight:u32)->Self {
        let class=script(text.chars().next().unwrap());
        let sounds=if class==2 {text.to_pinyin().map(|p|p.map_or("",|s|s.plain())).collect()}else{vec![]};
        Self{text:text.into(),class,weight,sounds}
    }
    fn phonetic(&self,q:&Word)->Option<(u32,&str)>{
        if self.sounds.is_empty() || q.class==2 && q.sounds.len()<2 {return None;}
        let initials=q.class==3 && q.text.len()>=2;
        let mut best=None;
        for i in 0..self.sounds.len(){
            let span=|n:usize|&self.text[i*3..(i+n)*3];
            if q.class==2 {
                if self.sounds[i..].starts_with(&q.sounds) && !q.sounds.contains(&""){
                    return Some((22,span(q.sounds.len())));
                }
            }else if initials {
                let mut remaining=q.text.as_str();
                for (j,&sound) in self.sounds[i..].iter().enumerate(){
                    let Some(rest)=remaining.strip_prefix(sound) else{break};
                    if rest.is_empty(){return Some((8,span(j+1)));}
                    remaining=rest;
                }
                if self.sounds.len()-i>=q.text.len() && self.sounds[i..].iter().zip(q.text.bytes())
                    .all(|(p,c)|p.as_bytes().first()==Some(&c)){
                    best=Some((11,span(q.text.len())));
                }
            }
        }
        best
    }
    fn hit(&self,q:&Word)->Option<(u32,&str)>{
        let s=self.text.as_str();
        if q.text==s {return Some((self.weight,s));}
        if q.class==1 || self.class==1 {return None;}
        if let Some(i)=s.find(&q.text){
            return Some((self.weight+if i==0{2}else{4},&s[i..i+q.text.len()]));
        }
        if let Some((score,part))=self.phonetic(q){return Some((score+self.weight,part));}
        if self.class!=q.class || q.text.bytes().any(|b|b.is_ascii_digit()) {return None;}
        let n=q.text.chars().count();
        let han=q.class==2;
        if n < (if han{2}else{3}) {return None;}
        // 比较词头，不把尚未输入的后半段算成拼错。编号从不参与纠错。
        let mut best=None;
        for size in [n,n+1,n-1] {
            let bytes=if han {size*3}else{size};
            let Some(part)=s.get(..bytes) else{continue};
            if size!=n && !han && n<4 {continue;}
            if let Some(cost)=edit(&q.text,part){
                if n==2 && cost!=0 && size<=n {continue;}
                if n==3 && !han && cost!=0 && (bytes<s.len() || s.as_bytes()[0]!=q.text.as_bytes()[0]){continue;}
                let score=20+cost+self.weight+u32::from(bytes<s.len());
                if best.is_none_or(|(old,_)|score<old){best=Some((score,part));}
            }
        }
        best
    }
}

// 只比较一次编辑：先看相邻换位，再看漏字、多字、错字。
fn edit(a:&str,b:&str)->Option<u32>{
    let (mut a,mut b)=(a.chars(),b.chars());
    loop {
        let (x,y)=(a.next(),b.next());
        if x==y {if x.is_none(){return None;}continue;}
        if let (Some(x),Some(y))=(x,y){
            if a.as_str().starts_with(y) && b.as_str().starts_with(x) &&
                a.clone().skip(1).eq(b.clone().skip(1)){return Some(0);}
            if a.as_str()==b.as_str(){return Some(5);}
        }
        if x.is_some() && a.as_str().chars().eq(y.into_iter().chain(b.clone())) ||
           y.is_some() && b.as_str().chars().eq(x.into_iter().chain(a)) {return Some(3);}
        return None;
    }
}

#[derive(Default)]
pub struct Keys {
    full:Vec<String>, terms:Vec<Word>, tags:Vec<String>,
}
impl Keys {
    pub fn name(&mut self,s:&str){self.add(s,0);}
    pub fn alias(&mut self,s:&str){self.add(s,2);}
    pub fn tag(&mut self,s:&str){if !s.is_empty(){self.tags.push(words(&fold(s)).concat());}}
    pub fn features(&mut self,name:&str,kind:&str,access:&str){
        self.alias(kind);
        for t in access.split(" · "){self.tag(t);}
        let title=format!("{name} {kind}");
        for (labels,english) in [
            (&["采矿","开采","矿场","矿井"][..],"mining"),
            (&["地堡","地下掩体"][..],"bunker"),
        ] {
            if labels.iter().any(|s|title.contains(s)) || title.to_ascii_lowercase().split_whitespace().any(|s|s==english){
                for label in labels {self.tag(label);}
                self.tag(english);
            }
        }
    }
    fn add(&mut self,s:&str,weight:u32){
        let lower=fold(s);
        let parts=words(&lower);
        let whole=parts.concat();
        if whole.is_empty() || self.full.contains(&whole){return;}
        if weight==0 {
            // 代号及其数字后缀也可以独立完整命中。
            for group in lower.split_whitespace(){
                let designator=words(group).concat();
                if designator.starts_with(|c:char|c.is_ascii_alphabetic()) && designator.bytes().any(|c|c.is_ascii_digit()){
                    self.full.push(designator);
                }
            }
        }
        self.full.push(whole);
        let mut han=String::new();
        for part in parts {
            if part.starts_with(|c|script(c)==2){han.push_str(part);}
            if !self.terms.iter().any(|w|w.text==part){self.terms.push(Word::new(part,weight));}
        }
        if !han.is_empty() && !self.terms.iter().any(|w|w.text==han){self.terms.push(Word::new(&han,weight));}
    }
    fn hit(&self,q:&Word)->Option<(u32,&str)>{
        let mut best=None;
        for w in &self.terms {
            if let Some(hit)=w.hit(q){
                if hit.0==0{return Some(hit);}
                if best.is_none_or(|(old,_)|hit.0<old){best=Some(hit);}
            }
        }
        if let Some(s)=self.tags.iter().find(|s|**s==q.text) {
            if best.is_none_or(|(cost,_)|cost>6){return Some((6,s));}
        }
        best
    }
}

pub static REGIONS:LazyLock<Vec<(&Body,Keys)>>=LazyLock::new(||BODIES.iter().map(|b|{
    let mut k=Keys::default();
    for s in b.label().split(" / ").chain(b.title.split(" / ")).chain(b.alias.split('|')).chain([b.id]){k.name(s);}
    (b,k)
}).collect());

struct Term { word:Word, region:Option<&'static Body> }
pub struct Query { full:String, terms:Vec<Term> }
pub struct Match {
    pub approximate:u32, pub cost:u32, pub complete:bool, pub highlights:String,
}
impl Query {
    pub fn new(s:&str)->Self{
        let input=fold(s);
        let mut parts=vec![];
        for part in words(&input){
            if !part.starts_with(|c|script(c)==2) {parts.push(part);continue;}
            let mut tail=part;
            while !tail.is_empty(){
                let boundary=REGIONS.iter().flat_map(|(_,k)|&k.full)
                    .filter(|k|k.starts_with(|c|script(c)==2))
                    .filter_map(|k|tail.find(k).map(|i|(i,k.len())))
                    .min_by_key(|&(i,len)|(i,std::cmp::Reverse(len)));
                let Some((i,len))=boundary else{parts.push(tail);break};
                if i>0 {parts.push(&tail[..i]);}
                parts.push(&tail[i..i+len]);
                tail=&tail[i+len..];
            }
        }
        let full=parts.concat();
        // 带编号的天体名优先作为一个整体，例如 Pyro 5a，而非 Pyro + 5 + a。
        let mut terms=vec![];
        let mut rest=parts.as_slice();
        while !rest.is_empty(){
            let mut chosen=None;
            let mut key=String::new();
            for (i,&part) in rest.iter().enumerate(){
                key.push_str(part);
                if let Some(&(body,_))=REGIONS.iter().find(|(_,k)|k.full.contains(&key)){
                    chosen=Some((i+1,body));
                }
                if !REGIONS.iter().any(|(_,k)|k.full.iter().any(|s|s.starts_with(&key))){break;}
            }
            let n=chosen.map_or(1,|(n,_)|n);
            terms.push(Term{word:Word::new(&rest[..n].concat(),0),region:chosen.map(|(_,b)|b)});
            rest=&rest[n..];
        }
        Self{full,terms}
    }
    pub fn empty(&self)->bool{self.terms.is_empty()}
    pub fn rank(&self,keys:&Keys,body:&Body,scoped:bool)->Option<Match>{
        let complete=!self.empty() && keys.full.contains(&self.full);
        let mut rank=Match{approximate:0,cost:0,complete,highlights:String::new()};
        if self.empty(){return Some(rank);}
        if complete || keys.tags.contains(&self.full) {
            rank.highlights=self.terms.iter().map(|t|t.word.text.as_str()).collect::<Vec<_>>().join(" ");
            if !complete {rank.cost=6;}
            return Some(rank);
        }
        if self.terms.len()==1 && keys.full.iter().any(|s|s.starts_with(&self.full)) && self.terms[0].word.class!=1 {
            rank.cost=2;
            rank.highlights=self.full.clone();
            return Some(rank);
        }
        for term in &self.terms {
            let word=&term.word;
            if let Some(area)=term.region.filter(|_|scoped || self.terms.len()>1) {
                let mut here=body;
                while here.id!=area.id {
                    here=bodies::find(here.parent)?;
                    rank.cost+=1;
                }
                continue;
            }
            let (cost,hit)=keys.hit(word)?;
            rank.cost+=cost;
            if cost>=20 {rank.approximate+=1;}
            if !rank.highlights.is_empty(){rank.highlights.push(' ');}
            rank.highlights.push_str(hit);
        }
        Some(rank)
    }
}

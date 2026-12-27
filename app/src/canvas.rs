use image::{ColorType, ImageDecoder, ImageReader};
use slint::{Image, Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};
use std::ffi::{c_char,c_void,CString};

pub type XY = [f32;2];
pub type Rect = [f32;4];
type Native = *mut c_void;
extern "C" {
    fn canvas_begin(data:*mut u8,w:i32,h:i32,scale:f32)->Native;
    fn canvas_end(p:Native,data:*mut u8,len:usize);
    fn canvas_measure(p:Native,s:*const c_char,size:f32,bold:i32)->f32;
    fn canvas_label(p:Native,s:*const c_char,x:f32,y:f32,size:f32,ink:u32,bold:i32);
    fn canvas_box(p:Native,x:f32,y:f32,w:f32,h:f32,r:f32,ink:u32);
    fn canvas_disc(p:Native,x:f32,y:f32,r:f32,fill:u32,line:u32,width:f32);
    fn canvas_path(p:Native,xy:*const XY,n:i32,ink:u32,width:f32,dashed:i32);
    fn canvas_reset_clip(p:Native);
    fn canvas_clip_rect(p:Native,x:f32,y:f32,w:f32,h:f32);
}

pub enum Raster {
    Rgb(SharedPixelBuffer<Rgb8Pixel>),
    Rgba(SharedPixelBuffer<Rgba8Pixel>),
}
impl Raster {
    pub fn read(file:&std::path::Path,nyx_palette:bool) -> image::ImageResult<Self> {
        let decoder=ImageReader::open(file)?.into_decoder()?;
        let (width,height)=decoder.dimensions();
        // Decode each opaque 8K sheet straight into Slint's RGB buffer.
        if decoder.color_type()==ColorType::Rgba8 {
            let mut pixels=SharedPixelBuffer::<Rgba8Pixel>::new(width,height);
            decoder.read_image(pixels.make_mut_bytes())?;
            return Ok(Self::Rgba(pixels));
        }
        let mut pixels=SharedPixelBuffer::<Rgb8Pixel>::new(width,height);
        decoder.read_image(pixels.make_mut_bytes())?;
        if nyx_palette {
            for p in pixels.make_mut_bytes().chunks_exact_mut(3) {
                p[0]=p[0].saturating_sub(8).saturating_mul(2);
                p[1]=((p[1] as f32-20.)/0.55).round() as u8;
                p[2]=((p[2] as f32-28.)/0.56).round() as u8;
            }
        }
        Ok(Self::Rgb(pixels))
    }
    pub fn image(self)->Image{
        match self {Self::Rgb(p)=>Image::from_rgb8(p),Self::Rgba(p)=>Image::from_rgba8(p)}
    }
}

// The native graphics object borrows only this buffer, until finish().
pub struct Canvas { handle:Native, data:SharedPixelBuffer<Rgba8Pixel> }
impl Canvas {
    pub fn new(w:u32,h:u32,dpi:f32)->Self {
        let mut data=SharedPixelBuffer::new(w,h);
        let handle=unsafe{canvas_begin(data.make_mut_bytes().as_mut_ptr(),w as i32,h as i32,dpi)};
        Self{handle,data}
    }
    pub fn finish(mut self)->Image {
        let bytes=self.data.make_mut_bytes();
        unsafe{canvas_end(self.handle,bytes.as_mut_ptr(),bytes.len())};
        Image::from_rgba8_premultiplied(self.data)
    }
    pub fn width(&self,text:&str,size:f32,bold:bool)->f32 {
        let s=CString::new(text).unwrap();
        unsafe{canvas_measure(self.handle,s.as_ptr(),size,bold as i32)}
    }
    pub fn text(&self,[x,y]:XY,text:&str,size:f32,ink:u32,bold:bool) {
        let s=CString::new(text).unwrap();
        unsafe{canvas_label(self.handle,s.as_ptr(),x,y,size,ink,bold as i32)}
    }
    pub fn center(&self,[x,y]:XY,text:&str,size:f32,ink:u32,bold:bool){
        self.text([x-self.width(text,size,bold)*0.5,y],text,size,ink,bold);
    }
    pub fn rect(&self,[x,y,w,h]:Rect,r:f32,ink:u32){ unsafe{canvas_box(self.handle,x,y,w,h,r,ink)} }
    pub fn disc(&self,[x,y]:XY,r:f32,fill:u32,line:u32,width:f32){unsafe{canvas_disc(self.handle,x,y,r,fill,line,width)}}
    pub fn line(&self,points:&[XY],ink:u32,width:f32,dashed:bool){
        if points.len()>1 { unsafe{canvas_path(self.handle,points.as_ptr(),points.len() as i32,ink,width,dashed as i32)} }
    }
    pub fn clip_rect(&self,[x,y,w,h]:Rect){ unsafe{canvas_clip_rect(self.handle,x,y,w,h)} }
    pub fn reset_clip(&self){unsafe{canvas_reset_clip(self.handle);}}
}

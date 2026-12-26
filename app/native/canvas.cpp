// GDI+ only draws into the Slint pixel buffer. There is no second presentation surface.
#define NOMINMAX
#include <windows.h>
#include <algorithm>
using std::min;
using std::max;
#include <gdiplus.h>
#include <cmath>
#include <memory>
#include <string>
using namespace Gdiplus;
namespace {
struct Engine {
    ULONG_PTR token{};
    Engine() { GdiplusStartupInput opt; GdiplusStartup(&token,&opt,nullptr); }
    ~Engine() { GdiplusShutdown(token); }
};
struct Paint {
    Bitmap target;
    Graphics g;
    FontFamily font{L"Microsoft YaHei UI"};
    StringFormat format{StringFormat::GenericTypographic()};
    Paint(BYTE *bytes,int w,int h,float scale):target(w,h,4*w,PixelFormat32bppPARGB,bytes),g(&target) {
        g.SetPageUnit(UnitPixel);
        g.ScaleTransform(scale,scale);
        g.SetSmoothingMode(SmoothingModeAntiAlias);
        g.SetTextRenderingHint(TextRenderingHintAntiAliasGridFit);
        // Transparent premultiplied annotation layer above the two Slint map textures.
        g.Clear(Color(0,0,0,0));
        format.SetFormatFlags(StringFormatFlagsNoWrap|StringFormatFlagsNoClip);
        format.SetLineAlignment(StringAlignmentCenter);
    }
};
std::wstring wide(const char *str) {
    int n=MultiByteToWideChar(CP_UTF8,0,str,-1,nullptr,0);
    std::wstring out(n,L'\0');
    MultiByteToWideChar(CP_UTF8,0,str,-1,out.data(),n);
    out.pop_back();
    return out;
}
}
extern "C" Paint *canvas_begin(BYTE *data,int w,int h,float scale) {
    static Engine engine;
    return new Paint(data,w,h,scale);
}
extern "C" void canvas_end(Paint *p,BYTE *data,size_t n) {
    delete p;
    for(size_t i=0;i<n;i+=4) std::swap(data[i],data[i+2]);
}
extern "C" void canvas_label(Paint *p,const char *s,float x,float y,float size,unsigned ink,int bold) {
    auto str=wide(s);
    Font f(&p->font,size,bold?FontStyleBold:FontStyleRegular,UnitPixel);
    SolidBrush brush(ink);
    p->g.DrawString(str.c_str(),-1,&f,PointF(x,y),&p->format,&brush);
}
extern "C" float canvas_measure(Paint *p,const char *s,float size,int bold) {
    auto str=wide(s);
    RectF bounds;
    Font f(&p->font,size,bold?FontStyleBold:FontStyleRegular,UnitPixel);
    p->g.MeasureString(str.c_str(),-1,&f,PointF(0,0),&p->format,&bounds);
    return std::ceil(bounds.Width);
}
extern "C" void canvas_box(Paint *p,float x,float y,float w,float h,float r,unsigned ink) {
    SolidBrush fill(ink);
    if(r<=0){p->g.FillRectangle(&fill,x,y,w,h);return;}
    GraphicsPath path;
    float d=std::min(2*r,std::min(w,h));
    path.AddArc(x,y,d,d,180.f,90.f); path.AddArc(x+w-d,y,d,d,270.f,90.f);
    path.AddArc(x+w-d,y+h-d,d,d,0.f,90.f); path.AddArc(x,y+h-d,d,d,90.f,90.f);
    path.CloseFigure(); p->g.FillPath(&fill,&path);
}
extern "C" void canvas_disc(Paint *p,float x,float y,float r,unsigned fill,unsigned line,float width) {
    if(fill){ SolidBrush b(fill); p->g.FillEllipse(&b,x-r,y-r,2*r,2*r); }
    if(line){ Pen pen(line,width); p->g.DrawEllipse(&pen,x-r,y-r,2*r,2*r); }
}
extern "C" void canvas_path(Paint *p,const float *xy,int n,unsigned ink,float width,int dashed) {
    Pen pen(ink,width); pen.SetLineJoin(LineJoinRound);
    if(dashed) pen.SetDashStyle(DashStyleDash);
    p->g.DrawLines(&pen,reinterpret_cast<const PointF*>(xy),n);
}
extern "C" void canvas_reset_clip(Paint *p) { p->g.ResetClip(); }
extern "C" void canvas_clip_rect(Paint *p,float x,float y,float w,float h) {
    p->g.SetClip(RectF(x,y,w,h));
}

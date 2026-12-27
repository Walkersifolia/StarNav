#define UNICODE
#define _UNICODE
#define NOMINMAX
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <windowsx.h>
#include <commctrl.h>
#include <dwmapi.h>
#include <shellapi.h>
#include <algorithm>
#include <string>

extern "C" long long clock_tick(){
    LARGE_INTEGER hz,c; QueryPerformanceFrequency(&hz); QueryPerformanceCounter(&c);
    return c.QuadPart/hz.QuadPart*1000000000LL+c.QuadPart%hz.QuadPart*1000000000LL/hz.QuadPart;
}
extern "C" long long clock_utc(){
    FILETIME t; GetSystemTimePreciseAsFileTime(&t);
    return (((static_cast<long long>(t.dwHighDateTime)<<32)|t.dwLowDateTime)-116444736000000000LL)*100;
}
extern "C" void new_text(const char*,long long,long long);
extern "C" void press_escape();

namespace {
HWND window;
struct Placement {
    WINDOWPLACEMENT wp{sizeof(WINDOWPLACEMENT)};
    RECT frame{};
    unsigned alpha=100;
    bool pinned=false;
} full, compact;
bool mini=false;
LONG_PTR original;
struct CaptionMove {
    POINT grab{};
    UINT dpi=0;
    WPARAM pendingDpi=0;
} move;
bool listening=false,writing=false;
DWORD lastSeq=0;
const UINT_PTR ReadTextTimer=0x4e59;
struct ClipboardEvent {DWORD seq; HWND front; long long tick,utc; int attempt;} pending{};

DWORD process_of(HWND w){DWORD pid=0;if(w)GetWindowThreadProcessId(w,&pid);return pid;}
bool game_title(HWND w){
    wchar_t t[128]={};HWND root=GetAncestor(w,GA_ROOTOWNER);
    GetWindowTextW(root?root:w,t,128);
    std::wstring title=t;title.erase(std::remove(title.begin(),title.end(),L' '),title.end());
    return !_wcsicmp(title.c_str(),L"StarCitizen") || title==L"星际公民";
}
bool from_game(HWND writer, HWND front){
    if(writer && game_title(writer))return true;
    DWORD pid=process_of(writer);
    if(front && (!pid || pid==process_of(front))){if(game_title(front))return true;pid=process_of(front);}
    HANDLE process=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,FALSE,pid);
    if(!process)return false;
    wchar_t image[1024]; DWORD n=1024;
    bool read=QueryFullProcessImageNameW(process,0,image,&n); CloseHandle(process);
    if(!read)return false;
    const wchar_t* name=wcsrchr(image,L'\\');return !_wcsicmp(name?name+1:image,L"StarCitizen.exe");
}
void receive_text(){
    KillTimer(window,ReadTextTimer);
    if(!listening || !pending.seq || GetClipboardSequenceNumber()!=pending.seq){pending.seq=0;return;}
    if(!OpenClipboard(window)){
        if(pending.attempt<4)SetTimer(window,ReadTextTimer,12*++pending.attempt,nullptr);
        else{pending.seq=0;new_text("BUSY",0,0);}
        return;
    }
    HWND owner=GetClipboardOwner();std::string line;
    if(process_of(owner)!=GetCurrentProcessId() && IsClipboardFormatAvailable(CF_UNICODETEXT)){
        HANDLE mem=GetClipboardData(CF_UNICODETEXT);
        auto len=mem?GlobalSize(mem)/sizeof(wchar_t):0;
        const auto* ptr=mem?static_cast<const wchar_t*>(GlobalLock(mem)):nullptr;
        if(ptr){
            bool beacon=len>4 && !wcsncmp(ptr,L"SC1-",4);
            if(beacon || (len>12 && !_wcsnicmp(ptr,L"Coordinates:",12))){
                const auto cap=std::min<size_t>(len,beacon?361:257);
                const auto n=wcsnlen(ptr,cap);
                if(n<cap && std::all_of(ptr,ptr+n,[](wchar_t c){return c<128;})){
                    for(size_t i=0;i<n;i++)line.push_back(static_cast<char>(ptr[i]));
                }
            }
            GlobalUnlock(mem);
        }
    }
    CloseClipboard();auto event=pending;pending.seq=0;
    if(!line.empty() && GetClipboardSequenceNumber()==event.seq && (line.rfind("SC1-",0)==0 || from_game(owner,event.front)))
        new_text(line.c_str(),event.tick,event.utc);
}

// Only the Slint root can be moved or resized. Child panels never acquire an HWND.
LRESULT CALLBACK hit_test(HWND w, UINT msg, WPARAM key, LPARAM pt, UINT_PTR, DWORD_PTR) {
    // Both the title bar and the mini-map grip use the native move loop.
    // Keep one physical grab point across the whole virtual desktop.
    if (msg==WM_MOVING && (GetKeyState(VK_LBUTTON)&0x8000)) {
        auto &r=*reinterpret_cast<RECT*>(pt);
        POINT cursor; GetCursorPos(&cursor);
        if (!move.dpi) {
            move.grab={cursor.x-r.left,cursor.y-r.top};
            move.dpi=GetDpiForWindow(w);
        }
        OffsetRect(&r,cursor.x-move.grab.x-r.left,cursor.y-move.grab.y-r.top);
        return TRUE;
    }
    // Winit resizes and nudges the frame onto a monitor on every DPI change.
    // Finish the native drag first, then scale once at the actual drop point.
    if (msg==WM_DPICHANGED && move.dpi) {
        move.pendingDpi=key;
        return 0;
    }
    if (msg==WM_EXITSIZEMOVE && move.dpi) {
        auto drag=move;
        move={};
        auto result=DefSubclassProc(w,msg,key,pt);
        const UINT dpi=LOWORD(drag.pendingDpi);
        if (dpi && dpi!=drag.dpi) {
            RECT r; GetWindowRect(w,&r);
            if (!IsZoomed(w)) {
                OffsetRect(&r,drag.grab.x-MulDiv(drag.grab.x,dpi,drag.dpi),
                              drag.grab.y-MulDiv(drag.grab.y,dpi,drag.dpi));
            }
            SendMessageW(w,WM_DPICHANGED,drag.pendingDpi,reinterpret_cast<LPARAM>(&r));
        }
        return result;
    }
    if(msg==WM_KEYDOWN && key==VK_ESCAPE){press_escape();return 0;}
    if(msg==WM_CLIPBOARDUPDATE && listening){
        DWORD seq=GetClipboardSequenceNumber();
        if(!writing && seq!=lastSeq){
            lastSeq=seq; DWORD age=GetTickCount()-static_cast<DWORD>(GetMessageTime());
            auto queued=(age>=32 && age<60000)?age*1000000LL:0LL;
            pending={seq,GetForegroundWindow(),clock_tick()-queued,clock_utc()-queued,0};receive_text();
        }
        return 0;
    }
    if(msg==WM_TIMER && key==ReadTextTimer){receive_text();return 0;}
    if (mini && msg==WM_NCHITTEST) {
        POINT p{GET_X_LPARAM(pt), GET_Y_LPARAM(pt)};
        ScreenToClient(w,&p);
        RECT r; GetClientRect(w,&r);
        int dpi=GetDpiForWindow(w), edge=MulDiv(6,dpi,96);
        bool left=p.x<edge, right=p.x>=r.right-edge;
        if (p.y<edge) return left?HTTOPLEFT:right?HTTOPRIGHT:HTTOP;
        if (p.y>=r.bottom-edge) return left?HTBOTTOMLEFT:right?HTBOTTOMRIGHT:HTBOTTOM;
        if (left || right) return left?HTLEFT:HTRIGHT;
        if (p.y<MulDiv(24,dpi,96) && abs(p.x-r.right/2)<MulDiv(50,dpi,96)) return HTCAPTION;
        return HTCLIENT;
    }
    if (mini && msg==WM_NCCALCSIZE) return 0;
    if (mini && (msg==WM_NCRBUTTONUP || msg==WM_NCLBUTTONDBLCLK)) return 0;
    return DefSubclassProc(w,msg,key,pt);
}

RECT visible(RECT r) {
    MONITORINFO m{sizeof(MONITORINFO)};
    GetMonitorInfo(MonitorFromRect(&r,MONITOR_DEFAULTTONEAREST),&m);
    auto a=m.rcWork;
    LONG width=std::min(a.right-a.left,r.right-r.left);
    LONG height=std::min(a.bottom-a.top,r.bottom-r.top);
    LONG x=std::clamp(r.left,a.left,a.right-width), y=std::clamp(r.top,a.top,a.bottom-height);
    return {x,y,x+width,y+height};
}
}

extern "C" void attach_window(INT_PTR handle) {
    window=reinterpret_cast<HWND>(handle);
    original=GetWindowLongPtr(window,GWL_STYLE);
    SetWindowSubclass(window,hit_test,1,0);
    BOOL dark=TRUE;
    DwmSetWindowAttribute(window,20,&dark,sizeof(dark));
    compact.pinned=true;
}

extern "C" void window_effects(int pinned,int opacity) {
    auto &mode=mini?compact:full;
    mode.pinned=pinned;
    mode.alpha=opacity;
    auto ex=GetWindowLongPtr(window,GWL_EXSTYLE);
    SetWindowLongPtr(window,GWL_EXSTYLE,opacity==100 ? ex&~WS_EX_LAYERED : ex|WS_EX_LAYERED);
    if (opacity!=100) SetLayeredWindowAttributes(window,0,BYTE(255*opacity/100),LWA_ALPHA);
    SetWindowPos(window,pinned?HWND_TOPMOST:HWND_NOTOPMOST,0,0,0,0,
                 SWP_NOSIZE|SWP_NOMOVE|SWP_NOACTIVATE);
}

// Capture before Slint changes the minimum size for the incoming layout.
extern "C" void remember_window() {
    auto &outgoing=mini?compact:full;
    GetWindowPlacement(window,&outgoing.wp);
    GetWindowRect(window,&outgoing.frame);
}

extern "C" void resize_window(int compact_mode) {
    if (mini==bool(compact_mode)) return;
    auto &outgoing=mini?compact:full;
    if (IsZoomed(window)) ShowWindow(window,SW_RESTORE);
    mini=compact_mode;
    auto &next=mini?compact:full;
    auto style=mini ? ((original & ~WS_OVERLAPPEDWINDOW) | WS_POPUP | WS_THICKFRAME) : original;
    SetWindowLongPtr(window,GWL_STYLE,style);
    if (mini && IsRectEmpty(&next.frame)) {
        int dpi=GetDpiForWindow(window);
        LONG x=outgoing.frame.left+32,y=outgoing.frame.top+52;
        next.frame={x,y,x+MulDiv(480,dpi,96),y+MulDiv(380,dpi,96)};
    }
    RECT r=visible(next.frame);
    SetWindowPos(window,nullptr,r.left,r.top,r.right-r.left,r.bottom-r.top,
                 SWP_NOACTIVATE|SWP_NOZORDER|SWP_FRAMECHANGED);
    if (!mini) SetWindowPlacement(window,&full.wp);
    DWORD corners=mini?2:0;
    DwmSetWindowAttribute(window,33,&corners,sizeof(corners));
    window_effects(next.pinned,next.alpha);
}

extern "C" int double_click_ms() { return int(GetDoubleClickTime()); }
extern "C" int client_animations() {
    BOOL on=TRUE;
    SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION,0,&on,0);
    return on!=FALSE;
}
extern "C" int shift_down() { return (GetKeyState(VK_SHIFT) & 0x8000)!=0; }
extern "C" void open_page(const wchar_t *url) { ShellExecuteW(window,L"open",url,nullptr,nullptr,SW_SHOWNORMAL); }
extern "C" int clipboard_listen(int on){
    if(listening==bool(on))return 1;
    KillTimer(window,ReadTextTimer);pending.seq=0;lastSeq=GetClipboardSequenceNumber();
    if(!(on?AddClipboardFormatListener(window):RemoveClipboardFormatListener(window)))return 0;
    listening=on!=0;return 1;
}
extern "C" int clipboard_share(const wchar_t* text){
    if(listening && (pending.seq || GetClipboardSequenceNumber()!=lastSeq))return 0;
    size_t n=(wcslen(text)+1)*sizeof(wchar_t);
    auto data=GlobalAlloc(GMEM_MOVEABLE,n);if(!data)return 0;
    void* ptr=GlobalLock(data);if(!ptr){GlobalFree(data);return 0;}
    memcpy(ptr,text,n);GlobalUnlock(data);
    if(!OpenClipboard(window)){GlobalFree(data);return 0;}
    writing=true;
    bool ok=(!listening || GetClipboardSequenceNumber()==lastSeq) && EmptyClipboard() && SetClipboardData(CF_UNICODETEXT,data);
    if(ok)lastSeq=GetClipboardSequenceNumber();else GlobalFree(data);
    CloseClipboard();writing=false;return ok;
}

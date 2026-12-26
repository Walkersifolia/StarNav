// One visible DisplayInfo rectangle per sample. No full-window capture session.
using System;
using System.Collections.Concurrent;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Threading;

public static partial class PanelReader {
    // Fractions of the current game client, not of the desktop or the monitor.
    const double PanelWidthFraction=0.375, PanelHeightFraction=0.20;
    const int SRCCOPY=0x00CC0020;
    [StructLayout(LayoutKind.Sequential)]
    struct Rect { public int Left,Top,Right,Bottom; }
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr w,out uint pid);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr w,out Rect rect);
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr w,ref Point point);
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr w);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr w,IntPtr dc);
    [DllImport("gdi32.dll",SetLastError=true)] static extern bool BitBlt(IntPtr dest,int x,int y,int width,int height,
                                                     IntPtr src,int srcX,int srcY,int operation);

    static bool Foreground(IntPtr w,int pid) {
        uint id;
        GetWindowThreadProcessId(w,out id);
        if(id!=pid)throw new Exception("Window changed");
        return GetForegroundWindow()==w;
    }
    static long Now() {return (long)(Stopwatch.GetTimestamp()*(10000000.0/Stopwatch.Frequency));}
    static volatile bool stop;

    static Rectangle PanelArea(Rect client) {
        int width=(int)Math.Ceiling((client.Right-client.Left)*PanelWidthFraction);
        int height=(int)Math.Ceiling((client.Bottom-client.Top)*PanelHeightFraction);
        return new Rectangle(client.Right-width,client.Top,width,height);
    }

    static string CopyPanel(IntPtr w,Rectangle area,Bitmap panel,out long stamp) {
        // Window DCs can return black for a GPU-presented game even when BitBlt succeeds.
        // Translate the game-relative corner on every sample, including on secondary displays.
        Point origin=area.Location;
        stamp=Now();
        if(!ClientToScreen(w,ref origin))return "ORIGIN";
        using(var graphics=Graphics.FromImage(panel)) {
            IntPtr dst=graphics.GetHdc();
            IntPtr src=GetDC(IntPtr.Zero);
            try {
                if(src==IntPtr.Zero)return "NO_DC";
                if(stop || GetForegroundWindow()!=w)return "AWAY";
                // One copy at native pixel size. Timestamp it before the copy, not after OCR.
                stamp=Now();
                if(BitBlt(dst,0,0,area.Width,area.Height,src,origin.X,origin.Y,SRCCOPY))return null;
                int error=Marshal.GetLastWin32Error();
                return error==5 ? "DENIED" : "REGION "+error;
            } finally {
                if(src!=IntPtr.Zero)ReleaseDC(IntPtr.Zero,src);
                graphics.ReleaseHdc(dst);
            }
        }
    }

    // Keep metadata next to the one reusable panel. Opening the viewer requests
    // the last pixels, never a second game capture or a second position event.
    sealed class Preview : IDisposable {
        readonly ConcurrentQueue<string> commands=new ConcurrentQueue<string>();
        Bitmap panel;
        string result;
        long stamp,copyTicks,readTicks;

        public void Listen() {
            try {
                string command;
                while((command=Console.ReadLine())!=null)commands.Enqueue(command);
            } finally {stop=true;}
        }

        public Bitmap BeforeCopy(Size size) {
            result=null;
            if(panel==null || panel.Size!=size) {
                if(panel!=null)panel.Dispose();
                panel=new Bitmap(size.Width,size.Height,PixelFormat.Format32bppRgb);
            }
            return panel;
        }

        public void Dispose() {if(panel!=null)panel.Dispose();}

        public void Complete(Engines engines,string value,long start,long copied,long end) {
            result=value;
            stamp=start;
            copyTicks=copied-start;
            readTicks=end-copied;
            if(Inspect)engines.ShowFrame(panel,result,stamp,copyTicks,readTicks);
        }

        // Called by the sampling thread even while the game is in the background.
        public void Process(Engines engines) {
            string command;
            while(commands.TryDequeue(out command)) {
                Inspect=command=="DETAIL ON";
                if(!Inspect) {
                    result=null;
                    engines.ClearRows();
                    if(panel!=null)using(var g=Graphics.FromImage(panel))g.Clear(Color.Black);
                } else if(result!=null) {
                    engines.ShowFrame(panel,result,stamp,copyTicks,readTicks);
                }
            }
        }
    }

    public static void Run(IntPtr w,int pid) {
        var engines=new Engines();
        const long interval=2*TimeSpan.TicksPerSecond;
        long next=0;
        IntPtr previousDpi=SetThreadDpiAwarenessContext(new IntPtr(-4));
        try {
            using(var preview=new Preview()) {
                new Thread(preview.Listen){IsBackground=true}.Start();
                while(!stop) {
                    Console.WriteLine("AWAY");
                    while(!stop && !Foreground(w,pid)) {
                        preview.Process(engines);
                        Thread.Sleep(250);
                    }
                    if(stop)return;
                    Console.WriteLine("READY");
                    while(!stop && Foreground(w,pid)) {
                        preview.Process(engines);
                        long remaining=next-Now();
                        if(remaining>0) {
                            Thread.Sleep((int)Math.Min(250,1+remaining/TimeSpan.TicksPerMillisecond));
                            continue;
                        }
                        Rect bounds;
                        if(!GetClientRect(w,out bounds)) {
                            Console.WriteLine("CLIENT_RECT");
                            return;
                        }
                        Rectangle area=PanelArea(bounds);
                        if(area.Width<=0 || area.Height<=0) {
                            Console.WriteLine("SIZE");
                            return;
                        }
                        long stamp;
                        Bitmap panel=preview.BeforeCopy(area.Size);
                        string failure=CopyPanel(w,area,panel,out stamp);
                        long copiedAt=Now();
                        next=stamp+interval;
                        if(stop || failure=="AWAY" || !Foreground(w,pid))break;
                        if(failure!=null) {
                            Console.WriteLine("0 {0} {1}",stamp,failure);
                            continue;
                        }
                        string result=engines.Read(panel);
                        long end=Now();
                        if(!stop && Foreground(w,pid) && end-stamp-engines.RecognitionTicks<=2500000)
                            Console.WriteLine("{0} {1} {2}",engines.RecognitionTicks,stamp,result);
                        if(!stop)preview.Complete(engines,result,stamp,copiedAt,end);
                    }
                }
            }
        } finally {SetThreadDpiAwarenessContext(previousDpi);}
    }
}
 

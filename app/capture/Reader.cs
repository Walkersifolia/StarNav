// Adapted from this project's WholeLineProbe and Probe-FrameTime (LIVE 13468618).
// Select both global rows and their optional neighbor before any recognition.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;
using System.Text.RegularExpressions;
using System.Web.Script.Serialization;

public static partial class PanelReader {
    sealed class Band {
        public int Y, Height, Left, Right, Count;
        public int[] Columns;
        public int Width { get {return Right - Left + 1;} }
    }
    const int WhiteChroma=48;
    static int Dark(byte[] p, int k) { return Math.Min(p[k], Math.Min(p[k+1],p[k+2])); }
    static int Chroma(byte[] p,int k,int low) { return Math.Max(p[k],Math.Max(p[k+1],p[k+2]))-low; }

    static List<Band> Rows(Bitmap panel,out bool black) {
        int w=panel.Width,h=panel.Height;
        var bits=panel.LockBits(new Rectangle(0,0,w,h),ImageLockMode.ReadOnly,PixelFormat.Format32bppRgb);
        int stride=bits.Stride;
        byte[] pixels=new byte[stride*h];
        try {Marshal.Copy(bits.Scan0,pixels,0,pixels.Length);} finally {panel.UnlockBits(bits);}
        // A successful BitBlt can still supply an all-black RGB rectangle.
        // Only inspect the pixels already copied for this frame; ignore the unused alpha byte.
        black=true;
        for(int k=0;k<pixels.Length;k+=4) {
            if((pixels[k]|pixels[k+1]|pixels[k+2])!=0){black=false;break;}
        }
        if(black)return new List<Band>();
        int[] energy=new int[h];
        byte[] ink=new byte[w*h];
        for(int y=2;y<h-2;y++) for(int x=2;x<w-2;x++) {
            int k=y*stride+x*4;
            int v=Dark(pixels,k);
            if(v<125 || Chroma(pixels,k,v)>WhiteChroma) continue;
            int floor=Math.Min(Math.Min(Dark(pixels,k-8),Dark(pixels,k+8)),
                               Math.Min(Dark(pixels,k-2*stride),Dark(pixels,k+2*stride)));
            if(v-floor<72) continue;
            ink[y*w+x]=1;
            energy[y]++;
        }
        var bands=new List<Band>();
        int threshold=Math.Max(14,w/40);
        for(int y=0;y<h;) {
            if(energy[y]<threshold){y++;continue;}
            int start=y;
            while(y<h && energy[y]>=threshold)y++;
            if(y-start<5 || y-start>20 || start<2 || y+2>h)continue;
            var band=new Band{Y=start,Height=y-start,Left=w,Right=-1,Columns=new int[w]};
            for(int x=0;x<w;x++) {
                int total=0;
                for(int yy=start;yy<y;yy++)total+=ink[yy*w+x];
                band.Columns[x]=total;
                band.Count+=total;
                if(total>=2){band.Left=Math.Min(x,band.Left);band.Right=x;}
            }
            if(band.Left>=4 && w-band.Right<=w/17 && band.Width>=band.Height*29)bands.Add(band);
        }
        return bands;
    }

    // Some HUDs keep the 1440p font; others scale it with the client height.
    // Use the actual line spacing to choose the units before reading any text.
    static double FontScale(Band a,Band b,int panelHeight) {
        int gap=b.Y-a.Y;
        return gap>=12 && gap<=14 ? 1.0 : panelHeight/(1440.0*PanelHeightFraction);
    }
    static bool Adjacent(Band a,Band b,double scale) {
        double gap=(b.Y-a.Y)/scale;
        double unit=(a.Height+b.Height)*.5;
        return gap>=12 && gap<=14 && Math.Abs(a.Height-b.Height)<=2*scale && Math.Abs(a.Right-b.Right)<=unit*.7;
    }
    static bool Pair(List<Band> rows,int panelHeight,out Band top,out Band bottom,out Band zone) {
        top=null;bottom=null;
        // When the pilot is in a vehicle there are more Zone lines above the
        // global rows. Rank the possible pairs by their shared right alignment
        // and ink profile. This uses geometry only, not OCR of partial fields.
        double best=-1;
        bool tied=false;
        int above=-1;
        for(int i=1;i<rows.Count;i++) {
            Band a=rows[i-1],b=rows[i];
            int gap=b.Y-a.Y;
            if(!Adjacent(a,b,FontScale(a,b,panelHeight)))continue;
            if(a.Width-b.Width<8*gap || a.Width-b.Width>16*gap || a.Width<32*gap || b.Width<19*gap)continue;
            int shared=0;
            for(int x=0;x<a.Columns.Length;x++)shared+=Math.Min(a.Columns[x],b.Columns[x]);
            double score=2.0*shared/(a.Count+b.Count);
            if(score==best)tied=true;
            if(score>best){top=a;bottom=b;above=i-2;best=score;tied=false;}
        }
        zone=above>=0 && Adjacent(rows[above],top,FontScale(top,bottom,panelHeight)) ? rows[above] : null;
        return top!=null && !tied;
    }

    static Rectangle RowRect(Bitmap panel,Band band,int rowHeight) {
        int top=band.Y-Math.Max(1,(rowHeight-band.Height)/2);
        return new Rectangle(0,top,panel.Width,rowHeight);
    }
    static byte[] WholeRow(Bitmap panel,Band band,Rectangle rect) {
        if(rect.Top<0 || rect.Bottom>panel.Height || band.Y+band.Height>rect.Bottom)return null;
        int pitch=rect.Width*4;
        byte[] raw=new byte[pitch*rect.Height];
        var bits=panel.LockBits(rect,ImageLockMode.ReadOnly,PixelFormat.Format32bppRgb);
        try {
            for(int y=0;y<rect.Height;y++)
                Marshal.Copy(IntPtr.Add(bits.Scan0,y*bits.Stride),raw,y*pitch,pitch);
        } finally {panel.UnlockBits(bits);}
        // Tone down coloured HUD text before the resize mixes it into the
        // digits. Use the row detector's colour scale without binarising edges.
        for(int k=0;k<raw.Length;k+=4) {
            int white=Dark(raw,k);
            int tint=Chroma(raw,k,white);
            raw[k]=raw[k+1]=raw[k+2]=(byte)(white*WhiteChroma/(WhiteChroma+tint));
        }
        return raw;
    }

    // The unit ends each axis even when OCR omits the following space.
    // Match the digits on each side of the decimal mark separately.
    const string Axis=@"([+-]?[0-9]{1,13})[.,]([0-9]{1,4})\s*(km|m)";
    const string Triple=Axis+@"\s*"+Axis+@"\s*"+Axis+@"\s*$";
    static readonly Regex Solar=new Regex(@"^\s*Zone\s*:\s*SolarSystem\s*_?\s*([0-9]{1,20})\s*Pos\s*:\s*"+Triple);
    static readonly Regex Root=new Regex(@"^\s*Zone\s*:\s*Root\s*Pos\s*:\s*"+Triple);
    // Match the entire reference name, never a system substring in a jump link.
    // The local Pos fields only complete the line; they are not position inputs.
    static readonly Regex NamedZone=new Regex(
        @"^\s*Zone\s*:\s*(?:OOC_)?(?:(?<system>Stanton|Pyro|Nyx)_?(?<body>[0-9]+[a-z]?)|(?<levski>Nyx_Levski|Levski_Nyx|levski_all-001))(?:[_-][0-9]+)?\s*Pos\s*:\s*"+Triple,
        RegexOptions.IgnoreCase|RegexOptions.CultureInvariant);
    static string Agree(string solar,string root,Band a,Band b,double scale) {
        Match s=Solar.Match(solar),r=Root.Match(root);
        if(!s.Success)return "SOLAR";
        if(!r.Success)return "ROOT";
        int chars=0;
        string[] xyz=new string[3];
        for(int i=0;i<3;i++) {
            int k=2+3*i; // SolarSystem also captures the instance number.
            string whole=s.Groups[k].Value,fraction=s.Groups[k+1].Value,u=s.Groups[k+2].Value;
            int decimals=fraction.Length;
            if(u=="km" ? (decimals!=3 && decimals!=4) : (decimals!=1 && decimals!=2))return "PRECISION";
            if(whole!=r.Groups[k-1].Value || fraction!=r.Groups[k].Value || u!=r.Groups[k+1].Value)return "CONFLICT";
            string n=whole+"."+fraction;
            chars+=n.Length+u.Length;
            decimal m=decimal.Parse(n,CultureInfo.InvariantCulture)*(u=="km" ? 1000 : 1);
            xyz[i]=m.ToString(CultureInfo.InvariantCulture);
        }
        int rootLen="Zone: Root Pos:   ".Length+chars;
        int solarLen="Zone: SolarSystem_ Pos:   ".Length+s.Groups[1].Length+chars;
        // Keep the original full-line check: comparing just the difference
        // would miss a minus sign omitted by OCR in both rows.
        if(Math.Abs(a.Width/scale-(7.5*solarLen-2))>3.5 || Math.Abs(b.Width/scale-(7.5*rootLen-2))>3.5)return "WIDTH";
        return "XYZ "+String.Join(" ",xyz);
    }

    public static System.Diagnostics.Process Recognizer;
    public static volatile bool Inspect;
    sealed class Engines {
        public long RecognitionTicks;
        List<Band> rows;
        Rectangle[] selected;
        string one,two;
        public void ClearRows() {
            RecognitionTicks=0;
            rows=null;
            selected=null;
            one=two=null;
        }
        public string Read(Bitmap panel) {
            ClearRows();
            Band a,b,zone;
            bool black;
            rows=Rows(panel,out black);
            if(black)return "BLACK";
            if(!Pair(rows,panel.Height,out a,out b,out zone))return "LAYOUT";
            // DisplayInfo line spacing comes from this pair, not the client resolution.
            int rowHeight=b.Y-a.Y;
            var first=RowRect(panel,a,rowHeight);
            var second=RowRect(panel,b,rowHeight);
            var solar=WholeRow(panel,a,first);
            var root=WholeRow(panel,b,second);
            if(solar==null || root==null)return "REJECT";
            var third=zone==null ? null : WholeRow(panel,zone,RowRect(panel,zone,rowHeight));
            selected=new[]{first,second};
            long start=Now();
            // LE Int32 width, height, hasZone; packed BGRX SolarSystem, Root, then optional Zone.
            using(var input=new BinaryWriter(Recognizer.StandardInput.BaseStream,System.Text.Encoding.UTF8,true)) {
                input.Write(first.Width);
                input.Write(first.Height);
                input.Write(third==null ? 0 : 1);
                input.Write(solar);
                input.Write(root);
                if(third!=null)input.Write(third);
                input.Flush();
            }
            one=Recognizer.StandardOutput.ReadLine();
            two=Recognizer.StandardOutput.ReadLine();
            string named=third==null ? null : Recognizer.StandardOutput.ReadLine();
            RecognitionTicks=Now()-start;
            string result=Agree(one,two,a,b,FontScale(a,b,panel.Height));
            if(named==null || !result.StartsWith("XYZ ",StringComparison.Ordinal))return result;
            Match match=NamedZone.Match(named);
            if(!match.Success)return result;
            return result+" "+(match.Groups["levski"].Success ? "nyx" :
                (match.Groups["system"].Value+match.Groups["body"].Value).ToLowerInvariant());
        }

        public void ShowFrame(Bitmap panel,string result,long stamp,long copyTicks,long readTicks) {
            // Use the same bitmap and line rectangles as Read. No second capture, no file.
            using(var png=new MemoryStream()) {
                panel.Save(png,ImageFormat.Png);
                var data=new {
                    stamp=stamp, stage=result.Split(' ')[0],
                    captureMs=copyTicks/10000.0, layoutMs=(readTicks-RecognitionTicks)/10000.0,
                    ocrMs=RecognitionTicks/10000.0,
                    bands=rows.ConvertAll(b=>new[]{b.Left,b.Y,b.Width,b.Height}),
                    selected=selected==null ? new int[0][] : Array.ConvertAll(selected,r=>new[]{r.X,r.Y,r.Width,r.Height}),
                    text=new[]{one,two}, panel=Convert.ToBase64String(png.ToArray())
                };
                Console.WriteLine("DETAIL "+new JavaScriptSerializer().Serialize(data));
            }
        }
    }

}

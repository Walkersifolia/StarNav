using System;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Forms;
using Microsoft.Win32.SafeHandles;
#if PARTS
using System.Collections.Generic;
using System.Security.Cryptography;
using Member = Part;
#else
using Member = System.IO.Compression.ZipArchiveEntry;
#endif

#if PARTS
// The signed updater contains the destination and content ID of each member.
// The transfer contains only member numbers and their compressed bytes.
internal sealed class Part
{
    internal readonly string FullName;
    internal readonly int Length;
    private readonly int packed, method;
    private readonly string id;
    private BinaryReader source;
    private long start;

    internal Part(string name, int bytes, int size, int compression, string version)
    {
        FullName = name; packed = bytes; Length = size; method = compression; id = version;
    }

    internal static List<Part> Read(BinaryReader reader)
    {
        var files = new List<Part>();
        Stream input = reader.BaseStream;
        while (input.Position < input.Length)
        {
            Part file = StarNavFiles.Files[reader.ReadInt32()];
            file.source = reader;
            file.start = input.Position;
            input.Position += file.packed;
            files.Add(file);
        }
        return files;
    }

    internal Stream Open()
    {
        source.BaseStream.Position = start;
        byte[] bytes = source.ReadBytes(packed);
        using (var sha = SHA256.Create())
        {
            string value = BitConverter.ToString(sha.ComputeHash(bytes)).Replace("-", "");
            if (!value.Equals(id, StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException("更新包与当前版本不符：" + FullName);
        }
        Stream input = new MemoryStream(bytes, false);
        return method == 0 ? input : new DeflateStream(input, CompressionMode.Decompress);
    }
}
#endif

internal sealed class StarNavSetup : Form
{
    [STAThread]
    private static void Main(string[] args)
    {
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        int? pid = args.Length > 0 && args[0] == "--update" ? (int?)int.Parse(args[1]) : null;
        string name = pid.HasValue && args.Length > 2 ? Path.GetFileName(args[2]) : "StarNav.exe";
#if PARTS
        using (var reader = new BinaryReader(File.OpenRead(Path.ChangeExtension(Application.ExecutablePath, "parts"))))
            Application.Run(new StarNavSetup(Part.Read(reader), pid, name));
#else
        using (var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("StarNav.payload"))
        using (var archive = new ZipArchive(stream, ZipArchiveMode.Read))
            Application.Run(new StarNavSetup(archive.Entries, pid, name));
#endif
    }

    private readonly System.Collections.Generic.IEnumerable<Member> payload;
    private readonly long totalBytes;
    private readonly int? oldPid;
    private readonly string programName;
    private readonly TextBox folder = new TextBox();
    private readonly Button browse = new Button();
    private readonly Button action = new Button();
    private readonly ProgressBar progress = new ProgressBar();
    private readonly Label status;
    private readonly Label detail;

    private StarNavSetup(System.Collections.Generic.IEnumerable<Member> files, int? pid, string name)
    {
        payload = files;
        oldPid = pid;
        programName = name;
        string version = Assembly.GetExecutingAssembly().GetName().Version.ToString(3);
        foreach (var file in files) totalBytes += file.Length;

        SuspendLayout();
        AutoScaleDimensions = new SizeF(96, 96);
        AutoScaleMode = AutoScaleMode.Dpi;
        Text = "星纬导航 · StarNav";
        Icon = System.Drawing.Icon.ExtractAssociatedIcon(Application.ExecutablePath);
        StartPosition = FormStartPosition.CenterScreen;
        FormBorderStyle = FormBorderStyle.FixedSingle;
        MaximizeBox = false;
        ClientSize = new Size(524, 258);
        BackColor = Color.White;
        ForeColor = Color.FromArgb(28, 46, 64);
        Font = new Font("Microsoft YaHei UI", 10);

        Controls.Add(new PictureBox {
            Bounds = new Rectangle(28, 30, 44, 44), Image = Icon.ToBitmap(),
            SizeMode = PictureBoxSizeMode.Zoom
        });
        AddLabel(Text, 84, 19, 412, 36).Font = new Font(Font.FontFamily, 16, FontStyle.Bold);
        Color muted = Color.FromArgb(90, 108, 125);
        AddLabel(string.Format("版本 {0}    ·    文件大小 {1:N0} MiB",
            version, Math.Ceiling(totalBytes / 1048576.0)), 86, 55, 410, 24).ForeColor = muted;

        status = AddLabel("安装目录", 26, 101, 470, 26);
        folder.SetBounds(28, 137, 370, 28);
        folder.Text = pid.HasValue ? Environment.CurrentDirectory : Path.Combine(Application.StartupPath, "StarNav");
        browse.SetBounds(410, 133, 86, 34);
        browse.Text = "浏览…";
        browse.FlatStyle = FlatStyle.Flat;
        browse.FlatAppearance.BorderColor = Color.FromArgb(201, 213, 224);
        browse.Click += ChooseFolder;

        progress.SetBounds(28, 142, 468, 14);
        progress.Visible = false;
        detail = AddLabel("收藏和更新偏好按 Windows 用户保存，重装后仍可使用。", 26, 169, 470, 26);
        detail.ForeColor = muted;
        action.SetBounds(362, 192, 134, 40);
        action.Text = "开始安装";
        action.FlatStyle = FlatStyle.Flat;
        action.FlatAppearance.BorderSize = 0;
        action.BackColor = Color.FromArgb(0, 104, 156);
        action.ForeColor = Color.White;
        Controls.AddRange(new Control[] { folder, browse, progress, action });
        if (pid.HasValue)
            Load += Install;
        else
        {
            action.Click += Install;
            AcceptButton = action;
            ActiveControl = action;
        }
        ResumeLayout(true);
    }

    private Label AddLabel(string text, int x, int y, int width, int height)
    {
        var label = new Label {
            Text = text, Bounds = new Rectangle(x, y, width, height),
            TextAlign = ContentAlignment.MiddleLeft, UseMnemonic = false, AutoEllipsis = true
        };
        Controls.Add(label);
        return label;
    }

    private void ChooseFolder(object sender, EventArgs e)
    {
        using (var dialog = new FolderBrowserDialog {
            Description = "选择星纬导航的安装目录", SelectedPath = folder.Text
        })
        {
            if (dialog.ShowDialog(this) == DialogResult.OK)
                folder.Text = dialog.SelectedPath;
        }
    }

    [DllImport("kernel32.dll")]
    private static extern SafeWaitHandle OpenProcess(uint access, bool inherit, int pid);

    [DllImport("kernel32.dll")]
    private static extern uint WaitForSingleObject(SafeWaitHandle handle, uint milliseconds);

    private void Install(object sender, EventArgs e)
    {
        string target = Path.GetFullPath(folder.Text);
        action.Click -= Install;
        folder.Visible = browse.Visible = action.Visible = false;
        progress.Visible = true;
        status.Text = oldPid.HasValue ? "正在等待星纬导航退出…" : "正在安装…";
        detail.Text = "";
        if (oldPid.HasValue)
            progress.Style = ProgressBarStyle.Marquee;

        ThreadPool.QueueUserWorkItem(delegate {
            if (oldPid.HasValue)
            {
                const uint Synchronize = 0x00100000;
                using (SafeWaitHandle previous = OpenProcess(Synchronize, false, oldPid.Value))
                {
                    // 主程序可能已在安装窗口打开前退出。
                    if (!previous.IsInvalid)
                        WaitForSingleObject(previous, uint.MaxValue);
                }
                BeginInvoke((MethodInvoker)delegate {
                    progress.Style = ProgressBarStyle.Continuous;
                    status.Text = "正在更新…";
                });
            }
            Extract(target);
            BeginInvoke((MethodInvoker)delegate {
                if (oldPid.HasValue)
                {
                    Launch(target);
                    return;
                }
                status.Text = "安装完成";
                detail.Text = "第一次用？打开星纬，点右上角的「指南」。";
                progress.Value = 100;
                action.Text = "启动星纬导航";
                action.Click += delegate { Launch(target); };
                action.Visible = true;
                action.Focus();
            });
        });
    }

    private void Extract(string target)
    {
        byte[] buffer = new byte[128 * 1024];
        long written = 0;
        int shown = -1;
        foreach (var file in payload)
        {
            string relative = file.FullName;
            if (relative.StartsWith("personal/", StringComparison.OrdinalIgnoreCase)) continue;
            if (relative == "StarNav.exe") relative = programName;

            string path = Path.Combine(target, relative.Replace('/', Path.DirectorySeparatorChar));
            Directory.CreateDirectory(Path.GetDirectoryName(path));
            using (Stream input = file.Open())
            using (FileStream output = File.Create(path))
            {
                int count;
                while ((count = input.Read(buffer, 0, buffer.Length)) != 0)
                {
                    output.Write(buffer, 0, count);
                    written += count;
                    int percent = (int)(written * 100 / totalBytes);
                    if (percent != shown)
                    {
                        shown = percent;
                        BeginInvoke((Action<int, string>)ShowProgress, percent, relative);
                    }
                }
            }
        }
    }

    private void ShowProgress(int percent, string relative)
    {
        progress.Value = percent;
        status.Text = (oldPid.HasValue ? "正在更新　" : "正在安装　") + percent + "%";
        detail.Text = relative;
    }

    private void Launch(string target)
    {
        Process.Start(new ProcessStartInfo(Path.Combine(target, programName)) {
            Arguments = oldPid.HasValue ? "--finish-update " + Process.GetCurrentProcess().Id : "",
            WorkingDirectory = target, UseShellExecute = true
        });
        Close();
    }
}

using System;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Linq;
using System.Windows.Forms;

internal sealed class StarNavUninstall : Form
{
    private readonly string folder = Application.StartupPath;
    private readonly string personal = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "StarNav", "personal");
    private readonly CheckBox erase = new CheckBox();

    [STAThread]
    private static void Main()
    {
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        Application.Run(new StarNavUninstall());
    }

    private StarNavUninstall()
    {
        Text = "卸载星纬导航";
        Icon = System.Drawing.Icon.ExtractAssociatedIcon(Application.ExecutablePath);
        StartPosition = FormStartPosition.CenterScreen;
        FormBorderStyle = FormBorderStyle.FixedSingle;
        MaximizeBox = false;
        AutoScaleDimensions = new SizeF(96, 96);
        AutoScaleMode = AutoScaleMode.Dpi;
        ClientSize = new Size(544, 306);
        BackColor = Color.White;
        ForeColor = Color.FromArgb(28, 46, 64);
        Font = new Font("Microsoft YaHei UI", 10);
        Controls.Add(new PictureBox { Bounds = new Rectangle(26, 24, 44, 44),
            SizeMode = PictureBoxSizeMode.Zoom, Image = Icon.ToBitmap() });
        Line("卸载星纬导航", 84, 24, 42).Font = new Font(Font.FontFamily, 16, FontStyle.Bold);
        Line("请先退出星纬。将移除以下位置的程序和地图：", 26, 79, 26);
        Line(folder, 26, 105, 26).ForeColor = Color.SlateGray;
        erase.Text = "同时删除当前 Windows 用户的全部星纬收藏和更新偏好";
        erase.SetBounds(28, 145, 490, 30);
        erase.UseVisualStyleBackColor = true;
        Controls.Add(erase);
        Line(personal, 46, 175, 25).ForeColor = Color.SlateGray;
        Label note = Line("保留后，下次安装可以继续使用这些收藏。", 46, 201, 26);
        erase.CheckedChanged += delegate {
            note.Text = erase.Checked ? "同一用户下的其他星纬也会失去这些收藏。" : "保留后，下次安装可以继续使用这些收藏。";
        };
        Button cancel = new Button { Text = "取消", Bounds = new Rectangle(280, 248, 108, 38),
            DialogResult = DialogResult.Cancel };
        Button remove = new Button { Text = "卸载", Bounds = new Rectangle(400, 248, 116, 38),
            FlatStyle = FlatStyle.Flat, BackColor = Color.FromArgb(181, 63, 50), ForeColor = Color.White };
        remove.FlatAppearance.BorderSize = 0;
        remove.Click += Uninstall;
        Controls.AddRange(new Control[] { cancel, remove });
        CancelButton = cancel;
    }

    private Label Line(string text, int x, int y, int height)
    {
        Label line = new Label { Text = text, Bounds = new Rectangle(x, y, 518 - x, height),
            UseMnemonic = false, AutoEllipsis = true, TextAlign = ContentAlignment.MiddleLeft };
        Controls.Add(line);
        return line;
    }

    private static void RemoveEmpty(string path)
    {
        if (Directory.Exists(path) && !Directory.EnumerateFileSystemEntries(path).Any())
            Directory.Delete(path);
    }

    private void Uninstall(object sender, EventArgs args)
    {
        // Only the shipping list is removed. The selected directory may also hold other apps.
        foreach (string relative in StarNavFiles.Installed)
            File.Delete(Path.Combine(folder, relative));
        foreach (string dir in new[] { "capture", "data", "ocr", "updates" })
            RemoveEmpty(Path.Combine(folder, dir));
        if (erase.Checked && Directory.Exists(personal))
        {
            foreach (string suffix in new[] { "", "-wal", "-shm", "-journal" })
                File.Delete(Path.Combine(personal, "bookmarks.sqlite3" + suffix));
            RemoveEmpty(personal);
            RemoveEmpty(Path.GetDirectoryName(personal));
        }

        // Windows releases this executable after exit. No batch file or second copy.
        const string finish = @"-NoProfile -NonInteractive -WindowStyle Hidden -Command ""
            Wait-Process -Id $env:STARNAV_UNINSTALL_PID
            $exe = $env:STARNAV_UNINSTALL_EXE
            $dir = [IO.Path]::GetDirectoryName($exe)
            [IO.File]::Delete($exe)
            if ([IO.Directory]::GetFileSystemEntries($dir).Length -eq 0) { [IO.Directory]::Delete($dir) }""";
        var cleanup = new ProcessStartInfo(Path.Combine(Environment.SystemDirectory,
            @"WindowsPowerShell\v1.0\powershell.exe"), finish) {
            UseShellExecute = false, CreateNoWindow = true, WorkingDirectory = Environment.SystemDirectory
        };
        cleanup.EnvironmentVariables["STARNAV_UNINSTALL_EXE"] = Application.ExecutablePath;
        cleanup.EnvironmentVariables["STARNAV_UNINSTALL_PID"] = Process.GetCurrentProcess().Id.ToString();
        Process.Start(cleanup);
        Close();
    }
}

// The navigation process opts in to the client-relative panel capture and whole-line reader.
using System;
using System.Diagnostics;
using System.Linq;
using System.Text;

internal static class PanelHost {
    static int Main(string[] args) {
        if (args.Length != 1 || !Console.IsInputRedirected || !Console.IsOutputRedirected ||
            Console.ReadLine() != "starnav-opt-in") return 1;
        Console.OutputEncoding = new UTF8Encoding(false);
        var games = Process.GetProcessesByName("StarCitizen").Where(p =>
            p.MainWindowHandle != IntPtr.Zero && string.Equals(p.MainWindowTitle.Trim(),
            "Star Citizen",StringComparison.OrdinalIgnoreCase)).ToArray();
        if (games.Length != 1) { Console.WriteLine("NO_GAME"); return 2; }
        var start = new ProcessStartInfo(args[0], "--ocr-rows") {
            UseShellExecute=false, CreateNoWindow=true,
            RedirectStandardInput=true, RedirectStandardOutput=true,
            StandardOutputEncoding=Encoding.UTF8
        };
        using(var worker = Process.Start(start)) {
            PanelReader.Recognizer=worker;
            try {
                var first=worker.StandardOutput.ReadLine() ?? "MODEL_ERROR 无法加载模型";
                Console.WriteLine(first);
                if(!first.StartsWith("MODEL "))return 3;
                PanelReader.Run(games[0].MainWindowHandle,games[0].Id);
                return 0;
            } finally { worker.StandardInput.Close(); worker.WaitForExit(); }
        }
    }
}

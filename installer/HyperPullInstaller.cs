// HyperPull v12.0.1 — Shareable Single-File Portable Windows Installer & Uninstaller
// Pure C# 5.0 (compiles natively with Windows .NET Framework 4.x csc.exe — Zero external packager required!)
// Embeds: HyperPull.exe, extension.zip, extension-firefox.zip, Uninstall_HyperPull.cmd, hyperpull.ico
using Microsoft.Win32;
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

namespace HyperPullSetup
{
    internal sealed class SetupForm : Form
    {
        private const string AppVersion = "12.0.1";
        private readonly string _installDir;
        private readonly CheckBox _chkDesktop;
        private readonly CheckBox _chkStartup;
        private readonly CheckBox _chkDeps;
        private readonly CheckBox _chkLaunch;
        private readonly Button _btnInstall;
        private readonly Button _btnUninstall;
        private readonly Button _btnClose;
        private readonly ProgressBar _progress;
        private readonly TextBox _logBox;
        private readonly Label _statusLbl;
        private bool _busy;

        public SetupForm(bool autoUninstall)
        {
            string localApp = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
            _installDir = Path.Combine(localApp, "HyperPull", "App");

            this.Text = "HyperPull v12.0.1 — Portable Installer & Uninstaller";
            this.ClientSize = new Size(560, 445);
            this.FormBorderStyle = FormBorderStyle.FixedDialog;
            this.MaximizeBox = false;
            this.StartPosition = FormStartPosition.CenterScreen;
            this.BackColor = Color.FromArgb(5, 18, 48);      // Sanzo Wada Deep Indigo #051230
            this.ForeColor = Color.FromArgb(248, 242, 200);  // Sulphur Off-White #F8F2C8
            this.Font = new Font("Segoe UI", 9.5f);

            try
            {
                Assembly asm = Assembly.GetExecutingAssembly();
                using (Stream s = asm.GetManifestResourceStream("hyperpull.ico"))
                {
                    if (s != null) this.Icon = new Icon(s);
                }
            }
            catch { }

            // Header Strip (Dark Tyrian Blue #12354E)
            Panel header = new Panel();
            header.Dock = DockStyle.Top;
            header.Height = 68;
            header.BackColor = Color.FromArgb(18, 53, 78);
            header.Padding = new Padding(18, 12, 18, 10);

            Label title = new Label();
            title.Text = "HyperPull v12.0.1 — Turbo Download Studio";
            title.Font = new Font("Segoe UI", 13.5f, FontStyle.Bold);
            title.ForeColor = Color.FromArgb(248, 242, 200);
            title.AutoSize = true;
            title.Location = new Point(18, 12);

            Label sub = new Label();
            sub.Text = "Zero-UAC Portable Installer  •  Installs App, Browser Extensions, Shortcuts & Optional Tools";
            sub.Font = new Font("Segoe UI", 8.5f);
            sub.ForeColor = Color.FromArgb(169, 189, 200);
            sub.AutoSize = true;
            sub.Location = new Point(18, 40);

            header.Controls.Add(title);
            header.Controls.Add(sub);
            this.Controls.Add(header);

            Label destLbl = new Label();
            destLbl.Text = "Install Location:  " + _installDir;
            destLbl.Font = new Font("Consolas", 8.5f);
            destLbl.ForeColor = Color.FromArgb(188, 228, 229);
            destLbl.Location = new Point(18, 82);
            destLbl.Size = new Size(524, 18);
            this.Controls.Add(destLbl);

            _chkDesktop = MakeCheck("Create Desktop & Start Menu shortcuts (instant launch)", true, 18, 108);
            _chkStartup = MakeCheck("Start HyperPull automatically in System Tray with Windows", true, 18, 134);
            _chkDeps = MakeCheck("Auto-install missing CLI dependencies via winget (FFmpeg, yt-dlp, aria2c)", true, 18, 160);
            _chkLaunch = MakeCheck("Launch HyperPull immediately after installation", true, 18, 186);

            this.Controls.Add(_chkDesktop);
            this.Controls.Add(_chkStartup);
            this.Controls.Add(_chkDeps);
            this.Controls.Add(_chkLaunch);

            _statusLbl = new Label();
            _statusLbl.Text = "Ready to install. No administrator (UAC) elevation required.";
            _statusLbl.ForeColor = Color.FromArgb(120, 205, 208);
            _statusLbl.Font = new Font("Segoe UI", 9f, FontStyle.Bold);
            _statusLbl.Location = new Point(18, 220);
            _statusLbl.Size = new Size(524, 20);
            this.Controls.Add(_statusLbl);

            _progress = new ProgressBar();
            _progress.Location = new Point(18, 244);
            _progress.Size = new Size(524, 14);
            _progress.Minimum = 0;
            _progress.Maximum = 100;
            this.Controls.Add(_progress);

            _logBox = new TextBox();
            _logBox.Multiline = true;
            _logBox.ReadOnly = true;
            _logBox.ScrollBars = ScrollBars.Vertical;
            _logBox.BackColor = Color.FromArgb(11, 33, 62);
            _logBox.ForeColor = Color.FromArgb(188, 228, 229);
            _logBox.BorderStyle = BorderStyle.FixedSingle;
            _logBox.Font = new Font("Consolas", 8.5f);
            _logBox.Location = new Point(18, 268);
            _logBox.Size = new Size(524, 112);
            this.Controls.Add(_logBox);

            _btnInstall = new Button();
            _btnInstall.Text = "Install HyperPull v12.0.1";
            _btnInstall.BackColor = Color.FromArgb(0, 147, 165); // Cerulean Blue #0093A5
            _btnInstall.ForeColor = Color.FromArgb(5, 18, 48);
            _btnInstall.FlatStyle = FlatStyle.Flat;
            _btnInstall.FlatAppearance.BorderSize = 0;
            _btnInstall.Font = new Font("Segoe UI", 9.5f, FontStyle.Bold);
            _btnInstall.Location = new Point(18, 394);
            _btnInstall.Size = new Size(195, 34);
            _btnInstall.Click += OnInstallClick;
            this.Controls.Add(_btnInstall);

            _btnUninstall = new Button();
            _btnUninstall.Text = "Uninstall";
            _btnUninstall.BackColor = Color.FromArgb(217, 102, 41); // English Red #D96629
            _btnUninstall.ForeColor = Color.FromArgb(5, 18, 48);
            _btnUninstall.FlatStyle = FlatStyle.Flat;
            _btnUninstall.FlatAppearance.BorderSize = 0;
            _btnUninstall.Font = new Font("Segoe UI", 9f, FontStyle.Bold);
            _btnUninstall.Location = new Point(223, 394);
            _btnUninstall.Size = new Size(115, 34);
            _btnUninstall.Click += OnUninstallClick;
            this.Controls.Add(_btnUninstall);

            _btnClose = new Button();
            _btnClose.Text = "Close";
            _btnClose.BackColor = Color.FromArgb(18, 53, 78);
            _btnClose.ForeColor = Color.FromArgb(248, 242, 200);
            _btnClose.FlatStyle = FlatStyle.Flat;
            _btnClose.FlatAppearance.BorderColor = Color.FromArgb(45, 63, 75);
            _btnClose.Location = new Point(442, 394);
            _btnClose.Size = new Size(100, 34);
            _btnClose.Click += delegate { this.Close(); };
            this.Controls.Add(_btnClose);

            if (autoUninstall)
            {
                this.Shown += delegate { OnUninstallClick(null, EventArgs.Empty); };
            }
        }

        private CheckBox MakeCheck(string text, bool isChecked, int x, int y)
        {
            CheckBox cb = new CheckBox();
            cb.Text = text;
            cb.Checked = isChecked;
            cb.ForeColor = Color.FromArgb(248, 242, 200);
            cb.AutoSize = true;
            cb.Location = new Point(x, y);
            return cb;
        }

        private void Log(string msg)
        {
            if (this.IsDisposed) return;
            this.BeginInvoke(new MethodInvoker(delegate
            {
                _logBox.AppendText(msg + Environment.NewLine);
            }));
        }

        private void SetProgress(int pct, string status)
        {
            if (this.IsDisposed) return;
            this.BeginInvoke(new MethodInvoker(delegate
            {
                _progress.Value = Math.Max(0, Math.Min(100, pct));
                _statusLbl.Text = status;
            }));
        }

        private void SetBusy(bool busy)
        {
            _busy = busy;
            if (this.IsDisposed) return;
            this.BeginInvoke(new MethodInvoker(delegate
            {
                _btnInstall.Enabled = !busy;
                _btnUninstall.Enabled = !busy;
                _chkDesktop.Enabled = !busy;
                _chkStartup.Enabled = !busy;
                _chkDeps.Enabled = !busy;
                _chkLaunch.Enabled = !busy;
            }));
        }

        private static void KillRunningHyperPull()
        {
            string[] procs = new string[] { "HyperPull", "hyperpull-core", "hyperpull-host" };
            foreach (string name in procs)
            {
                try
                {
                    Process[] list = Process.GetProcessesByName(name);
                    foreach (Process p in list)
                    {
                        try { p.Kill(); p.WaitForExit(1500); } catch { }
                    }
                }
                catch { }
            }
        }

        private static bool ExtractEmbeddedResource(string resName, string destPath)
        {
            Assembly asm = Assembly.GetExecutingAssembly();
            using (Stream src = asm.GetManifestResourceStream(resName))
            {
                if (src == null) return false;
                Directory.CreateDirectory(Path.GetDirectoryName(destPath));
                using (FileStream dst = new FileStream(destPath, FileMode.Create, FileAccess.Write, FileShare.None))
                {
                    src.CopyTo(dst);
                }
                return true;
            }
        }

        private static void ExtractEmbeddedZip(string resName, string destDir)
        {
            Assembly asm = Assembly.GetExecutingAssembly();
            using (Stream src = asm.GetManifestResourceStream(resName))
            {
                if (src == null) return;
                Directory.CreateDirectory(destDir);
                using (ZipArchive za = new ZipArchive(src, ZipArchiveMode.Read))
                {
                    foreach (ZipArchiveEntry entry in za.Entries)
                    {
                        if (string.IsNullOrEmpty(entry.Name)) continue;
                        string cleanRel = entry.FullName.Replace('/', Path.DirectorySeparatorChar).TrimStart(Path.DirectorySeparatorChar);
                        if (cleanRel.Contains("..")) continue;
                        string outPath = Path.Combine(destDir, cleanRel);
                        Directory.CreateDirectory(Path.GetDirectoryName(outPath));
                        entry.ExtractToFile(outPath, true);
                    }
                }
            }
        }

        private static bool IsToolOnPathOrWinGet(string exeName)
        {
            try
            {
                string pathEnv = Environment.GetEnvironmentVariable("PATH") ?? "";
                foreach (string dir in pathEnv.Split(';'))
                {
                    if (string.IsNullOrWhiteSpace(dir)) continue;
                    string cand = Path.Combine(dir.Trim(), exeName);
                    if (File.Exists(cand)) return true;
                }
                string wgLinks = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), @"Microsoft\WinGet\Links", exeName);
                if (File.Exists(wgLinks)) return true;
            }
            catch { }
            return false;
        }

        private void TryInstallWingetPackage(string exeName, string pkgId, string label)
        {
            if (IsToolOnPathOrWinGet(exeName))
            {
                Log("[OK] " + label + " already installed.");
                return;
            }
            Log("[DEPS] Installing " + label + " (" + pkgId + ") via winget...");
            try
            {
                ProcessStartInfo psi = new ProcessStartInfo();
                psi.FileName = "winget.exe";
                psi.Arguments = "install --id " + pkgId + " -e --silent --accept-source-agreements --accept-package-agreements";
                psi.UseShellExecute = false;
                psi.CreateNoWindow = true;
                psi.RedirectStandardOutput = true;
                psi.RedirectStandardError = true;
                using (Process p = Process.Start(psi))
                {
                    if (p != null)
                    {
                        p.WaitForExit(120000);
                        Log(p.ExitCode == 0
                            ? "[OK] Installed " + label + "."
                            : "[INFO] " + label + " winget exit " + p.ExitCode + " (optional, can install later).");
                    }
                }
            }
            catch (Exception ex)
            {
                Log("[INFO] Skipped " + label + " (" + ex.Message + ")");
            }
        }

        private void OnInstallClick(object sender, EventArgs e)
        {
            if (_busy) return;
            bool doDesktop = _chkDesktop.Checked;
            bool doStartup = _chkStartup.Checked;
            bool doDeps = _chkDeps.Checked;
            bool doLaunch = _chkLaunch.Checked;

            SetBusy(true);
            _logBox.Clear();

            ThreadPool.QueueUserWorkItem(delegate
            {
                try
                {
                    SetProgress(10, "Stopping any running HyperPull processes...");
                    Log("[1/6] Stopping existing HyperPull processes...");
                    KillRunningHyperPull();
                    Thread.Sleep(400);

                    SetProgress(28, "Extracting HyperPull v12.0.1 single-EXE & companion extensions...");
                    Log("[2/6] Extracting application payload to " + _installDir);
                    Directory.CreateDirectory(_installDir);
                    string appExe = Path.Combine(_installDir, "HyperPull.exe");
                    if (!ExtractEmbeddedResource("HyperPull.exe", appExe))
                    {
                        throw new InvalidOperationException("Embedded HyperPull.exe payload missing. Rebuild via Build_Portable_Installer.cmd.");
                    }
                    ExtractEmbeddedResource("hyperpull.ico", Path.Combine(_installDir, "hyperpull.ico"));
                    ExtractEmbeddedResource("Uninstall_HyperPull.cmd", Path.Combine(_installDir, "Uninstall_HyperPull.cmd"));
                    ExtractEmbeddedZip("extension.zip", Path.Combine(_installDir, "extension"));
                    ExtractEmbeddedZip("extension-firefox.zip", Path.Combine(_installDir, "extension-firefox"));
                    Log("[OK] Extracted HyperPull.exe, Chrome/Edge MV3 extension & Firefox add-on.");

                    SetProgress(46, "Preparing runtime & registering Native Messaging bridges...");
                    Log("[3/6] Extracting runtime & registering Add/Remove Programs + Browser Bridges...");
                    try
                    {
                        ProcessStartInfo prPsi = new ProcessStartInfo();
                        prPsi.FileName = appExe;
                        prPsi.Arguments = "--prepare-runtime";
                        prPsi.UseShellExecute = false;
                        prPsi.CreateNoWindow = true;
                        using (Process pr = Process.Start(prPsi)) { if (pr != null) pr.WaitForExit(10000); }
                    }
                    catch { }
                    string localApp = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
                    string rtDir = Path.Combine(localApp, "HyperPull", "Runtime", "v" + AppVersion);
                    string hostExe = Path.Combine(rtDir, "hyperpull-host.exe");
                    string hostEsc = hostExe.Replace("\\", "\\\\");

                    string ffJsonPath = Path.Combine(_installDir, "io.hyperpull.bridge.firefox.json");
                    File.WriteAllText(ffJsonPath,
                        "{\r\n  \"name\": \"io.hyperpull.bridge\",\r\n  \"description\": \"HyperPull Secure Native Messaging Host (Firefox)\",\r\n  \"path\": \"" + hostEsc + "\",\r\n  \"type\": \"stdio\",\r\n  \"allowed_extensions\": [\"hyperpull@hyperpull.local\"]\r\n}\r\n");

                    string crJsonPath = Path.Combine(_installDir, "io.hyperpull.bridge.json");
                    if (!File.Exists(crJsonPath))
                    {
                        File.WriteAllText(crJsonPath,
                            "{\r\n  \"name\": \"io.hyperpull.bridge\",\r\n  \"description\": \"HyperPull Secure Native Messaging Host\",\r\n  \"path\": \"" + hostEsc + "\",\r\n  \"type\": \"stdio\",\r\n  \"allowed_origins\": [\"chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/\"]\r\n}\r\n");
                    }

                    using (RegistryKey rk = Registry.CurrentUser.CreateSubKey(@"Software\Mozilla\NativeMessagingHosts\io.hyperpull.bridge"))
                    {
                        if (rk != null) rk.SetValue("", ffJsonPath);
                    }
                    string[] crKeys = new string[]
                    {
                        @"Software\Google\Chrome\NativeMessagingHosts\io.hyperpull.bridge",
                        @"Software\Microsoft\Edge\NativeMessagingHosts\io.hyperpull.bridge",
                        @"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts\io.hyperpull.bridge"
                    };
                    foreach (string k in crKeys)
                    {
                        using (RegistryKey rk = Registry.CurrentUser.CreateSubKey(k))
                        {
                            if (rk != null) rk.SetValue("", crJsonPath);
                        }
                    }

                    using (RegistryKey un = Registry.CurrentUser.CreateSubKey(@"Software\Microsoft\Windows\CurrentVersion\Uninstall\HyperPull"))
                    {
                        if (un != null)
                        {
                            un.SetValue("DisplayName", "HyperPull Turbo Download Studio");
                            un.SetValue("DisplayVersion", AppVersion);
                            un.SetValue("Publisher", "HyperPull Project");
                            un.SetValue("InstallLocation", _installDir);
                            un.SetValue("DisplayIcon", appExe + ",0");
                            un.SetValue("UninstallString", "\"" + Path.Combine(_installDir, "Uninstall_HyperPull.cmd") + "\"");
                            un.SetValue("NoModify", 1, RegistryValueKind.DWord);
                            un.SetValue("NoRepair", 1, RegistryValueKind.DWord);
                        }
                    }

                    SetProgress(62, "Creating Desktop & Start Menu shortcuts...");
                    Log("[4/6] Creating Start Menu" + (doDesktop ? " & Desktop" : "") + " shortcuts...");
                    ProcessStartInfo scPsi = new ProcessStartInfo();
                    scPsi.FileName = appExe;
                    scPsi.Arguments = doDesktop ? "--install-shortcuts" : "--install-startmenu";
                    scPsi.UseShellExecute = false;
                    scPsi.CreateNoWindow = true;
                    using (Process p = Process.Start(scPsi))
                    {
                        if (p != null) p.WaitForExit(5000);
                    }

                    if (doStartup)
                    {
                        using (RegistryKey runKey = Registry.CurrentUser.CreateSubKey(@"Software\Microsoft\Windows\CurrentVersion\Run"))
                        {
                            if (runKey != null) runKey.SetValue("HyperPull", "\"" + appExe + "\"");
                        }
                        Log("[OK] Registered Windows Startup auto-launch.");
                    }

                    if (doDeps)
                    {
                        SetProgress(76, "Checking & installing optional CLI tools (FFmpeg, yt-dlp, aria2c)...");
                        Log("[5/6] Checking optional media & BitTorrent CLI dependencies...");
                        TryInstallWingetPackage("ffmpeg.exe", "Gyan.FFmpeg", "FFmpeg (H.265 / NVENC & Muxing)");
                        TryInstallWingetPackage("yt-dlp.exe", "yt-dlp.yt-dlp", "yt-dlp (1,000+ Video Sites)");
                        TryInstallWingetPackage("aria2c.exe", "aria2.aria2", "aria2c (BitTorrent / Magnet)");
                    }
                    else
                    {
                        Log("[5/6] Skipped optional CLI dependencies per user selection.");
                    }

                    SetProgress(100, "HyperPull v12.0.1 installed successfully!");
                    Log("[6/6] Installation complete! Chrome/Edge extension: " + Path.Combine(_installDir, "extension"));
                    if (doLaunch)
                    {
                        ProcessStartInfo lp = new ProcessStartInfo();
                        lp.FileName = appExe;
                        lp.WorkingDirectory = _installDir;
                        lp.UseShellExecute = true;
                        Process.Start(lp);
                        Log("[OK] Launched HyperPull v12.0.1.");
                    }
                }
                catch (Exception ex)
                {
                    SetProgress(0, "Installation failed.");
                    Log("[ERROR] " + ex.Message);
                }
                finally
                {
                    SetBusy(false);
                }
            });
        }

        private void OnUninstallClick(object sender, EventArgs e)
        {
            if (_busy) return;
            SetBusy(true);
            _logBox.Clear();

            ThreadPool.QueueUserWorkItem(delegate
            {
                try
                {
                    SetProgress(20, "Stopping HyperPull background processes...");
                    Log("[1/4] Stopping running HyperPull processes...");
                    KillRunningHyperPull();
                    Thread.Sleep(400);

                    SetProgress(45, "Removing Desktop & Start Menu shortcuts...");
                    Log("[2/4] Removing Desktop, Start Menu & Startup shortcuts...");
                    string[] lnks = new string[]
                    {
                        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), "HyperPull.lnk"),
                        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs), "HyperPull.lnk"),
                        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Startup), "HyperPull.lnk")
                    };
                    foreach (string l in lnks)
                    {
                        try { if (File.Exists(l)) File.Delete(l); } catch { }
                    }

                    SetProgress(70, "Cleaning Windows Registry entries...");
                    Log("[3/4] Removing Startup, Uninstall & Browser Native Messaging keys...");
                    try
                    {
                        using (RegistryKey rk = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Run", true))
                        {
                            if (rk != null) rk.DeleteValue("HyperPull", false);
                        }
                    }
                    catch { }
                    string[] delKeys = new string[]
                    {
                        @"Software\Microsoft\Windows\CurrentVersion\Uninstall\HyperPull",
                        @"Software\Google\Chrome\NativeMessagingHosts\io.hyperpull.bridge",
                        @"Software\Microsoft\Edge\NativeMessagingHosts\io.hyperpull.bridge",
                        @"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts\io.hyperpull.bridge",
                        @"Software\Mozilla\NativeMessagingHosts\io.hyperpull.bridge"
                    };
                    foreach (string dk in delKeys)
                    {
                        try { Registry.CurrentUser.DeleteSubKeyTree(dk, false); } catch { }
                    }

                    SetProgress(90, "Deleting application files...");
                    Log("[4/4] Cleaning " + _installDir + " (your downloaded files are untouched)...");
                    try { if (Directory.Exists(_installDir)) Directory.Delete(_installDir, true); } catch { }
                    string rtRoot = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "HyperPull", "Runtime");
                    try { if (Directory.Exists(rtRoot)) Directory.Delete(rtRoot, true); } catch { }

                    SetProgress(100, "HyperPull uninstalled cleanly.");
                    Log("[DONE] HyperPull removed. Your Downloads folder was preserved.");
                }
                catch (Exception ex)
                {
                    SetProgress(0, "Uninstall encountered an error.");
                    Log("[ERROR] " + ex.Message);
                }
                finally
                {
                    SetBusy(false);
                }
            });
        }
    }

    internal static class Program
    {
        [STAThread]
        private static void Main(string[] args)
        {
            bool autoUninstall = false;
            if (args != null && args.Length > 0)
            {
                string a = args[0].Trim().ToLowerInvariant();
                if (a == "--uninstall" || a == "/uninstall") autoUninstall = true;
            }
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            Application.Run(new SetupForm(autoUninstall));
        }
    }
}

using System;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using Microsoft.Win32;
using System.Net;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Windows.Forms;

namespace HyperPullTray
{
    internal sealed class ProcessJobGuard : IDisposable
    {
        private IntPtr _handle;

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
        private static extern IntPtr CreateJobObject(IntPtr lpJobAttributes, string lpName);

        [DllImport("kernel32.dll")]
        private static extern bool SetInformationJobObject(IntPtr hJob, int infoType, IntPtr lpJobObjectInfo, uint cbJobObjectInfoLength);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool AssignProcessToJobObject(IntPtr hJob, IntPtr hProcess);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool CloseHandle(IntPtr hObject);

        [StructLayout(LayoutKind.Sequential)]
        private struct JOBOBJECT_BASIC_LIMIT_INFORMATION
        {
            public long PerProcessUserTimeLimit;
            public long PerJobUserTimeLimit;
            public uint LimitFlags;
            public UIntPtr MinimumWorkingSetSize;
            public UIntPtr MaximumWorkingSetSize;
            public uint ActiveProcessLimit;
            public UIntPtr Affinity;
            public uint PriorityClass;
            public uint SchedulingClass;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct IO_COUNTERS
        {
            public ulong ReadOperationCount;
            public ulong WriteOperationCount;
            public ulong OtherOperationCount;
            public ulong ReadTransferCount;
            public ulong WriteTransferCount;
            public ulong OtherTransferCount;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct JOBOBJECT_EXTENDED_LIMIT_INFORMATION
        {
            public JOBOBJECT_BASIC_LIMIT_INFORMATION BasicLimitInformation;
            public IO_COUNTERS IoInfo;
            public UIntPtr ProcessMemoryLimit;
            public UIntPtr JobMemoryLimit;
            public UIntPtr PeakProcessMemoryUsed;
            public UIntPtr PeakJobMemoryUsed;
        }

        public ProcessJobGuard()
        {
            _handle = CreateJobObject(IntPtr.Zero, null);
            if (_handle == IntPtr.Zero) return;

            JOBOBJECT_EXTENDED_LIMIT_INFORMATION info = new JOBOBJECT_EXTENDED_LIMIT_INFORMATION();
            info.BasicLimitInformation.LimitFlags = 0x2000;

            int length = Marshal.SizeOf(typeof(JOBOBJECT_EXTENDED_LIMIT_INFORMATION));
            IntPtr ptr = Marshal.AllocHGlobal(length);
            try
            {
                Marshal.StructureToPtr(info, ptr, false);
                SetInformationJobObject(_handle, 9, ptr, (uint)length);
            }
            finally
            {
                Marshal.FreeHGlobal(ptr);
            }
        }

        public void AddProcess(Process proc)
        {
            if (_handle != IntPtr.Zero && proc != null && !proc.HasExited)
            {
                AssignProcessToJobObject(_handle, proc.Handle);
            }
        }

        public void Dispose()
        {
            if (_handle != IntPtr.Zero)
            {
                CloseHandle(_handle);
                _handle = IntPtr.Zero;
            }
        }
    }


    internal sealed class ClipboardWatcherWindow : NativeWindow, IDisposable
    {
        private const int WM_CLIPBOARDUPDATE = 0x031D;

        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool AddClipboardFormatListener(IntPtr hwnd);

        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool RemoveClipboardFormatListener(IntPtr hwnd);

        public event Action ClipboardChanged;

        public ClipboardWatcherWindow()
        {
            CreateParams cp = new CreateParams();
            cp.Caption = "HyperPullClipboardSink";
            CreateHandle(cp);
            AddClipboardFormatListener(this.Handle);
        }

        protected override void WndProc(ref Message m)
        {
            if (m.Msg == WM_CLIPBOARDUPDATE)
            {
                Action handler = ClipboardChanged;
                if (handler != null) handler();
            }
            base.WndProc(ref m);
        }

        public void Dispose()
        {
            if (this.Handle != IntPtr.Zero)
            {
                RemoveClipboardFormatListener(this.Handle);
                DestroyHandle();
            }
        }
    }



    internal static class RuntimeExtractor
    {
        public const string RuntimeVersion = "12.1.1";

        public static string EnsureRuntimeDir()
        {
            string exeDir = AppDomain.CurrentDomain.BaseDirectory;
            string localCore = Path.Combine(exeDir, "hyperpull-core.exe");
            Assembly asm = Assembly.GetExecutingAssembly();
            bool hasEmbeddedCore = asm.GetManifestResourceInfo("hyperpull-core.exe") != null;

            if (hasEmbeddedCore)
            {
                string localApp = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
                string rtDir = Path.Combine(localApp, "HyperPull", "Runtime", "v" + RuntimeVersion);
                string stampFile = Path.Combine(rtDir, "version.stamp");
                string rtCore = Path.Combine(rtDir, "hyperpull-core.exe");
                if (File.Exists(stampFile) && File.Exists(rtCore))
                {
                    try
                    {
                        if (File.ReadAllText(stampFile).Trim() == RuntimeVersion)
                        {
                            return rtDir;
                        }
                    }
                    catch { }
                }

                Directory.CreateDirectory(rtDir);
                string[] resNames = new string[] { "hyperpull-core.exe", "hyperpull-host.exe", "hyperpull-cli.exe", "hyperpull.ico" };
                foreach (string resName in resNames)
                {
                    ExtractResourceIfPresent(asm, resName, Path.Combine(rtDir, resName));
                }
                try { File.WriteAllText(stampFile, RuntimeVersion); } catch { }
                return rtDir;
            }

            if (File.Exists(localCore))
            {
                return exeDir;
            }
            return exeDir;
        }

        private static void ExtractResourceIfPresent(Assembly asm, string resName, string destPath)
        {
            try
            {
                using (Stream src = asm.GetManifestResourceStream(resName))
                {
                    if (src == null) return;
                    string tmp = destPath + ".tmp";
                    using (FileStream dst = new FileStream(tmp, FileMode.Create, FileAccess.Write, FileShare.None))
                    {
                        src.CopyTo(dst);
                    }
                    if (File.Exists(destPath))
                    {
                        try { File.Delete(destPath); } catch { return; }
                    }
                    File.Move(tmp, destPath);
                }
            }
            catch { }
        }
    }

    internal static class DashboardLauncher
    {
        public static string EscapeJsonString(string raw)
        {
            if (string.IsNullOrEmpty(raw)) return "";
            StringBuilder sb = new StringBuilder(raw.Length + 8);
            for (int i = 0; i < raw.Length; i++)
            {
                char c = raw[i];
                if (c == '\\') sb.Append("\\\\");
                else if (c == '"') sb.Append("\\\"");
                else if (c == '\r') sb.Append("\\r");
                else if (c == '\n') sb.Append("\\n");
                else if (c == '\t') sb.Append("\\t");
                else if (c >= 0x20) sb.Append(c);
            }
            return sb.ToString();
        }

        public static void OpenAppWindow(string baseUrl, string token)
        {
            string url = string.IsNullOrEmpty(token)
                ? baseUrl
                : string.Format("{0}/?token={1}", baseUrl, Uri.EscapeDataString(token));
            string localApp = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
            string profileDir = Path.Combine(localApp, "HyperPull", "AppShellProfile_v90");
            try { Directory.CreateDirectory(profileDir); } catch { }

            string[] browsers = new string[]
            {
                Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86), @"Microsoft\Edge\Application\msedge.exe"),
                Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), @"Google\Chrome\Application\chrome.exe"),
                Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86), @"Google\Chrome\Application\chrome.exe"),
                Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), @"BraveSoftware\Brave-Browser\Application\brave.exe")
            };

            foreach (string browser in browsers)
            {
                if (File.Exists(browser))
                {
                    try
                    {
                        ProcessStartInfo psi = new ProcessStartInfo();
                        psi.FileName = browser;
                        psi.Arguments = string.Format("--app=\"{0}\" --user-data-dir=\"{1}\" --no-first-run --no-default-browser-check --window-size=1260,800", url, profileDir);
                        psi.UseShellExecute = true;
                        Process.Start(psi);
                        return;
                    }
                    catch { }
                }
            }

            try
            {
                Process.Start(url);
            }
            catch { }
        }
    }

    internal sealed class MiniActiveItem
    {
        public string Name;
        public float Progress;
        public string SpeedText;
    }

    internal sealed class MiniDropWidgetForm : Form
    {
        private readonly Action _onOpenDashboard;
        private readonly Func<string, bool> _onDropUrl;
        private readonly Func<string, bool> _onDropFile;
        private readonly Action _onPauseAll;
        private readonly Action _onResumeAll;
        private bool _dragging;
        private bool _dragHover;
        private Point _dragCursorStart;
        private Point _dragFormStart;

        private int _activeCount;
        private long _totalBps;
        private string _flashMessage = "";
        private int _flashTicks;
        private MiniActiveItem[] _topItems = new MiniActiveItem[0];

        public MiniDropWidgetForm(
            Action onOpenDashboard,
            Func<string, bool> onDropUrl,
            Func<string, bool> onDropFile,
            Action onPauseAll,
            Action onResumeAll)
        {
            _onOpenDashboard = onOpenDashboard;
            _onDropUrl = onDropUrl;
            _onDropFile = onDropFile;
            _onPauseAll = onPauseAll;
            _onResumeAll = onResumeAll;

            this.FormBorderStyle = FormBorderStyle.None;
            this.ShowInTaskbar = false;
            this.TopMost = true;
            this.StartPosition = FormStartPosition.Manual;
            this.Width = 320;
            this.Height = 166;
            this.BackColor = Color.FromArgb(5, 18, 48);
            this.Opacity = 0.96;
            this.AllowDrop = true;
            this.DoubleBuffered = true;

            Rectangle wa = Screen.PrimaryScreen.WorkingArea;
            this.Location = new Point(wa.Right - this.Width - 18, wa.Bottom - this.Height - 18);

            ContextMenuStrip ctx = new ContextMenuStrip();
            ctx.Items.Add("Open HyperPull Dashboard", null, delegate { if (_onOpenDashboard != null) _onOpenDashboard(); });
            ctx.Items.Add("Pause All Downloads", null, delegate { if (_onPauseAll != null) _onPauseAll(); });
            ctx.Items.Add("Resume All Downloads", null, delegate { if (_onResumeAll != null) _onResumeAll(); });
            ctx.Items.Add(new ToolStripSeparator());
            ctx.Items.Add("Hide 320px Mini-Widget", null, delegate { this.Hide(); });
            this.ContextMenuStrip = ctx;

            this.MouseDown += OnWidgetMouseDown;
            this.MouseMove += OnWidgetMouseMove;
            this.MouseUp += OnWidgetMouseUp;
            this.DoubleClick += delegate { if (_onOpenDashboard != null) _onOpenDashboard(); };
            this.Paint += OnPaintWidget;
            this.DragEnter += OnWidgetDragEnter;
            this.DragLeave += delegate { _dragHover = false; this.Invalidate(); };
            this.DragDrop += OnWidgetDragDrop;
        }

        private static string MiddleTruncate(string s, int maxLen)
        {
            if (string.IsNullOrEmpty(s) || s.Length <= maxLen) return s ?? "";
            int keepEnd = Math.Min(12, maxLen / 3);
            int keepStart = maxLen - keepEnd - 3;
            if (keepStart < 4) return s.Substring(0, maxLen);
            return s.Substring(0, keepStart) + "..." + s.Substring(s.Length - keepEnd);
        }

        private void OnPaintWidget(object sender, PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.Clear(_dragHover ? Color.FromArgb(18, 53, 78) : Color.FromArgb(5, 18, 48));

            Color hairline = Color.FromArgb(45, 63, 75);
            Color tyrian = Color.FromArgb(18, 53, 78);
            Color sulphur = Color.FromArgb(248, 242, 200);
            Color ash = Color.FromArgb(169, 189, 200);
            Color benzol = Color.FromArgb(0, 151, 141);
            Color cerulean = Color.FromArgb(0, 147, 165);

            using (SolidBrush hdrBrush = new SolidBrush(tyrian))
            {
                g.FillRectangle(hdrBrush, 1, 1, this.Width - 2, 34);
            }
            using (Pen hp = new Pen(hairline, 1f))
            {
                g.DrawLine(hp, 0, 35, this.Width, 35);
            }

            using (Font fBold = new Font("Segoe UI", 8.5f, FontStyle.Bold))
            using (Font fMono = new Font("Consolas", 9f, FontStyle.Bold))
            using (Font fRow = new Font("Segoe UI", 8f, FontStyle.Regular))
            using (Font fSmall = new Font("Consolas", 7.5f, FontStyle.Regular))
            using (SolidBrush bSulphur = new SolidBrush(sulphur))
            using (SolidBrush bAsh = new SolidBrush(ash))
            using (SolidBrush bBenzol = new SolidBrush(benzol))
            using (SolidBrush bCerulean = new SolidBrush(cerulean))
            using (SolidBrush bTrack = new SolidBrush(hairline))
            {
                string hdrLeft = _activeCount > 0
                    ? string.Format("HYPERPULL  |  {0} ACTIVE", _activeCount)
                    : "HYPERPULL v12.0  |  IDLE";
                g.DrawString(hdrLeft, fBold, bSulphur, 10, 10);

                string spdStr = string.Format("{0:0.00} MB/s", _totalBps / 1048576.0);
                SizeF sz = g.MeasureString(spdStr, fMono);
                g.DrawString(spdStr, fMono, _totalBps > 0 ? bBenzol : bAsh, this.Width - sz.Width - 10, 9);

                int y = 43;
                if (_topItems != null && _topItems.Length > 0)
                {
                    int limit = Math.Min(3, _topItems.Length);
                    for (int i = 0; i < limit; i++)
                    {
                        MiniActiveItem item = _topItems[i];
                        string nm = MiddleTruncate(item.Name, 28);
                        g.DrawString(nm, fRow, bSulphur, 10, y);
                        string sp = item.SpeedText ?? "";
                        SizeF ssz = g.MeasureString(sp, fSmall);
                        g.DrawString(sp, fSmall, bAsh, this.Width - ssz.Width - 10, y + 1);

                        int barY = y + 16;
                        int barW = this.Width - 20;
                        g.FillRectangle(bTrack, 10, barY, barW, 4);
                        int fillW = (int)(barW * Math.Max(0f, Math.Min(1f, item.Progress)));
                        if (fillW > 0) g.FillRectangle(bCerulean, 10, barY, fillW, 4);
                        y += 28;
                    }
                }
                else
                {
                    g.DrawString("No active transfers - double-click to open", fRow, bAsh, 10, 68);
                }

                int dropY = this.Height - 32;
                using (Pen dashPen = new Pen(_dragHover ? cerulean : hairline, 1f))
                {
                    dashPen.DashStyle = System.Drawing.Drawing2D.DashStyle.Dash;
                    g.DrawRectangle(dashPen, 10, dropY, this.Width - 20, 22);
                }
                string dropText = !string.IsNullOrEmpty(_flashMessage)
                    ? _flashMessage
                    : (_dragHover ? "Release to queue in HyperPull" : "Drop URL, .torrent, .ef2, or .txt here");
                g.DrawString(dropText, fSmall, _dragHover ? bBenzol : bAsh, 18, dropY + 5);
            }

            using (Pen borderPen = new Pen(_dragHover ? cerulean : hairline, 1f))
            {
                g.DrawRectangle(borderPen, 0, 0, this.Width - 1, this.Height - 1);
            }
        }

        private void OnWidgetMouseDown(object sender, MouseEventArgs e)
        {
            if (e.Button == MouseButtons.Left)
            {
                _dragging = true;
                _dragCursorStart = Cursor.Position;
                _dragFormStart = this.Location;
            }
        }

        private void OnWidgetMouseMove(object sender, MouseEventArgs e)
        {
            if (_dragging)
            {
                Point diff = Point.Subtract(Cursor.Position, new Size(_dragCursorStart));
                this.Location = Point.Add(_dragFormStart, new Size(diff));
            }
        }

        private void OnWidgetMouseUp(object sender, MouseEventArgs e)
        {
            _dragging = false;
        }

        private void OnWidgetDragEnter(object sender, DragEventArgs e)
        {
            if (e.Data.GetDataPresent(DataFormats.FileDrop) ||
                e.Data.GetDataPresent(DataFormats.UnicodeText) ||
                e.Data.GetDataPresent(DataFormats.Text))
            {
                e.Effect = DragDropEffects.Copy;
                _dragHover = true;
                this.Invalidate();
            }
            else
            {
                e.Effect = DragDropEffects.None;
            }
        }

        private void OnWidgetDragDrop(object sender, DragEventArgs e)
        {
            _dragHover = false;
            try
            {
                if (e.Data.GetDataPresent(DataFormats.FileDrop))
                {
                    string[] files = (string[])e.Data.GetData(DataFormats.FileDrop);
                    if (files != null && files.Length > 0 && _onDropFile != null)
                    {
                        int okCount = 0;
                        foreach (string fp in files)
                        {
                            if (_onDropFile(fp)) okCount++;
                        }
                        if (okCount > 0)
                        {
                            _flashMessage = string.Format("Queued {0} dropped file(s)!", okCount);
                            _flashTicks = 3;
                        }
                    }
                    this.Invalidate();
                    return;
                }
                string text = null;
                if (e.Data.GetDataPresent(DataFormats.UnicodeText))
                    text = (string)e.Data.GetData(DataFormats.UnicodeText);
                else if (e.Data.GetDataPresent(DataFormats.Text))
                    text = (string)e.Data.GetData(DataFormats.Text);

                if (!string.IsNullOrEmpty(text) && _onDropUrl != null)
                {
                    string[] lines = text.Split(new char[] { '\r', '\n' }, StringSplitOptions.RemoveEmptyEntries);
                    int queued = 0;
                    foreach (string rawLine in lines)
                    {
                        string u = rawLine.Trim();
                        string low = u.ToLowerInvariant();
                        if (low.StartsWith("http://") || low.StartsWith("https://") || low.StartsWith("ftp://")
                            || low.StartsWith("magnet:?") || low.StartsWith("webdav://") || low.StartsWith("webdavs://"))
                        {
                            if (_onDropUrl(u)) queued++;
                        }
                    }
                    if (queued > 0)
                    {
                        _flashMessage = string.Format("Queued {0} dropped URL(s)!", queued);
                        _flashTicks = 3;
                    }
                }
            }
            catch { }
            this.Invalidate();
        }

        public void UpdateMetrics(int activeCount, long totalBps, MiniActiveItem[] topItems)
        {
            if (this.IsDisposed || !this.IsHandleCreated) return;
            try
            {
                this.BeginInvoke(new MethodInvoker(delegate
                {
                    if (this.IsDisposed) return;
                    _activeCount = activeCount;
                    _totalBps = totalBps;
                    _topItems = topItems ?? new MiniActiveItem[0];
                    if (_flashTicks > 0)
                    {
                        _flashTicks--;
                        if (_flashTicks == 0) _flashMessage = "";
                    }
                    this.Invalidate();
                }));
            }
            catch { }
        }
    }

    internal sealed class TrayAppContext : ApplicationContext
    {
        private const string BaseUrl = "http://127.0.0.1:49217";
        private readonly NotifyIcon _trayIcon;
        private readonly System.Windows.Forms.Timer _pollTimer;
        private readonly ProcessJobGuard _jobGuard;
        private Process _engineProc;
        private string _tokenPath;
        private string _prefsPath;
        private string _runtimeDir;
        private bool _exiting;
        private ClipboardWatcherWindow _clipWatcher;
        private ToolStripMenuItem _clipMenuItem;
        private bool _clipboardMonitorEnabled;
        private string _lastClipUrl = "";
        private MiniDropWidgetForm _miniWidget;
        private ToolStripMenuItem _widgetMenuItem;
        private ToolStripMenuItem _startupMenuItem;

        public TrayAppContext()
        {
            _jobGuard = new ProcessJobGuard();
            string localApp = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
            string dataDir = Path.Combine(localApp, "HyperPull", "HyperPull", "data");
            try { Directory.CreateDirectory(dataDir); } catch { }
            _tokenPath = Path.Combine(dataDir, "session.token");
            _prefsPath = Path.Combine(dataDir, "tray_prefs.ini");
            _runtimeDir = RuntimeExtractor.EnsureRuntimeDir();

            try { if (File.Exists(_tokenPath)) File.Delete(_tokenPath); } catch { }

            StartEngine();

            ContextMenuStrip menu = new ContextMenuStrip();
            menu.ShowCheckMargin = true;
            menu.ShowImageMargin = false;

            ToolStripMenuItem openItem = new ToolStripMenuItem("Open HyperPull Dashboard");
            openItem.Font = new Font(openItem.Font, FontStyle.Bold);
            openItem.Click += OnOpenDashboard;
            menu.Items.Add(openItem);
            menu.Items.Add(new ToolStripSeparator());

            _widgetMenuItem = new ToolStripMenuItem();
            _widgetMenuItem.CheckOnClick = true;
            _widgetMenuItem.Checked = ReadBoolPref("mini_widget", false);
            UpdateWidgetMenuLabel();
            _widgetMenuItem.CheckedChanged += OnToggleMiniWidget;
            menu.Items.Add(_widgetMenuItem);

            _clipMenuItem = new ToolStripMenuItem();
            _clipMenuItem.CheckOnClick = true;
            _clipMenuItem.Checked = ReadBoolPref("clipboard_monitor", false);
            _clipboardMonitorEnabled = _clipMenuItem.Checked;
            UpdateClipMenuLabel();
            _clipMenuItem.CheckedChanged += OnToggleClipboardMonitor;
            menu.Items.Add(_clipMenuItem);

            _startupMenuItem = new ToolStripMenuItem();
            _startupMenuItem.CheckOnClick = true;
            _startupMenuItem.Checked = IsStartupEnabled();
            UpdateStartupMenuLabel();
            _startupMenuItem.CheckedChanged += OnToggleStartup;
            menu.Items.Add(_startupMenuItem);

            menu.Items.Add(new ToolStripSeparator());
            menu.Items.Add("Pause All Downloads", null, OnPauseAll);
            menu.Items.Add("Resume All Downloads", null, OnResumeAll);
            menu.Items.Add("Open Downloads Folder", null, OnOpenDownloadsFolder);
            menu.Items.Add("Create / Refresh Desktop Shortcut", null, OnCreateDesktopShortcut);
            menu.Items.Add(new ToolStripSeparator());
            menu.Items.Add("Exit HyperPull (Close All Background Processes)", null, OnExit);

            _trayIcon = new NotifyIcon();
            _trayIcon.Icon = LoadAppIcon();
            _trayIcon.Text = "HyperPull v12.1.1 - Starting...";
            _trayIcon.ContextMenuStrip = menu;
            _trayIcon.Visible = true;
            _trayIcon.DoubleClick += OnOpenDashboard;

            _pollTimer = new System.Windows.Forms.Timer();
            _pollTimer.Interval = 1500;
            _pollTimer.Tick += OnPollStatus;
            _pollTimer.Start();
            _clipWatcher = new ClipboardWatcherWindow();
            _clipWatcher.ClipboardChanged += OnClipboardUpdated;
            if (_widgetMenuItem.Checked) { OnToggleMiniWidget(null, EventArgs.Empty); }

            ThreadPool.QueueUserWorkItem(delegate
            {
                for (int i = 0; i < 80; i++)
                {
                    string tok = ReadToken();
                    if (!string.IsNullOrEmpty(tok) && PingEngine(tok)) break;
                    Thread.Sleep(100);
                }
                OpenDashboardWindow();
            });
        }

        private static Icon LoadAppIcon()
        {
            try
            {
                Assembly asm = Assembly.GetExecutingAssembly();
                using (Stream s = asm.GetManifestResourceStream("hyperpull.ico"))
                {
                    if (s != null) return new Icon(s, 48, 48);
                }
                string icoPath = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "hyperpull.ico");
                if (File.Exists(icoPath))
                {
                    return new Icon(icoPath, 48, 48);
                }
            }
            catch { }
            try
            {
                return Icon.ExtractAssociatedIcon(Application.ExecutablePath);
            }
            catch { }
            return SystemIcons.Application;
        }

        private void StartEngine()
        {
            string rtDir = string.IsNullOrEmpty(_runtimeDir) ? AppDomain.CurrentDomain.BaseDirectory : _runtimeDir;
            string coreExe = Path.Combine(rtDir, "hyperpull-core.exe");
            if (!File.Exists(coreExe))
            {
                MessageBox.Show("HyperPull engine runtime could not be prepared at: " + coreExe, "HyperPull Error", MessageBoxButtons.OK, MessageBoxIcon.Error);
                Environment.Exit(1);
            }

            ProcessStartInfo psi = new ProcessStartInfo();
            psi.FileName = coreExe;
            psi.WorkingDirectory = rtDir;
            psi.UseShellExecute = false;
            try { psi.EnvironmentVariables["HYPERPULL_LAUNCHER_DIR"] = AppDomain.CurrentDomain.BaseDirectory; } catch { }
            psi.CreateNoWindow = true;
            psi.WindowStyle = ProcessWindowStyle.Hidden;

            _engineProc = Process.Start(psi);
            _jobGuard.AddProcess(_engineProc);
        }

        private bool PingEngine(string token)
        {
            try
            {
                HttpWebRequest req = (HttpWebRequest)WebRequest.Create(BaseUrl + "/api/v1/system/status");
                req.Method = "GET";
                req.Timeout = 500;
                req.Headers["Authorization"] = "Bearer " + token;
                using (HttpWebResponse resp = (HttpWebResponse)req.GetResponse())
                {
                    return resp.StatusCode == HttpStatusCode.OK;
                }
            }
            catch { return false; }
        }

        private string ReadToken()
        {
            try
            {
                if (File.Exists(_tokenPath))
                {
                    return File.ReadAllText(_tokenPath).Trim();
                }
            }
            catch { }
            return "";
        }

        private void OnOpenDashboard(object sender, EventArgs e)
        {
            OpenDashboardWindow();
        }

        private void OpenDashboardWindow()
        {
            DashboardLauncher.OpenAppWindow(BaseUrl, ReadToken());
        }

        private void OnPauseAll(object sender, EventArgs e)
        {
            SendApiPost("/api/v1/downloads/pause-all");
        }

        private void OnResumeAll(object sender, EventArgs e)
        {
            SendApiPost("/api/v1/downloads/resume-all");
        }


        private bool ReadBoolPref(string key, bool fallback)
        {
            try
            {
                if (!File.Exists(_prefsPath)) return fallback;
                foreach (string line in File.ReadAllLines(_prefsPath))
                {
                    int idx = line.IndexOf('=');
                    if (idx > 0 && line.Substring(0, idx).Trim() == key)
                    {
                        return line.Substring(idx + 1).Trim() == "1";
                    }
                }
            }
            catch { }
            return fallback;
        }

        private void SaveBoolPref(string key, bool val)
        {
            try
            {
                System.Collections.Generic.Dictionary<string, string> map = new System.Collections.Generic.Dictionary<string, string>();
                if (File.Exists(_prefsPath))
                {
                    foreach (string line in File.ReadAllLines(_prefsPath))
                    {
                        int idx = line.IndexOf('=');
                        if (idx > 0) map[line.Substring(0, idx).Trim()] = line.Substring(idx + 1).Trim();
                    }
                }
                map[key] = val ? "1" : "0";
                StringBuilder sb = new StringBuilder();
                foreach (System.Collections.Generic.KeyValuePair<string, string> kv in map)
                {
                    sb.AppendLine(kv.Key + "=" + kv.Value);
                }
                File.WriteAllText(_prefsPath, sb.ToString());
            }
            catch { }
        }

        private void UpdateClipMenuLabel()
        {
            if (_clipMenuItem == null) return;
            _clipMenuItem.Text = _clipMenuItem.Checked
                ? "Disable Clipboard Monitor (Auto-Queue URLs)  [ON]"
                : "Enable Clipboard Monitor (Auto-Queue URLs)  [OFF]";
        }

        private void UpdateWidgetMenuLabel()
        {
            if (_widgetMenuItem == null) return;
            _widgetMenuItem.Text = _widgetMenuItem.Checked
                ? "Disable Floating Drop-Target && Speed Widget  [ON]"
                : "Enable Floating Drop-Target && Speed Widget  [OFF]";
        }

        private bool IsStartupEnabled()
        {
            try
            {
                using (RegistryKey rk = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Run", false))
                {
                    if (rk == null) return false;
                    object v = rk.GetValue("HyperPull");
                    return v != null && !string.IsNullOrEmpty(v.ToString());
                }
            }
            catch { return false; }
        }

        private void UpdateStartupMenuLabel()
        {
            if (_startupMenuItem == null) return;
            _startupMenuItem.Text = _startupMenuItem.Checked
                ? "Disable Start with Windows (Auto-Launch)  [ON]"
                : "Enable Start with Windows (Auto-Launch)  [OFF]";
        }

        private void OnToggleStartup(object sender, EventArgs e)
        {
            bool enable = _startupMenuItem != null && _startupMenuItem.Checked;
            try
            {
                using (RegistryKey rk = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Run", true))
                {
                    if (rk != null)
                    {
                        if (enable) rk.SetValue("HyperPull", "\"" + Application.ExecutablePath + "\"");
                        else rk.DeleteValue("HyperPull", false);
                    }
                }
            }
            catch { }
            UpdateStartupMenuLabel();
            _trayIcon.ShowBalloonTip(
                2000,
                "HyperPull Auto-Launch",
                enable ? "Enabled - HyperPull will start automatically with Windows." : "Disabled.",
                ToolTipIcon.Info
            );
        }

        private void OnCreateDesktopShortcut(object sender, EventArgs e)
        {
            ShellShortcutHelper.InstallShortcuts(true);
            _trayIcon.ShowBalloonTip(
                2200,
                "HyperPull Desktop Shortcut",
                "Desktop and Start Menu shortcuts updated for instant launch.",
                ToolTipIcon.Info
            );
        }

        private void OnToggleClipboardMonitor(object sender, EventArgs e)
        {
            _clipboardMonitorEnabled = _clipMenuItem != null && _clipMenuItem.Checked;
            UpdateClipMenuLabel();
            SaveBoolPref("clipboard_monitor", _clipboardMonitorEnabled);
            _trayIcon.ShowBalloonTip(
                2200,
                "HyperPull Clipboard Monitor",
                _clipboardMonitorEnabled ? "Enabled: Copied media/file URLs will auto-queue." : "Disabled.",
                ToolTipIcon.Info
            );
        }

        private void OnClipboardUpdated()
        {
            if (!_clipboardMonitorEnabled || _exiting) return;
            try
            {
                if (!Clipboard.ContainsText()) return;
                string raw = Clipboard.GetText().Trim();
                if (string.IsNullOrEmpty(raw) || raw.Length > 2048 || raw.Contains("\n") || raw.Contains(" ")) return;
                if (!raw.StartsWith("http://", StringComparison.OrdinalIgnoreCase) && !raw.StartsWith("https://", StringComparison.OrdinalIgnoreCase) && !raw.StartsWith("magnet:?", StringComparison.OrdinalIgnoreCase)) return;
                if (string.Equals(raw, _lastClipUrl, StringComparison.OrdinalIgnoreCase)) return;
                if (!IsDownloadableClipboardUrl(raw)) return;

                _lastClipUrl = raw;
                string capturedUrl = raw;
                ThreadPool.QueueUserWorkItem(delegate
                {
                    if (SendClipboardDownload(capturedUrl))
                    {
                        try
                        {
                            _trayIcon.ShowBalloonTip(2500, "HyperPull Captured URL", capturedUrl, ToolTipIcon.Info);
                        }
                        catch { }
                    }
                });
            }
            catch { }
        }

        private static bool IsDownloadableClipboardUrl(string url)
        {
            string low = url.ToLowerInvariant();
            if (low.StartsWith("magnet:?") || low.Contains("youtube.com/watch") || low.Contains("youtu.be/") || low.Contains("youtube.com/shorts/")
                || low.Contains("vimeo.com/") || low.Contains("twitch.tv/videos/"))
            {
                return true;
            }
            int qIdx = low.IndexOf('?');
            string pathOnly = qIdx >= 0 ? low.Substring(0, qIdx) : low;
            string[] exts = new string[] {
                ".mp4", ".mkv", ".webm", ".mov", ".ts", ".m3u8", ".mpd",
                ".mp3", ".flac", ".wav", ".m4a", ".opus",
                ".zip", ".7z", ".rar", ".tar", ".gz", ".iso", ".exe", ".msi", ".apk",
                ".pdf", ".doc", ".docx", ".xls", ".xlsx", ".ppt", ".pptx", ".csv", ".epub", ".odt", ".ods", ".odp", ".rtf", ".txt", ".md", ".meta4", ".metalink", ".torrent", ".glb", ".gltf", ".obj", ".fbx", ".stl", ".usdz", ".gif", ".png", ".jpg", ".webp"
            };
            foreach (string ext in exts)
            {
                if (pathOnly.EndsWith(ext)) return true;
            }
            return false;
        }

        private bool SendClipboardDownload(string url)
        {
            try
            {
                string token = ReadToken();
                if (string.IsNullOrEmpty(token)) return false;
                string escaped = DashboardLauncher.EscapeJsonString(url);
                string body = "{\"url\":\"" + escaped + "\",\"max_connections\":16}";
                byte[] bytes = Encoding.UTF8.GetBytes(body);
                HttpWebRequest req = (HttpWebRequest)WebRequest.Create(BaseUrl + "/api/v1/downloads");
                req.Method = "POST";
                req.Timeout = 3000;
                req.ContentType = "application/json";
                req.ContentLength = bytes.Length;
                req.Headers["Authorization"] = "Bearer " + token;
                using (Stream s = req.GetRequestStream())
                {
                    s.Write(bytes, 0, bytes.Length);
                }
                using (HttpWebResponse resp = (HttpWebResponse)req.GetResponse())
                {
                    return (int)resp.StatusCode >= 200 && (int)resp.StatusCode < 300;
                }
            }
            catch { return false; }
        }


        private void OnToggleMiniWidget(object sender, EventArgs e)
        {
            if (_widgetMenuItem != null && _widgetMenuItem.Checked)
            {
                if (_miniWidget == null || _miniWidget.IsDisposed)
                {
                    _miniWidget = new MiniDropWidgetForm(
                        delegate { OpenDashboardWindow(); },
                        SendClipboardDownload,
                        HandleDroppedLocalFile,
                        delegate { SendApiPost("/api/v1/downloads/pause-all"); },
                        delegate { SendApiPost("/api/v1/downloads/resume-all"); }
                    );
                    _miniWidget.VisibleChanged += delegate
                    {
                        if (_widgetMenuItem != null && _miniWidget != null && !_miniWidget.Visible)
                        {
                            _widgetMenuItem.Checked = false;
                            UpdateWidgetMenuLabel();
                            SaveBoolPref("mini_widget", false);
                        }
                    };
                }
                _miniWidget.Show();
            }
            else if (_miniWidget != null && !_miniWidget.IsDisposed)
            {
                _miniWidget.Hide();
            }
            UpdateWidgetMenuLabel();
            SaveBoolPref("mini_widget", _widgetMenuItem != null && _widgetMenuItem.Checked);
        }

        private bool HandleDroppedLocalFile(string filePath)
        {
            try
            {
                if (string.IsNullOrEmpty(filePath) || !File.Exists(filePath)) return false;
                string low = filePath.ToLowerInvariant();
                if (low.EndsWith(".torrent"))
                {
                    return SendClipboardDownload(filePath);
                }
                if (low.EndsWith(".ef2"))
                {
                    string token = ReadToken();
                    if (string.IsNullOrEmpty(token)) return false;
                    string txt = File.ReadAllText(filePath);
                    string escaped = DashboardLauncher.EscapeJsonString(txt);
                    byte[] bytes = Encoding.UTF8.GetBytes("{\"content\":\"" + escaped + "\"}");
                    HttpWebRequest req = (HttpWebRequest)WebRequest.Create(BaseUrl + "/api/v1/import/ef2");
                    req.Method = "POST";
                    req.Timeout = 4000;
                    req.ContentType = "application/json";
                    req.ContentLength = bytes.Length;
                    req.Headers["Authorization"] = "Bearer " + token;
                    using (Stream s = req.GetRequestStream()) { s.Write(bytes, 0, bytes.Length); }
                    using (HttpWebResponse resp = (HttpWebResponse)req.GetResponse())
                    {
                        return (int)resp.StatusCode >= 200 && (int)resp.StatusCode < 300;
                    }
                }
                if (low.EndsWith(".txt") || low.EndsWith(".urls"))
                {
                    string[] lines = File.ReadAllLines(filePath);
                    int ok = 0;
                    foreach (string ln in lines)
                    {
                        string u = ln.Trim();
                        string ul = u.ToLowerInvariant();
                        if (ul.StartsWith("http://") || ul.StartsWith("https://") || ul.StartsWith("ftp://") || ul.StartsWith("magnet:?"))
                        {
                            if (SendClipboardDownload(u)) ok++;
                        }
                    }
                    return ok > 0;
                }
                return false;
            }
            catch { return false; }
        }

        private void OnOpenDownloadsFolder(object sender, EventArgs e)
        {
            string dlDir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), "Downloads", "HyperPull");
            try
            {
                Directory.CreateDirectory(dlDir);
                Process.Start("explorer.exe", dlDir);
            }
            catch { }
        }

        private void OnPollStatus(object sender, EventArgs e)
        {
            if (_exiting) return;
            if (_engineProc != null && _engineProc.HasExited)
            {
                _trayIcon.Text = "HyperPull - Engine Stopped";
                return;
            }

            ThreadPool.QueueUserWorkItem(delegate
            {
                try
                {
                    string token = ReadToken();
                    if (string.IsNullOrEmpty(token)) return;
                    HttpWebRequest req = (HttpWebRequest)WebRequest.Create(BaseUrl + "/api/v1/downloads");
                    req.Method = "GET";
                    req.Timeout = 1000;
                    req.Headers["Authorization"] = "Bearer " + token;
                    using (HttpWebResponse resp = (HttpWebResponse)req.GetResponse())
                    using (StreamReader reader = new StreamReader(resp.GetResponseStream()))
                    {
                        string json = reader.ReadToEnd();
                        MatchCollection speeds = Regex.Matches(json, "\"speed_bps\":(\\d+)");
                        long totalBps = 0;
                        foreach (Match m in speeds)
                        {
                            long v = 0;
                            if (long.TryParse(m.Groups[1].Value, out v)) totalBps += v;
                        }
                        int activeCount = Regex.Matches(json, "\"status\":\"(Downloading|Extracting|Compressing MP4|Muxing)\"").Count;
                        string tip = activeCount > 0
                            ? string.Format("HyperPull | {0} active | {1:0.00} MB/s", activeCount, totalBps / 1048576.0)
                            : "HyperPull | Ready (Background)";
                        if (tip.Length > 63) tip = tip.Substring(0, 63);
                        _trayIcon.Text = tip;
                        if (_miniWidget != null && _miniWidget.Visible)
                        {
                            System.Collections.Generic.List<MiniActiveItem> top3 = new System.Collections.Generic.List<MiniActiveItem>();
                            MatchCollection blocks = Regex.Matches(json, "\"filename\":\"([^\"]*)\".*?\"status\":\"(Downloading|Extracting|Compressing MP4|Muxing)\".*?\"total_bytes\":(\\d+).*?\"downloaded_bytes\":(\\d+).*?\"speed_bps\":(\\d+)");
                            foreach (Match bm in blocks)
                            {
                                if (top3.Count >= 3) break;
                                long tb = 0, db = 0, sb = 0;
                                long.TryParse(bm.Groups[3].Value, out tb);
                                long.TryParse(bm.Groups[4].Value, out db);
                                long.TryParse(bm.Groups[5].Value, out sb);
                                MiniActiveItem mi = new MiniActiveItem();
                                mi.Name = bm.Groups[1].Value;
                                mi.Progress = tb > 0 ? (float)((double)db / (double)tb) : 0.15f;
                                mi.SpeedText = string.Format("{0:0.0} MB/s", sb / 1048576.0);
                                top3.Add(mi);
                            }
                            _miniWidget.UpdateMetrics(activeCount, totalBps, top3.ToArray());
                        }
                    }
                }
                catch { }
            });
        }

        private void SendApiPost(string path)
        {
            try
            {
                string token = ReadToken();
                if (string.IsNullOrEmpty(token)) return;
                HttpWebRequest req = (HttpWebRequest)WebRequest.Create(BaseUrl + path);
                req.Method = "POST";
                req.Timeout = 2000;
                req.ContentLength = 0;
                req.Headers["Authorization"] = "Bearer " + token;
                using (HttpWebResponse resp = (HttpWebResponse)req.GetResponse()) { }
            }
            catch { }
        }

        private void OnExit(object sender, EventArgs e)
        {
            if (_exiting) return;
            _exiting = true;
            _pollTimer.Stop();

            SendApiPost("/api/v1/system/shutdown");

            if (_engineProc != null)
            {
                try
                {
                    if (!_engineProc.WaitForExit(3000))
                    {
                        _engineProc.Kill();
                    }
                }
                catch { }
            }

            if (_miniWidget != null && !_miniWidget.IsDisposed) { _miniWidget.Close(); _miniWidget.Dispose(); _miniWidget = null; }
            if (_clipWatcher != null) { _clipWatcher.Dispose(); _clipWatcher = null; }
            _jobGuard.Dispose();
            _trayIcon.Visible = false;
            _trayIcon.Dispose();
            Application.Exit();
        }
    }


    internal static class ShellShortcutHelper
    {
        [ComImport]
        [Guid("00021401-0000-0000-C000-000000000046")]
        private class ShellLink { }

        [ComImport]
        [InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        [Guid("000214F9-0000-0000-C000-000000000046")]
        private interface IShellLinkW
        {
            void GetPath([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszFile, int cchMaxPath, IntPtr pfd, int fFlags);
            void GetIDList(out IntPtr ppidl);
            void SetIDList(IntPtr pidl);
            void GetDescription([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszName, int cchMaxName);
            void SetDescription([MarshalAs(UnmanagedType.LPWStr)] string pszName);
            void GetWorkingDirectory([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszDir, int cchMaxPath);
            void SetWorkingDirectory([MarshalAs(UnmanagedType.LPWStr)] string pszDir);
            void GetArguments([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszArgs, int cchMaxPath);
            void SetArguments([MarshalAs(UnmanagedType.LPWStr)] string pszArgs);
            void GetHotkey(out short pwHotkey);
            void SetHotkey(short wHotkey);
            void GetShowCmd(out int piShowCmd);
            void SetShowCmd(int iShowCmd);
            void GetIconLocation([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszIconPath, int cchIconPath, out int piIcon);
            void SetIconLocation([MarshalAs(UnmanagedType.LPWStr)] string pszIconPath, int iIcon);
            void SetRelativePath([MarshalAs(UnmanagedType.LPWStr)] string pszPathRel, int dwReserved);
            void Resolve(IntPtr hwnd, int fFlags);
            void SetPath([MarshalAs(UnmanagedType.LPWStr)] string pszFile);
        }

        private static void CreateLnk(string lnkPath, string targetExe, string workDir, string iconPath, string description)
        {
            IShellLinkW link = (IShellLinkW)new ShellLink();
            link.SetPath(targetExe);
            link.SetWorkingDirectory(workDir);
            link.SetDescription(description);
            if (!string.IsNullOrEmpty(iconPath) && File.Exists(iconPath))
            {
                link.SetIconLocation(iconPath, 0);
            }
            IPersistFile file = (IPersistFile)link;
            file.Save(lnkPath, false);
        }

        public static void InstallShortcuts(bool includeDesktop)
        {
            string exePath = Application.ExecutablePath;
            string workDir = AppDomain.CurrentDomain.BaseDirectory;
            string icoCand = Path.Combine(workDir, "hyperpull.ico");
            string iconPath = File.Exists(icoCand) ? icoCand : exePath;
            string startMenu = Environment.GetFolderPath(Environment.SpecialFolder.Programs);
            try
            {
                CreateLnk(Path.Combine(startMenu, "HyperPull.lnk"), exePath, workDir, iconPath, "HyperPull Turbo Download Studio");
            }
            catch { }

            if (includeDesktop)
            {
                string desktop = Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory);
                try
                {
                    CreateLnk(Path.Combine(desktop, "HyperPull.lnk"), exePath, workDir, iconPath, "HyperPull Turbo Download Studio");
                }
                catch { }
            }
        }

        public static void UninstallShortcuts()
        {
            string[] targets = new string[]
            {
                Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs), "HyperPull.lnk"),
                Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), "HyperPull.lnk"),
                Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Startup), "HyperPull.lnk")
            };
            foreach (string t in targets)
            {
                try { if (File.Exists(t)) File.Delete(t); } catch { }
            }
        }
    }

    internal static class Program
    {
        [STAThread]
        private static void Main(string[] args)
        {
            if (args != null && args.Length > 0)
            {
                string cmd = args[0].Trim().ToLowerInvariant();
                if (cmd == "--install-shortcuts")
                {
                    ShellShortcutHelper.InstallShortcuts(true);
                    return;
                }
                if (cmd == "--install-startmenu")
                {
                    ShellShortcutHelper.InstallShortcuts(false);
                    return;
                }
                if (cmd == "--uninstall-shortcuts")
                {
                    ShellShortcutHelper.UninstallShortcuts();
                    return;
                }
                if (cmd == "--prepare-runtime")
                {
                    RuntimeExtractor.EnsureRuntimeDir();
                    return;
                }
            }

            bool createdNew;
            using (Mutex mutex = new Mutex(true, "Local\\HyperPull_SingleInstance_Mutex", out createdNew))
            {
                if (!createdNew)
                {
                    string localApp = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
                    string p1 = Path.Combine(localApp, "HyperPull", "HyperPull", "data", "session.token");
                    string token = File.Exists(p1) ? File.ReadAllText(p1).Trim() : "";
                    if (!string.IsNullOrEmpty(token))
                    {
                        DashboardLauncher.OpenAppWindow("http://127.0.0.1:49217", token);
                    }
                    return;
                }

                Application.EnableVisualStyles();
                Application.SetCompatibleTextRenderingDefault(false);
                Application.Run(new TrayAppContext());
            }
        }
    }
}

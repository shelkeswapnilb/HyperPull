// HyperPull v12.1.1 — DPI-Safe Sanzo Wada Swiss-Grid Portable Installer & Uninstaller
// Strict C# 5.0 (compiles natively with Windows .NET Framework 4.x csc.exe — Zero external dependencies)
// Features: Per-Monitor DPI v2, Unified Pixel-Space Scaling, Dynamic Auto-Sizing (min 760x560),
//           Live 4-Row CLI Dependency Provisioner, Inline Safe Uninstall Sheet, and Ctrl+Shift+D QA Harness.
using Microsoft.Win32;
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Text;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;

namespace HyperPullSetup
{
    internal static class WadaPalette
    {
        public static readonly Color DeepIndigo     = Color.FromArgb(5, 18, 48);     // #051230 Canvas
        public static readonly Color InsetNavy      = Color.FromArgb(10, 28, 61);    // #0A1C3D Inputs / Track / Console
        public static readonly Color DarkTyrian     = Color.FromArgb(18, 53, 78);    // #12354E Header / Surface
        public static readonly Color TyrianHover    = Color.FromArgb(25, 66, 95);    // #19425F Hover Surface
        public static readonly Color FooterBg       = Color.FromArgb(8, 24, 56);     // #081838 Footer Strip
        public static readonly Color AndoverGreen   = Color.FromArgb(45, 63, 75);    // #2D3F4B 1px Hairline Border
        public static readonly Color SulphurYellow  = Color.FromArgb(248, 242, 200); // #F8F2C8 Primary Ink
        public static readonly Color NileBlue       = Color.FromArgb(188, 228, 229); // #BCE4E5 Path / Code Ink
        public static readonly Color AshBlue        = Color.FromArgb(142, 175, 184); // #BCE4E5 @ 75% on #051230
        public static readonly Color CalamineBlue   = Color.FromArgb(120, 205, 208); // #78CDD0 Focus / Active Info
        public static readonly Color CeruleanBlue   = Color.FromArgb(0, 147, 165);   // #0093A5 Primary Accent / CTA
        public static readonly Color CeruleanHover  = Color.FromArgb(0, 166, 186);   // #00A6BA CTA Hover
        public static readonly Color CossackGreen   = Color.FromArgb(67, 119, 66);   // #437742 Complete / Verified
        public static readonly Color BenzolGreen    = Color.FromArgb(0, 151, 141);   // #00978D OK Log Accent
        public static readonly Color YellowOrange   = Color.FromArgb(249, 157, 27);  // #F99D1B Warn / Fallback
        public static readonly Color EnglishRed     = Color.FromArgb(217, 102, 41);  // #D96629 Destructive / Error
        public static readonly Color EnglishRedSoft = Color.FromArgb(42, 25, 34);    // Destructive hover tint
        public static readonly Color WarnSoft       = Color.FromArgb(46, 36, 20);    // Subtle amber tint
    }

    internal static class GfxUtil
    {
        public static GraphicsPath RoundedRect(Rectangle r, int radius)
        {
            GraphicsPath path = new GraphicsPath();
            int d = radius * 2;
            if (radius <= 0 || d > r.Width || d > r.Height)
            {
                path.AddRectangle(r);
                return path;
            }
            path.AddArc(r.X, r.Y, d, d, 180, 90);
            path.AddArc(r.Right - d, r.Y, d, d, 270, 90);
            path.AddArc(r.Right - d, r.Bottom - d, d, d, 0, 90);
            path.AddArc(r.X, r.Bottom - d, d, d, 90, 90);
            path.CloseFigure();
            return path;
        }

        public static Font MakePixelFont(string family, float logicalPx, float scale, FontStyle style)
        {
            float px = Math.Max(8f, logicalPx * scale);
            return new Font(family, px, style, GraphicsUnit.Pixel);
        }

        public static Size MeasureSingleLine(string text, Font font)
        {
            return TextRenderer.MeasureText(text ?? "", font, new Size(int.MaxValue, int.MaxValue),
                TextFormatFlags.NoPrefix | TextFormatFlags.SingleLine | TextFormatFlags.NoPadding);
        }

        public static string MiddleTruncatePath(string path, Font font, int maxWidthPx)
        {
            if (string.IsNullOrEmpty(path)) return "";
            if (MeasureSingleLine(path, font).Width <= maxWidthPx) return path;

            string[] parts = path.Split(new char[] { '\\', '/' }, StringSplitOptions.RemoveEmptyEntries);
            if (parts.Length >= 3)
            {
                string prefix = parts[0] + "\\" + parts[1];
                string tail = parts[parts.Length - 2] + "\\" + parts[parts.Length - 1];
                string cand = prefix + "\\...\\" + tail;
                if (MeasureSingleLine(cand, font).Width <= maxWidthPx) return cand;

                string shortCand = parts[0] + "\\...\\" + parts[parts.Length - 1];
                if (MeasureSingleLine(shortCand, font).Width <= maxWidthPx) return shortCand;
            }

            int keep = Math.Max(6, path.Length / 2);
            while (keep > 4)
            {
                string cand = path.Substring(0, keep) + "..." + path.Substring(path.Length - Math.Min(keep, path.Length - keep));
                if (MeasureSingleLine(cand, font).Width <= maxWidthPx) return cand;
                keep--;
            }
            return path;
        }
    }

    internal sealed class WadaCheckBox : Control
    {
        private bool _checked;
        private bool _hover;
        private float _scale = 1f;
        private Font _ownedFont;
        private string _helperBadge = "";
        private Color _helperBadgeBg = Color.Transparent;
        private Color _helperBadgeFg = WadaPalette.AshBlue;
        private string _subNote = "";

        public event EventHandler CheckedChanged;

        public bool Checked
        {
            get { return _checked; }
            set
            {
                if (_checked == value) return;
                _checked = value;
                this.Invalidate();
                if (CheckedChanged != null) CheckedChanged(this, EventArgs.Empty);
            }
        }

        public string HelperBadge
        {
            get { return _helperBadge; }
            set { _helperBadge = value ?? ""; this.Invalidate(); }
        }

        public void SetBadgeStyle(string text, Color bg, Color fg)
        {
            _helperBadge = text ?? "";
            _helperBadgeBg = bg;
            _helperBadgeFg = fg;
            this.Invalidate();
        }

        public string SubNote
        {
            get { return _subNote; }
            set { _subNote = value ?? ""; this.Invalidate(); }
        }

        public WadaCheckBox(string labelText, bool initialChecked)
        {
            this.Text = labelText;
            _checked = initialChecked;
            this.DoubleBuffered = true;
            this.SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.Selectable | ControlStyles.StandardClick, true);
            this.TabStop = true;
            this.Cursor = Cursors.Hand;
            this.BackColor = WadaPalette.DeepIndigo;
            ApplyScale(1f);
        }

        public void ApplyScale(float scale)
        {
            _scale = Math.Max(0.75f, scale);
            Font next = GfxUtil.MakePixelFont("Segoe UI", 13.5f, _scale, FontStyle.Regular);
            Font prev = _ownedFont;
            _ownedFont = next;
            this.Font = next;
            if (prev != null) prev.Dispose();
            this.Invalidate();
        }

        protected override void Dispose(bool disposing)
        {
            if (disposing && _ownedFont != null)
            {
                _ownedFont.Dispose();
                _ownedFont = null;
            }
            base.Dispose(disposing);
        }

        public int MeasureRequiredWidth()
        {
            int box = (int)Math.Round(16 * _scale);
            int gap = (int)Math.Round(12 * _scale);
            int w = box + gap + GfxUtil.MeasureSingleLine(this.Text, this.Font).Width + (int)Math.Round(16 * _scale);
            if (!string.IsNullOrEmpty(_helperBadge))
            {
                using (Font bf = GfxUtil.MakePixelFont("Consolas", 11f, _scale, FontStyle.Bold))
                {
                    w += GfxUtil.MeasureSingleLine(_helperBadge, bf).Width + (int)Math.Round(24 * _scale);
                }
            }
            return w;
        }

        public int MeasureRequiredHeight()
        {
            int lineH = (int)Math.Ceiling(this.Font.Height * 1.45f);
            int h = Math.Max((int)Math.Round(26 * _scale), lineH + (int)Math.Round(6 * _scale));
            if (!string.IsNullOrEmpty(_subNote))
            {
                h += (int)Math.Round(18 * _scale);
            }
            return h;
        }

        protected override void OnMouseEnter(EventArgs e) { _hover = true; this.Invalidate(); base.OnMouseEnter(e); }
        protected override void OnMouseLeave(EventArgs e) { _hover = false; this.Invalidate(); base.OnMouseLeave(e); }
        protected override void OnGotFocus(EventArgs e) { this.Invalidate(); base.OnGotFocus(e); }
        protected override void OnLostFocus(EventArgs e) { this.Invalidate(); base.OnLostFocus(e); }

        protected override void OnClick(EventArgs e)
        {
            if (this.Enabled)
            {
                this.Focus();
                this.Checked = !this.Checked;
            }
            base.OnClick(e);
        }

        protected override void OnKeyDown(KeyEventArgs e)
        {
            if (this.Enabled && (e.KeyCode == Keys.Space || e.KeyCode == Keys.Enter))
            {
                e.Handled = true;
                this.Checked = !this.Checked;
            }
            base.OnKeyDown(e);
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.TextRenderingHint = TextRenderingHint.ClearTypeGridFit;
            g.Clear(this.BackColor);

            int boxSize = (int)Math.Round(16 * _scale);
            int firstLineH = (int)Math.Ceiling(this.Font.Height * 1.45f);
            int boxY = Math.Max(2, (firstLineH - boxSize) / 2);
            int radius = Math.Max(2, (int)Math.Round(3 * _scale));
            Rectangle boxRect = new Rectangle(2, boxY, boxSize, boxSize);

            if (this.Focused)
            {
                Rectangle focusRect = new Rectangle(boxRect.X - 2, boxRect.Y - 2, boxRect.Width + 4, boxRect.Height + 4);
                using (GraphicsPath fp = GfxUtil.RoundedRect(focusRect, radius + 1))
                using (Pen fpen = new Pen(WadaPalette.CalamineBlue, Math.Max(1.2f, 1.4f * _scale)))
                {
                    g.DrawPath(fpen, fp);
                }
            }

            using (GraphicsPath path = GfxUtil.RoundedRect(boxRect, radius))
            {
                Color fill = !this.Enabled
                    ? WadaPalette.InsetNavy
                    : (_checked ? WadaPalette.CeruleanBlue : (_hover ? WadaPalette.DarkTyrian : WadaPalette.InsetNavy));
                using (SolidBrush br = new SolidBrush(fill)) { g.FillPath(br, path); }

                Color border = !this.Enabled
                    ? WadaPalette.AndoverGreen
                    : (_checked ? WadaPalette.CeruleanBlue : (_hover ? WadaPalette.CalamineBlue : WadaPalette.AndoverGreen));
                using (Pen pen = new Pen(border, 1f)) { g.DrawPath(pen, path); }
            }

            if (_checked)
            {
                using (Pen chkPen = new Pen(this.Enabled ? WadaPalette.SulphurYellow : WadaPalette.AshBlue, Math.Max(1.6f, 1.9f * _scale)))
                {
                    chkPen.StartCap = LineCap.Round;
                    chkPen.EndCap = LineCap.Round;
                    chkPen.LineJoin = LineJoin.Round;
                    g.DrawLines(chkPen, new PointF[]
                    {
                        new PointF(boxRect.X + boxSize * 0.24f, boxRect.Y + boxSize * 0.52f),
                        new PointF(boxRect.X + boxSize * 0.43f, boxRect.Y + boxSize * 0.71f),
                        new PointF(boxRect.X + boxSize * 0.77f, boxRect.Y + boxSize * 0.31f)
                    });
                }
            }

            int textX = boxRect.Right + (int)Math.Round(12 * _scale);
            Size labelSz = GfxUtil.MeasureSingleLine(this.Text, this.Font);
            int badgeW = 0;
            if (!string.IsNullOrEmpty(_helperBadge))
            {
                using (Font bf = GfxUtil.MakePixelFont("Consolas", 11f, _scale, FontStyle.Bold))
                {
                    badgeW = GfxUtil.MeasureSingleLine(_helperBadge, bf).Width + (int)Math.Round(18 * _scale);
                }
            }

            int availTextW = Math.Max(40, this.Width - textX - (badgeW > 0 ? badgeW + (int)Math.Round(10 * _scale) : 4));
            Rectangle textRect = new Rectangle(textX, 0, availTextW, firstLineH);
            Color ink = !this.Enabled ? WadaPalette.AshBlue : WadaPalette.SulphurYellow;
            TextRenderer.DrawText(g, this.Text, this.Font, textRect, ink,
                TextFormatFlags.VerticalCenter | TextFormatFlags.Left | TextFormatFlags.NoPrefix | TextFormatFlags.SingleLine);

            if (!string.IsNullOrEmpty(_helperBadge))
            {
                int bx = Math.Min(this.Width - badgeW - 2, textX + labelSz.Width + (int)Math.Round(10 * _scale));
                int bh = (int)Math.Round(20 * _scale);
                int by = Math.Max(1, (firstLineH - bh) / 2);
                Rectangle brRect = new Rectangle(bx, by, badgeW, bh);
                using (GraphicsPath bp = GfxUtil.RoundedRect(brRect, Math.Max(2, (int)Math.Round(3 * _scale))))
                using (SolidBrush bb = new SolidBrush(_helperBadgeBg == Color.Transparent ? WadaPalette.WarnSoft : _helperBadgeBg))
                using (Pen bpen = new Pen(_helperBadgeFg, 1f))
                using (Font bf = GfxUtil.MakePixelFont("Consolas", 11f, _scale, FontStyle.Bold))
                {
                    g.FillPath(bb, bp);
                    g.DrawPath(bpen, bp);
                    TextRenderer.DrawText(g, _helperBadge, bf, brRect, _helperBadgeFg,
                        TextFormatFlags.VerticalCenter | TextFormatFlags.HorizontalCenter | TextFormatFlags.NoPrefix | TextFormatFlags.SingleLine);
                }
            }

            if (!string.IsNullOrEmpty(_subNote))
            {
                using (Font sf = GfxUtil.MakePixelFont("Segoe UI", 11.5f, _scale, FontStyle.Regular))
                {
                    Rectangle sr = new Rectangle(textX, firstLineH, Math.Max(40, this.Width - textX - 4), this.Height - firstLineH);
                    TextRenderer.DrawText(g, _subNote, sf, sr, WadaPalette.AshBlue,
                        TextFormatFlags.Top | TextFormatFlags.Left | TextFormatFlags.NoPrefix | TextFormatFlags.SingleLine);
                }
            }
        }
    }

    internal enum WadaButtonKind { Primary, Secondary, DestructiveSolid, DestructiveLink, WindowMin, WindowClose }

    internal sealed class WadaButton : Control
    {
        private WadaButtonKind _kind;
        private bool _showInstallIcon;
        private bool _hover;
        private bool _down;
        private float _scale = 1f;
        private Font _ownedFont;

        public WadaButton(string text, WadaButtonKind kind, bool showInstallIcon)
        {
            this.Text = text;
            _kind = kind;
            _showInstallIcon = showInstallIcon;
            this.DoubleBuffered = true;
            this.SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.Selectable | ControlStyles.StandardClick, true);
            this.TabStop = (kind != WadaButtonKind.WindowMin && kind != WadaButtonKind.WindowClose);
            this.Cursor = Cursors.Hand;
            ApplyScale(1f);
        }

        public void SetStyleKind(WadaButtonKind kind, bool showInstallIcon)
        {
            _kind = kind;
            _showInstallIcon = showInstallIcon;
            ApplyScale(_scale);
        }

        public void ApplyScale(float scale)
        {
            _scale = Math.Max(0.75f, scale);
            bool bold = (_kind == WadaButtonKind.Primary || _kind == WadaButtonKind.DestructiveSolid);
            Font next = GfxUtil.MakePixelFont("Segoe UI", bold ? 13.5f : 13f, _scale, bold ? FontStyle.Bold : FontStyle.Regular);
            Font prev = _ownedFont;
            _ownedFont = next;
            this.Font = next;
            if (prev != null) prev.Dispose();
            this.Invalidate();
        }

        protected override void Dispose(bool disposing)
        {
            if (disposing && _ownedFont != null)
            {
                _ownedFont.Dispose();
                _ownedFont = null;
            }
            base.Dispose(disposing);
        }

        public Size MeasureIdealSize()
        {
            if (_kind == WadaButtonKind.WindowMin || _kind == WadaButtonKind.WindowClose)
            {
                return new Size((int)Math.Round(38 * _scale), (int)Math.Round(32 * _scale));
            }
            Size txt = GfxUtil.MeasureSingleLine(this.Text, this.Font);
            int padX = (_kind == WadaButtonKind.Primary || _kind == WadaButtonKind.DestructiveSolid)
                ? (int)Math.Round(22 * _scale)
                : (_kind == WadaButtonKind.DestructiveLink ? (int)Math.Round(12 * _scale) : (int)Math.Round(18 * _scale));
            int padY = (int)Math.Round(9 * _scale);
            int iconExtra = _showInstallIcon ? (int)Math.Round(22 * _scale) : 0;
            int w = txt.Width + (padX * 2) + iconExtra;
            int h = Math.Max((int)Math.Round(38 * _scale), (int)Math.Ceiling(this.Font.Height * 1.45f) + padY * 2);
            return new Size(w, h);
        }

        protected override void OnMouseEnter(EventArgs e) { _hover = true; this.Invalidate(); base.OnMouseEnter(e); }
        protected override void OnMouseLeave(EventArgs e) { _hover = false; _down = false; this.Invalidate(); base.OnMouseLeave(e); }
        protected override void OnMouseDown(MouseEventArgs e) { if (e.Button == MouseButtons.Left) { _down = true; this.Invalidate(); } base.OnMouseDown(e); }
        protected override void OnMouseUp(MouseEventArgs e) { _down = false; this.Invalidate(); base.OnMouseUp(e); }
        protected override void OnGotFocus(EventArgs e) { this.Invalidate(); base.OnGotFocus(e); }
        protected override void OnLostFocus(EventArgs e) { this.Invalidate(); base.OnLostFocus(e); }

        protected override void OnKeyDown(KeyEventArgs e)
        {
            if (this.Enabled && (e.KeyCode == Keys.Space || e.KeyCode == Keys.Enter))
            {
                e.Handled = true;
                this.OnClick(EventArgs.Empty);
            }
            base.OnKeyDown(e);
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.TextRenderingHint = TextRenderingHint.ClearTypeGridFit;

            if (_kind == WadaButtonKind.WindowMin || _kind == WadaButtonKind.WindowClose)
            {
                Color bg = WadaPalette.DarkTyrian;
                if (_hover) bg = (_kind == WadaButtonKind.WindowClose) ? WadaPalette.EnglishRed : WadaPalette.TyrianHover;
                using (SolidBrush br = new SolidBrush(bg)) { g.FillRectangle(br, this.ClientRectangle); }
                Color fg = (_hover && _kind == WadaButtonKind.WindowClose) ? WadaPalette.SulphurYellow : (_hover ? WadaPalette.SulphurYellow : WadaPalette.AshBlue);
                using (Pen p = new Pen(fg, Math.Max(1.2f, 1.4f * _scale)))
                {
                    int cx = this.Width / 2;
                    int cy = this.Height / 2;
                    int d = Math.Max(4, (int)Math.Round(5 * _scale));
                    if (_kind == WadaButtonKind.WindowMin)
                    {
                        g.DrawLine(p, cx - d, cy + 1, cx + d, cy + 1);
                    }
                    else
                    {
                        g.DrawLine(p, cx - d, cy - d, cx + d, cy + d);
                        g.DrawLine(p, cx + d, cy - d, cx - d, cy + d);
                    }
                }
                return;
            }

            g.Clear(this.Parent != null ? this.Parent.BackColor : WadaPalette.DeepIndigo);

            Rectangle r = new Rectangle(1, 1, this.Width - 3, this.Height - 3);
            int radius = Math.Max(3, (int)Math.Round(4 * _scale));

            Color fill = WadaPalette.DeepIndigo;
            Color border = WadaPalette.AndoverGreen;
            Color ink = WadaPalette.SulphurYellow;

            if (_kind == WadaButtonKind.Primary)
            {
                fill = !this.Enabled ? Color.FromArgb(20, 74, 88) : (_down ? Color.FromArgb(0, 126, 142) : (_hover ? WadaPalette.CeruleanHover : WadaPalette.CeruleanBlue));
                border = this.Focused ? WadaPalette.CalamineBlue : fill;
                ink = !this.Enabled ? WadaPalette.AshBlue : WadaPalette.SulphurYellow;
            }
            else if (_kind == WadaButtonKind.DestructiveSolid)
            {
                fill = !this.Enabled ? Color.FromArgb(88, 44, 24) : (_down ? Color.FromArgb(186, 82, 30) : (_hover ? Color.FromArgb(232, 114, 52) : WadaPalette.EnglishRed));
                border = this.Focused ? WadaPalette.SulphurYellow : fill;
                ink = !this.Enabled ? WadaPalette.AshBlue : WadaPalette.SulphurYellow;
            }
            else if (_kind == WadaButtonKind.Secondary)
            {
                fill = !this.Enabled ? WadaPalette.InsetNavy : (_hover ? WadaPalette.TyrianHover : WadaPalette.DarkTyrian);
                border = this.Focused ? WadaPalette.CalamineBlue : (_hover ? WadaPalette.CalamineBlue : WadaPalette.AndoverGreen);
                ink = !this.Enabled ? WadaPalette.AshBlue : WadaPalette.SulphurYellow;
            }
            else if (_kind == WadaButtonKind.DestructiveLink)
            {
                fill = _hover ? WadaPalette.EnglishRedSoft : (this.Parent != null ? this.Parent.BackColor : WadaPalette.FooterBg);
                border = this.Focused ? WadaPalette.EnglishRed : (_hover ? WadaPalette.EnglishRed : Color.FromArgb(68, 46, 44));
                ink = !this.Enabled ? WadaPalette.AshBlue : WadaPalette.EnglishRed;
            }

            using (GraphicsPath path = GfxUtil.RoundedRect(r, radius))
            using (SolidBrush br = new SolidBrush(fill))
            using (Pen pen = new Pen(border, this.Focused ? 1.5f : 1f))
            {
                g.FillPath(br, path);
                g.DrawPath(pen, path);
            }

            if (_showInstallIcon)
            {
                Size txtSz = GfxUtil.MeasureSingleLine(this.Text, this.Font);
                int iconSize = (int)Math.Round(14 * _scale);
                int gap = (int)Math.Round(8 * _scale);
                int totalW = iconSize + gap + txtSz.Width;
                int startX = Math.Max((int)Math.Round(10 * _scale), (this.Width - totalW) / 2);
                int iconY = (this.Height - iconSize) / 2;

                using (Pen ip = new Pen(ink, Math.Max(1.4f, 1.6f * _scale)))
                {
                    ip.StartCap = LineCap.Round;
                    ip.EndCap = LineCap.Round;
                    ip.LineJoin = LineJoin.Round;
                    float mid = startX + iconSize * 0.5f;
                    g.DrawLine(ip, mid, iconY + 1, mid, iconY + iconSize * 0.65f);
                    g.DrawLines(ip, new PointF[]
                    {
                        new PointF(startX + iconSize * 0.25f, iconY + iconSize * 0.42f),
                        new PointF(mid, iconY + iconSize * 0.68f),
                        new PointF(startX + iconSize * 0.75f, iconY + iconSize * 0.42f)
                    });
                    g.DrawLines(ip, new PointF[]
                    {
                        new PointF(startX + 1, iconY + iconSize * 0.74f),
                        new PointF(startX + 1, iconY + iconSize - 1),
                        new PointF(startX + iconSize - 1, iconY + iconSize - 1),
                        new PointF(startX + iconSize - 1, iconY + iconSize * 0.74f)
                    });
                }

                Rectangle tr = new Rectangle(startX + iconSize + gap, 0, Math.Max(20, this.Width - (startX + iconSize + gap) - 4), this.Height);
                TextRenderer.DrawText(g, this.Text, this.Font, tr, ink,
                    TextFormatFlags.VerticalCenter | TextFormatFlags.Left | TextFormatFlags.NoPrefix | TextFormatFlags.SingleLine);
            }
            else
            {
                TextRenderer.DrawText(g, this.Text, this.Font, this.ClientRectangle, ink,
                    TextFormatFlags.VerticalCenter | TextFormatFlags.HorizontalCenter | TextFormatFlags.NoPrefix | TextFormatFlags.SingleLine);
            }
        }
    }

    internal sealed class WadaProgressBar : Control
    {
        private int _value;
        private bool _isComplete;
        private bool _isError;
        private float _scale = 1f;

        public int Value
        {
            get { return _value; }
            set
            {
                int v = Math.Max(0, Math.Min(100, value));
                if (_value == v) return;
                _value = v;
                this.Invalidate();
            }
        }

        public bool IsComplete { get { return _isComplete; } set { _isComplete = value; this.Invalidate(); } }
        public bool IsError { get { return _isError; } set { _isError = value; this.Invalidate(); } }

        public WadaProgressBar()
        {
            this.DoubleBuffered = true;
            this.BackColor = WadaPalette.DeepIndigo;
            ApplyScale(1f);
        }

        public void ApplyScale(float scale)
        {
            _scale = Math.Max(0.75f, scale);
            this.Height = Math.Max(8, (int)Math.Round(8 * _scale));
            this.Invalidate();
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.Clear(this.BackColor);

            int rad = Math.Max(3, this.Height / 2);
            Rectangle track = new Rectangle(0, 0, this.Width - 1, this.Height - 1);
            using (GraphicsPath tp = GfxUtil.RoundedRect(track, rad))
            using (SolidBrush tb = new SolidBrush(WadaPalette.InsetNavy))
            using (Pen tpen = new Pen(WadaPalette.AndoverGreen, 1f))
            {
                g.FillPath(tb, tp);
                if (_value > 0)
                {
                    int fillW = Math.Max(this.Height, (int)Math.Round((this.Width - 1) * (_value / 100.0)));
                    Rectangle fillRect = new Rectangle(0, 0, Math.Min(this.Width - 1, fillW), this.Height - 1);
                    Color fillColor = _isError ? WadaPalette.EnglishRed : (_isComplete ? WadaPalette.CossackGreen : WadaPalette.CeruleanBlue);
                    using (GraphicsPath fp = GfxUtil.RoundedRect(fillRect, rad))
                    using (SolidBrush fb = new SolidBrush(fillColor))
                    {
                        g.FillPath(fb, fp);
                    }
                }
                g.DrawPath(tpen, tp);
            }
        }
    }

    internal enum DepStatus { Pending, Fetching, Verified, Fallback, Skipped }

    internal sealed class DepRowModel
    {
        public string Name;
        public string VersionTag;
        public string Detail;
        public DepStatus Status;
        public DepRowModel(string name, string ver, string detail)
        {
            Name = name; VersionTag = ver; Detail = detail; Status = DepStatus.Pending;
        }
    }

    internal sealed class WadaProvisionerPanel : Control
    {
        private readonly DepRowModel[] _rows;
        private float _scale = 1f;
        private int _spinnerFrame;

        public WadaProvisionerPanel(DepRowModel[] rows)
        {
            _rows = rows;
            this.DoubleBuffered = true;
            this.BackColor = WadaPalette.DeepIndigo;
            this.SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer, true);
        }

        public void ApplyScale(float scale)
        {
            _scale = Math.Max(0.75f, scale);
            this.Invalidate();
        }

        public void TickSpinner()
        {
            _spinnerFrame = (_spinnerFrame + 1) % 12;
            bool anyFetch = false;
            for (int i = 0; i < _rows.Length; i++) { if (_rows[i].Status == DepStatus.Fetching) { anyFetch = true; break; } }
            if (anyFetch) this.Invalidate();
        }

        public int MeasureRequiredHeight()
        {
            int rowH = (int)Math.Round(46 * _scale);
            int gap = (int)Math.Round(8 * _scale);
            return (_rows.Length * rowH) + ((_rows.Length - 1) * gap);
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.TextRenderingHint = TextRenderingHint.ClearTypeGridFit;
            g.Clear(this.BackColor);

            int rowH = (int)Math.Round(46 * _scale);
            int gap = (int)Math.Round(8 * _scale);
            int rad = Math.Max(3, (int)Math.Round(4 * _scale));

            using (Font fName = GfxUtil.MakePixelFont("Segoe UI", 13f, _scale, FontStyle.Bold))
            using (Font fMono = GfxUtil.MakePixelFont("Consolas", 11.5f, _scale, FontStyle.Regular))
            using (Font fPill = GfxUtil.MakePixelFont("Consolas", 11f, _scale, FontStyle.Bold))
            {
                for (int i = 0; i < _rows.Length; i++)
                {
                    DepRowModel item = _rows[i];
                    int y = i * (rowH + gap);
                    Rectangle card = new Rectangle(0, y, this.Width - 1, rowH - 1);

                    using (GraphicsPath cp = GfxUtil.RoundedRect(card, rad))
                    using (SolidBrush cb = new SolidBrush(WadaPalette.InsetNavy))
                    using (Pen cpen = new Pen(item.Status == DepStatus.Fetching ? WadaPalette.CeruleanBlue : WadaPalette.AndoverGreen, 1f))
                    {
                        g.FillPath(cb, cp);
                        g.DrawPath(cpen, cp);
                    }

                    // Left status icon / spinner
                    int icoSz = (int)Math.Round(16 * _scale);
                    int icoX = (int)Math.Round(14 * _scale);
                    int icoY = y + (rowH - icoSz) / 2;
                    Rectangle icoR = new Rectangle(icoX, icoY, icoSz, icoSz);

                    if (item.Status == DepStatus.Verified)
                    {
                        using (SolidBrush sb = new SolidBrush(WadaPalette.CossackGreen)) { g.FillEllipse(sb, icoR); }
                        using (Pen p = new Pen(WadaPalette.SulphurYellow, Math.Max(1.4f, 1.6f * _scale)))
                        {
                            p.StartCap = LineCap.Round; p.EndCap = LineCap.Round;
                            g.DrawLines(p, new PointF[] {
                                new PointF(icoR.X + icoSz * 0.26f, icoR.Y + icoSz * 0.52f),
                                new PointF(icoR.X + icoSz * 0.44f, icoR.Y + icoSz * 0.70f),
                                new PointF(icoR.X + icoSz * 0.75f, icoR.Y + icoSz * 0.34f)
                            });
                        }
                    }
                    else if (item.Status == DepStatus.Fetching)
                    {
                        using (Pen track = new Pen(WadaPalette.AndoverGreen, Math.Max(1.6f, 2f * _scale)))
                        using (Pen arc = new Pen(WadaPalette.CeruleanBlue, Math.Max(1.6f, 2f * _scale)))
                        {
                            g.DrawEllipse(track, icoR);
                            g.DrawArc(arc, icoR, _spinnerFrame * 30f, 110f);
                        }
                    }
                    else if (item.Status == DepStatus.Fallback)
                    {
                        using (SolidBrush sb = new SolidBrush(WadaPalette.YellowOrange)) { g.FillEllipse(sb, icoR); }
                        using (Pen p = new Pen(WadaPalette.DeepIndigo, Math.Max(1.5f, 1.8f * _scale)))
                        {
                            float cx = icoR.X + icoSz * 0.5f;
                            g.DrawLine(p, cx, icoR.Y + icoSz * 0.26f, cx, icoR.Y + icoSz * 0.56f);
                            g.DrawLine(p, cx, icoR.Y + icoSz * 0.70f, cx, icoR.Y + icoSz * 0.76f);
                        }
                    }
                    else
                    {
                        using (Pen p = new Pen(WadaPalette.AndoverGreen, Math.Max(1.4f, 1.5f * _scale)))
                        {
                            g.DrawEllipse(p, icoR);
                        }
                    }

                    // Pill text & style
                    string pillText = "Queued";
                    Color pillBg = WadaPalette.DarkTyrian;
                    Color pillFg = WadaPalette.AshBlue;
                    Color pillBorder = WadaPalette.AndoverGreen;
                    if (item.Status == DepStatus.Verified) { pillText = "Verified"; pillBg = WadaPalette.CossackGreen; pillFg = WadaPalette.SulphurYellow; pillBorder = WadaPalette.CossackGreen; }
                    else if (item.Status == DepStatus.Fetching) { pillText = "Fetching..."; pillBg = WadaPalette.CeruleanBlue; pillFg = WadaPalette.SulphurYellow; pillBorder = WadaPalette.CeruleanBlue; }
                    else if (item.Status == DepStatus.Fallback) { pillText = "Bundled Fallback"; pillBg = WadaPalette.YellowOrange; pillFg = WadaPalette.DeepIndigo; pillBorder = WadaPalette.YellowOrange; }
                    else if (item.Status == DepStatus.Skipped) { pillText = "Skipped"; pillBg = WadaPalette.DarkTyrian; pillFg = WadaPalette.AshBlue; pillBorder = WadaPalette.AndoverGreen; }

                    int pillW = GfxUtil.MeasureSingleLine(pillText, fPill).Width + (int)Math.Round(18 * _scale);
                    int pillH = (int)Math.Round(22 * _scale);
                    Rectangle pillRect = new Rectangle(this.Width - pillW - (int)Math.Round(14 * _scale), y + (rowH - pillH) / 2, pillW, pillH);
                    using (GraphicsPath pp = GfxUtil.RoundedRect(pillRect, Math.Max(2, (int)Math.Round(3 * _scale))))
                    using (SolidBrush pb = new SolidBrush(pillBg))
                    using (Pen ppen = new Pen(pillBorder, 1f))
                    {
                        g.FillPath(pb, pp);
                        g.DrawPath(ppen, pp);
                        TextRenderer.DrawText(g, pillText, fPill, pillRect, pillFg,
                            TextFormatFlags.VerticalCenter | TextFormatFlags.HorizontalCenter | TextFormatFlags.NoPrefix | TextFormatFlags.SingleLine);
                    }

                    // Component name + version tag
                    int textX = icoR.Right + (int)Math.Round(12 * _scale);
                    int nameW = GfxUtil.MeasureSingleLine(item.Name, fName).Width;
                    int verW = GfxUtil.MeasureSingleLine(item.VersionTag, fMono).Width + (int)Math.Round(12 * _scale);
                    int verH = (int)Math.Round(18 * _scale);

                    TextRenderer.DrawText(g, item.Name, fName, new Rectangle(textX, y, nameW + 6, rowH),
                        WadaPalette.SulphurYellow, TextFormatFlags.VerticalCenter | TextFormatFlags.Left | TextFormatFlags.NoPrefix | TextFormatFlags.SingleLine);

                    Rectangle verRect = new Rectangle(textX + nameW + (int)Math.Round(8 * _scale), y + (rowH - verH) / 2, verW, verH);
                    using (GraphicsPath vp = GfxUtil.RoundedRect(verRect, 3))
                    using (SolidBrush vb = new SolidBrush(WadaPalette.DeepIndigo))
                    using (Pen vpen = new Pen(WadaPalette.AndoverGreen, 1f))
                    {
                        g.FillPath(vb, vp);
                        g.DrawPath(vpen, vp);
                        TextRenderer.DrawText(g, item.VersionTag, fMono, verRect, WadaPalette.NileBlue,
                            TextFormatFlags.VerticalCenter | TextFormatFlags.HorizontalCenter | TextFormatFlags.NoPrefix | TextFormatFlags.SingleLine);
                    }

                    // Tabular detail right of version tag
                    int detX = verRect.Right + (int)Math.Round(12 * _scale);
                    int detW = pillRect.Left - detX - (int)Math.Round(10 * _scale);
                    if (detW > 40)
                    {
                        TextRenderer.DrawText(g, item.Detail ?? "", fMono, new Rectangle(detX, y, detW, rowH),
                            WadaPalette.AshBlue, TextFormatFlags.VerticalCenter | TextFormatFlags.Right | TextFormatFlags.NoPrefix | TextFormatFlags.EndEllipsis | TextFormatFlags.SingleLine);
                    }
                }
            }
        }
    }

    internal sealed class WadaConsoleView : Control
    {
        private readonly List<string> _lines = new List<string>();
        private Font _monoFont;
        private float _scale = 1f;
        private int _scrollOffset;
        private bool _draggingThumb;
        private int _dragStartY;
        private int _dragStartOffset;

        public WadaConsoleView()
        {
            this.DoubleBuffered = true;
            this.BackColor = WadaPalette.InsetNavy;
            this.SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer, true);
            ApplyScale(1f);
        }

        public void ApplyScale(float scale)
        {
            _scale = Math.Max(0.75f, scale);
            Font next = GfxUtil.MakePixelFont("Consolas", 11.5f, _scale, FontStyle.Regular);
            Font prev = _monoFont;
            _monoFont = next;
            if (prev != null) prev.Dispose();
            this.Invalidate();
        }

        protected override void Dispose(bool disposing)
        {
            if (disposing && _monoFont != null)
            {
                _monoFont.Dispose();
                _monoFont = null;
            }
            base.Dispose(disposing);
        }

        public int LineCount { get { return _lines.Count; } }

        private int LineHeightPx() { return Math.Max(16, (int)Math.Ceiling(_monoFont.Height * 1.45f)); }

        public void ClearLines()
        {
            _lines.Clear();
            _scrollOffset = 0;
            this.Invalidate();
        }

        public void AppendLine(string line)
        {
            _lines.Add(line ?? "");
            int maxVis = Math.Max(1, (this.Height - (int)Math.Round(16 * _scale)) / LineHeightPx());
            _scrollOffset = Math.Max(0, _lines.Count - maxVis);
            this.Invalidate();
        }

        protected override void OnMouseWheel(MouseEventArgs e)
        {
            int maxVis = Math.Max(1, (this.Height - (int)Math.Round(16 * _scale)) / LineHeightPx());
            int maxScroll = Math.Max(0, _lines.Count - maxVis);
            _scrollOffset = Math.Max(0, Math.Min(maxScroll, _scrollOffset + (e.Delta > 0 ? -2 : 2)));
            this.Invalidate();
            base.OnMouseWheel(e);
        }

        protected override void OnMouseDown(MouseEventArgs e)
        {
            if (e.Button == MouseButtons.Left && e.X >= this.Width - (int)Math.Round(14 * _scale))
            {
                _draggingThumb = true;
                _dragStartY = e.Y;
                _dragStartOffset = _scrollOffset;
            }
            base.OnMouseDown(e);
        }

        protected override void OnMouseMove(MouseEventArgs e)
        {
            if (_draggingThumb)
            {
                int maxVis = Math.Max(1, (this.Height - (int)Math.Round(16 * _scale)) / LineHeightPx());
                int maxScroll = Math.Max(1, _lines.Count - maxVis);
                int trackH = Math.Max(20, this.Height - (int)Math.Round(16 * _scale));
                int dy = e.Y - _dragStartY;
                _scrollOffset = Math.Max(0, Math.Min(maxScroll, _dragStartOffset + (int)((dy / (double)trackH) * maxScroll)));
                this.Invalidate();
            }
            base.OnMouseMove(e);
        }

        protected override void OnMouseUp(MouseEventArgs e) { _draggingThumb = false; base.OnMouseUp(e); }

        private static Color PickLineColor(string line)
        {
            if (line.StartsWith("[OK]") || line.StartsWith("[DONE]") || line.StartsWith("[QA PASS]")) return WadaPalette.BenzolGreen;
            if (line.StartsWith("[ERROR]") || line.StartsWith("[QA FAIL]")) return WadaPalette.EnglishRed;
            if (line.StartsWith("[INFO]")) return WadaPalette.YellowOrange;
            if (line.StartsWith("[DEPS]") || line.IndexOf("winget", StringComparison.OrdinalIgnoreCase) >= 0
                || line.IndexOf("FFmpeg", StringComparison.OrdinalIgnoreCase) >= 0
                || line.IndexOf("yt-dlp", StringComparison.OrdinalIgnoreCase) >= 0
                || line.IndexOf("aria2c", StringComparison.OrdinalIgnoreCase) >= 0) return WadaPalette.CalamineBlue;
            if (line.StartsWith("[1/") || line.StartsWith("[2/") || line.StartsWith("[3/") || line.StartsWith("[4/") || line.StartsWith("[5/") || line.StartsWith("[6/")) return WadaPalette.SulphurYellow;
            return WadaPalette.NileBlue;
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.TextRenderingHint = TextRenderingHint.ClearTypeGridFit;

            Rectangle r = new Rectangle(0, 0, this.Width - 1, this.Height - 1);
            using (GraphicsPath rp = GfxUtil.RoundedRect(r, Math.Max(3, (int)Math.Round(4 * _scale))))
            using (SolidBrush bg = new SolidBrush(WadaPalette.InsetNavy))
            using (Pen bp = new Pen(WadaPalette.AndoverGreen, 1f))
            {
                g.FillPath(bg, rp);
                g.DrawPath(bp, rp);
            }

            int pad = (int)Math.Round(10 * _scale);
            int lh = LineHeightPx();
            if (_lines.Count == 0)
            {
                TextRenderer.DrawText(g, "Installer CLI log ready. Click Install HyperPull to begin (Ctrl+Shift+D for QA stress harness).", _monoFont,
                    new Rectangle(pad, pad, this.Width - pad * 2, lh), WadaPalette.AshBlue,
                    TextFormatFlags.Left | TextFormatFlags.NoPrefix | TextFormatFlags.EndEllipsis);
                return;
            }

            int maxVis = Math.Max(1, (this.Height - pad * 2) / lh);
            int y = pad;
            for (int i = _scrollOffset; i < _lines.Count && i < _scrollOffset + maxVis; i++)
            {
                string line = _lines[i];
                TextRenderer.DrawText(g, line, _monoFont, new Rectangle(pad, y, this.Width - pad * 2 - (int)Math.Round(10 * _scale), lh),
                    PickLineColor(line), TextFormatFlags.Left | TextFormatFlags.NoPrefix | TextFormatFlags.EndEllipsis);
                y += lh;
            }

            if (_lines.Count > maxVis)
            {
                int barW = Math.Max(5, (int)Math.Round(6 * _scale));
                int trackX = this.Width - barW - (int)Math.Round(5 * _scale);
                int trackY = (int)Math.Round(8 * _scale);
                int trackH = this.Height - trackY * 2;
                using (SolidBrush gutter = new SolidBrush(WadaPalette.DeepIndigo)) { g.FillRectangle(gutter, trackX, trackY, barW, trackH); }
                int thumbH = Math.Max((int)Math.Round(20 * _scale), (int)(trackH * (maxVis / (double)_lines.Count)));
                int maxScroll = Math.Max(1, _lines.Count - maxVis);
                int thumbY = trackY + (int)((trackH - thumbH) * (_scrollOffset / (double)maxScroll));
                using (GraphicsPath tp = GfxUtil.RoundedRect(new Rectangle(trackX, thumbY, barW, thumbH), 2))
                using (SolidBrush tb = new SolidBrush(WadaPalette.AndoverGreen)) { g.FillPath(tb, tp); }
            }
        }
    }

    internal enum InstallerViewMode { Setup, Provisioning, Complete, Uninstall }

    internal sealed class SetupForm : Form
    {
        private const string AppVersion = "12.1.1";
        private const int LogicalMinWidth = 760;
        private const int LogicalMinHeight = 560;

        private float _osDpiScale = 1f;
        private float _simScale = 1f;
        private int _stressMode; // 0=Normal, 1=150% Scale, 2=Long Path, 3=Provisioner+Drawer, 4=Safe Uninstall
        private InstallerViewMode _viewMode = InstallerViewMode.Setup;

        private string _installDir;
        private string _realInstallDir;
        private string _installedExePath = "";

        private readonly Panel _header;
        private readonly WadaButton _btnMin;
        private readonly WadaButton _btnWinClose;

        // Setup view controls
        private readonly Panel _pathBox;
        private readonly WadaButton _btnChangeDir;
        private readonly WadaCheckBox _chkDesktop;
        private readonly WadaCheckBox _chkStartup;
        private readonly WadaCheckBox _chkDeps;
        private readonly WadaCheckBox _chkLaunch;

        // Live CLI Provisioner controls
        private readonly DepRowModel[] _depRows;
        private readonly WadaProvisionerPanel _provisionerPanel;
        private readonly System.Windows.Forms.Timer _spinTimer;

        // Completion Card
        private readonly Panel _completeCard;

        // Safe Uninstall Sheet controls
        private readonly WadaCheckBox _unChkBins;
        private readonly WadaCheckBox _unChkNative;
        private readonly WadaCheckBox _unChkData;
        private readonly WadaCheckBox _unChkCli;

        // Progress + Collapsible Console Drawer
        private readonly WadaProgressBar _progress;
        private readonly Panel _drawerHeader;
        private readonly WadaConsoleView _consoleView;

        // Footer Actions
        private readonly Panel _footerPanel;
        private readonly WadaButton _btnUninstallLink;
        private readonly WadaButton _btnSecondary;
        private readonly WadaButton _btnPrimary;

        private string _statusText = "Ready to install · No UAC admin rights required";
        private int _pctValue;
        private bool _drawerOpen;
        private bool _drawerHover;
        private bool _busy;
        private bool _uninstallDone;

        // Computed layout Y coordinates for crisp OwnerDraw labels (no overlapping ever!)
        private int _lblPathY;
        private int _lblPathH;
        private int _lblSectionTitleY;
        private int _lblSectionTitleH;
        private int _statusRowY;
        private int _statusRowH;
        private int _padX;
        private int _contentW;

        private bool _draggingWin;
        private Point _dragCursorStart;
        private Point _dragFormStart;

        private float ScaleFactor { get { return _osDpiScale * _simScale; } }
        private int S(int logicalPx) { return (int)Math.Round(logicalPx * ScaleFactor); }

        public SetupForm(bool autoUninstall)
        {
            string localApp = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
            _realInstallDir = Path.Combine(localApp, "HyperPull", "App");
            _installDir = _realInstallDir;

            this.Text = "HyperPull v" + AppVersion + " — Portable Installer";
            this.FormBorderStyle = FormBorderStyle.None;
            this.StartPosition = FormStartPosition.CenterScreen;
            this.AutoScaleMode = AutoScaleMode.None; // We manage pixel-perfect DPI layout explicitly!
            this.BackColor = WadaPalette.DeepIndigo;
            this.ForeColor = WadaPalette.SulphurYellow;
            this.DoubleBuffered = true;
            this.KeyPreview = true;

            using (Graphics g = this.CreateGraphics())
            {
                _osDpiScale = Math.Max(1.0f, g.DpiX / 96.0f);
            }

            try
            {
                Assembly asm = Assembly.GetExecutingAssembly();
                using (Stream s = asm.GetManifestResourceStream("hyperpull.ico"))
                {
                    if (s != null) this.Icon = new Icon(s);
                }
            }
            catch { }

            // 1. Unified Dark Header
            _header = new Panel();
            _header.BackColor = WadaPalette.DarkTyrian;
            _header.Paint += OnPaintHeader;
            _header.MouseDown += OnHeaderMouseDown;
            _header.MouseMove += OnHeaderMouseMove;
            _header.MouseUp += OnHeaderMouseUp;

            _btnMin = new WadaButton("-", WadaButtonKind.WindowMin, false);
            _btnMin.Click += delegate { this.WindowState = FormWindowState.Minimized; };
            _btnWinClose = new WadaButton("x", WadaButtonKind.WindowClose, false);
            _btnWinClose.Click += delegate { if (!_busy) this.Close(); };
            _header.Controls.Add(_btnMin);
            _header.Controls.Add(_btnWinClose);
            this.Controls.Add(_header);

            // 2. Path Selector Box + Auto-Width Change... Button
            _pathBox = new Panel();
            _pathBox.BackColor = WadaPalette.DeepIndigo;
            _pathBox.Paint += OnPaintPathBox;
            this.Controls.Add(_pathBox);

            _btnChangeDir = new WadaButton("Change...", WadaButtonKind.Secondary, false);
            _btnChangeDir.Click += OnChangeDirClick;
            this.Controls.Add(_btnChangeDir);

            // 3. Concise, Unclipped Setup Checkboxes
            _chkDesktop = new WadaCheckBox("Create Desktop & Start Menu shortcuts", true);
            _chkStartup = new WadaCheckBox("Launch automatically in System Tray at Windows startup", true);
            _chkDeps = new WadaCheckBox("Install missing CLI tools via winget (FFmpeg, yt-dlp, aria2c)", true);
            _chkLaunch = new WadaCheckBox("Open HyperPull Studio immediately after setup", true);
            this.Controls.Add(_chkDesktop);
            this.Controls.Add(_chkStartup);
            this.Controls.Add(_chkDeps);
            this.Controls.Add(_chkLaunch);

            // 4. Live 4-Row CLI Dependency Provisioner
            _depRows = new DepRowModel[]
            {
                new DepRowModel("HyperPull Core Engine", "v" + AppVersion, "9.4 MB single-EXE"),
                new DepRowModel("FFmpeg (Media Encoding)", "v7.1", "H.265 / NVENC & Muxing"),
                new DepRowModel("yt-dlp (Stream Extraction)", "2026.12", "1,000+ video platforms"),
                new DepRowModel("aria2c (Multi-Thread Engine)", "v1.37", "BitTorrent DHT & Magnet")
            };
            _provisionerPanel = new WadaProvisionerPanel(_depRows);
            this.Controls.Add(_provisionerPanel);

            _spinTimer = new System.Windows.Forms.Timer();
            _spinTimer.Interval = 90;
            _spinTimer.Tick += delegate { _provisionerPanel.TickSpinner(); };
            _spinTimer.Start();

            // 5. Restrained Post-Install Completion Card
            _completeCard = new Panel();
            _completeCard.BackColor = WadaPalette.DeepIndigo;
            _completeCard.Paint += OnPaintCompleteCard;
            this.Controls.Add(_completeCard);

            // 6. Inline Safe Uninstall & Granular Retention Sheet
            _unChkBins = new WadaCheckBox("Remove HyperPull application binaries & shortcuts", true);
            _unChkNative = new WadaCheckBox("Unregister Chrome, Firefox & Edge native messaging hosts", true);
            _unChkData = new WadaCheckBox("Also delete saved download history, settings & custom rules", false);
            _unChkData.SetBadgeStyle(ComputeUserDataSizeLabel(), WadaPalette.WarnSoft, WadaPalette.YellowOrange);
            _unChkCli = new WadaCheckBox("Remove shared CLI tools (FFmpeg, yt-dlp, aria2c)", false);
            _unChkCli.SubNote = "Other apps may depend on these — unchecked by default for safety.";
            this.Controls.Add(_unChkBins);
            this.Controls.Add(_unChkNative);
            this.Controls.Add(_unChkData);
            this.Controls.Add(_unChkCli);

            // 7. Flat 8px Progress Track + Collapsible Console Drawer
            _progress = new WadaProgressBar();
            this.Controls.Add(_progress);

            _drawerHeader = new Panel();
            _drawerHeader.BackColor = WadaPalette.DeepIndigo;
            _drawerHeader.Cursor = Cursors.Hand;
            _drawerHeader.Paint += OnPaintDrawerHeader;
            _drawerHeader.MouseEnter += delegate { _drawerHover = true; _drawerHeader.Invalidate(); };
            _drawerHeader.MouseLeave += delegate { _drawerHover = false; _drawerHeader.Invalidate(); };
            _drawerHeader.Click += delegate { ToggleConsoleDrawer(!_drawerOpen); };
            this.Controls.Add(_drawerHeader);

            _consoleView = new WadaConsoleView();
            this.Controls.Add(_consoleView);

            // 8. Full-Width Action Footer
            _footerPanel = new Panel();
            _footerPanel.BackColor = WadaPalette.FooterBg;
            _footerPanel.Paint += OnPaintFooter;

            _btnUninstallLink = new WadaButton("Uninstall...", WadaButtonKind.DestructiveLink, false);
            _btnUninstallLink.Click += delegate { if (!_busy) SwitchViewMode(InstallerViewMode.Uninstall); };

            _btnSecondary = new WadaButton("Cancel", WadaButtonKind.Secondary, false);
            _btnSecondary.Click += OnSecondaryButtonClick;

            _btnPrimary = new WadaButton("Install HyperPull", WadaButtonKind.Primary, true);
            _btnPrimary.Click += OnPrimaryButtonClick;

            _footerPanel.Controls.Add(_btnUninstallLink);
            _footerPanel.Controls.Add(_btnSecondary);
            _footerPanel.Controls.Add(_btnPrimary);
            this.Controls.Add(_footerPanel);

            this.Paint += OnPaintFormChrome;
            this.KeyDown += OnFormKeyDown;

            LayoutAllControls();

            if (autoUninstall)
            {
                this.Shown += delegate { SwitchViewMode(InstallerViewMode.Uninstall); };
            }
        }

        private static string ComputeUserDataSizeLabel()
        {
            try
            {
                string dataDir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "HyperPull", "HyperPull");
                if (!Directory.Exists(dataDir)) return "0.0 MB";
                long total = 0;
                foreach (string f in Directory.GetFiles(dataDir, "*", SearchOption.AllDirectories))
                {
                    try { total += new FileInfo(f).Length; } catch { }
                }
                return string.Format("{0:0.0} MB", total / 1048576.0);
            }
            catch { return "0.0 MB"; }
        }

        private void OnFormKeyDown(object sender, KeyEventArgs e)
        {
            if (e.KeyCode == Keys.Escape && !_busy)
            {
                if (_viewMode == InstallerViewMode.Uninstall) SwitchViewMode(InstallerViewMode.Setup);
                else this.Close();
                return;
            }
            // Built-in Multi-DPI & Edge-Case Stress Harness (Ctrl+Shift+D)
            if (e.Control && e.Shift && e.KeyCode == Keys.D && !_busy)
            {
                e.Handled = true;
                CycleStressHarness();
            }
        }

        private void CycleStressHarness()
        {
            _stressMode = (_stressMode + 1) % 5;
            if (_stressMode == 0)
            {
                _simScale = 1.0f;
                _installDir = _realInstallDir;
                _drawerOpen = false;
                SwitchViewMode(InstallerViewMode.Setup);
                _statusText = "Ready to install · No UAC admin rights required";
            }
            else if (_stressMode == 1)
            {
                _simScale = 1.35f;
                _installDir = _realInstallDir;
                SwitchViewMode(InstallerViewMode.Setup);
                _statusText = "[QA Stress 1/4] Simulated High-DPI Font Scale (1.35x)";
            }
            else if (_stressMode == 2)
            {
                _simScale = 1.0f;
                _installDir = @"C:\Users\Administrator\AppData\Local\Programs\HyperPull_Portable_v12.1.1_x64\bin\App";
                SwitchViewMode(InstallerViewMode.Setup);
                _statusText = "[QA Stress 2/4] Ultra-Long Windows Path (Middle-Ellipsis)";
            }
            else if (_stressMode == 3)
            {
                _simScale = 1.0f;
                _installDir = _realInstallDir;
                _depRows[0].Status = DepStatus.Verified; _depRows[0].Detail = "9.4 MB verified";
                _depRows[1].Status = DepStatus.Verified; _depRows[1].Detail = "On PATH";
                _depRows[2].Status = DepStatus.Fetching; _depRows[2].Detail = "winget 14.8 MB";
                _depRows[3].Status = DepStatus.Fallback; _depRows[3].Detail = "Offline mode";
                _drawerOpen = true;
                SwitchViewMode(InstallerViewMode.Provisioning);
                _pctValue = 68; _progress.Value = 68;
                _statusText = "[QA Stress 3/4] Live 4-Row Provisioner + Expanded CLI Drawer";
            }
            else
            {
                _simScale = 1.0f;
                _drawerOpen = false;
                SwitchViewMode(InstallerViewMode.Uninstall);
                _statusText = "[QA Stress 4/4] Inline Safe Uninstall & Data Retention Sheet";
            }
            LayoutAllControls();
            string audit = RunGeometricAudit();
            _consoleView.AppendLine(audit);
            _drawerHeader.Invalidate();
        }

        private void SwitchViewMode(InstallerViewMode mode)
        {
            _viewMode = mode;
            _uninstallDone = false;
            _btnPrimary.Visible = true;
            if (mode == InstallerViewMode.Setup)
            {
                _btnSecondary.Text = "Cancel";
                _btnPrimary.Text = "Install HyperPull";
                _btnPrimary.SetStyleKind(WadaButtonKind.Primary, true);
            }
            else if (mode == InstallerViewMode.Provisioning)
            {
                _btnSecondary.Text = "Cancel";
                _btnPrimary.Text = "Installing...";
                _btnPrimary.SetStyleKind(WadaButtonKind.Primary, false);
            }
            else if (mode == InstallerViewMode.Complete)
            {
                _btnSecondary.Text = "Close";
                _btnPrimary.Text = "Launch HyperPull Studio";
                _btnPrimary.SetStyleKind(WadaButtonKind.Primary, false);
            }
            else if (mode == InstallerViewMode.Uninstall)
            {
                _unChkData.SetBadgeStyle(ComputeUserDataSizeLabel(), WadaPalette.WarnSoft, WadaPalette.YellowOrange);
                _btnSecondary.Text = "Back to Setup";
                _btnPrimary.Text = "Confirm & Uninstall";
                _btnPrimary.SetStyleKind(WadaButtonKind.DestructiveSolid, false);
                _statusText = "Review items to remove · Your Downloads folder is never deleted";
                _pctValue = 0; _progress.IsComplete = false; _progress.IsError = false; _progress.Value = 0;
            }
            LayoutAllControls();
        }

        private void LayoutAllControls()
        {
            float sc = ScaleFactor;
            _btnMin.ApplyScale(sc);
            _btnWinClose.ApplyScale(sc);
            _btnChangeDir.ApplyScale(sc);
            _chkDesktop.ApplyScale(sc);
            _chkStartup.ApplyScale(sc);
            _chkDeps.ApplyScale(sc);
            _chkLaunch.ApplyScale(sc);
            _unChkBins.ApplyScale(sc);
            _unChkNative.ApplyScale(sc);
            _unChkData.ApplyScale(sc);
            _unChkCli.ApplyScale(sc);
            _provisionerPanel.ApplyScale(sc);
            _progress.ApplyScale(sc);
            _consoleView.ApplyScale(sc);
            _btnUninstallLink.ApplyScale(sc);
            _btnSecondary.ApplyScale(sc);
            _btnPrimary.ApplyScale(sc);

            _padX = S(24);

            // Compute minimum required content width dynamically so NO checkbox, header, or footer button EVER clips!
            int reqContentW = S(LogicalMinWidth) - (_padX * 2);
            WadaCheckBox[] allChks = new WadaCheckBox[] { _chkDesktop, _chkStartup, _chkDeps, _chkLaunch, _unChkBins, _unChkNative, _unChkData, _unChkCli };
            foreach (WadaCheckBox cb in allChks)
            {
                int cw = cb.MeasureRequiredWidth();
                if (cw > reqContentW) reqContentW = cw;
            }

            Size szUninstall = _btnUninstallLink.MeasureIdealSize();
            Size szSec = _btnSecondary.MeasureIdealSize();
            Size szPri = _btnPrimary.MeasureIdealSize();
            int footerMinW = szUninstall.Width + szSec.Width + szPri.Width + S(64);
            if (footerMinW > reqContentW) reqContentW = footerMinW;

            int winW = Math.Max(S(LogicalMinWidth), reqContentW + _padX * 2);
            Rectangle wa = (Screen.PrimaryScreen != null) ? Screen.PrimaryScreen.WorkingArea : new Rectangle(0, 0, 1920, 1080);
            if (winW > wa.Width - 32) winW = wa.Width - 32;
            _contentW = winW - (_padX * 2);

            // 1. Header Zone (generous padding: 20px 24px, measured from title + subtitle heights)
            int titleH, subH;
            using (Font ft = GfxUtil.MakePixelFont("Segoe UI", 18f, sc, FontStyle.Bold))
            using (Font fs = GfxUtil.MakePixelFont("Segoe UI", 13f, sc, FontStyle.Regular))
            {
                titleH = (int)Math.Ceiling(ft.Height * 1.38f);
                subH = (int)Math.Ceiling(fs.Height * 1.45f);
            }
            int headerH = S(20) + titleH + S(4) + subH + S(18);
            _header.Bounds = new Rectangle(1, 1, winW - 2, headerH);

            Size minSz = _btnMin.MeasureIdealSize();
            Size clsSz = _btnWinClose.MeasureIdealSize();
            _btnWinClose.Bounds = new Rectangle(_header.Width - clsSz.Width, 0, clsSz.Width, clsSz.Height);
            _btnMin.Bounds = new Rectangle(_btnWinClose.Left - minSz.Width, 0, minSz.Width, minSz.Height);

            int y = _header.Bottom + S(20);

            bool showSetup = (_viewMode == InstallerViewMode.Setup);
            bool showProv = (_viewMode == InstallerViewMode.Provisioning);
            bool showDone = (_viewMode == InstallerViewMode.Complete);
            bool showUn = (_viewMode == InstallerViewMode.Uninstall);

            _pathBox.Visible = showSetup;
            _btnChangeDir.Visible = showSetup;
            _chkDesktop.Visible = showSetup;
            _chkStartup.Visible = showSetup;
            _chkDeps.Visible = showSetup;
            _chkLaunch.Visible = showSetup;
            _provisionerPanel.Visible = showProv;
            _completeCard.Visible = showDone;
            _unChkBins.Visible = showUn;
            _unChkNative.Visible = showUn;
            _unChkData.Visible = showUn;
            _unChkCli.Visible = showUn;

            if (showSetup)
            {
                using (Font fc = GfxUtil.MakePixelFont("Segoe UI", 11f, sc, FontStyle.Bold))
                {
                    _lblPathY = y;
                    _lblPathH = (int)Math.Ceiling(fc.Height * 1.45f);
                }
                y += _lblPathH + S(8);

                Size chgSz = _btnChangeDir.MeasureIdealSize();
                int pathH = Math.Max(S(40), chgSz.Height);
                int pathGap = S(10);
                _pathBox.Bounds = new Rectangle(_padX, y, _contentW - chgSz.Width - pathGap, pathH);
                _btnChangeDir.Bounds = new Rectangle(_pathBox.Right + pathGap, y, chgSz.Width, pathH);
                y += pathH + S(20);

                WadaCheckBox[] setupChks = new WadaCheckBox[] { _chkDesktop, _chkStartup, _chkDeps, _chkLaunch };
                for (int i = 0; i < setupChks.Length; i++)
                {
                    int ch = setupChks[i].MeasureRequiredHeight();
                    setupChks[i].Bounds = new Rectangle(_padX, y, _contentW, ch);
                    y += ch + (i < setupChks.Length - 1 ? S(14) : 0);
                }
            }
            else if (showProv)
            {
                using (Font fc = GfxUtil.MakePixelFont("Segoe UI", 11f, sc, FontStyle.Bold))
                {
                    _lblSectionTitleY = y;
                    _lblSectionTitleH = (int)Math.Ceiling(fc.Height * 1.45f);
                }
                y += _lblSectionTitleH + S(10);

                int ph = _provisionerPanel.MeasureRequiredHeight();
                _provisionerPanel.Bounds = new Rectangle(_padX, y, _contentW, ph);
                y += ph;
            }
            else if (showDone)
            {
                int cardH = S(214);
                _completeCard.Bounds = new Rectangle(_padX, y, _contentW, cardH);
                y += cardH;
            }
            else if (showUn)
            {
                using (Font fc = GfxUtil.MakePixelFont("Segoe UI", 11f, sc, FontStyle.Bold))
                {
                    _lblSectionTitleY = y;
                    _lblSectionTitleH = (int)Math.Ceiling(fc.Height * 1.45f);
                }
                y += _lblSectionTitleH + S(12);

                WadaCheckBox[] unChks = new WadaCheckBox[] { _unChkBins, _unChkNative, _unChkData, _unChkCli };
                for (int i = 0; i < unChks.Length; i++)
                {
                    int ch = unChks[i].MeasureRequiredHeight();
                    unChks[i].Bounds = new Rectangle(_padX, y, _contentW, ch);
                    y += ch + (i < unChks.Length - 1 ? S(14) : 0);
                }
            }

            // Status & Flat 8px Progress Zone
            y += S(22);
            using (Font fStat = GfxUtil.MakePixelFont("Segoe UI", 13f, sc, FontStyle.Bold))
            {
                _statusRowY = y;
                _statusRowH = Math.Max(S(24), (int)Math.Ceiling(fStat.Height * 1.45f));
            }
            y += _statusRowH + S(8);
            _progress.Bounds = new Rectangle(_padX, y, _contentW, _progress.Height);
            y += _progress.Height + S(16);

            // Collapsible Console Output Accordion
            int drawerBtnH = S(38);
            _drawerHeader.Bounds = new Rectangle(_padX, y, _contentW, drawerBtnH);
            y += drawerBtnH;

            _consoleView.Visible = _drawerOpen;
            if (_drawerOpen)
            {
                y += S(8);
                int termH = S(156);
                _consoleView.Bounds = new Rectangle(_padX, y, _contentW, termH);
                y += termH;
            }

            y += S(20);

            // Full-Width Footer Bar (padding: 16px 24px)
            int footerPadY = S(16);
            int btnH = Math.Max(szSec.Height, szPri.Height);
            int footerH = btnH + (footerPadY * 2);

            int totalH = Math.Max(_drawerOpen ? y + footerH + 1 : S(LogicalMinHeight), y + footerH + 1);
            if (totalH > wa.Height - 24) totalH = wa.Height - 24;

            this.ClientSize = new Size(winW, totalH);
            _footerPanel.Bounds = new Rectangle(1, totalH - footerH - 1, winW - 2, footerH);

            int btnY = (footerH - btnH) / 2;
            _btnUninstallLink.Visible = showSetup;
            _btnUninstallLink.Bounds = new Rectangle(_padX - 1, btnY, szUninstall.Width, btnH);

            bool showPrimary = !_uninstallDone;
            _btnPrimary.Visible = showPrimary;
            if (showPrimary)
            {
                _btnPrimary.Bounds = new Rectangle(_footerPanel.Width - _padX - szPri.Width + 1, btnY, szPri.Width, btnH);
                _btnSecondary.Bounds = new Rectangle(_btnPrimary.Left - S(12) - szSec.Width, btnY, szSec.Width, btnH);
            }
            else
            {
                _btnSecondary.Bounds = new Rectangle(_footerPanel.Width - _padX - szSec.Width + 1, btnY, szSec.Width, btnH);
            }

            // Re-center safely inside working area if window expanded off bottom edge
            if (this.Top + this.Height > wa.Bottom) this.Top = Math.Max(wa.Top + 12, wa.Bottom - this.Height - 12);
            if (this.Left + this.Width > wa.Right) this.Left = Math.Max(wa.Left + 12, wa.Right - this.Width - 12);

            _header.Invalidate();
            _pathBox.Invalidate();
            _drawerHeader.Invalidate();
            _completeCard.Invalidate();
            _footerPanel.Invalidate();
            this.Invalidate();
        }

        public string RunGeometricAudit()
        {
            List<string> fails = new List<string>();
            bool isSetup = (_viewMode == InstallerViewMode.Setup);
            bool isUninstall = (_viewMode == InstallerViewMode.Uninstall);

            List<Control> activeButtons = new List<Control>();
            if (isSetup) { activeButtons.Add(_btnChangeDir); activeButtons.Add(_btnUninstallLink); }
            activeButtons.Add(_btnSecondary);
            if (!_uninstallDone) activeButtons.Add(_btnPrimary);

            foreach (Control c in activeButtons)
            {
                if (c.Width < 60 || c.Height < 26) fails.Add("Collapsed/missing button: " + c.Text);
                Size req = GfxUtil.MeasureSingleLine(c.Text, c.Font);
                if (req.Width > c.Width - 8) fails.Add("Width overflow on button: " + c.Text);
                if (c.Height < Math.Ceiling(c.Font.Height * 1.40f)) fails.Add("Height slice on button: " + c.Text);
            }
            if (isSetup && _btnUninstallLink.Right >= _btnSecondary.Left)
                fails.Add("Footer collision: Uninstall overlaps Cancel");
            if (!_uninstallDone && _btnSecondary.Right >= _btnPrimary.Left)
                fails.Add("Footer collision: Cancel overlaps Primary CTA");
            if (isSetup && _pathBox.Right >= _btnChangeDir.Left)
                fails.Add("Path collision: Input overlaps Change button");

            WadaCheckBox[] chks = isSetup
                ? new WadaCheckBox[] { _chkDesktop, _chkStartup, _chkDeps, _chkLaunch }
                : (isUninstall ? new WadaCheckBox[] { _unChkBins, _unChkNative, _unChkData, _unChkCli } : new WadaCheckBox[0]);
            foreach (WadaCheckBox cb in chks)
            {
                if (cb.MeasureRequiredWidth() > cb.Width + 2) fails.Add("Checkbox overflow: " + cb.Text);
                if (cb.Height < cb.MeasureRequiredHeight()) fails.Add("Checkbox height slice: " + cb.Text);
            }

            if (fails.Count == 0)
            {
                return string.Format("[QA PASS] view={0}, 0 overflows, 0 collisions, scale={1:0}% ({2}x{3}px)",
                    _viewMode, ScaleFactor * 100f, this.ClientSize.Width, this.ClientSize.Height);
            }
            return "[QA FAIL] (" + _viewMode + ") " + string.Join(" | ", fails.ToArray());
        }

        public string RunFullHeadlessQaMatrix()
        {
            List<string> lines = new List<string>();
            bool allPass = true;
            float[] scales = new float[] { 1.0f, 1.25f, 1.5f };
            InstallerViewMode[] modes = new InstallerViewMode[]
            {
                InstallerViewMode.Setup,
                InstallerViewMode.Provisioning,
                InstallerViewMode.Complete,
                InstallerViewMode.Uninstall
            };
            foreach (float s in scales)
            {
                _simScale = s;
                foreach (InstallerViewMode m in modes)
                {
                    _drawerOpen = (m == InstallerViewMode.Provisioning);
                    SwitchViewMode(m);
                    string r = RunGeometricAudit();
                    lines.Add(r);
                    if (!r.StartsWith("[QA PASS]")) allPass = false;
                }
            }
            return (allPass ? "[QA PASS] All 12 view x DPI matrix checks passed." : "[QA FAIL] Matrix check failed.")
                + Environment.NewLine + string.Join(Environment.NewLine, lines.ToArray());
        }

        protected override void OnFormClosed(FormClosedEventArgs e)
        {
            try { _spinTimer.Stop(); _spinTimer.Dispose(); } catch { }
            base.OnFormClosed(e);
        }

        private void OnHeaderMouseDown(object sender, MouseEventArgs e)
        {
            if (e.Button == MouseButtons.Left) { _draggingWin = true; _dragCursorStart = Cursor.Position; _dragFormStart = this.Location; }
        }
        private void OnHeaderMouseMove(object sender, MouseEventArgs e)
        {
            if (_draggingWin)
            {
                Point diff = Point.Subtract(Cursor.Position, new Size(_dragCursorStart));
                this.Location = Point.Add(_dragFormStart, new Size(diff));
            }
        }
        private void OnHeaderMouseUp(object sender, MouseEventArgs e) { _draggingWin = false; }

        private void OnPaintHeader(object sender, PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.TextRenderingHint = TextRenderingHint.ClearTypeGridFit;
            g.Clear(WadaPalette.DarkTyrian);

            float sc = ScaleFactor;
            int padX = S(24);
            int padTop = S(20);
            int badgeSz = S(28);

            Rectangle badge = new Rectangle(padX, padTop + S(2), badgeSz, badgeSz);
            using (GraphicsPath bp = GfxUtil.RoundedRect(badge, Math.Max(4, S(5))))
            using (SolidBrush bb = new SolidBrush(WadaPalette.DeepIndigo))
            using (Pen bpen = new Pen(WadaPalette.CeruleanBlue, Math.Max(1.2f, 1.4f * sc)))
            {
                g.FillPath(bb, bp);
                g.DrawPath(bpen, bp);
            }
            using (Pen ap = new Pen(WadaPalette.SulphurYellow, Math.Max(1.6f, 1.8f * sc)))
            {
                ap.StartCap = LineCap.Round; ap.EndCap = LineCap.Round; ap.LineJoin = LineJoin.Round;
                float cx = badge.X + badgeSz * 0.5f;
                g.DrawLine(ap, cx, badge.Y + badgeSz * 0.22f, cx, badge.Y + badgeSz * 0.64f);
                g.DrawLines(ap, new PointF[]
                {
                    new PointF(badge.X + badgeSz * 0.30f, badge.Y + badgeSz * 0.48f),
                    new PointF(cx, badge.Y + badgeSz * 0.68f),
                    new PointF(badge.X + badgeSz * 0.70f, badge.Y + badgeSz * 0.48f)
                });
                g.DrawLine(ap, badge.X + badgeSz * 0.30f, badge.Y + badgeSz * 0.80f, badge.X + badgeSz * 0.70f, badge.Y + badgeSz * 0.80f);
            }

            int textX = badge.Right + S(14);
            int maxTextW = _btnMin.Left - textX - S(12);
            using (Font fTitle = GfxUtil.MakePixelFont("Segoe UI", 18f, sc, FontStyle.Bold))
            using (Font fSub = GfxUtil.MakePixelFont("Segoe UI", 13f, sc, FontStyle.Regular))
            {
                int tH = (int)Math.Ceiling(fTitle.Height * 1.38f);
                int sH = (int)Math.Ceiling(fSub.Height * 1.45f);
                TextRenderer.DrawText(g, "HyperPull v" + AppVersion + " — Turbo Download Studio", fTitle,
                    new Rectangle(textX, padTop - S(2), maxTextW, tH), WadaPalette.SulphurYellow,
                    TextFormatFlags.Left | TextFormatFlags.NoPrefix | TextFormatFlags.SingleLine);
                TextRenderer.DrawText(g, "Zero-UAC Portable Installer · App, Browser Extensions, Shortcuts & CLI Tools", fSub,
                    new Rectangle(textX, padTop + tH + S(2), _header.Width - textX - S(20), sH), WadaPalette.AshBlue,
                    TextFormatFlags.Left | TextFormatFlags.NoPrefix | TextFormatFlags.SingleLine | TextFormatFlags.EndEllipsis);
            }

            using (Pen dp = new Pen(WadaPalette.AndoverGreen, 1f))
            {
                g.DrawLine(dp, 0, _header.Height - 1, _header.Width, _header.Height - 1);
            }
        }

        private void OnPaintPathBox(object sender, PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.TextRenderingHint = TextRenderingHint.ClearTypeGridFit;
            g.Clear(WadaPalette.DeepIndigo);

            Rectangle r = new Rectangle(0, 0, _pathBox.Width - 1, _pathBox.Height - 1);
            using (GraphicsPath rp = GfxUtil.RoundedRect(r, Math.Max(3, S(4))))
            using (SolidBrush br = new SolidBrush(WadaPalette.InsetNavy))
            using (Pen pen = new Pen(WadaPalette.AndoverGreen, 1f))
            {
                g.FillPath(br, rp);
                g.DrawPath(pen, rp);
            }

            int pad = S(12);
            using (Font fMono = GfxUtil.MakePixelFont("Consolas", 12.5f, ScaleFactor, FontStyle.Regular))
            {
                string display = GfxUtil.MiddleTruncatePath(_installDir, fMono, _pathBox.Width - pad * 2);
                TextRenderer.DrawText(g, display, fMono, new Rectangle(pad, 0, _pathBox.Width - pad * 2, _pathBox.Height),
                    WadaPalette.NileBlue, TextFormatFlags.VerticalCenter | TextFormatFlags.Left | TextFormatFlags.NoPrefix | TextFormatFlags.SingleLine);
            }
        }

        private void OnPaintCompleteCard(object sender, PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.TextRenderingHint = TextRenderingHint.ClearTypeGridFit;
            g.Clear(WadaPalette.DeepIndigo);

            Rectangle r = new Rectangle(0, 0, _completeCard.Width - 1, _completeCard.Height - 1);
            using (GraphicsPath rp = GfxUtil.RoundedRect(r, Math.Max(4, S(6))))
            using (SolidBrush bg = new SolidBrush(WadaPalette.InsetNavy))
            using (Pen bp = new Pen(WadaPalette.CossackGreen, 1.3f))
            {
                g.FillPath(bg, rp);
                g.DrawPath(bp, rp);
            }

            int px = S(20);
            int y = S(18);
            using (Font fBadge = GfxUtil.MakePixelFont("Consolas", 11f, ScaleFactor, FontStyle.Bold))
            using (Font fTitle = GfxUtil.MakePixelFont("Segoe UI", 16f, ScaleFactor, FontStyle.Bold))
            using (Font fMono = GfxUtil.MakePixelFont("Consolas", 12f, ScaleFactor, FontStyle.Regular))
            {
                string bTxt = "INSTALLED · v" + AppVersion;
                int bw = GfxUtil.MeasureSingleLine(bTxt, fBadge).Width + S(18);
                int bh = S(22);
                Rectangle br = new Rectangle(px, y, bw, bh);
                using (GraphicsPath bp = GfxUtil.RoundedRect(br, 3))
                using (SolidBrush bb = new SolidBrush(WadaPalette.CossackGreen))
                {
                    g.FillPath(bb, bp);
                    TextRenderer.DrawText(g, bTxt, fBadge, br, WadaPalette.SulphurYellow,
                        TextFormatFlags.VerticalCenter | TextFormatFlags.HorizontalCenter | TextFormatFlags.NoPrefix);
                }
                y += bh + S(12);

                int th = (int)Math.Ceiling(fTitle.Height * 1.4f);
                TextRenderer.DrawText(g, "HyperPull Studio is ready to launch", fTitle,
                    new Rectangle(px, y, _completeCard.Width - px * 2, th), WadaPalette.SulphurYellow,
                    TextFormatFlags.Left | TextFormatFlags.NoPrefix);
                y += th + S(12);

                int lh = (int)Math.Ceiling(fMono.Height * 1.55f);
                string appLine = "App Binary:  " + GfxUtil.MiddleTruncatePath(Path.Combine(_installDir, "HyperPull.exe"), fMono, _completeCard.Width - px * 2 - S(95));
                string extLine = "Extensions:  " + GfxUtil.MiddleTruncatePath(Path.Combine(_installDir, "extension"), fMono, _completeCard.Width - px * 2 - S(95));
                TextRenderer.DrawText(g, appLine, fMono, new Rectangle(px, y, _completeCard.Width - px * 2, lh), WadaPalette.NileBlue, TextFormatFlags.Left | TextFormatFlags.NoPrefix);
                y += lh + S(4);
                TextRenderer.DrawText(g, extLine, fMono, new Rectangle(px, y, _completeCard.Width - px * 2, lh), WadaPalette.AshBlue, TextFormatFlags.Left | TextFormatFlags.NoPrefix);
            }
        }

        private void OnPaintDrawerHeader(object sender, PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.TextRenderingHint = TextRenderingHint.ClearTypeGridFit;
            g.Clear(WadaPalette.DeepIndigo);

            Rectangle r = new Rectangle(0, 0, _drawerHeader.Width - 1, _drawerHeader.Height - 1);
            using (GraphicsPath rp = GfxUtil.RoundedRect(r, Math.Max(3, S(4))))
            using (SolidBrush br = new SolidBrush(_drawerHover ? WadaPalette.DarkTyrian : WadaPalette.InsetNavy))
            using (Pen pen = new Pen(_drawerHover ? WadaPalette.CeruleanBlue : WadaPalette.AndoverGreen, 1f))
            {
                g.FillPath(br, rp);
                g.DrawPath(pen, rp);
            }

            string arrow = _drawerOpen ? "▾" : "▸";
            string lbl = arrow + "  " + (_drawerOpen ? "Hide Installation Details & CLI Output" : "Show Installation Details & CLI Output");
            string cnt = string.Format("{0} line{1}", _consoleView.LineCount, _consoleView.LineCount == 1 ? "" : "s");
            using (Font fLbl = GfxUtil.MakePixelFont("Segoe UI", 12.5f, ScaleFactor, FontStyle.Bold))
            using (Font fCnt = GfxUtil.MakePixelFont("Consolas", 11.5f, ScaleFactor, FontStyle.Regular))
            {
                int cntW = GfxUtil.MeasureSingleLine(cnt, fCnt).Width + S(16);
                TextRenderer.DrawText(g, lbl, fLbl, new Rectangle(S(14), 0, _drawerHeader.Width - cntW - S(24), _drawerHeader.Height),
                    WadaPalette.SulphurYellow, TextFormatFlags.VerticalCenter | TextFormatFlags.Left | TextFormatFlags.NoPrefix | TextFormatFlags.SingleLine);
                TextRenderer.DrawText(g, cnt, fCnt, new Rectangle(_drawerHeader.Width - cntW - S(12), 0, cntW, _drawerHeader.Height),
                    WadaPalette.AshBlue, TextFormatFlags.VerticalCenter | TextFormatFlags.Right | TextFormatFlags.NoPrefix | TextFormatFlags.SingleLine);
            }
        }

        private void OnPaintFooter(object sender, PaintEventArgs e)
        {
            e.Graphics.Clear(WadaPalette.FooterBg);
            using (Pen p = new Pen(WadaPalette.AndoverGreen, 1f))
            {
                e.Graphics.DrawLine(p, 0, 0, _footerPanel.Width, 0);
            }
        }

        private void OnPaintFormChrome(object sender, PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.TextRenderingHint = TextRenderingHint.ClearTypeGridFit;

            using (Font fCap = GfxUtil.MakePixelFont("Segoe UI", 11f, ScaleFactor, FontStyle.Bold))
            using (Font fStat = GfxUtil.MakePixelFont("Segoe UI", 13f, ScaleFactor, FontStyle.Bold))
            using (Font fPct = GfxUtil.MakePixelFont("Consolas", 13f, ScaleFactor, FontStyle.Bold))
            {
                if (_viewMode == InstallerViewMode.Setup)
                {
                    TextRenderer.DrawText(g, "INSTALL LOCATION", fCap, new Rectangle(_padX, _lblPathY, _contentW, _lblPathH),
                        WadaPalette.AshBlue, TextFormatFlags.VerticalCenter | TextFormatFlags.Left | TextFormatFlags.NoPrefix);
                }
                else if (_viewMode == InstallerViewMode.Provisioning)
                {
                    TextRenderer.DrawText(g, "LIVE COMPONENT & CLI DEPENDENCY PROVISIONING", fCap, new Rectangle(_padX, _lblSectionTitleY, _contentW, _lblSectionTitleH),
                        WadaPalette.CalamineBlue, TextFormatFlags.VerticalCenter | TextFormatFlags.Left | TextFormatFlags.NoPrefix);
                }
                else if (_viewMode == InstallerViewMode.Uninstall)
                {
                    TextRenderer.DrawText(g, "SAFE UNINSTALL & DATA RETENTION", fCap, new Rectangle(_padX, _lblSectionTitleY, _contentW, _lblSectionTitleH),
                        WadaPalette.EnglishRed, TextFormatFlags.VerticalCenter | TextFormatFlags.Left | TextFormatFlags.NoPrefix);
                }

                Color statColor = _progress.IsError ? WadaPalette.EnglishRed : (_progress.IsComplete ? WadaPalette.BenzolGreen : WadaPalette.CalamineBlue);
                string pctStr = string.Format("{0}%", _pctValue);
                int pctW = GfxUtil.MeasureSingleLine("100%", fPct).Width + S(12);
                TextRenderer.DrawText(g, _statusText, fStat, new Rectangle(_padX, _statusRowY, _contentW - pctW - S(10), _statusRowH),
                    statColor, TextFormatFlags.VerticalCenter | TextFormatFlags.Left | TextFormatFlags.NoPrefix | TextFormatFlags.EndEllipsis | TextFormatFlags.SingleLine);
                TextRenderer.DrawText(g, pctStr, fPct, new Rectangle(_padX + _contentW - pctW, _statusRowY, pctW, _statusRowH),
                    statColor, TextFormatFlags.VerticalCenter | TextFormatFlags.Right | TextFormatFlags.NoPrefix | TextFormatFlags.SingleLine);
            }

            using (Pen borderPen = new Pen(WadaPalette.AndoverGreen, 1f))
            {
                g.DrawRectangle(borderPen, 0, 0, this.ClientSize.Width - 1, this.ClientSize.Height - 1);
            }
        }

        private void ToggleConsoleDrawer(bool open)
        {
            _drawerOpen = open;
            LayoutAllControls();
        }

        private void OnChangeDirClick(object sender, EventArgs e)
        {
            if (_busy) return;
            using (FolderBrowserDialog dlg = new FolderBrowserDialog())
            {
                dlg.Description = "Choose HyperPull installation folder";
                dlg.SelectedPath = Directory.Exists(_installDir) ? _installDir : Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
                if (dlg.ShowDialog(this) == DialogResult.OK && !string.IsNullOrWhiteSpace(dlg.SelectedPath))
                {
                    _installDir = dlg.SelectedPath;
                    _realInstallDir = dlg.SelectedPath;
                    _pathBox.Invalidate();
                }
            }
        }

        private void OnSecondaryButtonClick(object sender, EventArgs e)
        {
            if (_busy) return;
            if (_viewMode == InstallerViewMode.Uninstall && !_uninstallDone) SwitchViewMode(InstallerViewMode.Setup);
            else this.Close();
        }

        private void OnPrimaryButtonClick(object sender, EventArgs e)
        {
            if (_busy) return;
            if (_viewMode == InstallerViewMode.Setup)
            {
                RunInstallation();
            }
            else if (_viewMode == InstallerViewMode.Complete)
            {
                LaunchInstalledApp();
                this.Close();
            }
            else if (_viewMode == InstallerViewMode.Uninstall)
            {
                RunUninstall();
            }
        }

        private void LaunchInstalledApp()
        {
            try
            {
                string exe = !string.IsNullOrEmpty(_installedExePath) ? _installedExePath : Path.Combine(_installDir, "HyperPull.exe");
                if (File.Exists(exe))
                {
                    ProcessStartInfo lp = new ProcessStartInfo();
                    lp.FileName = exe;
                    lp.WorkingDirectory = Path.GetDirectoryName(exe);
                    lp.UseShellExecute = true;
                    Process.Start(lp);
                }
            }
            catch { }
        }

        private void SafeUiInvoke(MethodInvoker act)
        {
            if (this.IsDisposed || !this.IsHandleCreated) return;
            try { this.BeginInvoke(act); } catch { }
        }

        private void Log(string msg)
        {
            SafeUiInvoke(delegate
            {
                _consoleView.AppendLine(msg);
                _drawerHeader.Invalidate();
            });
        }

        private void SetDepState(int idx, DepStatus st, string detail)
        {
            SafeUiInvoke(delegate
            {
                _depRows[idx].Status = st;
                _depRows[idx].Detail = detail;
                _provisionerPanel.Invalidate();
            });
        }

        private void SetProgress(int pct, string status, bool isComplete, bool isError)
        {
            if (this.IsDisposed) return;
            this.BeginInvoke(new MethodInvoker(delegate
            {
                _pctValue = Math.Max(0, Math.Min(100, pct));
                _statusText = status;
                _progress.IsComplete = isComplete;
                _progress.IsError = isError;
                _progress.Value = _pctValue;
                if (isError && !_drawerOpen) ToggleConsoleDrawer(true);
                this.Invalidate(new Rectangle(_padX, _statusRowY - 2, _contentW, _statusRowH + 4));
            }));
        }

        private void SetBusy(bool busy)
        {
            _busy = busy;
            if (this.IsDisposed) return;
            this.BeginInvoke(new MethodInvoker(delegate
            {
                _btnPrimary.Enabled = !busy;
                _btnSecondary.Enabled = !busy;
                _btnUninstallLink.Enabled = !busy;
                _btnChangeDir.Enabled = !busy;
                _chkDesktop.Enabled = !busy;
                _chkStartup.Enabled = !busy;
                _chkDeps.Enabled = !busy;
                _chkLaunch.Enabled = !busy;
                _unChkBins.Enabled = !busy;
                _unChkNative.Enabled = !busy;
                _unChkData.Enabled = !busy;
                _unChkCli.Enabled = !busy;
            }));
        }

        private static void KillRunningHyperPull()
        {
            string[] procs = new string[] { "HyperPull", "hyperpull-core", "hyperpull-host" };
            foreach (string name in procs)
            {
                try
                {
                    foreach (Process p in Process.GetProcessesByName(name))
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
                string canonRoot = Path.GetFullPath(destDir);
                if (!canonRoot.EndsWith(Path.DirectorySeparatorChar.ToString(), StringComparison.Ordinal))
                {
                    canonRoot += Path.DirectorySeparatorChar;
                }
                using (ZipArchive za = new ZipArchive(src, ZipArchiveMode.Read))
                {
                    foreach (ZipArchiveEntry entry in za.Entries)
                    {
                        if (string.IsNullOrEmpty(entry.Name)) continue;
                        string cleanRel = entry.FullName.Replace('/', Path.DirectorySeparatorChar).TrimStart(Path.DirectorySeparatorChar);
                        if (cleanRel.Contains("..") || Path.IsPathRooted(cleanRel)) continue;
                        string outPath = Path.GetFullPath(Path.Combine(destDir, cleanRel));
                        if (!outPath.StartsWith(canonRoot, StringComparison.OrdinalIgnoreCase)) continue;
                        Directory.CreateDirectory(Path.GetDirectoryName(outPath));
                        entry.ExtractToFile(outPath, true);
                    }
                }
            }
        }

        private static string ResolveWingetExe()
        {
            try
            {
                string winApps = Path.Combine(
                    Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
                    @"Microsoft\WindowsApps\winget.exe"
                );
                if (File.Exists(winApps)) return winApps;
            }
            catch { }
            return "winget.exe";
        }

        private static bool IsToolAvailable(string exeName)
        {
            try
            {
                string pathEnv = Environment.GetEnvironmentVariable("PATH") ?? "";
                foreach (string dir in pathEnv.Split(';'))
                {
                    if (!string.IsNullOrWhiteSpace(dir) && File.Exists(Path.Combine(dir.Trim(), exeName))) return true;
                }
                string wgLinks = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), @"Microsoft\WinGet\Links", exeName);
                if (File.Exists(wgLinks)) return true;
            }
            catch { }
            return false;
        }

        private void ProvisionCliTool(int rowIdx, string exeName, string pkgId, string label)
        {
            if (IsToolAvailable(exeName))
            {
                SetDepState(rowIdx, DepStatus.Verified, "Already installed");
                Log("[OK] " + label + " already installed.");
                return;
            }
            SetDepState(rowIdx, DepStatus.Fetching, "winget install...");
            Log("[DEPS] Installing " + label + " (" + pkgId + ") via winget...");
            try
            {
                ProcessStartInfo psi = new ProcessStartInfo();
                psi.FileName = ResolveWingetExe();
                psi.Arguments = "install --id " + pkgId + " -e --silent --accept-source-agreements --accept-package-agreements";
                psi.UseShellExecute = false;
                psi.CreateNoWindow = true;
                using (Process p = Process.Start(psi))
                {
                    if (p != null)
                    {
                        bool exited = p.WaitForExit(120000);
                        if (exited && (p.ExitCode == 0 || IsToolAvailable(exeName)))
                        {
                            SetDepState(rowIdx, DepStatus.Verified, "Installed via winget");
                            Log("[OK] Installed " + label + ".");
                        }
                        else if (!exited)
                        {
                            try { p.Kill(); } catch { }
                            SetDepState(rowIdx, DepStatus.Fallback, "Timed out (optional)");
                            Log("[INFO] " + label + " winget timed out after 120s — bundled fallback active.");
                        }
                        else
                        {
                            SetDepState(rowIdx, DepStatus.Fallback, "Install optional");
                            Log("[INFO] " + label + " winget exit " + p.ExitCode + " — bundled fallback active.");
                        }
                    }
                }
            }
            catch (Exception ex)
            {
                SetDepState(rowIdx, DepStatus.Fallback, "Offline fallback");
                Log("[INFO] " + label + " offline fallback (" + ex.Message + ")");
            }
        }

        private void RunInstallation()
        {
            bool doDesktop = _chkDesktop.Checked;
            bool doStartup = _chkStartup.Checked;
            bool doDeps = _chkDeps.Checked;
            bool doLaunch = _chkLaunch.Checked;
            string targetDir = _installDir;

            for (int i = 0; i < _depRows.Length; i++) _depRows[i].Status = DepStatus.Pending;
            _consoleView.ClearLines();
            SwitchViewMode(InstallerViewMode.Provisioning);
            SetBusy(true);

            ThreadPool.QueueUserWorkItem(delegate
            {
                try
                {
                    SetDepState(0, DepStatus.Fetching, "Extracting payload...");
                    SetProgress(12, "Stopping existing HyperPull processes...", false, false);
                    Log("[1/6] Stopping existing HyperPull processes...");
                    KillRunningHyperPull();
                    Thread.Sleep(350);

                    SetProgress(28, "Extracting HyperPull v" + AppVersion + " & extensions...", false, false);
                    Log("[2/6] Extracting single-EXE & companion extensions to " + targetDir);
                    Directory.CreateDirectory(targetDir);
                    string appExe = Path.Combine(targetDir, "HyperPull.exe");
                    _installedExePath = appExe;
                    if (!ExtractEmbeddedResource("HyperPull.exe", appExe))
                    {
                        throw new InvalidOperationException("Embedded HyperPull.exe payload missing. Rebuild via Build_Portable_Installer.cmd.");
                    }
                    ExtractEmbeddedResource("hyperpull.ico", Path.Combine(targetDir, "hyperpull.ico"));
                    ExtractEmbeddedResource("Uninstall_HyperPull.cmd", Path.Combine(targetDir, "Uninstall_HyperPull.cmd"));
                    ExtractEmbeddedZip("extension.zip", Path.Combine(targetDir, "extension"));
                    ExtractEmbeddedZip("extension-firefox.zip", Path.Combine(targetDir, "extension-firefox"));
                    Log("[OK] Extracted HyperPull.exe, Chrome/Edge MV3 & Firefox add-on.");

                    SetProgress(44, "Preparing runtime & browser native bridges...", false, false);
                    Log("[3/6] Preparing Runtime v" + AppVersion + " & registering Native Messaging...");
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
                    string hostExe = Path.Combine(localApp, "HyperPull", "Runtime", "v" + AppVersion, "hyperpull-host.exe");
                    string hostEsc = hostExe.Replace("\\", "\\\\");

                    string ffJsonPath = Path.Combine(targetDir, "io.hyperpull.bridge.firefox.json");
                    File.WriteAllText(ffJsonPath,
                        "{\r\n  \"name\": \"io.hyperpull.bridge\",\r\n  \"description\": \"HyperPull Secure Native Messaging Host (Firefox)\",\r\n  \"path\": \"" + hostEsc + "\",\r\n  \"type\": \"stdio\",\r\n  \"allowed_extensions\": [\"hyperpull@hyperpull.local\"]\r\n}\r\n",
                        new System.Text.UTF8Encoding(false));

                    string crJsonPath = Path.Combine(targetDir, "io.hyperpull.bridge.json");
                    if (!File.Exists(crJsonPath))
                    {
                        File.WriteAllText(crJsonPath,
                            "{\r\n  \"name\": \"io.hyperpull.bridge\",\r\n  \"description\": \"HyperPull Secure Native Messaging Host\",\r\n  \"path\": \"" + hostEsc + "\",\r\n  \"type\": \"stdio\",\r\n  \"allowed_origins\": [\"chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/\"]\r\n}\r\n",
                            new System.Text.UTF8Encoding(false));
                    }

                    using (RegistryKey rk = Registry.CurrentUser.CreateSubKey(@"Software\Mozilla\NativeMessagingHosts\io.hyperpull.bridge")) { if (rk != null) rk.SetValue("", ffJsonPath); }
                    foreach (string k in new string[] {
                        @"Software\Google\Chrome\NativeMessagingHosts\io.hyperpull.bridge",
                        @"Software\Microsoft\Edge\NativeMessagingHosts\io.hyperpull.bridge",
                        @"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts\io.hyperpull.bridge"
                    })
                    {
                        using (RegistryKey rk = Registry.CurrentUser.CreateSubKey(k)) { if (rk != null) rk.SetValue("", crJsonPath); }
                    }

                    using (RegistryKey un = Registry.CurrentUser.CreateSubKey(@"Software\Microsoft\Windows\CurrentVersion\Uninstall\HyperPull"))
                    {
                        if (un != null)
                        {
                            un.SetValue("DisplayName", "HyperPull Turbo Download Studio");
                            un.SetValue("DisplayVersion", AppVersion);
                            un.SetValue("Publisher", "HyperPull Project");
                            un.SetValue("InstallLocation", targetDir);
                            un.SetValue("DisplayIcon", appExe + ",0");
                            un.SetValue("UninstallString", "\"" + Path.Combine(targetDir, "Uninstall_HyperPull.cmd") + "\"");
                            un.SetValue("NoModify", 1, RegistryValueKind.DWord);
                            un.SetValue("NoRepair", 1, RegistryValueKind.DWord);
                        }
                    }

                    SetProgress(58, "Creating shortcuts...", false, false);
                    Log("[4/6] Creating Start Menu" + (doDesktop ? " & Desktop" : "") + " shortcuts...");
                    ProcessStartInfo scPsi = new ProcessStartInfo();
                    scPsi.FileName = appExe;
                    scPsi.Arguments = doDesktop ? "--install-shortcuts" : "--install-startmenu";
                    scPsi.UseShellExecute = false;
                    scPsi.CreateNoWindow = true;
                    using (Process p = Process.Start(scPsi)) { if (p != null) p.WaitForExit(5000); }

                    if (doStartup)
                    {
                        using (RegistryKey runKey = Registry.CurrentUser.CreateSubKey(@"Software\Microsoft\Windows\CurrentVersion\Run"))
                        {
                            if (runKey != null) runKey.SetValue("HyperPull", "\"" + appExe + "\"");
                        }
                        Log("[OK] Registered Windows Startup auto-launch.");
                    }

                    SetDepState(0, DepStatus.Verified, "Installed & Ready");

                    if (doDeps)
                    {
                        SetProgress(70, "Provisioning FFmpeg (Media Encoding)...", false, false);
                        ProvisionCliTool(1, "ffmpeg.exe", "Gyan.FFmpeg", "FFmpeg");
                        SetProgress(82, "Provisioning yt-dlp (Stream Extraction)...", false, false);
                        ProvisionCliTool(2, "yt-dlp.exe", "yt-dlp.yt-dlp", "yt-dlp");
                        SetProgress(92, "Provisioning aria2c (Multi-Thread Engine)...", false, false);
                        ProvisionCliTool(3, "aria2c.exe", "aria2.aria2", "aria2c");
                    }
                    else
                    {
                        SetDepState(1, DepStatus.Skipped, "Skipped by user");
                        SetDepState(2, DepStatus.Skipped, "Skipped by user");
                        SetDepState(3, DepStatus.Skipped, "Skipped by user");
                        Log("[5/6] Skipped optional CLI dependencies.");
                    }

                    SetProgress(100, "HyperPull v" + AppVersion + " installed successfully", true, false);
                    Log("[6/6] Setup complete!");

                    this.BeginInvoke(new MethodInvoker(delegate
                    {
                        SwitchViewMode(InstallerViewMode.Complete);
                    }));

                    if (doLaunch)
                    {
                        LaunchInstalledApp();
                        Log("[OK] Launched HyperPull v" + AppVersion + ".");
                    }
                }
                catch (Exception ex)
                {
                    SetProgress(0, "Installation failed — see CLI output below", false, true);
                    Log("[ERROR] " + ex.Message);
                }
                finally
                {
                    SetBusy(false);
                }
            });
        }

        private void RunUninstall()
        {
            bool rmBins = _unChkBins.Checked;
            bool rmNative = _unChkNative.Checked;
            bool rmData = _unChkData.Checked;
            bool rmCli = _unChkCli.Checked;

            _consoleView.ClearLines();
            SetBusy(true);

            ThreadPool.QueueUserWorkItem(delegate
            {
                try
                {
                    SetProgress(18, "Stopping running HyperPull processes...", false, false);
                    Log("[1/4] Stopping HyperPull processes...");
                    KillRunningHyperPull();
                    Thread.Sleep(350);

                    if (rmBins)
                    {
                        SetProgress(42, "Removing shortcuts & application binaries...", false, false);
                        Log("[2/4] Removing Desktop, Start Menu & Startup shortcuts...");
                        foreach (string l in new string[] {
                            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), "HyperPull.lnk"),
                            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs), "HyperPull.lnk"),
                            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Startup), "HyperPull.lnk")
                        }) { try { if (File.Exists(l)) File.Delete(l); } catch { } }

                        string regDir = _installDir;
                        try
                        {
                            using (RegistryKey unRead = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Uninstall\HyperPull", false))
                            {
                                if (unRead != null && unRead.GetValue("InstallLocation") != null)
                                    regDir = unRead.GetValue("InstallLocation").ToString();
                            }
                        }
                        catch { }

                        try { using (RegistryKey rk = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Run", true)) { if (rk != null) rk.DeleteValue("HyperPull", false); } } catch { }
                        try { Registry.CurrentUser.DeleteSubKeyTree(@"Software\Microsoft\Windows\CurrentVersion\Uninstall\HyperPull", false); } catch { }
                        try { if (Directory.Exists(regDir)) Directory.Delete(regDir, true); } catch { }
                        string rtRoot = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "HyperPull", "Runtime");
                        try { if (Directory.Exists(rtRoot)) Directory.Delete(rtRoot, true); } catch { }
                        Log("[OK] Removed application binaries & shortcuts.");
                    }

                    if (rmNative)
                    {
                        SetProgress(65, "Unregistering browser native messaging hosts...", false, false);
                        Log("[3/4] Removing Chrome, Edge, Brave & Firefox native bridges...");
                        foreach (string dk in new string[] {
                            @"Software\Google\Chrome\NativeMessagingHosts\io.hyperpull.bridge",
                            @"Software\Microsoft\Edge\NativeMessagingHosts\io.hyperpull.bridge",
                            @"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts\io.hyperpull.bridge",
                            @"Software\Mozilla\NativeMessagingHosts\io.hyperpull.bridge"
                        }) { try { Registry.CurrentUser.DeleteSubKeyTree(dk, false); } catch { } }
                        Log("[OK] Native messaging hosts unregistered.");
                    }

                    if (rmData)
                    {
                        SetProgress(80, "Deleting saved settings & download history...", false, false);
                        string dataDir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "HyperPull", "HyperPull");
                        try { if (Directory.Exists(dataDir)) Directory.Delete(dataDir, true); } catch { }
                        Log("[OK] Deleted HyperPull SQLite history & settings.");
                    }

                    if (rmCli)
                    {
                        SetProgress(90, "Removing shared CLI tools via winget...", false, false);
                        foreach (string pkg in new string[] { "Gyan.FFmpeg", "yt-dlp.yt-dlp", "aria2.aria2" })
                        {
                            try
                            {
                                ProcessStartInfo up = new ProcessStartInfo(ResolveWingetExe(), "uninstall --id " + pkg + " -e --silent");
                                up.UseShellExecute = false; up.CreateNoWindow = true;
                                using (Process p = Process.Start(up)) { if (p != null) p.WaitForExit(60000); }
                            }
                            catch { }
                        }
                        Log("[OK] Requested winget removal of shared CLI tools.");
                    }

                    SetProgress(100, "HyperPull uninstalled cleanly · Downloads preserved", true, false);
                    Log("[DONE] Uninstall complete. Your Downloads folder was NOT touched.");
                    SafeUiInvoke(delegate
                    {
                        _uninstallDone = true;
                        _btnPrimary.Visible = false;
                        _btnSecondary.Text = "Close";
                        LayoutAllControls();
                    });
                }
                catch (Exception ex)
                {
                    SetProgress(0, "Uninstall encountered an error", false, true);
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
        [DllImport("user32.dll")]
        private static extern bool SetProcessDpiAwarenessContext(IntPtr value);
        [DllImport("shcore.dll")]
        private static extern int SetProcessDpiAwareness(int awareness);
        [DllImport("user32.dll")]
        private static extern bool SetProcessDPIAware();
        [DllImport("kernel32.dll")]
        private static extern bool AttachConsole(int dwProcessId);

        private static void EnablePerMonitorDpiV2()
        {
            try { if (SetProcessDpiAwarenessContext(new IntPtr(-4))) return; } catch { }
            try { if (SetProcessDpiAwareness(2) == 0) return; } catch { }
            try { SetProcessDPIAware(); } catch { }
        }

        [STAThread]
        private static int Main(string[] args)
        {
            EnablePerMonitorDpiV2();
            bool autoUninstall = false;
            bool qaAuditOnly = false;
            if (args != null)
            {
                foreach (string raw in args)
                {
                    string a = (raw ?? "").Trim().ToLowerInvariant();
                    if (a == "--uninstall" || a == "/uninstall") autoUninstall = true;
                    if (a == "--qa-audit" || a == "/qa-audit") qaAuditOnly = true;
                }
            }
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            if (qaAuditOnly)
            {
                try { AttachConsole(-1); } catch { }
                using (SetupForm f = new SetupForm(false))
                {
                    string report = f.RunFullHeadlessQaMatrix();
                    Console.WriteLine(report);
                    return report.StartsWith("[QA PASS]") ? 0 : 1;
                }
            }
            Application.Run(new SetupForm(autoUninstall));
            return 0;
        }
    }
}

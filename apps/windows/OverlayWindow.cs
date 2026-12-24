using System.Globalization;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Threading;
using LiveCaption.Core;

namespace LiveCaption.Windows;

/// <summary>不搶焦點的獨立桌面字幕，使用公開 Win32 視窗樣式達成穿透。</summary>
public sealed class OverlayWindow : Window
{
    private readonly AppSettings _settings;
    private readonly Border _background;
    private readonly OutlinedSubtitle _source = new();
    private readonly OutlinedSubtitle _translation = new();
    private readonly DispatcherTimer _hide = new();
    public event Action? BoundsChanged;

    /// <summary>建立透明工具視窗並恢復上次螢幕位置。</summary>
    public OverlayWindow(AppSettings settings)
    {
        _settings = settings;
        Title = "LiveCaption AI 字幕"; Width = 960; Height = 180; MinWidth = 300; MinHeight = 90;
        WindowStyle = WindowStyle.None; AllowsTransparency = true; Background = Brushes.Transparent;
        Topmost = true; ShowInTaskbar = false; ShowActivated = false; ResizeMode = ResizeMode.CanResizeWithGrip;
        Opacity = 0;
        var stack = new StackPanel { Margin = new Thickness(20, 12, 20, 12), VerticalAlignment = VerticalAlignment.Center };
        stack.Children.Add(_source); stack.Children.Add(_translation);
        _background = new Border { CornerRadius = new CornerRadius(12), Child = stack, Padding = new Thickness(4) };
        Content = _background;
        SourceInitialized += (_, _) =>
        {
            var source = HwndSource.FromHwnd(new WindowInteropHelper(this).Handle);
            source?.AddHook(WindowMessage); ApplySettings();
        };
        MouseLeftButtonDown += (_, e) => { if (!_settings.OverlayLocked && !_settings.ClickThrough && e.ButtonState == MouseButtonState.Pressed) { try { DragMove(); } catch (InvalidOperationException) { } } };
        LocationChanged += (_, _) => SaveBounds(); SizeChanged += (_, _) => SaveBounds();
        _hide.Tick += (_, _) => { _hide.Stop(); BeginAnimation(OpacityProperty, new DoubleAnimation(0, TimeSpan.FromMilliseconds(300))); };
        RestoreOverlayBounds();
    }

    /// <summary>套用外觀時不改變主視窗焦點；鎖定後仍可由主介面解除。</summary>
    public void ApplySettings()
    {
        _source.FontName = _translation.FontName = _settings.FontFamily;
        _source.Size = _settings.SourceFontSize; _translation.Size = _settings.FontSize;
        _source.Color = ParseColor(_settings.SourceColor); _translation.Color = ParseColor(_settings.TextColor);
        _source.Lines = _translation.Lines = _settings.SubtitleLines;
        _source.Visibility = _settings.Bilingual ? Visibility.Visible : Visibility.Collapsed;
        _background.Background = new SolidColorBrush(System.Windows.Media.Color.FromArgb((byte)(_settings.BackgroundOpacity * 255), 8, 12, 20));
        ResizeMode = _settings.OverlayLocked || _settings.ClickThrough ? ResizeMode.NoResize : ResizeMode.CanResizeWithGrip;
        var handle = new WindowInteropHelper(this).Handle;
        if (handle != IntPtr.Zero)
        {
            long style = GetWindowLongPtr(handle, -20).ToInt64() | 0x08000000L | 0x80L;
            style = _settings.ClickThrough ? style | 0x20L : style & ~0x20L;
            SetWindowLongPtr(handle, -20, new IntPtr(style));
        }
        _source.InvalidateMeasure(); _translation.InvalidateMeasure();
    }

    /// <summary>新字幕重新計時並淡入，無字幕時只隱藏內容而不反覆建立視窗。</summary>
    public void Present(string source, string translation)
    {
        _source.Text = source; _translation.Text = translation;
        _source.InvalidateMeasure(); _translation.InvalidateMeasure();
        if (!_settings.OverlayEnabled) return;
        if (!IsVisible) Show();
        ApplySettings();
        BeginAnimation(OpacityProperty, new DoubleAnimation(1, TimeSpan.FromMilliseconds(120)));
        _hide.Stop(); _hide.Interval = TimeSpan.FromSeconds(_settings.SubtitleSeconds); _hide.Start();
    }

    /// <summary>停止擷取時立即清空字幕，避免殘留誤導。</summary>
    public void Clear() { _hide.Stop(); BeginAnimation(OpacityProperty, null); Opacity = 0; _source.Text = _translation.Text = ""; }

    /// <summary>螢幕配置變動時夾限到虛擬桌面，避免視窗遺失在已移除螢幕。</summary>
    private void RestoreOverlayBounds()
    {
        double x = SystemParameters.VirtualScreenLeft, y = SystemParameters.VirtualScreenTop;
        double width = SystemParameters.VirtualScreenWidth, height = SystemParameters.VirtualScreenHeight;
        double[] b = _settings.OverlayBounds;
        if (b.Length == 4) { Width = Math.Clamp(b[2], 300, Math.Max(300, width)); Height = Math.Clamp(b[3], 90, Math.Max(90, height)); }
        Left = Math.Clamp(b.Length == 4 ? b[0] : x + (width - Width) / 2, x, x + Math.Max(0, width - Width));
        Top = Math.Clamp(b.Length == 4 ? b[1] : y + height - Height - 90, y, y + Math.Max(0, height - Height));
    }

    /// <summary>只記錄正常尺寸，主介面負責合併保存設定。</summary>
    private void SaveBounds() { if (!IsLoaded) return; _settings.OverlayBounds = [Left, Top, ActualWidth, ActualHeight]; BoundsChanged?.Invoke(); }

    /// <summary>MA_NOACTIVATE 讓互動式字幕視窗不搶走播放器焦點。</summary>
    private IntPtr WindowMessage(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
    { if (msg == 0x21) { handled = true; return new IntPtr(3); } return IntPtr.Zero; }

    /// <summary>無效色碼回到白色，避免設定檔使字幕無法開啟。</summary>
    private static System.Windows.Media.Color ParseColor(string value) { try { return (System.Windows.Media.Color)ColorConverter.ConvertFromString(value); } catch (FormatException) { return Colors.White; } }
    [DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW")] private static extern IntPtr GetWindowLongPtr(IntPtr hwnd, int index);
    [DllImport("user32.dll", EntryPoint = "SetWindowLongPtrW")] private static extern IntPtr SetWindowLongPtr(IntPtr hwnd, int index, IntPtr value);
}

/// <summary>以向量輪廓繪製文字，分別控制原文與譯文顏色、大小及行數。</summary>
public sealed class OutlinedSubtitle : FrameworkElement
{
    public string Text { get; set; } = "";
    public string FontName { get; set; } = "Microsoft JhengHei UI";
    public double Size { get; set; } = 32;
    public System.Windows.Media.Color Color { get; set; } = Colors.White;
    public int Lines { get; set; } = 3;

    /// <summary>依實際 DPI 與可用寬度換行，不讓長句超出字幕視窗。</summary>
    private FormattedText Format(double width)
    {
        return new FormattedText(Text, CultureInfo.CurrentUICulture, FlowDirection.LeftToRight,
            new Typeface(FontName), Size, new SolidColorBrush(Color), VisualTreeHelper.GetDpi(this).PixelsPerDip)
        { MaxTextWidth = Math.Max(10, double.IsFinite(width) ? width : 900), MaxLineCount = Lines, TextAlignment = TextAlignment.Center, Trimming = TextTrimming.CharacterEllipsis };
    }

    /// <summary>文字變更後依實際內容量測高度。</summary>
    protected override Size MeasureOverride(Size availableSize) { var text = Format(availableSize.Width); return new Size(double.IsFinite(availableSize.Width) ? availableSize.Width : 900, text.Height + 4); }

    /// <summary>先描黑邊再填色，提升明亮畫面的可讀性。</summary>
    protected override void OnRender(DrawingContext drawingContext)
    {
        var geometry = Format(ActualWidth).BuildGeometry(new Point(0, 2));
        drawingContext.DrawGeometry(new SolidColorBrush(Color), new Pen(Brushes.Black, 2.6) { LineJoin = PenLineJoin.Round }, geometry);
    }
}

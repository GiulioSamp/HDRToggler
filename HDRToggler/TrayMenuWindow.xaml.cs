using System.ComponentModel;
using System.Windows;
using System.Windows.Input;

namespace HDRToggler;

public partial class TrayMenuWindow : Window
{
    // Transparent margin around the menu that holds its shadow (see the XAML).
    private const double ShadowMargin = 20;

    private readonly Action _onExit;
    private System.Drawing.Point _cursorSnapshot;
    private bool _closing;

    public TrayMenuWindow(Action onExit)
    {
        InitializeComponent();
        _onExit = onExit;
        Refresh();

        HdrService.StateChanged += OnStateChanged;
        Closed += (_, _) => HdrService.StateChanged -= OnStateChanged;
    }

    private void OnStateChanged() => Dispatcher.InvokeAsync(Refresh);

    private void Refresh()
    {
        var monitors = App.BindMonitors(MonitorList);
        EmptyText.Visibility = monitors.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    /// <summary>
    /// Snapshot cursor position now; actual repositioning happens in OnContentRendered
    /// once the window has a PresentationSource and a real rendered size.
    /// </summary>
    public void ShowNearCursor()
    {
        _cursorSnapshot = System.Windows.Forms.Cursor.Position;

        // Start off-screen so nothing flickers
        Left = -10000;
        Top  = -10000;
        Show();
        Activate();
    }

    protected override void OnContentRendered(EventArgs e)
    {
        base.OnContentRendered(e);

        var source = PresentationSource.FromVisual(this);
        if (source?.CompositionTarget is null) return;

        // TransformFromDevice converts physical device pixels to WPF logical units
        var transform = source.CompositionTarget.TransformFromDevice;

        var cursor = _cursorSnapshot;
        var screen = System.Windows.Forms.Screen.FromPoint(cursor);
        var work   = screen.WorkingArea; // physical pixels, excludes taskbar

        var curLogical   = transform.Transform(new System.Windows.Point(cursor.X, cursor.Y));
        var workTopLeft  = transform.Transform(new System.Windows.Point(work.Left, work.Top));
        var workBotRight = transform.Transform(new System.Windows.Point(work.Right, work.Bottom));

        double w = ActualWidth;
        double h = ActualHeight;

        // Prefer placing the visible menu above and left of the cursor.
        // The window is larger than the menu by ShadowMargin on every side.
        double x = curLogical.X - w + ShadowMargin;
        double y = curLogical.Y - h + ShadowMargin - 8;

        // Keep the visible menu inside the work area; only the shadow may spill over.
        Left = Math.Max(workTopLeft.X - ShadowMargin, Math.Min(x, workBotRight.X - w + ShadowMargin));
        Top  = Math.Max(workTopLeft.Y - ShadowMargin, Math.Min(y, workBotRight.Y - h + ShadowMargin));
    }

    private void Monitor_Click(object sender, RoutedEventArgs e)
    {
        if (((FrameworkElement)sender).DataContext is HdrMonitor monitor)
            HdrService.ToggleHdr(monitor);
    }

    private void Exit_Click(object sender, RoutedEventArgs e)
    {
        Close();
        _onExit();
    }

    private void Window_PreviewKeyDown(object sender, System.Windows.Input.KeyEventArgs e)
    {
        if (e.Key != Key.Escape) return;

        // Handled, or the same key press goes on to close the main panel too.
        e.Handled = true;
        Close();
    }

    // Closing deactivates the window; calling Close() again from there would throw.
    protected override void OnClosing(CancelEventArgs e)
    {
        _closing = true;
        base.OnClosing(e);
    }

    private void Window_Deactivated(object sender, EventArgs e)
    {
        if (!_closing)
            Close();
    }
}

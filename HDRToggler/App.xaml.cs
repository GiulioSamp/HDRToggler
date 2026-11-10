using System.Collections.ObjectModel;
using System.Reflection;
using System.Windows;
using System.Windows.Forms;
using Microsoft.Win32;

namespace HDRToggler;

public partial class App : System.Windows.Application
{
    private NotifyIcon _trayIcon = null!;
    private System.Drawing.Icon? _appIcon;
    private MainWindow? _mainWindow;
    private EventWaitHandle? _showSignal;

    protected override void OnStartup(StartupEventArgs e)
    {
        base.OnStartup(e);
        ShutdownMode = ShutdownMode.OnExplicitShutdown;

        // Single instance: a second launch asks the running one to show its panel, then exits.
        _showSignal = new EventWaitHandle(false, EventResetMode.AutoReset, "HDRToggler.ShowPanel", out bool isFirstInstance);
        if (!isFirstInstance)
        {
            _showSignal.Set();
            Shutdown();
            return;
        }

        ThreadPool.RegisterWaitForSingleObject(
            _showSignal,
            (_, _) => Dispatcher.InvokeAsync(OpenMainWindow),
            null, Timeout.Infinite, executeOnlyOnce: false);

        _appIcon = LoadEmbeddedIcon();

        _trayIcon = new NotifyIcon
        {
            Icon    = _appIcon ?? System.Drawing.SystemIcons.Application,
            Visible = true,
        };

        _trayIcon.MouseClick += TrayIcon_MouseClick;

        HdrService.StateChanged += () => Dispatcher.InvokeAsync(UpdateTooltip);

        // HDR toggled elsewhere (Win+Alt+B, Settings) or a monitor plugged in or out.
        SystemEvents.DisplaySettingsChanged += (_, _) => HdrService.NotifyChanged();

        UpdateTooltip();
        OpenMainWindow();
    }

    private void TrayIcon_MouseClick(object? sender, MouseEventArgs e)
    {
        if (e.Button == MouseButtons.Left)
        {
            OpenMainWindow();
        }
        else if (e.Button == MouseButtons.Right)
        {
            var menu = new TrayMenuWindow(DoExit);
            menu.ShowNearCursor();
        }
    }

    private void OpenMainWindow()
    {
        if (_mainWindow is { IsVisible: true })
        {
            _mainWindow.Activate();
            return;
        }

        _mainWindow = new MainWindow();
        _mainWindow.Show();
        _mainWindow.Activate();
    }

    private void UpdateTooltip()
    {
        var lines = HdrService.GetMonitors()
            .Select(m => $"{m.FriendlyName}: {(m.HdrEnabled ? "on" : "off")}")
            .Prepend("HDR Toggler");

        var text = string.Join('\n', lines);
        _trayIcon.Text = text.Length > 127 ? text[..127] : text; // NotifyIcon limit
    }

    /// <summary>
    /// Re-queries Windows and updates the list in place, touching only the entries
    /// that changed. A changed entry gets a new item container, so keyboard focus
    /// is put back on the same position afterwards.
    /// </summary>
    internal static IReadOnlyList<HdrMonitor> BindMonitors(System.Windows.Controls.ItemsControl list)
    {
        if (list.ItemsSource is not ObservableCollection<HdrMonitor> items)
            list.ItemsSource = items = new ObservableCollection<HdrMonitor>();

        int focused = list.IsKeyboardFocusWithin
            ? list.Items.IndexOf((System.Windows.Input.Keyboard.FocusedElement as FrameworkElement)?.DataContext)
            : -1;

        var monitors = HdrService.GetMonitors();

        for (int i = 0; i < monitors.Count; i++)
        {
            if (i == items.Count) items.Add(monitors[i]);
            else if (items[i] != monitors[i]) items[i] = monitors[i];
        }

        while (items.Count > monitors.Count)
            items.RemoveAt(items.Count - 1);

        if (focused >= 0 && focused < monitors.Count && !list.IsKeyboardFocusWithin)
        {
            list.UpdateLayout();
            if (list.ItemContainerGenerator.ContainerFromIndex(focused) is System.Windows.Media.Visual container
                && System.Windows.Media.VisualTreeHelper.GetChildrenCount(container) > 0
                && System.Windows.Media.VisualTreeHelper.GetChild(container, 0) is UIElement item)
                item.Focus();
        }

        return monitors;
    }

    private void DoExit()
    {
        // Hide tray icon immediately for instant visual feedback
        _trayIcon.Visible = false;
        _trayIcon.Dispose();
        _appIcon?.Dispose();
        Shutdown();
    }

    private static System.Drawing.Icon? LoadEmbeddedIcon()
    {
        var asm = Assembly.GetExecutingAssembly();
        using var stream = asm.GetManifestResourceStream("HDRToggler.icon.HDRToggler.ico");
        if (stream is null) return null;
        return new System.Drawing.Icon(stream);
    }

}

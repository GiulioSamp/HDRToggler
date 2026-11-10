using System.Windows;
using System.Windows.Input;

namespace HDRToggler;

public partial class MainWindow : Window
{
    public MainWindow()
    {
        InitializeComponent();
        Refresh();

        HdrService.StateChanged += OnStateChanged;
        Closed += (_, _) => HdrService.StateChanged -= OnStateChanged;
    }

    private void OnStateChanged() => Dispatcher.InvokeAsync(Refresh);

    private void Refresh()
    {
        var monitors = App.BindMonitors(MonitorList);

        EmptyText.Visibility = monitors.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
        StatusDot.Fill = (System.Windows.Media.Brush)FindResource(
            monitors.Any(m => m.HdrEnabled) ? "Accent" : "Hairline");
    }

    // Buttons swallow their own clicks, so anything arriving here is empty panel area.
    private void Root_MouseLeftButtonDown(object sender, MouseButtonEventArgs e)
    {
        if (e.ButtonState == MouseButtonState.Pressed)
            DragMove();
    }

    private void Monitor_Click(object sender, RoutedEventArgs e)
    {
        if (((FrameworkElement)sender).DataContext is HdrMonitor monitor)
            HdrService.ToggleHdr(monitor);
    }

    private void CloseButton_Click(object sender, RoutedEventArgs e) => Close();
}

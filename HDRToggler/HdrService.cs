using System.Runtime.InteropServices;

namespace HDRToggler;

public record struct HdrMonitor(
    string FriendlyName,
    NativeMethods.LUID AdapterId,
    uint TargetId,
    bool SupportsHdr,
    bool HdrEnabled)
{
    public string Status => HdrEnabled ? "HDR on" : "HDR off";
}

public static class HdrService
{
    private static readonly uint TargetDeviceNameSize = (uint)Marshal.SizeOf<NativeMethods.DISPLAYCONFIG_TARGET_DEVICE_NAME>();
    private static readonly uint AdvancedColorInfoSize = (uint)Marshal.SizeOf<NativeMethods.DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>();
    private static readonly uint AdvancedColorStateSize = (uint)Marshal.SizeOf<NativeMethods.DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE>();

    // Fired whenever HDR state may have changed; listeners re-query GetMonitors().
    public static event Action? StateChanged;

    public static void NotifyChanged() => StateChanged?.Invoke();

    public static List<HdrMonitor> GetMonitors()
    {
        var result = new List<HdrMonitor>();

        if (NativeMethods.GetDisplayConfigBufferSizes(
                NativeMethods.QDC_ONLY_ACTIVE_PATHS,
                out uint pathCount,
                out uint modeCount) != NativeMethods.ERROR_SUCCESS)
            return result;

        var paths = new NativeMethods.DISPLAYCONFIG_PATH_INFO[pathCount];
        var modes = new NativeMethods.DISPLAYCONFIG_MODE_INFO[modeCount];

        if (NativeMethods.QueryDisplayConfig(
                NativeMethods.QDC_ONLY_ACTIVE_PATHS,
                ref pathCount, paths,
                ref modeCount, modes,
                IntPtr.Zero) != NativeMethods.ERROR_SUCCESS)
            return result;

        foreach (var path in paths)
        {
            var nameReq = new NativeMethods.DISPLAYCONFIG_TARGET_DEVICE_NAME
            {
                header = new NativeMethods.DISPLAYCONFIG_DEVICE_INFO_HEADER
                {
                    type = NativeMethods.DISPLAYCONFIG_DEVICE_INFO_TYPE.DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                    size = TargetDeviceNameSize,
                    adapterId = path.targetAdapterId,
                    id = path.targetId,
                }
            };
            NativeMethods.DisplayConfigGetTargetName(ref nameReq);

            var name = string.IsNullOrWhiteSpace(nameReq.monitorFriendlyDeviceName)
                ? $"Display {path.targetId}"
                : nameReq.monitorFriendlyDeviceName;

            var colorReq = new NativeMethods.DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO
            {
                header = new NativeMethods.DISPLAYCONFIG_DEVICE_INFO_HEADER
                {
                    type = NativeMethods.DISPLAYCONFIG_DEVICE_INFO_TYPE.DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                    size = AdvancedColorInfoSize,
                    adapterId = path.targetAdapterId,
                    id = path.targetId,
                }
            };

            if (NativeMethods.DisplayConfigGetAdvancedColorInfo(ref colorReq) != NativeMethods.ERROR_SUCCESS)
                continue;

            if (!colorReq.AdvancedColorSupported)
                continue;

            result.Add(new HdrMonitor(
                FriendlyName:  name,
                AdapterId:     path.targetAdapterId,
                TargetId:      path.targetId,
                SupportsHdr:   true,
                HdrEnabled:    colorReq.AdvancedColorEnabled));
        }

        // Identical monitors report identical names; number them so they can be told apart.
        var duplicates = result
            .Select((monitor, index) => (monitor, index))
            .GroupBy(x => x.monitor.FriendlyName)
            .Where(g => g.Count() > 1)
            .ToList();

        foreach (var group in duplicates)
        {
            int n = 1;
            foreach (var (monitor, index) in group)
                result[index] = monitor with { FriendlyName = $"{monitor.FriendlyName} ({n++})" };
        }

        return result;
    }

    public static bool SetHdr(HdrMonitor monitor, bool enabled)
    {
        var req = new NativeMethods.DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE
        {
            header = new NativeMethods.DISPLAYCONFIG_DEVICE_INFO_HEADER
            {
                type = NativeMethods.DISPLAYCONFIG_DEVICE_INFO_TYPE.DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE,
                size = AdvancedColorStateSize,
                adapterId = monitor.AdapterId,
                id = monitor.TargetId,
            },
            value = enabled ? 1u : 0u
        };

        bool ok = NativeMethods.DisplayConfigSetDeviceInfo(ref req) == NativeMethods.ERROR_SUCCESS;

        // Raised on failure too, so every window falls back to the real state.
        StateChanged?.Invoke();
        return ok;
    }

    public static void ToggleHdr(HdrMonitor monitor)
        => SetHdr(monitor, !monitor.HdrEnabled);
}

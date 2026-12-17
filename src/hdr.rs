use std::mem::size_of;

use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{ERROR_SUCCESS, LUID};

#[derive(Clone, PartialEq)]
pub struct Monitor {
    pub name: String,
    pub adapter: LUID,
    pub target: u32,
    pub hdr: bool,
    /// Windows 11 24H2+ HDR API available for this display.
    modern: bool,
}

impl Monitor {
    pub fn status(&self) -> &'static str {
        if self.hdr { "HDR on" } else { "HDR off" }
    }
}

// Windows 11 24H2 API, not in the `windows` crate yet. Layouts from wingdi.h (SDK 10.0.26100).
const GET_ADVANCED_COLOR_INFO_2: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_TYPE(15);
const SET_HDR_STATE: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_TYPE(16);

#[repr(C)]
struct AdvancedColorInfo2 {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    value: u32,
    color_encoding: i32,
    bits_per_color_channel: u32,
    active_color_mode: i32,
}

#[repr(C)]
struct HdrState {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    value: u32,
}

/// HDR state from the color-info bits: `Some(enabled)` if the display can do HDR.
///
/// The legacy "advanced color" bits also cover wide color gamut (Auto Color Management), which
/// reads as enabled with HDR off. Trusting them made the switch stick on "HDR on" (issue #1).
fn decode(modern: Option<u32>, legacy: u32) -> Option<bool> {
    match modern {
        // highDynamicRangeSupported (bit 4), highDynamicRangeUserEnabled (bit 5)
        Some(v) => (v & 0x10 != 0).then_some(v & 0x20 != 0),
        // advancedColorSupported (bit 0), advancedColorEnabled (bit 1), wideColorEnforced (bit 2)
        None => (legacy & 0x1 != 0).then_some(legacy & 0x2 != 0 && legacy & 0x4 == 0),
    }
}

fn header(kind: DISPLAYCONFIG_DEVICE_INFO_TYPE, size: usize, adapter: LUID, id: u32) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: kind, size: size as u32, adapterId: adapter, id }
}

/// Active displays that support HDR, in display-config order.
pub fn monitors() -> Vec<Monitor> {
    let mut result = Vec::new();
    unsafe {
        let (mut path_count, mut mode_count) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count) != ERROR_SUCCESS {
            return result;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        ) != ERROR_SUCCESS
        {
            return result;
        }
        paths.truncate(path_count as usize);

        for path in &paths {
            let (adapter, target) = (path.targetInfo.adapterId, path.targetInfo.id);

            let mut info2 = AdvancedColorInfo2 {
                header: header(GET_ADVANCED_COLOR_INFO_2, size_of::<AdvancedColorInfo2>(), adapter, target),
                value: 0,
                color_encoding: 0,
                bits_per_color_channel: 0,
                active_color_mode: 0,
            };
            let modern = (DisplayConfigGetDeviceInfo(&mut info2.header) == ERROR_SUCCESS.0 as i32).then_some(info2.value);

            let mut color = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
                header: header(
                    DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                    size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>(),
                    adapter,
                    target,
                ),
                ..Default::default()
            };
            let legacy = if DisplayConfigGetDeviceInfo(&mut color.header) == ERROR_SUCCESS.0 as i32 {
                color.Anonymous.value
            } else {
                0
            };
            let Some(hdr) = decode(modern, legacy) else { continue };

            let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME {
                header: header(
                    DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                    size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(),
                    adapter,
                    target,
                ),
                ..Default::default()
            };
            DisplayConfigGetDeviceInfo(&mut name.header);
            let raw = &name.monitorFriendlyDeviceName;
            let len = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
            let friendly = String::from_utf16_lossy(&raw[..len]);
            let friendly = friendly.trim();

            result.push(Monitor {
                name: if friendly.is_empty() { format!("Display {target}") } else { friendly.to_owned() },
                adapter,
                target,
                hdr,
                modern: modern.is_some(),
            });
        }
    }
    number_duplicates(&mut result);
    result
}

/// Identical monitors report identical names; number them so they can be told apart.
fn number_duplicates(list: &mut [Monitor]) {
    let names: Vec<String> = list.iter().map(|m| m.name.clone()).collect();
    for name in &names {
        let total = names.iter().filter(|n| *n == name).count();
        if total < 2 {
            continue;
        }
        let mut n = 0;
        for m in list.iter_mut().filter(|m| m.name == *name) {
            n += 1;
            m.name = format!("{name} ({n})");
        }
    }
}

pub fn set_hdr(m: &Monitor, enabled: bool) -> bool {
    if m.modern {
        let req = HdrState {
            header: header(SET_HDR_STATE, size_of::<HdrState>(), m.adapter, m.target),
            value: enabled as u32,
        };
        return unsafe { DisplayConfigSetDeviceInfo(&req.header) == ERROR_SUCCESS.0 as i32 };
    }
    let mut req = DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE {
        header: header(
            DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE,
            size_of::<DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE>(),
            m.adapter,
            m.target,
        ),
        ..Default::default()
    };
    req.Anonymous.value = enabled as u32;
    unsafe { DisplayConfigSetDeviceInfo(&req.header) == ERROR_SUCCESS.0 as i32 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(name: &str) -> Monitor {
        Monitor { name: name.into(), adapter: LUID::default(), target: 0, hdr: false, modern: false }
    }

    #[test]
    fn numbers_only_duplicates() {
        let mut list = vec![m("LG"), m("Dell"), m("LG")];
        number_duplicates(&mut list);
        let names: Vec<_> = list.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["LG (1)", "Dell", "LG (2)"]);
    }

    #[test]
    fn wide_color_is_not_hdr() {
        // 24H2 API, values read from real displays: HDR-capable but off, and wide-color-only.
        assert_eq!(decode(Some(0b0101_0001), 0b0001), Some(false));
        assert_eq!(decode(Some(0b0111_0011), 0b0011), Some(true));
        assert_eq!(decode(Some(0b0100_0101), 0b0101), None);
        // Legacy API: advanced color enabled only through wide color enforcement is not HDR.
        assert_eq!(decode(None, 0b0111), Some(false));
        assert_eq!(decode(None, 0b0011), Some(true));
        assert_eq!(decode(None, 0b0000), None);
    }
}

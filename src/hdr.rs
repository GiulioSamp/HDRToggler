use std::mem::size_of;

use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{ERROR_SUCCESS, LUID};

#[derive(Clone, PartialEq)]
pub struct Monitor {
    pub name: String,
    pub adapter: LUID,
    pub target: u32,
    pub hdr: bool,
}

impl Monitor {
    pub fn status(&self) -> &'static str {
        if self.hdr { "HDR on" } else { "HDR off" }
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

            let mut color = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
                header: header(
                    DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                    size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>(),
                    adapter,
                    target,
                ),
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut color.header) != ERROR_SUCCESS.0 as i32 {
                continue;
            }
            let bits = color.Anonymous.value;
            if bits & 0x1 == 0 {
                continue; // advancedColorSupported
            }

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
                hdr: bits & 0x2 != 0, // advancedColorEnabled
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
        Monitor { name: name.into(), adapter: LUID::default(), target: 0, hdr: false }
    }

    #[test]
    fn numbers_only_duplicates() {
        let mut list = vec![m("LG"), m("Dell"), m("LG")];
        number_duplicates(&mut list);
        let names: Vec<_> = list.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["LG (1)", "Dell", "LG (2)"]);
    }
}

//! The variable refresh range of a display (G-Sync Compatible, FreeSync,
//! VESA Adaptive-Sync, Apple's ProMotion), for [`Monitor::variable_refresh`].
//!
//! - Windows: read from the display's EDID, which Windows keeps in the
//!   registry under the display's device instance. A display tells it in
//!   three ways: AMD's FreeSync block in the CTA-861 extension (its range),
//!   the HDMI Forum block's VRR range, or, over DisplayPort, a base block
//!   (EDID 1.4) that declares continuous frequencies with a "range limits
//!   only" range descriptor, which is how Adaptive-Sync displays advertise
//!   their range. A display with a dedicated G-Sync module that says none
//!   of this is reported without a range. Whether variable refresh is also
//!   switched on in the graphics driver's settings is not visible here.
//! - macOS: `NSScreen`'s shortest and longest refresh interval
//!   (`minimumRefreshInterval`, `maximumRefreshInterval`, macOS 12): a
//!   display that can wait longer than its shortest interval varies its
//!   refresh.
//! - Elsewhere: unknown (`None`).
//!
//! [`Monitor::variable_refresh`]: crate::window::Monitor::variable_refresh

use serde::{Deserialize, Serialize};

/// A display's variable refresh range ([`Monitor::variable_refresh`](crate::window::Monitor::variable_refresh)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefreshRange {
    /// The lowest refresh rate, in millihertz.
    pub min_millihertz: u32,
    /// The highest refresh rate, in millihertz.
    pub max_millihertz: u32,
}

impl RefreshRange {
    /// A frame cap that keeps frames inside the range with vsync on: a
    /// little under the highest rate (`3600 max / (3600 + max)`: 138 at
    /// 144 Hz, 116 at 120 Hz, 59 at 60 Hz), so a frame never
    /// waits for the next refresh as it would at the top of the range.
    ///
    /// ```
    /// # use ponko::window::RefreshRange;
    /// let range = RefreshRange { min_millihertz: 48_000, max_millihertz: 144_000 };
    /// assert_eq!(range.frame_cap_hz().round(), 138.0);
    /// ```
    pub fn frame_cap_hz(&self) -> f32 {
        let max = self.max_millihertz as f32 / 1000.0;
        3600.0 * max / (3600.0 + max)
    }
}

/// The variable refresh range of the display behind a winit monitor, if it
/// reports one.
pub(crate) fn of_monitor(monitor: &winit::monitor::MonitorHandle) -> Option<RefreshRange> {
    #[cfg(target_os = "windows")]
    {
        use winit::platform::windows::MonitorHandleExtWindows;
        win::display_edid(&monitor.native_id()).and_then(|edid| from_edid(&edid))
    }
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::MonitorHandleExtMacOS;
        monitor.ns_screen().and_then(macos::screen_range)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = monitor;
        None
    }
}

/// A range in whole hertz, if it is one a display varies over (at least
/// 10 Hz wide).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))] // EDIDs are read on Windows only.
fn range_hz(min: u32, max: u32) -> Option<RefreshRange> {
    (min > 0 && max >= min + 10).then(|| RefreshRange {
        min_millihertz: min * 1000,
        max_millihertz: max * 1000,
    })
}

/// The variable refresh range an EDID (base block and extensions)
/// declares, if any (see the module's documentation).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))] // EDIDs are read on Windows only.
pub(crate) fn from_edid(edid: &[u8]) -> Option<RefreshRange> {
    const HEADER: [u8; 8] = [0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0];
    if edid.len() < 128 || edid[..8] != HEADER {
        return None;
    }
    // CTA-861 extensions: AMD's FreeSync block, the HDMI Forum's VRR range.
    for ext in edid[128..].as_chunks::<128>().0 {
        if let Some(range) = cta_range(ext) {
            return Some(range);
        }
    }
    // DisplayPort Adaptive-Sync: EDID 1.4, digital, continuous frequencies,
    // and a range descriptor marked "range limits only".
    let v14 = edid[0x12] == 1 && edid[0x13] >= 4;
    let digital = edid[0x14] & 0x80 != 0;
    let continuous = edid[0x18] & 0x01 != 0;
    if !(v14 && digital && continuous) {
        return None;
    }
    edid[0x36..0x7e].as_chunks::<18>().0.iter().find_map(|d| {
        if d[..4] != [0, 0, 0, 0xfd] || d[10] != 0x01 {
            return None;
        }
        // Byte 4: +255 Hz on the minimum (bit 0) and maximum (bit 1).
        let min = u32::from(d[5]) + if d[4] & 0x01 != 0 { 255 } else { 0 };
        let max = u32::from(d[6]) + if d[4] & 0x02 != 0 { 255 } else { 0 };
        range_hz(min, max)
    })
}

/// The range a CTA-861 extension block's vendor blocks declare.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))] // EDIDs are read on Windows only.
fn cta_range(ext: &[u8]) -> Option<RefreshRange> {
    if ext[0] != 0x02 {
        return None;
    }
    // Data blocks run from byte 4 to the first detailed timing (byte 2).
    let end = usize::from(ext[2]).clamp(4, 127);
    let mut i = 4;
    while i < end {
        let tag = ext[i] >> 5;
        let len = usize::from(ext[i] & 0x1f);
        let block = ext.get(i + 1..(i + 1 + len).min(end))?;
        // Vendor-specific data block: a 24-bit IEEE OUI, low byte first.
        if tag == 3 && block.len() >= 3 {
            let oui = u32::from(block[0]) | u32::from(block[1]) << 8 | u32::from(block[2]) << 16;
            let data = &block[3..];
            match oui {
                // AMD (FreeSync): version (2 bytes), minimum, maximum Hz.
                0x00_001a if data.len() >= 4 => {
                    if let Some(range) = range_hz(data[2].into(), data[3].into()) {
                        return Some(range);
                    }
                }
                // HDMI Forum: VRRmin in bits 5..0 of byte 6 after the OUI,
                // VRRmax as bits 7..6 of it over byte 7.
                0xc4_5dd8 if data.len() >= 8 => {
                    let min = u32::from(data[6] & 0x3f);
                    let max = (u32::from(data[6] & 0xc0) << 2) | u32::from(data[7]);
                    if let Some(range) = range_hz(min, max) {
                        return Some(range);
                    }
                }
                _ => {}
            }
        }
        i += 1 + len;
    }
    None
}

#[cfg(target_os = "windows")]
mod win {
    use windows::Win32::Graphics::Gdi::{DISPLAY_DEVICEW, EnumDisplayDevicesW};
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_BINARY, RegGetValueW};
    use windows::core::{HSTRING, PCWSTR};

    /// `EDD_GET_DEVICE_INTERFACE_NAME`: the monitor's device interface
    /// path in `DeviceID`.
    const INTERFACE_NAME: u32 = 1;

    /// The EDID Windows keeps for the monitor on the display adapter output
    /// `device` (a GDI device name such as `\\.\DISPLAY1`).
    pub(super) fn display_edid(device: &str) -> Option<Vec<u8>> {
        let mut info = DISPLAY_DEVICEW {
            cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        // SAFETY: `info` is a DISPLAY_DEVICEW with `cb` set, as the call
        // asks; the device name is a NUL-terminated wide string that lives
        // over the call.
        let ok = unsafe { EnumDisplayDevicesW(&HSTRING::from(device), 0, &mut info, INTERFACE_NAME) };
        if !ok.as_bool() {
            return None;
        }
        let id_len = info
            .DeviceID
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.DeviceID.len());
        let id = String::from_utf16_lossy(&info.DeviceID[..id_len]);
        let key = registry_key(&id)?;
        let key = HSTRING::from(key);
        let value = HSTRING::from("EDID");
        let mut len = 0u32;
        // SAFETY: the first call only asks the value's size into `len`; the
        // second writes at most `len` bytes into a buffer of that size. Both
        // strings are NUL-terminated and live over the calls.
        unsafe {
            let sized = RegGetValueW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(key.as_ptr()),
                PCWSTR(value.as_ptr()),
                RRF_RT_REG_BINARY,
                None,
                None,
                Some(&mut len),
            );
            if sized.is_err() || len == 0 {
                return None;
            }
            let mut edid = vec![0u8; len as usize];
            let read = RegGetValueW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(key.as_ptr()),
                PCWSTR(value.as_ptr()),
                RRF_RT_REG_BINARY,
                None,
                Some(edid.as_mut_ptr().cast()),
                Some(&mut len),
            );
            if read.is_err() {
                return None;
            }
            edid.truncate(len as usize);
            Some(edid)
        }
    }

    /// The registry key holding the EDID of the monitor with device
    /// interface path `id`
    /// (`\\?\DISPLAY#<model>#<instance>#{<interface class>}`).
    pub(super) fn registry_key(id: &str) -> Option<String> {
        let mut parts = id.split('#');
        let (_, model, instance) = (parts.next()?, parts.next()?, parts.next()?);
        if model.is_empty() || instance.is_empty() {
            return None;
        }
        Some(format!(
            r"SYSTEM\CurrentControlSet\Enum\DISPLAY\{model}\{instance}\Device Parameters"
        ))
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::c_void;

    use objc2_06::msg_send;
    use objc2_06::runtime::{AnyObject, Sel};
    use objc2_06::sel;

    use super::RefreshRange;

    /// The refresh range of an `NSScreen` that varies its refresh.
    pub(super) fn screen_range(screen: *mut c_void) -> Option<RefreshRange> {
        if screen.is_null() {
            return None;
        }
        // SAFETY: `screen` is an NSScreen (winit's `ns_screen`, or the main
        // screen in the test), alive over the call; the two properties
        // (macOS 12) are asked only where the screen answers them, and
        // return NSTimeInterval (seconds, f64).
        let (shortest, longest) = unsafe {
            let screen = &*screen.cast::<AnyObject>();
            let asks = |sel: Sel| -> bool { msg_send![screen, respondsToSelector: sel] };
            if !asks(sel!(minimumRefreshInterval)) || !asks(sel!(maximumRefreshInterval)) {
                return None;
            }
            let shortest: f64 = msg_send![screen, minimumRefreshInterval];
            let longest: f64 = msg_send![screen, maximumRefreshInterval];
            (shortest, longest)
        };
        if !(shortest > 0.0 && longest > shortest * 1.1) {
            return None;
        }
        Some(RefreshRange {
            min_millihertz: (1000.0 / longest).round() as u32,
            max_millihertz: (1000.0 / shortest).round() as u32,
        })
    }

    #[cfg(test)]
    mod tests {
        use objc2_06::runtime::AnyClass;

        #[test]
        fn the_main_screen_answers_with_a_range_or_none() {
            let Some(class) = AnyClass::get(c"NSScreen") else {
                return;
            };
            // SAFETY: `mainScreen` is a class property returning an NSScreen
            // or nil.
            let screen: *mut objc2_06::runtime::AnyObject = unsafe { objc2_06::msg_send![class, mainScreen] };
            if let Some(range) = super::screen_range(screen.cast()) {
                assert!(range.min_millihertz < range.max_millihertz, "{range:?}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A base block (EDID 1.4 digital unless changed) with one range
    /// descriptor and `extensions` CTA blocks.
    fn edid(min: u8, max: u8, range_only: bool, continuous: bool, extensions: &[[u8; 128]]) -> Vec<u8> {
        let mut e = vec![0u8; 128];
        e[..8].copy_from_slice(&[0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0]);
        e[0x12] = 1;
        e[0x13] = 4;
        e[0x14] = 0xa5;
        e[0x18] = if continuous { 0x3b } else { 0x3a };
        let d = &mut e[0x5a..0x6c];
        d[..4].copy_from_slice(&[0, 0, 0, 0xfd]);
        d[5] = min;
        d[6] = max;
        d[10] = if range_only { 0x01 } else { 0x00 };
        e[0x7e] = extensions.len() as u8;
        for x in extensions {
            e.extend_from_slice(x);
        }
        e
    }

    /// A CTA-861 extension holding one vendor block `oui` + `data`.
    fn cta(oui: [u8; 3], data: &[u8]) -> [u8; 128] {
        let mut x = [0u8; 128];
        x[0] = 0x02;
        x[1] = 0x03;
        let len = 3 + data.len();
        x[4] = (3 << 5) | len as u8;
        x[5..8].copy_from_slice(&oui);
        x[8..8 + data.len()].copy_from_slice(data);
        x[2] = (5 + len) as u8;
        x
    }

    fn hz(r: Option<RefreshRange>) -> Option<(u32, u32)> {
        r.map(|r| (r.min_millihertz / 1000, r.max_millihertz / 1000))
    }

    #[test]
    fn displayport_adaptive_sync_reads_the_range_limits_only_descriptor() {
        assert_eq!(hz(from_edid(&edid(48, 144, true, true, &[]))), Some((48, 144)));
        // A fixed-rate display: a range for its timings, not "range limits only".
        assert_eq!(hz(from_edid(&edid(50, 60, false, false, &[]))), None);
        assert_eq!(hz(from_edid(&edid(48, 144, false, true, &[]))), None);
        assert_eq!(hz(from_edid(&edid(48, 144, true, false, &[]))), None);
        // Too narrow to vary over.
        assert_eq!(hz(from_edid(&edid(56, 60, true, true, &[]))), None);
    }

    #[test]
    fn the_range_descriptor_can_add_255_hz() {
        let mut e = edid(48, 0, true, true, &[]);
        // 48 to 300 Hz: the maximum carries the +255 flag (45 + 255).
        e[0x5a + 4] = 0x02;
        e[0x5a + 6] = 45;
        assert_eq!(hz(from_edid(&e)), Some((48, 300)));
    }

    #[test]
    fn freesync_and_hdmi_vrr_blocks_give_their_range() {
        // An HDMI display (EDID 1.3, no Adaptive-Sync descriptor) with
        // AMD's block: version 1.1, 48 to 144 Hz.
        let mut e = edid(48, 144, false, false, &[cta([0x1a, 0, 0], &[1, 1, 48, 144, 0xe6])]);
        e[0x13] = 3;
        assert_eq!(hz(from_edid(&e)), Some((48, 144)));
        // HDMI Forum block: VRRmin 40, VRRmax 0x100 + 0x20 = 288.
        let hf = cta([0xd8, 0x5d, 0xc4], &[1, 0x78, 0, 0, 0, 0, 0x40 | 40, 0x20]);
        assert_eq!(hz(from_edid(&edid(60, 60, false, false, &[hf]))), Some((40, 288)));
        // Another vendor's block says nothing about refresh.
        let other = cta([0x03, 0x0c, 0x00], &[0x10, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(hz(from_edid(&edid(60, 75, false, false, &[other]))), None);
    }

    #[test]
    fn broken_edids_report_nothing() {
        assert_eq!(from_edid(&[]), None);
        assert_eq!(from_edid(&[0u8; 128]), None);
        // A CTA block whose data block runs past its end.
        let mut x = cta([0x1a, 0, 0], &[1, 1, 48, 144]);
        x[2] = 6;
        x[4] = (3 << 5) | 31;
        let mut e = edid(60, 60, false, false, &[x]);
        e[0x13] = 3;
        assert_eq!(from_edid(&e), None);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_finds_the_registry_key_of_a_monitor_interface() {
        let id = r"\\?\DISPLAY#ABC1234#5&1a2b3c&0&UID4352#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
        assert_eq!(
            win::registry_key(id).as_deref(),
            Some(r"SYSTEM\CurrentControlSet\Enum\DISPLAY\ABC1234\5&1a2b3c&0&UID4352\Device Parameters")
        );
        assert_eq!(win::registry_key("garbage"), None);
        // The first display, if there is one: its EDID is read (or nothing,
        // on a machine without a monitor), and parsed without panicking.
        if let Some(edid) = win::display_edid(r"\\.\DISPLAY1") {
            assert!(edid.len() >= 128, "{}", edid.len());
            eprintln!("the first display's variable refresh: {:?}", from_edid(&edid));
        }
        assert_eq!(win::display_edid(r"\\.\NO_SUCH_DISPLAY"), None);
    }
}

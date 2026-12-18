// src/taskbar.rs - Taskbar overlay badge (Windows) and Dock badge/icon (macOS) management
use std::fmt;
use tao::window::Window;

#[cfg(windows)]
use tao::platform::windows::WindowExtWindows;
#[cfg(windows)]
use tracing::warn;

#[cfg(windows)]
const BADGE_1: &[u8] = include_bytes!("../assets/notification/badge-1.png");
#[cfg(windows)]
const BADGE_2: &[u8] = include_bytes!("../assets/notification/badge-2.png");
#[cfg(windows)]
const BADGE_3: &[u8] = include_bytes!("../assets/notification/badge-3.png");
#[cfg(windows)]
const BADGE_4: &[u8] = include_bytes!("../assets/notification/badge-4.png");
#[cfg(windows)]
const BADGE_5: &[u8] = include_bytes!("../assets/notification/badge-5.png");
#[cfg(windows)]
const BADGE_6: &[u8] = include_bytes!("../assets/notification/badge-6.png");
#[cfg(windows)]
const BADGE_7: &[u8] = include_bytes!("../assets/notification/badge-7.png");
#[cfg(windows)]
const BADGE_8: &[u8] = include_bytes!("../assets/notification/badge-8.png");
#[cfg(windows)]
const BADGE_9: &[u8] = include_bytes!("../assets/notification/badge-9.png");
#[cfg(windows)]
const BADGE_10: &[u8] = include_bytes!("../assets/notification/badge-10.png");

#[cfg(windows)]
#[repr(C)]
#[allow(non_snake_case)]
struct ITaskbarList3Vtbl {
    pub QueryInterface: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        riid: *const windows_sys::core::GUID,
        ppvObject: *mut *mut std::ffi::c_void,
    ) -> windows_sys::core::HRESULT,
    pub AddRef: unsafe extern "system" fn(this: *mut std::ffi::c_void) -> u32,
    pub Release: unsafe extern "system" fn(this: *mut std::ffi::c_void) -> u32,
    pub HrInit: unsafe extern "system" fn(this: *mut std::ffi::c_void) -> windows_sys::core::HRESULT,
    pub AddTab: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        hwnd: *mut std::ffi::c_void,
    ) -> windows_sys::core::HRESULT,
    pub DeleteTab: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        hwnd: *mut std::ffi::c_void,
    ) -> windows_sys::core::HRESULT,
    pub ActivateTab: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        hwnd: *mut std::ffi::c_void,
    ) -> windows_sys::core::HRESULT,
    pub SetActiveAlt: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        hwnd: *mut std::ffi::c_void,
    ) -> windows_sys::core::HRESULT,
    pub MarkFullscreenWindow: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        hwnd: *mut std::ffi::c_void,
        fFullscreen: i32,
    ) -> windows_sys::core::HRESULT,
    pub SetProgressValue: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        hwnd: *mut std::ffi::c_void,
        ullCompleted: u64,
        ullTotal: u64,
    ) -> windows_sys::core::HRESULT,
    pub SetProgressState: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        hwnd: *mut std::ffi::c_void,
        tbpFlags: i32,
    ) -> windows_sys::core::HRESULT,
    pub RegisterTab: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        hwndTab: *mut std::ffi::c_void,
        hwndMDI: *mut std::ffi::c_void,
    ) -> windows_sys::core::HRESULT,
    pub UnregisterTab: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        hwndTab: *mut std::ffi::c_void,
    ) -> windows_sys::core::HRESULT,
    pub SetTabOrder: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        hwndTab: *mut std::ffi::c_void,
        hwndInsertBefore: *mut std::ffi::c_void,
    ) -> windows_sys::core::HRESULT,
    pub SetTabActive: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        hwndTab: *mut std::ffi::c_void,
        hwndMDI: *mut std::ffi::c_void,
        dwReserved: u32,
    ) -> windows_sys::core::HRESULT,
    pub ThumbBarAddButtons: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        hwnd: *mut std::ffi::c_void,
        cButtons: u32,
        pButton: *mut std::ffi::c_void,
    ) -> windows_sys::core::HRESULT,
    pub ThumbBarUpdateButtons: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        hwnd: *mut std::ffi::c_void,
        cButtons: u32,
        pButton: *mut std::ffi::c_void,
    ) -> windows_sys::core::HRESULT,
    pub ThumbBarSetImageList: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        hwnd: *mut std::ffi::c_void,
        himl: *mut std::ffi::c_void,
    ) -> windows_sys::core::HRESULT,
    pub SetOverlayIcon: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        hwnd: *mut std::ffi::c_void,
        hIcon: *mut std::ffi::c_void,
        pszDescription: *const u16,
    ) -> windows_sys::core::HRESULT,
}

#[cfg(windows)]
const CLSID_TASKBAR_LIST: windows_sys::core::GUID =
    windows_sys::core::GUID::from_u128(0x56fdf344_fd6d_11d0_958a_006097c9a090);
#[cfg(windows)]
const IID_ITASKBAR_LIST3: windows_sys::core::GUID =
    windows_sys::core::GUID::from_u128(0xea1afb91_9e28_4b86_90e9_9e9f8a5eefaf);

pub struct TaskbarManager {
    #[cfg(windows)]
    taskbar_ptr: *mut *const ITaskbarList3Vtbl,
    #[cfg(windows)]
    current_hicon: *mut std::ffi::c_void,
}

impl Default for TaskbarManager {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for TaskbarManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        #[cfg(windows)]
        {
            f.debug_struct("TaskbarManager")
                .field("initialized", &(!self.taskbar_ptr.is_null()))
                .field("has_overlay", &(!self.current_hicon.is_null()))
                .finish()
        }
        #[cfg(not(windows))]
        {
            f.debug_struct("TaskbarManager").finish()
        }
    }
}

impl TaskbarManager {
    pub fn new() -> Self {
        #[cfg(windows)]
        {
            let mut mgr = Self {
                taskbar_ptr: std::ptr::null_mut(),
                current_hicon: std::ptr::null_mut(),
            };
            mgr.ensure_initialized();
            mgr
        }
        #[cfg(not(windows))]
        {
            Self {}
        }
    }

    #[cfg(windows)]
    fn ensure_initialized(&mut self) -> bool {
        if !self.taskbar_ptr.is_null() {
            return true;
        }
        unsafe {
            windows_sys::Win32::System::Com::CoInitialize(std::ptr::null_mut());

            let mut ppv: *mut std::ffi::c_void = std::ptr::null_mut();
            let hr = windows_sys::Win32::System::Com::CoCreateInstance(
                &CLSID_TASKBAR_LIST,
                std::ptr::null_mut(),
                windows_sys::Win32::System::Com::CLSCTX_INPROC_SERVER,
                &IID_ITASKBAR_LIST3,
                &mut ppv,
            );
            if hr == 0 && !ppv.is_null() {
                let tbl = ppv as *mut *const ITaskbarList3Vtbl;
                let init_hr = ((*(*tbl)).HrInit)(ppv);
                if init_hr != 0 {
                    warn!("ITaskbarList3::HrInit failed with HRESULT {:#x}", init_hr);
                }
                self.taskbar_ptr = tbl;
                true
            } else {
                warn!(
                    "CoCreateInstance(ITaskbarList3) failed with HRESULT {:#x}",
                    hr
                );
                false
            }
        }
    }

    /// Update the taskbar overlay badge (Windows) or Dock tile badge (macOS) using a `tao::window::Window`
    /// (preserved for `--legacy-webview`).
    pub fn set_badge(&mut self, window: &Window, count: u32) {
        #[cfg(windows)]
        {
            self.set_badge_hwnd(window.hwnd(), count);
        }
        #[cfg(not(windows))]
        {
            let _ = window;
            self.set_badge_hwnd(0, count);
        }
    }

    /// Update the taskbar overlay badge (Windows raw `HWND` as `isize`) or macOS `NSApplication` Dock tile badge
    /// (used directly by Iced Native UI via `iced::window::run`).
    pub fn set_badge_hwnd(&mut self, hwnd: isize, count: u32) {
        #[cfg(windows)]
        unsafe {
            let hwnd_ptr = hwnd as *mut std::ffi::c_void;
            if hwnd_ptr.is_null() || !self.ensure_initialized() {
                return;
            }

            // Clean up previous HICON if any
            if !self.current_hicon.is_null() {
                let _ = windows_sys::Win32::UI::WindowsAndMessaging::DestroyIcon(
                    self.current_hicon,
                );
                self.current_hicon = std::ptr::null_mut();
            }

            let tbl = self.taskbar_ptr;
            if count == 0 {
                let hr = ((*(*tbl)).SetOverlayIcon)(
                    tbl as _,
                    hwnd_ptr,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                );
                if hr != 0 {
                    warn!("ITaskbarList3::SetOverlayIcon(clear) returned {:#x}", hr);
                }
            } else {
                let bytes: &[u8] = badge_png_for_count(count);

                let hicon =
                    windows_sys::Win32::UI::WindowsAndMessaging::CreateIconFromResourceEx(
                        bytes.as_ptr() as *mut u8,
                        bytes.len() as u32,
                        1,
                        0x00030000,
                        16,
                        16,
                        windows_sys::Win32::UI::WindowsAndMessaging::LR_DEFAULTCOLOR,
                    );

                if !hicon.is_null() {
                    self.current_hicon = hicon;
                    let desc: Vec<u16> = format!("{} unread", count)
                        .encode_utf16()
                        .chain(Some(0))
                        .collect();
                    let hr =
                        ((*(*tbl)).SetOverlayIcon)(tbl as _, hwnd_ptr, hicon, desc.as_ptr());
                    if hr != 0 {
                        warn!(
                            "ITaskbarList3::SetOverlayIcon(count={}) returned {:#x}",
                            count, hr
                        );
                    }
                } else {
                    warn!("CreateIconFromResourceEx failed for taskbar badge {}", count);
                }
            }
        }

        #[cfg(target_os = "macos")]
        {
            let _ = hwnd;
            set_macos_dock_badge(count);
        }

        #[cfg(all(not(windows), not(target_os = "macos")))]
        {
            let _ = (hwnd, count);
        }
    }
}

#[cfg(windows)]
fn badge_png_for_count(count: u32) -> &'static [u8] {
    match count {
        1 => BADGE_1,
        2 => BADGE_2,
        3 => BADGE_3,
        4 => BADGE_4,
        5 => BADGE_5,
        6 => BADGE_6,
        7 => BADGE_7,
        8 => BADGE_8,
        9 => BADGE_9,
        _ => BADGE_10,
    }
}

/// Return the already-initialized macOS `NSApp` pointer ONLY when `NSApplication`
/// has already been bootstrapped (e.g. by `winit`/`iced` or `tao`) and we are executing
/// on the AppKit main thread.
///
/// Never calls `[NSApplication sharedApplication]` lazily, so headless unit tests
/// (e.g. macOS CI without a WindowServer session) return `None` cleanly without
/// triggering `SIGTRAP` inside AppKit/SkyLight.
#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
unsafe fn active_ns_application() -> Option<*mut objc::runtime::Object> {
    use objc::runtime::{Class, Object, BOOL, YES};
    use objc::{msg_send, sel, sel_impl};

    #[link(name = "AppKit", kind = "framework")]
    extern "C" {
        static NSApp: *mut Object;
    }

    let app = NSApp;
    if app.is_null() {
        return None;
    }

    let thread_cls = Class::get("NSThread")?;
    let is_main: BOOL = msg_send![thread_cls, isMainThread];
    if is_main != YES {
        return None;
    }

    Some(app)
}

/// Flash the taskbar icon on Windows (`FLASHW_TRAY | FLASHW_TIMERNOFG`) or bounce the
/// Dock icon once on macOS (`NSInformationalRequest = 10`) until the app is focused.
#[cfg_attr(target_os = "macos", allow(unexpected_cfgs))]
pub fn flash_window_hwnd(hwnd: isize) {
    #[cfg(windows)]
    unsafe {
        if hwnd != 0 {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                FlashWindowEx, FLASHWINFO, FLASHW_TIMERNOFG, FLASHW_TRAY,
            };
            let info = FLASHWINFO {
                cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
                hwnd: hwnd as _,
                dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
                uCount: 3,
                dwTimeout: 0,
            };
            FlashWindowEx(&info);
        }
    }
    #[cfg(target_os = "macos")]
    unsafe {
        let _ = hwnd;
        use objc::{msg_send, sel, sel_impl};
        let Some(app) = active_ns_application() else {
            return;
        };
        // NSInformationalRequest = 10: bounces Dock icon once when unfocused.
        let _: isize = msg_send![app, requestUserAttention: 10usize];
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let _ = hwnd;
    }
}

/// Explicitly stop any active taskbar flash highlight on Windows.
pub fn stop_flash_window_hwnd(hwnd: isize) {
    #[cfg(windows)]
    unsafe {
        if hwnd != 0 {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                FlashWindowEx, FLASHWINFO, FLASHW_STOP,
            };
            let info = FLASHWINFO {
                cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
                hwnd: hwnd as _,
                dwFlags: FLASHW_STOP,
                uCount: 0,
                dwTimeout: 0,
            };
            FlashWindowEx(&info);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
    }
}

/// Ask the operating system to trim idle working-set pages for the current process
/// (e.g., when hiding the window to the system tray after releasing in-memory caches).
pub fn trim_process_working_set() {
    #[cfg(windows)]
    unsafe {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> isize;
            fn SetProcessWorkingSetSize(
                hProcess: isize,
                dwMinimumWorkingSetSize: usize,
                dwMaximumWorkingSetSize: usize,
            ) -> i32;
        }
        let ok = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        if ok == 0 {
            warn!("SetProcessWorkingSetSize(-1, -1) failed");
        }
    }
}

/// Bring the main window to the foreground from Tray, Notification click, or Second Instance activation.
#[cfg_attr(target_os = "macos", allow(unexpected_cfgs))]
pub fn present_window_hwnd(hwnd: isize) {
    #[cfg(windows)]
    unsafe {
        if hwnd == 0 {
            return;
        }
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
        };
        let ptr = hwnd as _;
        if IsIconic(ptr) != 0 {
            ShowWindow(ptr, SW_RESTORE);
        } else {
            ShowWindow(ptr, SW_SHOW);
        }
        SetForegroundWindow(ptr);
    }
    #[cfg(target_os = "macos")]
    unsafe {
        let _ = hwnd;
        use objc::runtime::{Object, YES};
        use objc::{msg_send, sel, sel_impl};
        let Some(app) = active_ns_application() else {
            return;
        };
        let nil: *mut Object = std::ptr::null_mut();
        let _: () = msg_send![app, unhide: nil];
        let _: () = msg_send![app, activateIgnoringOtherApps: YES];
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let _ = hwnd;
    }
}

/// Dynamically update the macOS Dock icon (`NSApplication.applicationIconImage`) to match one of the 3 THK variants.
#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
pub fn set_macos_dock_icon_for_variant(variant: &str) {
    unsafe {
        use objc::runtime::{Class, Object};
        use objc::{msg_send, sel, sel_impl};

        let Some(app) = active_ns_application() else {
            return;
        };

        let png_bytes: &[u8] = match crate::tray::normalize_icon_variant(variant) {
            "thk-signature" => include_bytes!("../assets/thk_signature.png"),
            "dog" => include_bytes!("../assets/thk_dog.png"),
            _ => include_bytes!("../assets/thk.png"),
        };

        let Some(pool_cls) = Class::get("NSAutoreleasePool") else {
            return;
        };
        let pool: *mut Object = msg_send![pool_cls, new];

        if let (Some(data_cls), Some(img_cls)) = (Class::get("NSData"), Class::get("NSImage")) {
            let ns_data: *mut Object = msg_send![
                data_cls,
                dataWithBytes: png_bytes.as_ptr() as *const std::ffi::c_void
                length: png_bytes.len()
            ];
            if !ns_data.is_null() {
                let img_alloc: *mut Object = msg_send![img_cls, alloc];
                let img: *mut Object = msg_send![img_alloc, initWithData: ns_data];
                if !img.is_null() {
                    let _: () = msg_send![app, setApplicationIconImage: img];
                    let _: () = msg_send![img, release];
                }
            }
        }

        let _: () = msg_send![pool, drain];
    }
}

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
fn set_macos_dock_badge(count: u32) {
    use objc::runtime::{Class, Object};
    use objc::{msg_send, sel, sel_impl};
    use std::ffi::CString;

    unsafe {
        let Some(app) = active_ns_application() else {
            return;
        };
        let Some(pool_cls) = Class::get("NSAutoreleasePool") else {
            return;
        };
        let pool: *mut Object = msg_send![pool_cls, new];
        let dock_tile: *mut Object = msg_send![app, dockTile];
        if !dock_tile.is_null() {
            if count == 0 {
                let nil: *mut Object = std::ptr::null_mut();
                let _: () = msg_send![dock_tile, setBadgeLabel: nil];
            } else {
                let label_str = crate::notification::format_badge_count(count);
                if let Some(str_cls) = Class::get("NSString") {
                    let c_str = CString::new(label_str).unwrap_or_default();
                    let ns_str: *mut Object =
                        msg_send![str_cls, stringWithUTF8String: c_str.as_ptr()];
                    let _: () = msg_send![dock_tile, setBadgeLabel: ns_str];
                }
            }
        }
        let _: () = msg_send![pool, drain];
    }
}

impl Drop for TaskbarManager {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            if !self.current_hicon.is_null() {
                let _ = windows_sys::Win32::UI::WindowsAndMessaging::DestroyIcon(
                    self.current_hicon,
                );
                self.current_hicon = std::ptr::null_mut();
            }
            if !self.taskbar_ptr.is_null() {
                let _ = ((*(*self.taskbar_ptr)).Release)(self.taskbar_ptr as _);
                self.taskbar_ptr = std::ptr::null_mut();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_hwnd_operations_are_safe_noops() {
        let mut mgr = TaskbarManager::new();
        mgr.set_badge_hwnd(0, 0);
        mgr.set_badge_hwnd(0, 5);
        flash_window_hwnd(0);
        stop_flash_window_hwnd(0);
        present_window_hwnd(0);
        #[cfg(target_os = "macos")]
        set_macos_dock_icon_for_variant("original");
    }

    #[test]
    fn trim_process_working_set_executes_cleanly() {
        trim_process_working_set();
    }

    #[cfg(windows)]
    #[test]
    fn embedded_windows_badges_are_valid_pngs() {
        for count in 1..=12 {
            let png = badge_png_for_count(count);
            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        }
    }
}

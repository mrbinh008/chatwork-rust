use std::{
    io,
    path::{Path, PathBuf},
};

/// Native Save As dialog, owned by the main app window where supported.
#[derive(Debug, Clone, Copy, Default)]
pub struct SaveDialog {
    #[cfg(windows)]
    owner: isize,
}

impl SaveDialog {
    /// Create a Save As dialog owned by a `tao::window::Window` (preserved for `--legacy-webview`).
    pub fn new(_window: &tao::window::Window) -> Self {
        Self {
            #[cfg(windows)]
            owner: {
                use tao::platform::windows::WindowExtWindows;
                _window.hwnd()
            },
        }
    }

    /// Create a Save As dialog owned by a raw Win32 `HWND` (`isize`) from Iced/winit.
    /// On macOS/Linux the `hwnd` argument is ignored and the platform native dialog is shown.
    pub fn from_hwnd(hwnd: isize) -> Self {
        #[cfg(windows)]
        {
            Self { owner: hwnd }
        }
        #[cfg(not(windows))]
        {
            let _ = hwnd;
            Self {}
        }
    }

    /// Create an unowned Save As dialog (safe to invoke from background/async tasks in Iced).
    pub fn unowned() -> Self {
        Self::from_hwnd(0)
    }

    #[cfg(windows)]
    pub fn choose(&self, suggested: &Path) -> io::Result<Option<PathBuf>> {
        use std::{
            ffi::OsString,
            os::windows::ffi::{OsStrExt, OsStringExt},
        };
        use windows_native::*;

        let mut filename = vec![0u16; 32_768];
        let name: Vec<u16> = suggested
            .file_name()
            .unwrap_or_default()
            .encode_wide()
            .collect();
        if name.len() >= filename.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Filename is too long",
            ));
        }
        filename[..name.len()].copy_from_slice(&name);
        // canonicalize() may return a verbatim Windows path; the shell dialog uses normal paths.
        let directory = suggested.parent().unwrap_or(Path::new(""));
        let directory_text = directory.to_string_lossy();
        let directory_text = directory_text
            .strip_prefix(r"\\?\UNC\")
            .map(|path| format!(r"\\{path}"))
            .unwrap_or_else(|| {
                directory_text
                    .strip_prefix(r"\\?\")
                    .unwrap_or(&directory_text)
                    .to_string()
            });
        let directory: Vec<u16> = directory_text.encode_utf16().chain(Some(0)).collect();
        let title: Vec<u16> = "THK-Chat — Lưu file"
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let filter: Vec<u16> = "All files (*.*)\0*.*\0\0".encode_utf16().collect();
        let extension: Vec<u16> = suggested
            .extension()
            .unwrap_or_default()
            .encode_wide()
            .chain(Some(0))
            .collect();
        let mut dialog = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: self.owner as _,
            lpstrFilter: filter.as_ptr(),
            nFilterIndex: 1,
            lpstrFile: filename.as_mut_ptr(),
            nMaxFile: filename.len() as u32,
            lpstrInitialDir: directory.as_ptr(),
            lpstrTitle: title.as_ptr(),
            lpstrDefExt: extension.as_ptr(),
            Flags: OFN_EXPLORER
                | OFN_NOCHANGEDIR
                | OFN_PATHMUSTEXIST
                | OFN_OVERWRITEPROMPT
                | OFN_HIDEREADONLY,
            ..Default::default()
        };
        if unsafe { GetSaveFileNameW(&mut dialog) } != 0 {
            let length = filename
                .iter()
                .position(|ch| *ch == 0)
                .unwrap_or(filename.len());
            Ok(Some(PathBuf::from(OsString::from_wide(
                &filename[..length],
            ))))
        } else {
            let error = unsafe { CommDlgExtendedError() };
            if error == 0 {
                Ok(None)
            } else {
                Err(io::Error::other(format!(
                    "Cannot open Save As dialog ({error:#x})"
                )))
            }
        }
    }

    /// On macOS and Linux, delegate to `rfd::FileDialog` which automatically dispatches
    /// `NSSavePanel` onto the AppKit main thread (`dispatch2::run_on_main`) so calls from
    /// Tokio `spawn_blocking` tasks never trigger `NSInternalInconsistencyException`.
    #[cfg(not(windows))]
    pub fn choose(&self, suggested: &Path) -> io::Result<Option<PathBuf>> {
        let mut dialog = rfd::FileDialog::new()
            .set_title("THK-Chat — Lưu file")
            .set_can_create_directories(true);
        if let Some(parent) = suggested.parent().filter(|p| !p.as_os_str().is_empty()) {
            dialog = dialog.set_directory(parent);
        }
        if let Some(name) = suggested.file_name().and_then(|n| n.to_str()) {
            dialog = dialog.set_file_name(name);
        }
        Ok(dialog.save_file())
    }

    /// Open a native Save As dialog with a specific extension filter (e.g. JSON export).
    pub fn choose_with_filter(
        &self,
        suggested: &Path,
        filter_name: &str,
        extensions: &[&str],
    ) -> io::Result<Option<PathBuf>> {
        let mut dialog = rfd::FileDialog::new()
            .set_title("THK-Chat — Lưu file")
            .set_can_create_directories(true);
        if !extensions.is_empty() {
            dialog = dialog.add_filter(filter_name, extensions);
        }
        if let Some(parent) = suggested.parent().filter(|p| !p.as_os_str().is_empty()) {
            dialog = dialog.set_directory(parent);
        }
        if let Some(name) = suggested.file_name().and_then(|n| n.to_str()) {
            dialog = dialog.set_file_name(name);
        }
        Ok(dialog.save_file())
    }
}

/// Open a cross-platform native single-file Open dialog (e.g. Import Folder Tree JSON).
pub fn pick_open_file(title: &str, filters: &[(&str, &[&str])]) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new().set_title(title);
    for (name, exts) in filters {
        dialog = dialog.add_filter(*name, exts);
    }
    dialog.pick_file()
}

/// Open a cross-platform native multi-file Open dialog (e.g. Attach files in Composer).
pub fn pick_open_files(title: &str, filters: &[(&str, &[&str])]) -> Vec<PathBuf> {
    let mut dialog = rfd::FileDialog::new().set_title(title);
    for (name, exts) in filters {
        dialog = dialog.add_filter(*name, exts);
    }
    dialog.pick_files().unwrap_or_default()
}

// OPENFILENAMEW ABI from the Windows SDK. Link the existing system import
// library so GNU builds do not need an additional resource/assembler tool.
#[cfg(windows)]
#[allow(non_snake_case)]
mod windows_native {
    use std::ffi::c_void;
    #[cfg_attr(target_arch = "x86", repr(C, packed(1)))]
    #[cfg_attr(not(target_arch = "x86"), repr(C))]
    pub struct OPENFILENAMEW {
        pub lStructSize: u32,
        pub hwndOwner: *mut c_void,
        pub hInstance: *mut c_void,
        pub lpstrFilter: *const u16,
        pub lpstrCustomFilter: *mut u16,
        pub nMaxCustFilter: u32,
        pub nFilterIndex: u32,
        pub lpstrFile: *mut u16,
        pub nMaxFile: u32,
        pub lpstrFileTitle: *mut u16,
        pub nMaxFileTitle: u32,
        pub lpstrInitialDir: *const u16,
        pub lpstrTitle: *const u16,
        pub Flags: u32,
        pub nFileOffset: u16,
        pub nFileExtension: u16,
        pub lpstrDefExt: *const u16,
        pub lCustData: isize,
        pub lpfnHook: Option<unsafe extern "system" fn(*mut c_void, u32, usize, isize) -> usize>,
        pub lpTemplateName: *const u16,
        pub pvReserved: *mut c_void,
        pub dwReserved: u32,
        pub FlagsEx: u32,
    }
    impl Default for OPENFILENAMEW {
        fn default() -> Self {
            unsafe { std::mem::zeroed() }
        }
    }
    pub const OFN_EXPLORER: u32 = 0x0008_0000;
    pub const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
    pub const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    pub const OFN_OVERWRITEPROMPT: u32 = 0x0000_0002;
    pub const OFN_HIDEREADONLY: u32 = 0x0000_0004;
    #[link(name = "comdlg32")]
    extern "system" {
        pub fn GetSaveFileNameW(dialog: *mut OPENFILENAMEW) -> i32;
        pub fn CommDlgExtendedError() -> u32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructs_from_hwnd_and_unowned() {
        let _unowned = SaveDialog::unowned();
        let _default = SaveDialog::default();
        let _owned = SaveDialog::from_hwnd(12345);
    }
}

//! Platform-specific file and Explorer actions.

use std::path::Path;

/// Opens a file with its Windows-associated application.
#[cfg(windows)]
pub fn open_file(path: &Path) -> Result<(), String> {
    use std::iter;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    const OPEN: [u16; 5] = ['o' as u16, 'p' as u16, 'e' as u16, 'n' as u16, 0];
    let wide_path: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(iter::once(0))
        .collect();

    // SAFETY: `OPEN` and `wide_path` are valid, null-terminated UTF-16 buffers that
    // remain alive for the duration of the call. Null handles and optional arguments
    // are explicitly supported by ShellExecuteW.
    let result = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            OPEN.as_ptr(),
            wide_path.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    let result_code = result as isize;
    if result_code > 32 {
        Ok(())
    } else {
        Err(format!(
            "Windows could not open {} (ShellExecuteW code {result_code})",
            path.display()
        ))
    }
}

/// Reveals a file and selects it in Windows Explorer using the Shell API.
///
/// Using `SHOpenFolderAndSelectItems` avoids `explorer.exe /select,` argument
/// parsing quirks on paths containing commas, spaces, or special characters.
#[cfg(windows)]
pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    use std::iter;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use windows_sys::Win32::Foundation::S_OK;
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: `self.0` is true only when `CoInitializeEx` returned a
                // success HRESULT on this thread, requiring a balanced uninit call.
                unsafe { CoUninitialize() };
            }
        }
    }

    let wide_path: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(iter::once(0))
        .collect();

    // SAFETY: `CoInitializeEx` accepts a null reserved pointer and valid COINIT flags.
    let com_hr = unsafe { CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    let _com_guard = ComGuard(com_hr >= 0);

    // SAFETY: `wide_path` is a valid, null-terminated UTF-16 string.
    let pidl = unsafe { ILCreateFromPathW(wide_path.as_ptr()) };
    if pidl.is_null() {
        return Err(format!(
            "Could not locate {} in Windows Explorer (path may no longer exist).",
            path.display()
        ));
    }

    // SAFETY: `pidl` is a non-null ITEMIDLIST allocated by `ILCreateFromPathW`.
    // Passing `cidl = 0` and `apidl = null` instructs Shell to open the parent
    // folder and select the item referenced by `pidl`.
    let result_hr = unsafe { SHOpenFolderAndSelectItems(pidl, 0, ptr::null(), 0) };

    // SAFETY: `pidl` was returned by `ILCreateFromPathW` and is freed exactly once.
    unsafe { ILFree(pidl) };

    if result_hr == S_OK || result_hr >= 0 {
        Ok(())
    } else {
        Err(format!(
            "Windows Explorer could not reveal {} (HRESULT 0x{:08X})",
            path.display(),
            result_hr as u32
        ))
    }
}

/// Reports that opening files is unavailable on non-Windows builds.
#[cfg(not(windows))]
pub fn open_file(path: &Path) -> Result<(), String> {
    Err(format!(
        "Opening {} is only supported on Windows",
        path.display()
    ))
}

/// Reports that Explorer integration is unavailable on non-Windows builds.
#[cfg(not(windows))]
pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    Err(format!(
        "Revealing {} is only supported on Windows",
        path.display()
    ))
}

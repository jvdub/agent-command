use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
use windows_sys::Win32::Storage::Packaging::Appx::{
    GetPackagePathByFullName, GetPackagesByPackageFamily,
};

/// Query packages registered for the current user, independently of the shell's PATH.
pub(crate) fn installed_codex() -> Option<PathBuf> {
    let family: Vec<u16> = "OpenAI.Codex_2p2nqsd0c76g0"
        .encode_utf16()
        .chain([0])
        .collect();
    let mut count = 0;
    let mut length = 0;
    // The first call requests the required buffer sizes; the second fills both buffers.
    let status = unsafe {
        GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            null_mut(),
            &mut length,
            null_mut(),
        )
    };
    if status != ERROR_INSUFFICIENT_BUFFER || count == 0 || length == 0 {
        return None;
    }
    let mut names = vec![null_mut(); count as usize];
    let mut buffer = vec![0u16; length as usize];
    let status = unsafe {
        GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            names.as_mut_ptr(),
            &mut length,
            buffer.as_mut_ptr(),
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    // Each name points into the live buffer above. Only use registered, existing executables.
    names.into_iter().take(count as usize).find_map(|name| {
        if name.is_null() {
            return None;
        }
        let mut path_length = 0;
        if unsafe { GetPackagePathByFullName(name, &mut path_length, null_mut()) }
            != ERROR_INSUFFICIENT_BUFFER
            || path_length == 0
        {
            return None;
        }
        let mut path = vec![0u16; path_length as usize];
        if unsafe { GetPackagePathByFullName(name, &mut path_length, path.as_mut_ptr()) }
            != ERROR_SUCCESS
        {
            return None;
        }
        let end = path.iter().position(|&unit| unit == 0)?;
        let executable =
            PathBuf::from(OsString::from_wide(&path[..end])).join("app/resources/codex.exe");
        (executable.is_absolute() && executable.is_file()).then_some(executable)
    })
}

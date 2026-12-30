//! Where Windows looks for the libraries the app asks for while it runs. The ones it starts with
//! are settled by build.rs.
#![allow(unsafe_code, reason = "the system's own functions have no safe way in")]

/// Windows' own folder, and those that a library of Windows adds itself.
const SYSTEM32_AND_ADDED: u32 = 0x800 | 0x400;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetDefaultDllDirectories(folders: u32) -> i32;
}

/// A library named without its folder comes from Windows, not from the folder the app stands in,
/// which may be one that anything is downloaded to.
pub(crate) fn only_of_windows() {
    // SAFETY: it takes a number and changes only the search order of this process.
    let _ = unsafe { SetDefaultDllDirectories(SYSTEM32_AND_ADDED) };
}

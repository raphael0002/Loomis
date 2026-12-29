//! Who Windows says a notification is from. It knows only programs that were made known to it, by
//! an installer or by themselves; for any other it would name a stranger, or show nothing.
#![allow(
    unsafe_code,
    reason = "nothing Loomis builds on writes to the registry"
)]
use std::{ffi::c_void, fs, io, path::Path, sync::OnceLock};

/// An installed Loomis, as the installer names it too (`installer/loomis.iss`).
const INSTALLED: &str = "Loomis.Desktop";
/// One that is only a file. It leaves the installed one's name and icon alone.
const PORTABLE: &str = "Loomis.Portable";
const ICON: &[u8] = include_bytes!("../assets/app.ico");
/// `HKEY_CURRENT_USER`, a number that stands for an open key.
const CURRENT_USER: usize = 0x8000_0001;
/// `REG_SZ`: a text.
const TEXT: u32 = 1;

static KNOWN: OnceLock<&str> = OnceLock::new();

#[link(name = "advapi32")]
unsafe extern "system" {
    /// Makes the key too when it is not there.
    fn RegSetKeyValueW(
        key: *mut c_void,
        below: *const u16,
        name: *const u16,
        kind: u32,
        data: *const c_void,
        bytes: u32,
    ) -> u32;
}

/// Makes Loomis known by its name and icon. The installer did so for an installed copy; one that
/// is only a file does it here, keeping the icon in `data`, the folder of all profiles.
pub(crate) fn introduce(data: &Path) {
    let known = || -> io::Result<&str> {
        let exe = std::env::current_exe()?;
        if exe.with_file_name("unins000.exe").exists() {
            return Ok(INSTALLED);
        }
        let icon = data.join("notification.ico");
        if fs::read(&icon).ok().as_deref() != Some(ICON) {
            fs::write(&icon, ICON)?;
        }
        write("DisplayName", "Loomis")?;
        write("IconUri", &icon.to_string_lossy())?;
        Ok(PORTABLE)
    };
    // Without it Loomis still runs, and shows what it has to say within its window.
    if let Ok(id) = known() {
        let _ = KNOWN.set(id);
    }
}

/// What to send a notification as; `None` while Windows would not say that it is from Loomis.
pub(crate) fn id() -> Option<&'static str> {
    KNOWN.get().copied()
}

fn write(name: &str, value: &str) -> io::Result<()> {
    let below = wide(&format!("Software\\Classes\\AppUserModelId\\{PORTABLE}"));
    let (name, value) = (wide(name), wide(value));
    let bytes = u32::try_from(size_of_val(value.as_slice())).map_err(io::Error::other)?;
    // SAFETY: the texts end with a zero and live through the call, and `bytes` is the length of
    // `value` with its zero.
    let error = unsafe {
        RegSetKeyValueW(
            std::ptr::without_provenance_mut(CURRENT_USER),
            below.as_ptr(),
            name.as_ptr(),
            TEXT,
            value.as_ptr().cast(),
            bytes,
        )
    };
    if error == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(error.cast_signed()))
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

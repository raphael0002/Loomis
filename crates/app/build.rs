//! On a Mac: asks the linker for all of the Objective-C code in the sound library. Calls need it, and
//! what the library's own build script asks for does not reach the app.
//!
//! On Windows: puts `assets/app.ico` into the executable as icon resource 1, which GPUI uses
//! for the window and taskbar and Explorer shows for the file. The `.res` file is written here
//! directly (its format is fixed since Win32), so no resource compiler is needed. The app's own
//! folder is also left out of where its libraries are looked for.
use std::{env, error::Error, fs, path::PathBuf};

/// The icon file, its group icon id, and the first image id.
const ICON: (&str, u16, u16) = ("assets/app.ico", 1, 1);
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const LANG_EN_US: u16 = 0x0409;
const MOVEABLE_PURE_DISCARDABLE: u16 = 0x1030;

fn main() -> Result<(), Box<dyn Error>> {
    let system = env::var("CARGO_CFG_TARGET_OS")?;
    if system == "macos" {
        println!("cargo:rustc-link-arg-bins=-ObjC");
    }
    let msvc = env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|target| target == "msvc");
    if !(system == "windows" && msvc) {
        return Ok(());
    }
    let (path, group, first) = ICON;
    println!("cargo:rerun-if-changed={path}");
    let res = icon_resources(&fs::read(path)?, path, group, first)?;
    let out = PathBuf::from(env::var("OUT_DIR")?).join("app.res");
    fs::write(&out, res)?;
    println!("cargo:rustc-link-arg-bins={}", out.display());
    // The libraries the app starts with come from the folder of Windows only (the loader's
    // LOAD_LIBRARY_SEARCH_SYSTEM32), not from the one a person started the app in.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    Ok(())
}

/// One `RT_ICON` per image in the `.ico`, then the `RT_GROUP_ICON` `group_id` that lists them;
/// image ids start at `first`.
fn icon_resources(
    ico: &[u8],
    name: &str,
    group_id: u16,
    first: u16,
) -> Result<Vec<u8>, Box<dyn Error>> {
    let field = |at: usize, len: usize| {
        ico.get(at..at + len)
            .ok_or_else(|| format!("{name} is cut short at byte {at}"))
    };
    let u16_at = |at: usize| -> Result<u16, Box<dyn Error>> {
        Ok(u16::from_le_bytes(field(at, 2)?.try_into()?))
    };
    let u32_at = |at: usize| -> Result<u32, Box<dyn Error>> {
        Ok(u32::from_le_bytes(field(at, 4)?.try_into()?))
    };
    if u16_at(0)? != 0 || u16_at(2)? != 1 {
        return Err(format!("{name} is not an icon file").into());
    }
    let count = u16_at(4)?;
    // A .res file opens with an empty entry (size 0, header 32, type 0, name 0) that marks it
    // as the 32-bit format.
    let mut res = vec![0; 32];
    res[4] = 32;
    res[8..10].copy_from_slice(&[0xFF, 0xFF]);
    res[12..14].copy_from_slice(&[0xFF, 0xFF]);
    let mut group = Vec::with_capacity(6 + 14 * usize::from(count));
    group.extend_from_slice(&[0, 0, 1, 0]);
    group.extend_from_slice(&count.to_le_bytes());
    for index in 0..count {
        let entry = 6 + 16 * usize::from(index);
        let size = u32_at(entry + 8)?;
        let offset = usize::try_from(u32_at(entry + 12)?)?;
        let image = field(offset, usize::try_from(size)?)?;
        let id = first + index;
        append(&mut res, RT_ICON, id, image)?;
        // Width, height, colours, reserved; planes (at least 1), bit count; size; resource id.
        group.extend_from_slice(field(entry, 4)?);
        group.extend_from_slice(&u16_at(entry + 4)?.max(1).to_le_bytes());
        group.extend_from_slice(field(entry + 6, 2)?);
        group.extend_from_slice(&size.to_le_bytes());
        group.extend_from_slice(&id.to_le_bytes());
    }
    append(&mut res, RT_GROUP_ICON, group_id, &group)?;
    Ok(res)
}

/// Appends one resource: a 32-byte header with a numeric type and name, then the data, padded
/// to a 4-byte boundary as the format requires.
fn append(res: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) -> Result<(), Box<dyn Error>> {
    res.extend_from_slice(&u32::try_from(data.len())?.to_le_bytes());
    res.extend_from_slice(&32_u32.to_le_bytes());
    res.extend_from_slice(&[0xFF, 0xFF]);
    res.extend_from_slice(&kind.to_le_bytes());
    res.extend_from_slice(&[0xFF, 0xFF]);
    res.extend_from_slice(&id.to_le_bytes());
    res.extend_from_slice(&0_u32.to_le_bytes());
    res.extend_from_slice(&MOVEABLE_PURE_DISCARDABLE.to_le_bytes());
    res.extend_from_slice(&LANG_EN_US.to_le_bytes());
    res.extend_from_slice(&0_u32.to_le_bytes());
    res.extend_from_slice(&0_u32.to_le_bytes());
    res.extend_from_slice(data);
    res.resize(res.len().next_multiple_of(4), 0);
    Ok(())
}

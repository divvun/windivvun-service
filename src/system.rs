//! What Windows knows of its folders and languages.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use windows::Win32::Globalization::ResolveLocaleName;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_ProgramData, FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};
use windows::core::{GUID, HSTRING};

use crate::places::Places;

/// `LOCALE_NAME_MAX_LENGTH`, which counts the NUL.
const LOCALE_NAME_LENGTH: usize = 85;

pub fn places() -> Places {
    Places::new(
        &program_data(),
        &program_files(),
        local_app_data().as_deref(),
    )
}

pub fn program_files() -> PathBuf {
    known_folder(&FOLDERID_ProgramFiles, "ProgramFiles", r"C:\Program Files")
}

fn program_data() -> PathBuf {
    known_folder(&FOLDERID_ProgramData, "ProgramData", r"C:\ProgramData")
}

/// The folder Windows says `id` is, or the one `variable` names if it does
/// not say.
fn known_folder(id: &GUID, variable: &str, default: &str) -> PathBuf {
    let folder = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }
        .ok()
        .map(|path| unsafe {
            let folder = PathBuf::from(OsString::from_wide(path.as_wide()));
            CoTaskMemFree(Some(path.as_ptr().cast()));
            folder
        });
    folder
        .or_else(|| std::env::var_os(variable).map(PathBuf::from))
        .unwrap_or_else(|| default.into())
}

/// The signed-in user's local application data. In a sandboxed process
/// Windows gives a folder of the sandbox's own for it, so it is found beside
/// the roaming one, which is still the user's.
fn local_app_data() -> Option<PathBuf> {
    let roaming = std::env::var_os("APPDATA")?;
    Some(Path::new(&roaming).parent()?.join("Local"))
}

/// The locale Windows knows `tag` by, `se-NO` for `se`, or `None` if it knows
/// none.
pub fn resolve_locale(tag: &str) -> Option<String> {
    let mut name = [0; LOCALE_NAME_LENGTH];
    let length = unsafe { ResolveLocaleName(&HSTRING::from(tag), Some(&mut name)) };
    // The length counts the NUL, so an empty name is 1 long.
    let length = usize::try_from(length).ok()?.checked_sub(1)?;
    let name = String::from_utf16(name.get(..length)?).ok()?;
    (!name.is_empty()).then_some(name)
}

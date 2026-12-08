use std::path::{Path, PathBuf};

use ttf_parser::{Face, name_id};

/// Every file `FontNest` writes into the user font directory starts with this. It is the first
/// thing checked before anything is deleted, so a font the user installed themselves is never
/// mistaken for one of ours.
/// The prefix every file `FontNest` installs carries, followed by the first characters of the
/// digest of the bytes it was installed from. The ownership proof reads that digest back out of
/// the name, so this is part of the evidence rather than decoration.
pub const MANAGED_FILE_PREFIX: &str = "FontNest-";

/// Where Windows records the fonts registered for the signed-in account only.
#[cfg(windows)]
const USER_FONTS_REGISTRY_KEY: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Fonts";

/// The folder `FontNest` installs into on Linux, inside the per-user font folder.
#[cfg(target_os = "linux")]
const LINUX_MANAGED_FOLDER: &str = "FontNest";

/// How long a refresh of the fontconfig cache waits before it runs. See [`refresh_font_cache`].
#[cfg(target_os = "linux")]
const FONT_CACHE_REFRESH_DELAY: std::time::Duration = std::time::Duration::from_millis(750);

/// Whether a refresh of the fontconfig cache is waiting to run.
#[cfg(target_os = "linux")]
static FONT_CACHE_REFRESH_WAITING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[derive(Debug, Clone)]
pub struct ValidatedFontMetadata {
    pub family_name: String,
    pub full_name: String,
}

#[derive(Debug, Clone)]
pub struct PlatformInstallation {
    pub installed_path: PathBuf,
    pub registry_value_name: String,
    pub display_name: String,
}

#[derive(Debug, thiserror::Error)]
pub enum FontPlatformError {
    #[error("the font file is not a supported desktop font")]
    InvalidFont,
    #[error("the font contains invalid naming metadata")]
    InvalidMetadata,
    #[error("the current-user font directory is unavailable")]
    UserFontDirectoryUnavailable,
    #[error("the target font file already exists outside the FontNest ledger")]
    TargetConflict,
    // Only Windows has a registry to hold another file's name, or a loader to turn a font down.
    // The variants stay everywhere because what handles them is shared, and so is the stand-in
    // computer the tests run on.
    #[cfg_attr(not(windows), allow(dead_code))]
    #[error("the Windows font registry already contains a different file for this font")]
    RegistryConflict,
    #[cfg_attr(not(windows), allow(dead_code))]
    #[error("the operating system rejected the font registration")]
    RegistrationFailed,
    #[cfg(not(any(windows, target_os = "linux")))]
    #[error("font installation is supported on Windows and Linux only")]
    UnsupportedPlatform,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub fn validate_font(bytes: &[u8]) -> Result<ValidatedFontMetadata, FontPlatformError> {
    let face = Face::parse(bytes, 0).map_err(|_| FontPlatformError::InvalidFont)?;
    if face.number_of_glyphs() == 0 {
        return Err(FontPlatformError::InvalidFont);
    }

    let family_name = unicode_name(&face, name_id::TYPOGRAPHIC_FAMILY)
        .or_else(|| unicode_name(&face, name_id::FAMILY))
        .ok_or(FontPlatformError::InvalidMetadata)?;
    let full_name = unicode_name(&face, name_id::FULL_NAME).unwrap_or_else(|| family_name.clone());
    let post_script_name =
        unicode_name(&face, name_id::POST_SCRIPT_NAME).ok_or(FontPlatformError::InvalidMetadata)?;

    if [
        family_name.as_str(),
        full_name.as_str(),
        post_script_name.as_str(),
    ]
    .iter()
    .any(|value| value.trim().is_empty() || value.chars().count() > 255)
    {
        return Err(FontPlatformError::InvalidMetadata);
    }

    Ok(ValidatedFontMetadata {
        family_name,
        full_name,
    })
}

/// How much of the request the file manager could honour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevealOutcome {
    /// The file manager opened with the font file itself highlighted.
    Selected,
    /// Only the containing folder could be opened. See [`reveal_in_file_manager`].
    FolderOnly,
}

/// Opens the platform file manager with `path` selected.
///
/// The path always originates from the catalogue scan, never from the web view, so no
/// caller-supplied string reaches a shell. Every argument is passed as a separate process
/// argument rather than through a shell command line.
///
/// Selecting the file is not always possible. Windows presents `C:\Windows\Fonts` as the
/// Fonts control panel rather than a directory, and the files inside it are not addressable
/// as shell items at all, so system fonts fall back to opening the folder.
pub fn reveal_in_file_manager(path: &Path) -> Result<RevealOutcome, FontPlatformError> {
    if !path.is_file() {
        return Err(FontPlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "the font file is no longer on disk",
        )));
    }

    #[cfg(windows)]
    {
        reveal_on_windows(path)
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("-R")
            .arg(path)
            .spawn()
            .map(|_| RevealOutcome::Selected)
            .map_err(FontPlatformError::Io)
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        open_containing_folder(path).map(|()| RevealOutcome::FolderOnly)
    }
}

/// Reveals `path` through the shell rather than through `explorer.exe /select,`.
///
/// `explorer.exe` parses its own command line and mangles `/select,` arguments containing
/// spaces or commas; worse, when the argument names something the shell cannot resolve it
/// silently opens the user's default folder instead of reporting an error. Going through
/// `SHOpenFolderAndSelectItems` avoids both problems and lets an unresolvable item be
/// detected up front, which is what the system font directory produces.
#[cfg(windows)]
#[allow(unsafe_code)]
fn reveal_on_windows(path: &Path) -> Result<RevealOutcome, FontPlatformError> {
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};

    let wide = wide_path(path);

    // windows-sys types the COINIT constants as i32 but the parameter as u32. The constant
    // is a small positive flag, so widening it loses nothing.
    #[allow(clippy::cast_sign_loss)]
    let apartment_threaded = COINIT_APARTMENTTHREADED as u32;

    // The shell APIs below need an initialized apartment on the calling thread, and without
    // one ILCreateFromPathW skips the namespace lookup entirely and returns a PIDL for paths
    // that have no shell item. This runs on a dedicated blocking worker, so the apartment is
    // ours to manage.
    // SAFETY: CoUninitialize below is paired with a successful CoInitializeEx only.
    let initialized = unsafe { CoInitializeEx(std::ptr::null(), apartment_threaded) } >= 0;

    // SAFETY: `wide` is a live, null-terminated UTF-16 buffer. ILCreateFromPathW returns
    // either null or a PIDL owned by the caller, which is freed on every path below before
    // the buffer goes out of scope.
    let item = unsafe { ILCreateFromPathW(wide.as_ptr()) };

    let outcome = if item.is_null() {
        // The path is inside a shell namespace folder that does not expose its files, so
        // no item PIDL exists to select. The folder itself still resolves.
        open_containing_folder(path).map(|()| RevealOutcome::FolderOnly)
    } else {
        // SAFETY: `item` is a valid PIDL. Passing it as the folder with a count of zero is
        // the documented way to ask the shell to open its parent and select it.
        let result = unsafe { SHOpenFolderAndSelectItems(item, 0, std::ptr::null(), 0) };
        // SAFETY: `item` came from ILCreateFromPathW and is freed exactly once.
        unsafe { ILFree(item) };

        if result >= 0 {
            Ok(RevealOutcome::Selected)
        } else {
            open_containing_folder(path).map(|()| RevealOutcome::FolderOnly)
        }
    };

    if initialized {
        // SAFETY: Balances the CoInitializeEx above on the same thread.
        unsafe { CoUninitialize() };
    }

    outcome
}

/// Opens the directory holding `path`, without selecting anything inside it.
fn open_containing_folder(path: &Path) -> Result<(), FontPlatformError> {
    let directory = path.parent().unwrap_or(path);

    #[cfg(windows)]
    let mut command = std::process::Command::new("explorer.exe");
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");

    // explorer.exe exits with a non-zero status even when the window opens, so the status
    // is deliberately not checked; only a failure to spawn is an error.
    command
        .arg(directory)
        .spawn()
        .map(|_| ())
        .map_err(FontPlatformError::Io)
}

fn unicode_name(face: &Face<'_>, name_id: u16) -> Option<String> {
    face.names()
        .into_iter()
        .filter(|name| name.name_id == name_id && name.is_unicode())
        .find_map(|name| name.to_string())
        .map(|name| name.trim().to_owned())
}

/// The font formats `FontNest` installs, and the word the operating system uses for each one in
/// the registry.
///
/// Both belong together: a registration whose value name does not carry the word Windows expects
/// for that format leaves a font registered but not usable. Deriving the name anywhere else would
/// be a second copy of this table, and a copy that drifted would make an installed font
/// unprovable, so everything goes through [`InstallableFormat`].
const INSTALLABLE_FORMATS: &[(&str, &str)] = &[("ttf", "TrueType"), ("otf", "OpenType")];

/// A font format this platform can install, recognized from a file name.
///
/// Holding it as a value rather than a string is what makes the registry name underivable for a
/// format nothing recognized: there is no way to ask for one without having been given a format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstallableFormat {
    extension: &'static str,
    registry_label: &'static str,
}

impl InstallableFormat {
    /// The format `file_name` names, or `None` when it is not one `FontNest` installs.
    ///
    /// Font collections are deliberately absent. A `.ttc` holds several faces that Windows
    /// registers together under names taken from inside the file, which is a different operation
    /// from installing one face, and `FontNest` previews them rather than pretending otherwise.
    #[must_use]
    pub fn of_file_name(file_name: &str) -> Option<Self> {
        let lowered = file_name.to_ascii_lowercase();
        INSTALLABLE_FORMATS
            .iter()
            .find(|(extension, _)| lowered.ends_with(&format!(".{extension}")))
            .map(|(extension, registry_label)| Self {
                extension,
                registry_label,
            })
    }

    #[must_use]
    pub const fn extension(self) -> &'static str {
        self.extension
    }

    /// What the operating system calls this font once it is registered.
    #[must_use]
    pub fn registry_value_name(self, full_name: &str) -> String {
        format!("{full_name} ({})", self.registry_label)
    }
}

/// The one file name a provider artifact may be installed under.
///
/// Install writes it and uninstall derives it again from the bundled manifest, so the name on the
/// disk is checked against the provider's own record rather than against anything the ledger
/// stored. The first twelve characters of the artifact hash are part of the name, which is what
/// ties a file to the bytes it is supposed to hold.
///
/// # Errors
///
/// Returns [`FontPlatformError::InvalidFont`] when the file is not a format this platform
/// installs, and [`FontPlatformError::InvalidMetadata`] when the name has nothing safe left in it
/// or the hash is not a full hexadecimal digest.
pub fn managed_file_name(
    original_file_name: &str,
    source_hash: &str,
) -> Result<String, FontPlatformError> {
    let file_name = Path::new(original_file_name)
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(FontPlatformError::InvalidMetadata)?;
    let format =
        InstallableFormat::of_file_name(file_name).ok_or(FontPlatformError::InvalidFont)?;
    let stem = file_name
        .get(..file_name.len() - (format.extension().len() + 1))
        .ok_or(FontPlatformError::InvalidFont)?;
    let safe_stem = stem
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.') {
                character
            } else {
                '_'
            }
        })
        .collect::<String>();
    if safe_stem.is_empty()
        || source_hash.len() != 40
        || !source_hash.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(FontPlatformError::InvalidMetadata);
    }
    Ok(format!(
        "{MANAGED_FILE_PREFIX}{}-{safe_stem}.{}",
        &source_hash[..12],
        format.extension()
    ))
}

/// Where per-user fonts live for the signed-in account.
///
/// This is the one directory `FontNest` installs into and removes from, so it comes from the shell
/// (the account's local application data folder) and never from `LOCALAPPDATA`: an environment
/// variable is whatever the process that started `FontNest` said it was. Windows has no known
/// folder for per-user fonts itself; they live at a fixed place under that one.
///
/// # Errors
///
/// Returns [`FontPlatformError::UserFontDirectoryUnavailable`] when the shell cannot name the
/// account's local application data folder.
#[cfg(windows)]
pub fn user_font_directory() -> Result<PathBuf, FontPlatformError> {
    let local_app_data = known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_LocalAppData)
        .ok_or(FontPlatformError::UserFontDirectoryUnavailable)?;
    Ok(local_app_data
        .join("Microsoft")
        .join("Windows")
        .join("Fonts"))
}

/// The machine's own font directory, which nothing may import from, as the shell names it.
///
/// Read from the shell for the same reason as [`user_font_directory`]: `SystemRoot` is only an
/// environment variable, and a protected directory decided by one is decided by whoever set it.
#[cfg(windows)]
#[must_use]
pub fn system_font_directory() -> Option<PathBuf> {
    known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Fonts)
}

/// A folder Windows names for the signed-in account, asked of the shell rather than the
/// environment. `None` when the shell has no path for it.
#[cfg(windows)]
#[allow(unsafe_code)] // Known folders are only reachable through this Win32 call.
fn known_folder(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};

    // windows-sys types the flag constants as i32 and the parameter as u32. The default flags
    // are zero, so the conversion loses nothing.
    #[allow(clippy::cast_sign_loss)]
    let flags = KF_FLAG_DEFAULT as u32;
    let mut raw: windows_sys::core::PWSTR = std::ptr::null_mut();
    // SAFETY: `id` is a live GUID for the whole call, a null token asks for the current user, and
    // `raw` is a valid place for the shell to write the pointer it allocates.
    let result = unsafe { SHGetKnownFolderPath(id, flags, std::ptr::null_mut(), &raw mut raw) };

    let path = if result >= 0 && !raw.is_null() {
        let mut length = 0;
        // SAFETY: on success `raw` is a null-terminated UTF-16 string the shell allocated, so every
        // unit up to and including the terminator is readable.
        while unsafe { *raw.add(length) } != 0 {
            length += 1;
        }
        // SAFETY: the `length` units before the terminator were just read one by one, and nothing
        // frees or writes `raw` until after this slice is copied into an owned string.
        let wide = unsafe { std::slice::from_raw_parts(raw, length) };
        Some(PathBuf::from(std::ffi::OsString::from_wide(wide)))
    } else {
        None
    };

    // SAFETY: the shell allocates the string with CoTaskMemAlloc and leaves freeing it to the
    // caller even when the call fails. CoTaskMemFree accepts null, and `raw` is freed once.
    unsafe { CoTaskMemFree(raw.cast()) };
    // A folder the shell names by a relative path is not one to install into or trust.
    path.filter(|path| path.is_absolute())
}

/// Where `FontNest` keeps the fonts it installs for the signed-in account on Linux: a folder of
/// its own inside the per-user font folder fontconfig reads.
///
/// Linux has no shell to ask. The per-user font folder is `fonts` under the XDG data directory,
/// and that directory is whatever `XDG_DATA_HOME` and `HOME` say it is. fontconfig works it out
/// from the same two variables, so a font written anywhere else would be one no program looks
/// for. What stands in for the shell's answer is the check every session makes before it may
/// change fonts (`managed_storage::verify_managed_folders`): the folder has to resolve somewhere
/// that is a per-user font folder by its own path, whatever the environment called it.
///
/// A folder of its own keeps what `FontNest` installed apart from the fonts the person or another
/// program put beside it. fontconfig reads the folders inside a font folder, so programs find
/// these fonts the same way.
///
/// # Errors
///
/// Returns [`FontPlatformError::UserFontDirectoryUnavailable`] when neither variable names an
/// absolute path.
#[cfg(target_os = "linux")]
pub fn user_font_directory() -> Result<PathBuf, FontPlatformError> {
    linux_font_directory(
        std::env::var_os("XDG_DATA_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
    .ok_or(FontPlatformError::UserFontDirectoryUnavailable)
}

/// The folder [`user_font_directory`] names for these two variables, without reading either.
///
/// The XDG base directory specification gives the rule: `XDG_DATA_HOME` when it is set to an
/// absolute path, and `.local/share` under the home directory otherwise. A relative path is
/// ignored, as the specification says to, because it would mean a different folder from wherever
/// `FontNest` happened to be started.
#[cfg(target_os = "linux")]
fn linux_font_directory(
    xdg_data_home: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    let absolute = |value: Option<&std::ffi::OsStr>| {
        value
            .map(Path::new)
            .filter(|path| path.is_absolute())
            .map(Path::to_path_buf)
    };
    let data_home =
        absolute(xdg_data_home).or_else(|| Some(absolute(home)?.join(".local").join("share")))?;
    Some(data_home.join("fonts").join(LINUX_MANAGED_FOLDER))
}

/// Nothing installs fonts on a platform `FontNest` cannot manage, so it reports no managed
/// directory either rather than naming one nothing may write to.
///
/// # Errors
///
/// Always returns [`FontPlatformError::UnsupportedPlatform`].
#[cfg(not(any(windows, target_os = "linux")))]
pub fn user_font_directory() -> Result<PathBuf, FontPlatformError> {
    Err(FontPlatformError::UnsupportedPlatform)
}

/// The file the operating system currently maps a per-user font registration to, if any.
///
/// Uninstall asks this before it removes anything: a value that has come to name a different file
/// belongs to another font now, and taking it away would unregister that font instead.
#[cfg(windows)]
#[must_use]
pub fn registered_user_font_path(value_name: &str) -> Option<String> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE};

    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(USER_FONTS_REGISTRY_KEY, KEY_QUERY_VALUE)
        .ok()?
        .get_value::<String, _>(value_name)
        .ok()
}

/// No per-user font registry exists off Windows, so nothing is ever registered.
#[cfg(not(windows))]
#[must_use]
pub fn registered_user_font_path(_value_name: &str) -> Option<String> {
    None
}

/// Works out exactly where a font would be written and what it would be called in the registry,
/// without touching either.
///
/// Installation is journalled before it begins, and the journal can only be written from values
/// that are already known. Resolving them here, ahead of any change to the computer, is what lets
/// an interrupted install be undone from the record instead of from a guess.
///
/// # Errors
///
/// Returns [`FontPlatformError::InvalidMetadata`] or [`FontPlatformError::InvalidFont`] when the
/// artifact cannot produce a safe managed file name, and
/// [`FontPlatformError::UserFontDirectoryUnavailable`] when the user font directory is unknown.
#[cfg(any(windows, target_os = "linux"))]
pub fn plan_user_font_installation(
    original_file_name: &str,
    source_hash: &str,
    metadata: &ValidatedFontMetadata,
) -> Result<PlatformInstallation, FontPlatformError> {
    plan_installation_in(
        &user_font_directory()?,
        original_file_name,
        source_hash,
        metadata,
    )
}

/// The plan for one font written directly into `font_directory`.
///
/// Everything [`plan_user_font_installation`] decides except which directory that is, so a test
/// plans against a folder of its own with the names an installation would really use.
///
/// # Errors
///
/// Returns [`FontPlatformError::InvalidMetadata`] or [`FontPlatformError::InvalidFont`] when the
/// artifact cannot produce a safe managed file name.
pub fn plan_installation_in(
    font_directory: &Path,
    original_file_name: &str,
    source_hash: &str,
    metadata: &ValidatedFontMetadata,
) -> Result<PlatformInstallation, FontPlatformError> {
    let file_name = managed_file_name(original_file_name, source_hash)?;
    let format =
        InstallableFormat::of_file_name(&file_name).ok_or(FontPlatformError::InvalidFont)?;
    Ok(PlatformInstallation {
        installed_path: font_directory.join(&file_name),
        registry_value_name: format.registry_value_name(&metadata.full_name),
        display_name: metadata.full_name.clone(),
    })
}

/// Whether this path is one `FontNest` may delete while cleaning up after itself.
///
/// Recovery works from a journal that a crashed process wrote, so the path is checked again rather
/// than trusted: it must be named like a managed font, sit directly in the real user font
/// directory, and not be a symlink or junction that could redirect the delete somewhere else.
#[cfg(any(windows, target_os = "linux"))]
pub fn is_managed_installation_path(path: &Path) -> bool {
    user_font_directory().is_ok_and(|font_directory| is_managed_path_in(&font_directory, path))
}

/// Whether `path` is a managed font sitting directly in `font_directory`, and not a link to
/// somewhere else. [`is_managed_installation_path`] asks this about the real per-user font
/// directory.
#[must_use]
pub fn is_managed_path_in(font_directory: &Path, path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    if !is_managed_file_name(name) {
        return false;
    }
    // Never follow a reparse point to a delete: the target could be anywhere on the computer.
    if std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
        return false;
    }
    let Some(parent) = path.parent() else {
        return false;
    };
    match (
        std::fs::canonicalize(parent),
        std::fs::canonicalize(font_directory),
    ) {
        (Ok(parent), Ok(font_directory)) => parent == font_directory,
        // Without both real directories there is nothing safe to compare, and nothing to delete.
        _ => false,
    }
}

/// Nothing is managed on a platform that cannot install fonts, so nothing may be deleted either.
#[cfg(not(any(windows, target_os = "linux")))]
pub fn is_managed_installation_path(_path: &Path) -> bool {
    false
}

/// Whether a file name is one `FontNest` writes. It says nothing about where the file is, so it is
/// only ever half of a decision.
#[must_use]
pub fn is_managed_file_name(name: &str) -> bool {
    name.starts_with(MANAGED_FILE_PREFIX) && InstallableFormat::of_file_name(name).is_some()
}

/// Where an install writes a font before renaming it into place: beside it, hidden, and named
/// after the operation.
///
/// The name comes from two things the journal already holds, the installed path and the operation
/// ID, so recovery after a crash mid-write can work out exactly which file was left behind without
/// the journal ever naming it. The operation ID is digested because it contains characters Windows
/// does not allow in a file name. Returns `None` for a path with no file name to build on.
#[must_use]
pub fn staging_path(installed_path: &Path, operation_id: &str) -> Option<PathBuf> {
    use sha2::{Digest, Sha256};

    let name = installed_path.file_name()?.to_str()?;
    let tag = Sha256::digest(operation_id.as_bytes())
        .iter()
        .take(8)
        .fold(0_u64, |tag, byte| (tag << 8) | u64::from(*byte));
    Some(installed_path.with_file_name(format!(".{name}.{tag:016x}.tmp")))
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn plan_user_font_installation(
    _original_file_name: &str,
    _source_hash: &str,
    _metadata: &ValidatedFontMetadata,
) -> Result<PlatformInstallation, FontPlatformError> {
    Err(FontPlatformError::UnsupportedPlatform)
}

/// Carries out a plan that has already been written to the operation journal under
/// `operation_id`. The bytes go to [`staging_path`] first and are renamed into place once they are
/// on the disk, so a crash mid-write leaves a file recovery knows how to find.
///
/// Other windows are not told here. A batch installs several files, and every window that listens
/// rebuilds its font list once per announcement, so the caller calls [`announce_font_change`]
/// once when the batch is done.
///
/// # Errors
///
/// Returns the platform error when the file cannot be written, the registry value conflicts with
/// an existing entry, or the operating system refuses to register the font. Every failure path
/// removes what it created before returning.
#[cfg(windows)]
pub fn install_planned_user_font(
    bytes: &[u8],
    plan: &PlatformInstallation,
    operation_id: &str,
) -> Result<(), FontPlatformError> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    let target = plan.installed_path.clone();
    write_font_file(bytes, &target, operation_id)?;

    let registry_value_name = plan.registry_value_name.clone();
    let target_value = target.to_string_lossy().into_owned();
    let current_user = RegKey::predef(HKEY_CURRENT_USER);
    let (fonts_key, _) = match current_user.create_subkey(USER_FONTS_REGISTRY_KEY) {
        Ok(result) => result,
        Err(error) => {
            let _ = std::fs::remove_file(&target);
            return Err(FontPlatformError::Io(error));
        }
    };
    match fonts_key.get_value::<String, _>(&registry_value_name) {
        Ok(existing) if !existing.eq_ignore_ascii_case(&target_value) => {
            let _ = std::fs::remove_file(&target);
            return Err(FontPlatformError::RegistryConflict);
        }
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            let _ = std::fs::remove_file(&target);
            return Err(FontPlatformError::Io(error));
        }
        _ => {}
    }
    if let Err(error) = fonts_key.set_value(&registry_value_name, &target_value) {
        let _ = std::fs::remove_file(&target);
        return Err(FontPlatformError::Io(error));
    }

    if !register_font_resource(&target) {
        let _ = fonts_key.delete_value(&registry_value_name);
        let _ = std::fs::remove_file(&target);
        return Err(FontPlatformError::RegistrationFailed);
    }

    Ok(())
}

/// Whether something is already where an installation would put its file.
///
/// An install asks before its journal entry names the path, because undoing an unfinished install
/// removes what is there, and a file that was there first is not that install's to remove.
/// Anything but a plain "not found" counts as occupied: a path that cannot be looked at is not one
/// to promise to clean up.
#[must_use]
pub fn is_occupied(path: &Path) -> bool {
    !matches!(
        std::fs::symlink_metadata(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound
    )
}

/// Writes a font's bytes to `target`, the file half of [`install_planned_user_font`].
///
/// The bytes go to [`staging_path`] first and are renamed into place once they are on the disk. A
/// file already at `target` is never written over: it is not this operation's, whoever put it
/// there.
///
/// # Errors
///
/// Returns [`FontPlatformError::TargetConflict`] when something is already at `target`, and the
/// I/O error when the folder, the staged copy or the rename fails. A staged copy this call made is
/// removed before it returns an error.
pub fn write_font_file(
    bytes: &[u8],
    target: &Path,
    operation_id: &str,
) -> Result<(), FontPlatformError> {
    use std::fs::OpenOptions;
    use std::io::Write;

    let font_dir = target
        .parent()
        .ok_or(FontPlatformError::UserFontDirectoryUnavailable)?;
    std::fs::create_dir_all(font_dir)?;

    if target.exists() {
        return Err(FontPlatformError::TargetConflict);
    }
    let temp = staging_path(target, operation_id).ok_or(FontPlatformError::TargetConflict)?;
    let mut temp_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    if let Err(error) = temp_file
        .write_all(bytes)
        .and_then(|()| temp_file.sync_all())
    {
        let _ = std::fs::remove_file(&temp);
        return Err(FontPlatformError::Io(error));
    }
    drop(temp_file);
    if let Err(error) = std::fs::rename(&temp, target) {
        let _ = std::fs::remove_file(&temp);
        return Err(FontPlatformError::Io(error));
    }
    Ok(())
}

/// Carries out a plan that has already been written to the operation journal under
/// `operation_id`, on Linux.
///
/// Writing the file is the whole installation. Linux keeps no registry of fonts: fontconfig
/// serves whatever is in the folders it reads, and `FontNest`'s folder is inside one of them, so
/// the font is in service as soon as its file is in place. The registration name in the plan is
/// still journalled and recorded, because the ownership proof derives it again from the bytes and
/// compares the two, but nothing on the computer is written under it.
///
/// As on Windows, nothing is announced here. The caller calls [`announce_font_change`] once for
/// the whole batch.
///
/// # Errors
///
/// Returns what [`write_font_file`] returns: [`FontPlatformError::TargetConflict`] when something
/// is already at the planned path, and the I/O error when the file cannot be written.
#[cfg(target_os = "linux")]
pub fn install_planned_user_font(
    bytes: &[u8],
    plan: &PlatformInstallation,
    operation_id: &str,
) -> Result<(), FontPlatformError> {
    write_font_file(bytes, &plan.installed_path, operation_id)
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn install_planned_user_font(
    _bytes: &[u8],
    _plan: &PlatformInstallation,
    _operation_id: &str,
) -> Result<(), FontPlatformError> {
    Err(FontPlatformError::UnsupportedPlatform)
}

/// Takes back an installation, whether it failed moments ago or was left behind by a run that
/// never finished.
///
/// Both the registry value and the file are removed only when they are still the ones this
/// installation created: an entry that now points somewhere else belongs to another font, and a
/// path outside the managed naming and location is not `FontNest`'s to delete.
///
/// The copy `operation_id` was still writing when the process died goes too. Its name is worked
/// out from the installed path, which has to pass [`is_managed_installation_path`] first, so a
/// journal entry cannot point this at any other file.
///
/// # Errors
///
/// Returns [`FontPlatformError::TargetConflict`] when the file is no longer recognizably a managed
/// font, and the I/O error when it or the staged copy exists but cannot be removed.
#[cfg(windows)]
pub fn rollback_user_font(
    installation: &PlatformInstallation,
    operation_id: &str,
) -> Result<(), FontPlatformError> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE};

    remove_staged_copy(
        &installation.installed_path,
        operation_id,
        is_managed_installation_path,
    )?;

    unregister_font_resource(&installation.installed_path);
    let target_value = installation.installed_path.to_string_lossy().into_owned();
    let current_user = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(fonts_key) = current_user
        .open_subkey_with_flags(USER_FONTS_REGISTRY_KEY, KEY_QUERY_VALUE | KEY_SET_VALUE)
        && fonts_key
            .get_value::<String, _>(&installation.registry_value_name)
            .is_ok_and(|existing| existing.eq_ignore_ascii_case(&target_value))
    {
        let _ = fonts_key.delete_value(&installation.registry_value_name);
    }
    remove_installed_file(&installation.installed_path, is_managed_installation_path)?;
    broadcast_font_change();
    Ok(())
}

/// Removes the copy an install was still writing when it stopped, the first file half of
/// [`rollback_user_font`]. `is_managed` decides whether `installed_path` is one `FontNest` may
/// clean up beside; a path that is not is left alone, staged copy included.
///
/// # Errors
///
/// Returns the I/O error when the staged copy is there and cannot be removed.
pub fn remove_staged_copy(
    installed_path: &Path,
    operation_id: &str,
    is_managed: impl Fn(&Path) -> bool,
) -> Result<(), FontPlatformError> {
    if is_managed(installed_path) {
        if let Some(staged) = staging_path(installed_path, operation_id) {
            match std::fs::remove_file(&staged) {
                Ok(()) => {}
                // The write finished, or never started: nothing was left behind.
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(FontPlatformError::Io(error)),
            }
        }
    }
    Ok(())
}

/// Removes the font an install put in place, the second file half of [`rollback_user_font`].
///
/// # Errors
///
/// Returns [`FontPlatformError::TargetConflict`] when a file is there that `is_managed` does not
/// accept, and the I/O error when it is accepted and cannot be removed.
pub fn remove_installed_file(
    installed_path: &Path,
    is_managed: impl Fn(&Path) -> bool,
) -> Result<(), FontPlatformError> {
    if installed_path.exists() {
        if !is_managed(installed_path) {
            return Err(FontPlatformError::TargetConflict);
        }
        std::fs::remove_file(installed_path)?;
    }
    Ok(())
}

/// Takes back an installation on Linux: the copy `operation_id` was still writing, then the font
/// itself. There is no registration to take back with them.
///
/// Both files are removed only while the installed path is still a managed font directly in
/// `FontNest`'s own font folder ([`is_managed_installation_path`]), so a journal entry cannot
/// point this at any other file.
///
/// # Errors
///
/// Returns [`FontPlatformError::TargetConflict`] when the file is no longer recognizably a managed
/// font, and the I/O error when it or the staged copy exists but cannot be removed.
#[cfg(target_os = "linux")]
pub fn rollback_user_font(
    installation: &PlatformInstallation,
    operation_id: &str,
) -> Result<(), FontPlatformError> {
    remove_staged_copy(
        &installation.installed_path,
        operation_id,
        is_managed_installation_path,
    )?;
    remove_installed_file(&installation.installed_path, is_managed_installation_path)?;
    refresh_font_cache();
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn rollback_user_font(
    _installation: &PlatformInstallation,
    _operation_id: &str,
) -> Result<(), FontPlatformError> {
    Err(FontPlatformError::UnsupportedPlatform)
}

/// Stops the operating system serving a font, leaving the file itself alone.
///
/// This runs before the file moves, so an uninstall that stops here has taken a font out of use
/// without having taken it away. A registry value that has come to name a different file is left
/// exactly as it is and reported as a conflict: it belongs to another font now, and removing it
/// would unregister that one instead.
///
/// # Errors
///
/// Returns [`FontPlatformError::RegistryConflict`] when the value names another file, and the I/O
/// error when the registry cannot be read or written.
#[cfg(windows)]
pub fn unregister_user_font(
    registry_value_name: &str,
    path: &Path,
) -> Result<(), FontPlatformError> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE};

    unregister_font_resource(path);
    let fonts_key = match RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(USER_FONTS_REGISTRY_KEY, KEY_QUERY_VALUE | KEY_SET_VALUE)
    {
        Ok(key) => key,
        // No per-user font key at all means nothing is registered to remove.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(FontPlatformError::Io(error)),
    };
    match fonts_key.get_value::<String, _>(registry_value_name) {
        Ok(existing) if crate::managed_ownership::registers_the_same_file(&existing, path) => {
            fonts_key
                .delete_value(registry_value_name)
                .map_err(FontPlatformError::Io)?;
        }
        Ok(_) => return Err(FontPlatformError::RegistryConflict),
        // Already gone, which is the state this function is trying to reach.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(FontPlatformError::Io(error)),
    }
    broadcast_font_change();
    Ok(())
}

/// The Linux half of taking a font out of service, which is nothing but a note for fontconfig.
///
/// Linux has no registration to remove. A font is in service for as long as its file is in a
/// folder fontconfig reads, so it goes out of service when the caller moves the file, which is
/// the step after this one. The cache refresh is asked for here because a removal has no later
/// step that could ask, and [`refresh_font_cache`] waits long enough for that move to be done.
///
/// # Errors
///
/// Never fails. It returns a `Result` because every platform's version does.
#[cfg(target_os = "linux")]
#[allow(clippy::unnecessary_wraps)] // The signature is the one every platform shares.
pub fn unregister_user_font(
    _registry_value_name: &str,
    _path: &Path,
) -> Result<(), FontPlatformError> {
    refresh_font_cache();
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn unregister_user_font(
    _registry_value_name: &str,
    _path: &Path,
) -> Result<(), FontPlatformError> {
    Err(FontPlatformError::UnsupportedPlatform)
}

/// Puts a font back into service after an uninstall was undone.
///
/// A value that already names a different file is left exactly as it is and reported as a
/// conflict, the same way installing and unregistering treat it: it belongs to another font, and
/// writing over it would take that font out of service.
///
/// # Errors
///
/// Returns [`FontPlatformError::RegistryConflict`] when the value names another file,
/// [`FontPlatformError::RegistrationFailed`] when the operating system refuses the font, and the
/// I/O error when the registry cannot be read or written.
#[cfg(windows)]
pub fn register_user_font(registry_value_name: &str, path: &Path) -> Result<(), FontPlatformError> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    let (fonts_key, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(USER_FONTS_REGISTRY_KEY)
        .map_err(FontPlatformError::Io)?;
    match fonts_key.get_value::<String, _>(registry_value_name) {
        Ok(existing) if !crate::managed_ownership::registration_names(&existing, path) => {
            return Err(FontPlatformError::RegistryConflict);
        }
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            return Err(FontPlatformError::Io(error));
        }
        _ => {}
    }
    fonts_key
        .set_value(registry_value_name, &path.to_string_lossy().into_owned())
        .map_err(FontPlatformError::Io)?;
    if !register_font_resource(path) {
        return Err(FontPlatformError::RegistrationFailed);
    }
    broadcast_font_change();
    Ok(())
}

/// The Linux half of putting a font back into service. The caller has already moved the file
/// back into `FontNest`'s font folder, which is what puts it back, so all that is left is to tell
/// fontconfig.
///
/// # Errors
///
/// Never fails. It returns a `Result` because every platform's version does.
#[cfg(target_os = "linux")]
#[allow(clippy::unnecessary_wraps)] // The signature is the one every platform shares.
pub fn register_user_font(
    _registry_value_name: &str,
    _path: &Path,
) -> Result<(), FontPlatformError> {
    refresh_font_cache();
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn register_user_font(
    _registry_value_name: &str,
    _path: &Path,
) -> Result<(), FontPlatformError> {
    Err(FontPlatformError::UnsupportedPlatform)
}

#[cfg(windows)]
fn wide_path(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn register_font_resource(path: &Path) -> bool {
    use windows_sys::Win32::Graphics::Gdi::AddFontResourceExW;

    let path = wide_path(path);
    // SAFETY: `path` is a live, null-terminated UTF-16 buffer for the duration of the call;
    // flags are zero and the reserved pointer is null as required by AddFontResourceExW.
    unsafe { AddFontResourceExW(path.as_ptr(), 0, std::ptr::null()) > 0 }
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn unregister_font_resource(path: &Path) {
    use windows_sys::Win32::Graphics::Gdi::RemoveFontResourceExW;

    let path = wide_path(path);
    // SAFETY: `path` is a live, null-terminated UTF-16 buffer and uses the same flags that
    // were passed to AddFontResourceExW. The reserved pointer is required to be null.
    let _ = unsafe { RemoveFontResourceExW(path.as_ptr(), 0, std::ptr::null()) };
}

/// Tells the other windows on this desktop that the installed fonts changed, once, for a whole
/// batch of [`install_planned_user_font`] calls.
#[cfg(windows)]
pub fn announce_font_change() {
    broadcast_font_change();
}

/// Tells fontconfig that `FontNest`'s fonts changed, once, for a whole batch of
/// [`install_planned_user_font`] calls.
#[cfg(target_os = "linux")]
pub fn announce_font_change() {
    refresh_font_cache();
}

#[cfg(not(any(windows, target_os = "linux")))]
pub const fn announce_font_change() {}

/// Asks fontconfig to bring its cache of the per-user font folder up to date, shortly and in the
/// background.
///
/// Nothing depends on this. Every program that uses fontconfig compares a font folder against
/// the cache when it starts and reads the folder again when the two differ, so a font is in or
/// out of service the moment its file moves. Running `fc-cache` only saves the next program that
/// work. That is why a failure is logged and nothing else, and why this returns before anything
/// has run.
///
/// The run waits a moment, and every request made while one is waiting is folded into it. A
/// family of eighteen files asks eighteen times and needs one run, and a removal asks before it
/// has moved the file.
#[cfg(target_os = "linux")]
fn refresh_font_cache() {
    use std::sync::atomic::Ordering;

    if FONT_CACHE_REFRESH_WAITING.swap(true, Ordering::AcqRel) {
        return;
    }
    let started = std::thread::Builder::new()
        .name("fontnest-font-cache".to_owned())
        .spawn(|| {
            std::thread::sleep(FONT_CACHE_REFRESH_DELAY);
            // Cleared before the run rather than after it, so a change made while `fc-cache` is
            // working asks for another run instead of being folded into one that may miss it.
            FONT_CACHE_REFRESH_WAITING.store(false, Ordering::Release);
            run_fc_cache();
        });
    if let Err(error) = started {
        FONT_CACHE_REFRESH_WAITING.store(false, Ordering::Release);
        log::warn!(
            "The fontconfig cache was not refreshed, because no thread could start: {error}"
        );
    }
}

/// Runs `fc-cache` on the per-user font folder and waits for it.
///
/// The folder is the one that holds `FontNest`'s own, not `FontNest`'s own: the first install
/// makes a folder fontconfig has not seen, and the cache that lists a font folder's folders is
/// its parent's. `fc-cache` reads only what changed, so the person's other fonts cost nothing.
/// The folder is the only argument and nothing passes through a shell.
#[cfg(target_os = "linux")]
fn run_fc_cache() {
    use std::process::{Command, Stdio};

    let Some(font_folder) = user_font_directory()
        .ok()
        .and_then(|managed| managed.parent().map(Path::to_path_buf))
    else {
        return;
    };
    if !font_folder.is_dir() {
        // Nothing was ever installed, so there is nothing for fontconfig to have cached.
        return;
    }
    let outcome = Command::new("fc-cache")
        .arg("--")
        .arg(&font_folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    match outcome {
        Ok(status) if status.success() => {}
        Ok(status) => {
            log::warn!("fc-cache did not refresh the fontconfig cache: {status}");
        }
        Err(error) => {
            log::warn!("fc-cache could not be started to refresh the fontconfig cache: {error}");
        }
    }
}

/// Sends `WM_FONTCHANGE` to every top-level window and returns without waiting for them.
///
/// `SendMessageTimeoutW` waited for each window in turn, and a broadcast gives every window the
/// whole timeout, so one busy design app could hold an install for a second per file.
/// `SendNotifyMessageW` hands the message to windows on other threads and returns at once. The
/// windows that care still get it, and rebuild their font lists when they next read their
/// messages. A window that has stopped responding gets it when it recovers rather than never.
#[cfg(windows)]
#[allow(unsafe_code)]
fn broadcast_font_change() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SendNotifyMessageW, WM_FONTCHANGE,
    };

    // SAFETY: HWND_BROADCAST and WM_FONTCHANGE are documented constants. WM_FONTCHANGE carries
    // no parameters, so both are zero and no pointer has to outlive the call, which matters
    // because the message is delivered after this function has returned.
    let _ = unsafe { SendNotifyMessageW(HWND_BROADCAST, WM_FONTCHANGE, 0, 0) };
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{
        FontPlatformError, InstallableFormat, is_managed_file_name, managed_file_name, staging_path,
    };

    /// Pins the assumption the Windows reveal path branches on: files inside the system
    /// font directory are not addressable as shell items, because Explorer renders that
    /// directory as the Fonts control panel. If a future Windows release changes this,
    /// the fallback becomes dead code and this test says so.
    ///
    /// The COM initialization matters. Without it `ILCreateFromPathW` does not consult the
    /// shell namespace and happily returns a PIDL for these files, which would make the
    /// whole check silently pass and the fallback never run.
    #[cfg(windows)]
    #[test]
    #[allow(unsafe_code)]
    fn system_font_files_are_not_shell_items_but_ordinary_files_are() {
        use std::os::windows::ffi::OsStrExt;

        use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
        use windows_sys::Win32::UI::Shell::{ILCreateFromPathW, ILFree};

        fn parses(path: &std::path::Path) -> bool {
            let wide: Vec<u16> = path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            // SAFETY: `wide` is a live, null-terminated UTF-16 buffer, and any returned
            // PIDL is freed before the function returns.
            let pidl = unsafe { ILCreateFromPathW(wide.as_ptr()) };
            if pidl.is_null() {
                return false;
            }
            // SAFETY: `pidl` came from ILCreateFromPathW and is freed exactly once.
            unsafe { ILFree(pidl) };
            true
        }

        #[allow(clippy::cast_sign_loss)]
        let apartment_threaded = COINIT_APARTMENTTHREADED as u32;
        // SAFETY: Initializes COM for this test thread, matching what reveal_on_windows does
        // on its worker thread.
        unsafe { CoInitializeEx(std::ptr::null(), apartment_threaded) };

        let system_fonts = std::path::Path::new(r"C:\Windows\Fonts");
        let Some(system_font) = std::fs::read_dir(system_fonts)
            .ok()
            .and_then(|entries| entries.flatten().find(|entry| entry.path().is_file()))
        else {
            return; // No readable system fonts on this machine; nothing to assert.
        };

        let ordinary = tempfile::NamedTempFile::new().expect("a temporary file");

        assert!(
            parses(system_fonts),
            "the system font directory itself must still resolve, since the fallback opens it"
        );
        assert!(
            !parses(&system_font.path()),
            "a file inside the system font directory unexpectedly resolved as a shell item"
        );
        assert!(
            parses(ordinary.path()),
            "an ordinary file must resolve, or every reveal would fall back"
        );
    }

    // Both separators, on every platform. A backslash divides a path on Windows and is an
    // ordinary character in a name everywhere else, where the name it is part of is still not one
    // to keep.
    #[test]
    fn managed_file_names_cannot_escape_the_user_font_directory() {
        let hash = "047c92f6e2212473dc436020afed689527076d44";

        assert_eq!(
            managed_file_name("../../Inter[opsz,wght].ttf", hash).expect("a safe managed name"),
            "FontNest-047c92f6e221-Inter_opsz_wght_.ttf"
        );
        for original in [
            "../../Inter[opsz,wght].ttf",
            "..\\..\\Inter[opsz,wght].ttf",
            "/usr/share/fonts/Inter[opsz,wght].ttf",
        ] {
            let name = managed_file_name(original, hash).expect("a safe managed name");

            assert!(name.starts_with("FontNest-047c92f6e221-"), "{name}");
            assert!(name.ends_with("Inter_opsz_wght_.ttf"), "{name}");
            assert!(!name.contains(['/', '\\']), "{name}");
            assert_eq!(
                Path::new(&name).file_name(),
                Some(std::ffi::OsStr::new(&name)),
                "{name} names a file and nothing above it"
            );
        }
    }

    // fontconfig reads `fonts` under the XDG data directory, so that is where a font has to go
    // to be found. The specification says a relative `XDG_DATA_HOME` is to be ignored, and an
    // empty one is not set.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_linux_font_folder_is_fontnests_own_inside_the_one_fontconfig_reads() {
        use std::ffi::OsStr;
        use std::path::PathBuf;

        use super::linux_font_directory;

        let home = Some(OsStr::new("/home/akari"));
        let under_home = Some(PathBuf::from("/home/akari/.local/share/fonts/FontNest"));

        assert_eq!(linux_font_directory(None, home), under_home);
        assert_eq!(
            linux_font_directory(Some(OsStr::new("/data/akari")), home),
            Some(PathBuf::from("/data/akari/fonts/FontNest"))
        );
        assert_eq!(
            linux_font_directory(Some(OsStr::new("data")), home),
            under_home,
            "a relative data directory is ignored"
        );
        assert_eq!(
            linux_font_directory(Some(OsStr::new("")), home),
            under_home,
            "an empty one is not set"
        );
        assert_eq!(
            linux_font_directory(None, Some(OsStr::new("akari"))),
            None,
            "a home that is not a place names no font folder"
        );
        assert_eq!(linux_font_directory(None, None), None);
    }

    #[test]
    fn managed_file_names_require_a_manifest_hash() {
        let error = managed_file_name("Inter.ttf", "not-a-hash")
            .expect_err("untrusted hashes must be rejected");

        assert!(matches!(error, FontPlatformError::InvalidMetadata));
    }

    // An OpenType font installed under a .ttf name is a font Windows will not serve, and one
    // FontNest could no longer derive a matching name for.
    #[test]
    fn a_managed_name_keeps_the_format_the_file_actually_is() {
        let hash = "047c92f6e2212473dc436020afed689527076d44";

        assert_eq!(
            managed_file_name("Cardo-Regular.otf", hash).expect("an OpenType name"),
            "FontNest-047c92f6e221-Cardo-Regular.otf"
        );
        assert_eq!(
            managed_file_name("Cardo-Regular.OTF", hash).expect("an OpenType name"),
            "FontNest-047c92f6e221-Cardo-Regular.otf"
        );
    }

    /// An install writes its bytes to a hidden copy beside the font before renaming it into place.
    /// Recovery has to find that copy after a crash from the journal alone, so its name is worked
    /// out again from the installed path and the operation ID, and it is one no other operation
    /// and no installed font can share.
    #[test]
    fn the_staged_copy_is_named_from_what_the_journal_holds() {
        let installed = Path::new("Fonts").join("FontNest-047c92f6e221-Cardo-Regular.otf");
        let installed = installed.as_path();
        let operation = "google-fonts:gf:cardo:1723996800000000000:4242";

        let staged = staging_path(installed, operation).expect("a staged path");
        let name = staged
            .file_name()
            .and_then(|name| name.to_str())
            .expect("a UTF-8 name");

        assert_eq!(
            staged.parent(),
            installed.parent(),
            "it sits beside the font"
        );
        assert!(
            name.starts_with(".FontNest-047c92f6e221-Cardo-Regular.otf."),
            "{name}"
        );
        assert_eq!(staged.extension(), Some(std::ffi::OsStr::new("tmp")));
        assert!(
            !name.contains([':', '\\', '/', '*', '?', '"', '<', '>', '|']),
            "{name} has to be a name Windows accepts"
        );
        assert!(
            !is_managed_file_name(name),
            "a half-written copy is never mistaken for an installed font"
        );
        assert_eq!(
            staging_path(installed, operation).as_ref(),
            Some(&staged),
            "recovery works out the same name the install used"
        );
        assert_ne!(
            staging_path(installed, "google-fonts:gf:cardo:1723996800000000001:4242").as_ref(),
            Some(&staged),
            "another operation writes a copy of its own"
        );
    }

    #[test]
    fn formats_this_platform_does_not_install_have_no_managed_name() {
        let hash = "047c92f6e2212473dc436020afed689527076d44";

        for file_name in ["Noto.ttc", "Inter.woff2", "Inter.pfb", "Inter"] {
            assert!(
                matches!(
                    managed_file_name(file_name, hash),
                    Err(FontPlatformError::InvalidFont)
                ),
                "{file_name} must not resolve to a managed name"
            );
        }
    }

    // Installation and the ownership proof both derive the registration name from this table, so
    // the words matter: Windows will not serve an OpenType font registered as a TrueType one.
    #[test]
    fn a_registration_is_named_the_way_its_format_requires() {
        let truetype = InstallableFormat::of_file_name("FontNest-047c92f6e221-Inter.ttf")
            .expect("a TrueType format");
        let opentype = InstallableFormat::of_file_name("FontNest-047c92f6e221-Cardo.otf")
            .expect("an OpenType format");

        assert_eq!(
            truetype.registry_value_name("Inter Regular"),
            "Inter Regular (TrueType)"
        );
        assert_eq!(
            opentype.registry_value_name("Cardo Regular"),
            "Cardo Regular (OpenType)"
        );
    }

    #[test]
    fn a_managed_file_is_recognized_in_every_format_fontnest_installs() {
        assert!(is_managed_file_name("FontNest-047c92f6e221-Inter.ttf"));
        assert!(is_managed_file_name("FontNest-047c92f6e221-Cardo.otf"));
        assert!(!is_managed_file_name("FontNest-047c92f6e221-Noto.ttc"));
        assert!(!is_managed_file_name("Inter.ttf"));
    }

    // The managed root is where installs and removals happen, so it has to be the account's own
    // folder as the shell names it. Changing LOCALAPPDATA cannot be tried here (setting a variable
    // races every other test), so this pins what the shell answers with instead.
    #[cfg(windows)]
    #[test]
    fn the_managed_root_comes_from_the_shell() {
        let directory = super::user_font_directory().expect("the shell names the folder");

        assert!(directory.is_absolute());
        assert!(directory.ends_with("Microsoft/Windows/Fonts"));
        assert!(
            directory
                .parent()
                .and_then(Path::parent)
                .and_then(Path::parent)
                .is_some_and(Path::is_dir),
            "{} should sit under an existing local application data folder",
            directory.display()
        );
    }

    #[cfg(windows)]
    #[test]
    fn the_system_font_directory_comes_from_the_shell() {
        let directory = super::system_font_directory().expect("the shell names the folder");

        assert!(directory.is_absolute());
        assert!(directory.ends_with("Fonts"));
        assert!(directory.is_dir());
    }
}

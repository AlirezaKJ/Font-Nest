//! Real fonts for tests, and the folder a test's fonts go in.
//!
//! The parser, the ownership proof and the journal are all tested on fonts somebody shipped, not
//! on bytes a test invented. The repository carries no font it would have to license, so the
//! fonts are read from where the operating system keeps its own, on whichever machine the tests
//! run. They are only ever read: every test writes its copies into a temporary directory of its
//! own.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::font_platform::validate_font;

/// A font the operating system ships, read whole.
pub(crate) struct SystemFont {
    /// Where the operating system keeps it.
    pub(crate) path: PathBuf,
    pub(crate) bytes: Vec<u8>,
}

/// One font from this computer. `None` on a machine that has none a test can use.
pub(crate) fn one() -> Option<&'static SystemFont> {
    found().first()
}

/// Two fonts from this computer that differ in their bytes and in the name they are registered
/// under, for the tests that work with a family. `None` on a machine with fewer than two.
pub(crate) fn pair() -> Option<(&'static SystemFont, &'static SystemFont)> {
    match found() {
        [first, second] => Some((first, second)),
        _ => None,
    }
}

/// Where `FontNest` keeps the fonts it installs for the account whose profile is `profile`, laid
/// out the way the platform the tests run on lays it out. The folder is not made.
///
/// A test's font folder has to be shaped like the real one, because removal only ever proves a
/// font that sits where a per-user font does.
pub(crate) fn font_folder_in(profile: &Path) -> PathBuf {
    if cfg!(windows) {
        profile
            .join("AppData")
            .join("Local")
            .join("Microsoft")
            .join("Windows")
            .join("Fonts")
    } else {
        profile
            .join(".local")
            .join("share")
            .join("fonts")
            .join("FontNest")
    }
}

/// The fonts, looked for once for the whole test run. At most two.
fn found() -> &'static [SystemFont] {
    static FOUND: OnceLock<Vec<SystemFont>> = OnceLock::new();
    FOUND.get_or_init(|| {
        let mut fonts: Vec<SystemFont> = Vec::new();
        let mut names = Vec::new();
        for path in candidates() {
            let Some((font, name)) = usable(path) else {
                continue;
            };
            if names.contains(&name) || fonts.iter().any(|other| other.bytes == font.bytes) {
                continue;
            }
            names.push(name);
            fonts.push(font);
            if fonts.len() == 2 {
                break;
            }
        }
        fonts
    })
}

/// Reads `path` when it is a single TrueType font `FontNest` would install, and reports the name
/// it would be registered under.
fn usable(path: PathBuf) -> Option<(SystemFont, String)> {
    /// Far above an ordinary text font, and small enough that the tests stay quick.
    const LARGEST: u64 = 4 * 1024 * 1024;

    if std::fs::metadata(&path).ok()?.len() > LARGEST {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    if ttf_parser::fonts_in_collection(&bytes).is_some() {
        return None;
    }
    let name = validate_font(&bytes).ok()?.full_name;
    Some((SystemFont { path, bytes }, name))
}

/// The two fonts every supported edition of Windows has.
#[cfg(windows)]
fn candidates() -> Vec<PathBuf> {
    [
        r"C:\Windows\Fonts\arial.ttf",
        r"C:\Windows\Fonts\arialbd.ttf",
    ]
    .iter()
    .map(PathBuf::from)
    .collect()
}

/// Every `.ttf` file in the folders the operating system keeps its own fonts in, in an order that
/// is the same on every run. No distribution ships the same fonts as another, so they are looked
/// for and not named.
#[cfg(not(windows))]
fn candidates() -> Vec<PathBuf> {
    /// Font folders are shallow: a folder per foundry or per format, then the files.
    const DEEPEST: usize = 4;

    fn collect(folder: &Path, depth: usize, files: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(folder) else {
            return;
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            if path.is_dir() {
                if depth < DEEPEST {
                    collect(&path, depth + 1, files);
                }
            } else if path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("ttf"))
            {
                files.push(path);
            }
        }
    }

    let mut files = Vec::new();
    for folder in [
        "/usr/share/fonts",
        "/System/Library/Fonts",
        "/Library/Fonts",
    ] {
        collect(Path::new(folder), 0, &mut files);
    }
    files.sort();
    files
}

#[cfg(test)]
mod tests {
    use super::{font_folder_in, pair};
    use crate::dto::FontOrigin;
    use crate::font_origin;

    // Every test that needs a font skips itself on a machine without one. That is right for
    // somebody's laptop and wrong for the build that is supposed to have run them all, so that
    // build sets this and fails here instead of passing with most of the suite skipped.
    #[test]
    fn the_build_that_has_to_run_every_test_has_fonts_to_run_them_on() {
        if std::env::var_os("FONTNEST_TESTS_NEED_FONTS").is_none() {
            return;
        }

        assert!(
            pair().is_some(),
            "no two TrueType fonts were found where the operating system keeps its own"
        );
    }

    #[test]
    fn the_two_fonts_are_two_fonts() {
        let Some((first, second)) = pair() else {
            return;
        };

        assert_ne!(first.bytes, second.bytes);
        assert_ne!(first.path, second.path);
    }

    // Removal proves a font only where a per-user font sits, so a test whose font folder is
    // shaped any other way would be testing a refusal.
    #[test]
    fn a_test_font_folder_is_where_a_per_user_font_sits() {
        let font = font_folder_in(std::path::Path::new("profile")).join("FontNest-font.ttf");

        assert_eq!(font_origin::classify(&font, ""), FontOrigin::UserInstalled);
    }
}

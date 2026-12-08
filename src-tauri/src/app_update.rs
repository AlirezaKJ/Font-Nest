//! How this copy of `FontNest` takes a new version, which depends on how it was installed.
//!
//! The Windows installer and the `AppImage` are replaced by `FontNest` itself, through the updater
//! plugin, once the plugin has checked the download's signature. A `.deb` or an `.rpm` belongs to
//! the system's package database, and installing one needs an administrator. The plugin would ask
//! for that through `pkexec`, then through a password box whose answer it hands to `sudo`, and
//! `FontNest` does not take part in handling anybody's password. So a build installed from one of
//! those packages checks the update feed like any other and sends the person to the release page
//! for the new package. A copy installed some other way (a distribution's own package, a build
//! from source) is updated by whatever installed it, and `FontNest` does not check at all: the
//! feed only knows the builds on the release page.
//!
//! The bundler writes which package a binary was built for into the binary itself, and
//! [`tauri::utils::platform::bundle_type`] reads it back. A binary no bundler touched reads back
//! nothing.

use tauri::utils::config::BundleType;

use crate::dto::{AppUpdateMethod, FontPlatform};

/// The page that lists the newest published release. A draft release never appears there, so it
/// agrees with the update feed, which is read from the same release.
// Only a Linux package is sent there, so nothing else opens it. The constant stays everywhere
// because a test on every system holds the update feed to it.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub const RELEASE_PAGE: &str = "https://github.com/AlirezaKJ/Font-Nest/releases/latest";

/// How this copy of `FontNest` takes a new version.
#[must_use]
pub fn current_method() -> AppUpdateMethod {
    method_for(
        FontPlatform::current(),
        tauri::utils::platform::bundle_type().as_ref(),
        std::env::var_os("APPIMAGE").is_some(),
    )
}

/// How a build for `system`, bundled as `bundle`, takes a new version.
///
/// `running_as_appimage` is whether the `AppImage` runtime started this process: it names the file
/// the updater would replace, and an `AppImage` somebody unpacked has no such file.
fn method_for(
    system: FontPlatform,
    bundle: Option<&BundleType>,
    running_as_appimage: bool,
) -> AppUpdateMethod {
    match system {
        FontPlatform::Windows => AppUpdateMethod::WindowsInstaller,
        FontPlatform::Linux => match bundle {
            Some(BundleType::AppImage) if running_as_appimage => AppUpdateMethod::AppImage,
            Some(BundleType::Deb) => AppUpdateMethod::DebPackage,
            Some(BundleType::Rpm) => AppUpdateMethod::RpmPackage,
            _ => AppUpdateMethod::Elsewhere,
        },
        // No build for any other system is published, so the feed has nothing for it.
        FontPlatform::Unsupported => AppUpdateMethod::Elsewhere,
    }
}

/// Opens [`RELEASE_PAGE`] in the person's browser.
///
/// The address is the constant above, never one from the web view, and it reaches `xdg-open` as
/// its only argument, with no shell in between. As when a font is revealed, only a failure to
/// start `xdg-open` is an error: the interface shows the address as well, so a browser that does
/// not open costs nothing that cannot be typed. `xdg-open` is waited for on a thread of its own,
/// so a browser it starts in the foreground holds nothing up.
///
/// # Errors
///
/// Returns the error from starting `xdg-open`, or [`std::io::ErrorKind::Unsupported`] on a system
/// whose builds are never sent to the release page.
pub fn open_release_page() -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        use std::process::{Command, Stdio};

        let mut opener = Command::new("xdg-open")
            .arg(RELEASE_PAGE)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        // Without a wait the finished process would stay in the process table until FontNest
        // exits. A thread that cannot be started leaves exactly that, and nothing worse.
        let _ = std::thread::Builder::new()
            .name("release-page".into())
            .spawn(move || match opener.wait() {
                Ok(status) if !status.success() => {
                    log::warn!("xdg-open did not open the release page: {status}");
                }
                Ok(_) => {}
                Err(error) => log::warn!("Waiting for xdg-open failed: {error}"),
            });
        Ok(())
    }

    #[cfg(not(target_os = "linux"))]
    {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_builds_install_their_own_updates() {
        for bundle in [None, Some(&BundleType::Nsis), Some(&BundleType::Msi)] {
            assert_eq!(
                method_for(FontPlatform::Windows, bundle, false),
                AppUpdateMethod::WindowsInstaller
            );
        }
    }

    #[test]
    fn an_appimage_replaces_itself_only_while_the_appimage_runtime_runs_it() {
        assert_eq!(
            method_for(FontPlatform::Linux, Some(&BundleType::AppImage), true),
            AppUpdateMethod::AppImage
        );
        // Unpacked, there is no AppImage file to put the new version in place of.
        assert_eq!(
            method_for(FontPlatform::Linux, Some(&BundleType::AppImage), false),
            AppUpdateMethod::Elsewhere
        );
    }

    #[test]
    fn a_package_from_the_release_page_is_sent_back_there() {
        for running_as_appimage in [false, true] {
            assert_eq!(
                method_for(
                    FontPlatform::Linux,
                    Some(&BundleType::Deb),
                    running_as_appimage
                ),
                AppUpdateMethod::DebPackage
            );
            assert_eq!(
                method_for(
                    FontPlatform::Linux,
                    Some(&BundleType::Rpm),
                    running_as_appimage
                ),
                AppUpdateMethod::RpmPackage
            );
        }
    }

    // A distribution's package or a build from source is a binary no bundler marked. The feed
    // has nothing for it, and offering the AppImage would put a file where a package manager
    // keeps its own.
    #[test]
    fn a_copy_installed_any_other_way_is_left_to_whatever_installed_it() {
        assert_eq!(
            method_for(FontPlatform::Linux, None, false),
            AppUpdateMethod::Elsewhere
        );
        assert_eq!(
            method_for(FontPlatform::Linux, None, true),
            AppUpdateMethod::Elsewhere
        );
        assert_eq!(
            method_for(FontPlatform::Unsupported, Some(&BundleType::App), false),
            AppUpdateMethod::Elsewhere
        );
    }

    #[test]
    fn only_the_installer_and_the_appimage_are_installed_by_fontnest() {
        assert!(AppUpdateMethod::WindowsInstaller.installs_in_app());
        assert!(AppUpdateMethod::AppImage.installs_in_app());
        for method in [
            AppUpdateMethod::DebPackage,
            AppUpdateMethod::RpmPackage,
            AppUpdateMethod::Elsewhere,
        ] {
            assert!(!method.installs_in_app(), "{method:?}");
        }
    }

    #[test]
    fn only_the_packages_send_anybody_to_the_release_page() {
        assert!(AppUpdateMethod::DebPackage.sends_to_release_page());
        assert!(AppUpdateMethod::RpmPackage.sends_to_release_page());
        for method in [
            AppUpdateMethod::WindowsInstaller,
            AppUpdateMethod::AppImage,
            AppUpdateMethod::Elsewhere,
        ] {
            assert!(!method.sends_to_release_page(), "{method:?}");
        }
    }

    #[test]
    fn the_release_page_is_the_feed_s_own_repository() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
        let feed = config["plugins"]["updater"]["endpoints"][0]
            .as_str()
            .expect("an update feed");
        assert_eq!(
            feed,
            format!("{RELEASE_PAGE}/download/latest.json"),
            "the release page and the update feed name different releases"
        );
    }
}

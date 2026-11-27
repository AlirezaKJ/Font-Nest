//! Images and fonts a theme brings in its own folder.
//!
//! Both reach the web view the way installed fonts do: Rust reads the file, decides whether it is
//! what it claims to be, and serves the bytes behind an opaque handle. The web view never learns a
//! path. Images are decoded in full, not sniffed, so a file that only starts like a PNG is
//! refused, and decoding runs under limits on dimensions and memory. Fonts go through
//! [`crate::local_fonts::validate_and_register`] like every other font, and are pinned in the
//! preview store so browsing previews can never evict the interface font.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use image::{ImageFormat, ImageReader, Limits};
use sha2::{Digest, Sha256};

use crate::customize_color::Color;
use crate::customize_theme::{LoadedFont, LoadedImage, ThemeAssets, ThemeFontFace};
use crate::local_fonts::{self, PreviewStore};

pub const MAX_IMAGE_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_FONT_BYTES: u64 = 32 * 1024 * 1024;
const MAX_IMAGE_SIDE: u32 = 8192;
const MAX_DECODE_ALLOCATION: u64 = 512 * 1024 * 1024;
/// The size an image is measured at. Small enough that it approximates the blur a region puts
/// over it, large enough that a bright band or a dark corner still shows.
const MEASURE_SIDE: u32 = 32;
const HANDLE_HEX_LENGTH: usize = 40;

struct ThemeImage {
    bytes: Arc<[u8]>,
    content_type: &'static str,
}

/// Validated theme images, keyed by opaque handle.
#[derive(Default, Clone)]
pub struct ThemeImageStore {
    images: Arc<Mutex<HashMap<String, ThemeImage>>>,
}

impl ThemeImageStore {
    /// The bytes and content type behind a handle, or `None` for anything unknown or malformed.
    #[must_use]
    pub fn get(&self, handle: &str) -> Option<(Arc<[u8]>, &'static str)> {
        if handle.len() != HANDLE_HEX_LENGTH || !handle.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return None;
        }
        let images = self
            .images
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        images
            .get(handle)
            .map(|image| (Arc::clone(&image.bytes), image.content_type))
    }

    /// Drops every image not in `keep`, so a theme that stops using an image stops holding it.
    pub fn retain(&self, keep: &[String]) {
        let mut images = self
            .images
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        images.retain(|handle, _| keep.contains(handle));
    }

    fn insert(&self, bytes: Vec<u8>, content_type: &'static str) -> String {
        let digest = Sha256::digest(&bytes);
        let mut handle = hex(&digest);
        handle.truncate(HANDLE_HEX_LENGTH);
        let mut images = self
            .images
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        images.entry(handle.clone()).or_insert(ThemeImage {
            bytes: bytes.into(),
            content_type,
        });
        handle
    }
}

/// The URL the web view loads a theme image from.
#[must_use]
pub fn image_url(handle: &str) -> String {
    if cfg!(windows) {
        format!("http://fontnest-theme.localhost/{handle}")
    } else {
        format!("fontnest-theme://localhost/{handle}")
    }
}

/// Reads one theme's assets from its own folder.
pub struct FolderAssets<'a> {
    pub folder: PathBuf,
    pub images: &'a ThemeImageStore,
    pub previews: &'a PreviewStore,
    /// Every image handle and font key this theme used, so the stores can let go of the rest.
    pub used_images: Vec<String>,
    pub used_fonts: Vec<String>,
}

impl ThemeAssets for FolderAssets<'_> {
    fn image(&mut self, relative: &str) -> Result<LoadedImage, String> {
        let path = contained(&self.folder, relative, &["png", "jpg", "jpeg", "webp"])?;
        let bytes = crate::customize::read_bounded(&path, MAX_IMAGE_BYTES)
            .map_err(|error| error.to_string())?;
        let measured = decode_and_measure(&bytes)?;
        let handle = self.images.insert(bytes, measured.content_type);
        self.used_images.push(handle.clone());
        Ok(LoadedImage {
            url: image_url(&handle),
            darkest: measured.darkest,
            lightest: measured.lightest,
        })
    }

    fn font(&mut self, relative: &str) -> Result<LoadedFont, String> {
        let path = contained(&self.folder, relative, &["ttf", "otf"])?;
        let bytes = crate::customize::read_bounded(&path, MAX_FONT_BYTES)
            .map_err(|error| error.to_string())?;
        if ttf_parser::fonts_in_collection(&bytes).is_some() {
            return Err("is a collection; a theme font file holds one face".to_owned());
        }
        // Read what the face says about itself before the bytes move into the store.
        let (weight, italic, variable) = ttf_parser::Face::parse(&bytes, 0)
            .map(|face| {
                (
                    face.weight().to_number(),
                    face.is_italic(),
                    face.is_variable(),
                )
            })
            .map_err(|_| "is not a usable font".to_owned())?;
        let key = format!("theme-font:{}", hex_digest(&bytes));
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("font");
        let validated =
            local_fonts::validate_and_register_pinned(self.previews, &key, bytes, file_name)
                .map_err(|error| format!("is not a usable font: {error}"))?;
        self.used_fonts.push(key);
        Ok(LoadedFont {
            face: ThemeFontFace {
                family: validated.preview_family,
                url: validated.preview_url,
                weight: if variable {
                    "1 1000".to_owned()
                } else {
                    weight.to_string()
                },
                style: if italic {
                    "italic".to_owned()
                } else {
                    "normal".to_owned()
                },
            },
        })
    }
}

/// Resolves `relative` inside `folder`, refusing anything that could step outside it.
fn contained(folder: &Path, relative: &str, extensions: &[&str]) -> Result<PathBuf, String> {
    let candidate = Path::new(relative);
    let plain = candidate.components().all(|component| match component {
        Component::Normal(part) => part.to_str().is_some_and(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && part.chars().all(|character| {
                    character.is_alphanumeric() || matches!(character, '-' | '_' | '.' | ' ')
                })
        }),
        _ => false,
    });
    if !plain || relative.contains('\\') || candidate.components().count() > 3 {
        return Err(
            "must be a plain path inside the theme's folder, such as images/sky.jpg".to_owned(),
        );
    }
    let extension = candidate
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !extensions.contains(&extension.as_str()) {
        return Err(format!("must be one of: {}", extensions.join(", ")));
    }
    Ok(folder.join(candidate))
}

struct Measured {
    content_type: &'static str,
    darkest: Color,
    lightest: Color,
}

fn decode_and_measure(bytes: &[u8]) -> Result<Measured, String> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| "could not be read".to_owned())?;
    let content_type = match reader.format() {
        Some(ImageFormat::Png) => "image/png",
        Some(ImageFormat::Jpeg) => "image/jpeg",
        Some(ImageFormat::WebP) => "image/webp",
        _ => return Err("is not a PNG, JPEG or WebP image".to_owned()),
    };
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_SIDE);
    limits.max_image_height = Some(MAX_IMAGE_SIDE);
    limits.max_alloc = Some(MAX_DECODE_ALLOCATION);
    reader.limits(limits);
    let decoded = reader.decode().map_err(|error| {
        format!(
            "could not be decoded ({error}); images can be at most {MAX_IMAGE_SIDE} px on a side"
        )
    })?;
    let small = decoded.thumbnail(MEASURE_SIDE, MEASURE_SIDE).to_rgba8();
    let mut darkest = (f64::INFINITY, Color::BLACK);
    let mut lightest = (f64::NEG_INFINITY, Color::WHITE);
    for pixel in small.pixels() {
        let [r, g, b, a] = pixel.0;
        let color = Color { r, g, b, a };
        // Transparent pixels show the color behind the image; measure what they let through
        // conservatively as both extremes.
        let candidates: &[Color] = if color.is_opaque() {
            &[color]
        } else {
            &[color.over(Color::BLACK), color.over(Color::WHITE)]
        };
        for &candidate in candidates {
            let luminance = candidate.relative_luminance();
            if luminance < darkest.0 {
                darkest = (luminance, candidate);
            }
            if luminance > lightest.0 {
                lightest = (luminance, candidate);
            }
        }
    }
    if !darkest.0.is_finite() {
        return Err("has no pixels".to_owned());
    }
    Ok(Measured {
        content_type,
        darkest: darkest.1,
        lightest: lightest.1,
    })
}

/// Lowercase hex for a digest.
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

fn hex_digest(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(width, height, image::Rgba(color));
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .expect("encodes");
        bytes
    }

    #[test]
    fn an_image_is_measured_for_its_darkest_and_lightest_colors() {
        let mut image = image::RgbaImage::from_pixel(64, 64, image::Rgba([20, 20, 20, 255]));
        for x in 0..64 {
            for y in 0..8 {
                image.put_pixel(x, y, image::Rgba([240, 240, 240, 255]));
            }
        }
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .expect("encodes");
        let measured = decode_and_measure(&bytes).expect("a valid image");
        assert_eq!(measured.content_type, "image/png");
        assert!(measured.darkest.relative_luminance() < 0.02);
        assert!(measured.lightest.relative_luminance() > 0.8);
    }

    #[test]
    fn a_file_that_only_starts_like_an_image_is_refused() {
        let mut bytes = png(4, 4, [0, 0, 0, 255]);
        bytes.truncate(bytes.len() / 2);
        assert!(decode_and_measure(&bytes).is_err());
        assert!(decode_and_measure(b"GIF89a....").is_err());
    }

    #[test]
    fn paths_cannot_leave_the_theme_folder() {
        let folder = Path::new("theme");
        assert!(contained(folder, "images/sky.jpg", &["jpg"]).is_ok());
        for bad in [
            "../sky.jpg",
            "/etc/sky.jpg",
            "images\\sky.jpg",
            ".hidden/sky.jpg",
            "images/sky.gif",
            "a/b/c/d.jpg",
            "C:/sky.jpg",
        ] {
            assert!(
                contained(folder, bad, &["jpg"]).is_err(),
                "{bad} should be refused"
            );
        }
    }

    #[test]
    fn handles_are_content_addressed_and_malformed_ones_are_unknown() {
        let store = ThemeImageStore::default();
        let bytes = png(2, 2, [1, 2, 3, 255]);
        let first = store.insert(bytes.clone(), "image/png");
        let second = store.insert(bytes, "image/png");
        assert_eq!(first, second);
        assert!(store.get(&first).is_some());
        assert!(store.get("../../etc").is_none());
        store.retain(&[]);
        assert!(store.get(&first).is_none());
    }
}

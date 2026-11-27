//! Theme documents: `themes/<name>.json`, or `themes/<name>/theme.json` beside its own `images/`
//! and `fonts/`.
//!
//! A theme starts from the shipped Quiet Ledger tokens and may change any color (translucent
//! ones included), paint the window's regions with colors, gradients or images, blur what sits
//! behind a region, and set radii, spacing, shadows and the interface fonts. Every value is
//! parsed into a typed shape and written back out as CSS by this module, so nothing from the
//! file reaches the stylesheet as text.
//!
//! One thing a theme cannot do is make text unreadable. Before a theme applies, every text token
//! is checked against every surface it can sit on, composited over everything that can sit
//! behind that surface, and a theme that misses WCAG 2.2 AA anywhere is refused with the pairs
//! named. The floor is the product's, not the theme author's.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::OnceLock;

use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use crate::customize_color::{
    AA_LARGE_OR_UI, AA_TEXT, Color, contrast_ratio, meets, worst_contrast,
};

pub const THEME_VERSION: u32 = 1;
pub const BUILTIN_THEME_ID: &str = "builtin:quiet-ledger";

const MAX_NAME_CHARS: usize = 64;
const MAX_DESCRIPTION_CHARS: usize = 280;
const MAX_GRADIENT_STOPS: usize = 8;
const MAX_FONT_FILES: usize = 6;
const MAX_SHADOW_LAYERS: usize = 3;
const GRADIENT_SAMPLES_PER_SEGMENT: usize = 16;

/// The stylesheet the shipped tokens live in. Parsed at runtime so the Rust side can never drift
/// from what the interface actually draws.
const SHIPPED_STYLESHEET: &str = include_str!("../../src/routes/layout.css");

/// Every color token in `layout.css`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum ColorToken {
    Bg,
    Surface,
    Panel,
    Raised,
    Control,
    Text,
    Muted,
    Subtle,
    Border,
    Accent,
    AccentHover,
    AccentInk,
    Selected,
    Hover,
    Focus,
    Success,
    Warning,
    Danger,
    Skeleton,
    ScrollbarThumb,
    ScrollbarThumbHover,
    ScrollbarThumbActive,
    StickyGlass,
    StickyGlassElevated,
    StickyEdge,
}

impl ColorToken {
    pub const ALL: [Self; 25] = [
        Self::Bg,
        Self::Surface,
        Self::Panel,
        Self::Raised,
        Self::Control,
        Self::Text,
        Self::Muted,
        Self::Subtle,
        Self::Border,
        Self::Accent,
        Self::AccentHover,
        Self::AccentInk,
        Self::Selected,
        Self::Hover,
        Self::Focus,
        Self::Success,
        Self::Warning,
        Self::Danger,
        Self::Skeleton,
        Self::ScrollbarThumb,
        Self::ScrollbarThumbHover,
        Self::ScrollbarThumbActive,
        Self::StickyGlass,
        Self::StickyGlassElevated,
        Self::StickyEdge,
    ];

    /// Text tokens, from primary to tertiary ink.
    const TEXT: [Self; 3] = [Self::Text, Self::Muted, Self::Subtle];
    /// Surfaces text renders on. Hover and selected washes are excluded: text over them uses the
    /// primary token, which is checked against the surface they sit on.
    const SURFACES: [Self; 5] = [
        Self::Bg,
        Self::Surface,
        Self::Panel,
        Self::Control,
        Self::Raised,
    ];
    /// State colors. They always come with an icon or a label, so they are held to the 3:1 a
    /// non-text indicator needs.
    const STATES: [Self; 3] = [Self::Success, Self::Warning, Self::Danger];

    /// The kebab-case name after `--color-`.
    #[must_use]
    pub const fn css_suffix(self) -> &'static str {
        match self {
            Self::Bg => "bg",
            Self::Surface => "surface",
            Self::Panel => "panel",
            Self::Raised => "raised",
            Self::Control => "control",
            Self::Text => "text",
            Self::Muted => "muted",
            Self::Subtle => "subtle",
            Self::Border => "border",
            Self::Accent => "accent",
            Self::AccentHover => "accent-hover",
            Self::AccentInk => "accent-ink",
            Self::Selected => "selected",
            Self::Hover => "hover",
            Self::Focus => "focus",
            Self::Success => "success",
            Self::Warning => "warning",
            Self::Danger => "danger",
            Self::Skeleton => "skeleton",
            Self::ScrollbarThumb => "scrollbar-thumb",
            Self::ScrollbarThumbHover => "scrollbar-thumb-hover",
            Self::ScrollbarThumbActive => "scrollbar-thumb-active",
            Self::StickyGlass => "sticky-glass",
            Self::StickyGlassElevated => "sticky-glass-elevated",
            Self::StickyEdge => "sticky-edge",
        }
    }

    /// The camelCase name a document uses.
    #[must_use]
    pub fn document_name(self) -> String {
        let mut name = String::new();
        let mut upper = false;
        for character in self.css_suffix().chars() {
            if character == '-' {
                upper = true;
            } else if upper {
                name.push(character.to_ascii_uppercase());
                upper = false;
            } else {
                name.push(character);
            }
        }
        name
    }

    fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|token| token.document_name() == name)
    }
}

/// A color as paint and mods write it: hex, or the name of a theme token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorRef {
    Hex(Color),
    Token(ColorToken),
}

impl ColorRef {
    #[must_use]
    pub fn resolve(self, tokens: &TokenSet) -> Color {
        match self {
            Self::Hex(color) => color,
            Self::Token(token) => tokens.get(token),
        }
    }

    #[must_use]
    pub fn css(self) -> String {
        match self {
            Self::Hex(color) => color.css(),
            Self::Token(token) => format!("var(--color-{})", token.css_suffix()),
        }
    }

    /// Parses hex or a token name.
    ///
    /// # Errors
    ///
    /// Describes what was wrong with `text`.
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.starts_with('#') {
            return Color::parse_hex(text)
                .map(Self::Hex)
                .map_err(|error| error.to_string());
        }
        ColorToken::parse(text).map(Self::Token).ok_or_else(|| {
            format!(
                "`{}` is not a color or a theme color name such as \"accent\" or \"surface\"",
                text.chars().take(32).collect::<String>()
            )
        })
    }
}

impl<'de> Deserialize<'de> for ColorRef {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

/// One resolved color for every token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenSet(BTreeMap<ColorToken, Color>);

impl TokenSet {
    #[must_use]
    pub fn get(&self, token: ColorToken) -> Color {
        self.0.get(&token).copied().unwrap_or(Color::BLACK)
    }

    fn with_overrides(&self, overrides: &BTreeMap<ColorToken, Color>) -> Self {
        let mut tokens = self.0.clone();
        tokens.extend(overrides.iter().map(|(token, color)| (*token, *color)));
        Self(tokens)
    }

    /// Rebuilds a token set from [`TokenSet::by_document_name`], filling anything missing or
    /// unreadable from `fallback`.
    #[must_use]
    pub fn from_document_names(names: &BTreeMap<String, String>, fallback: &Self) -> Self {
        let mut tokens = fallback.0.clone();
        for (name, css) in names {
            if let (Some(token), Ok(color)) = (ColorToken::parse(name), Color::parse_hex(css)) {
                tokens.insert(token, color);
            }
        }
        Self(tokens)
    }

    /// The tokens as a map keyed by document name, for mods.
    #[must_use]
    pub fn by_document_name(&self) -> BTreeMap<String, String> {
        self.0
            .iter()
            .map(|(token, color)| (token.document_name(), color.css()))
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum Appearance {
    Light,
    Dark,
}

impl Appearance {
    pub const BOTH: [Self; 2] = [Self::Light, Self::Dark];

    #[must_use]
    pub const fn css_name(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

/// The parts of `layout.css` a theme builds on.
pub struct ShippedTokens {
    pub light: TokenSet,
    pub dark: TokenSet,
    pub font_ui: String,
    pub font_display: String,
}

impl ShippedTokens {
    #[must_use]
    pub fn for_appearance(&self, appearance: Appearance) -> &TokenSet {
        match appearance {
            Appearance::Light => &self.light,
            Appearance::Dark => &self.dark,
        }
    }
}

/// The shipped tokens, parsed once.
///
/// # Panics
///
/// Panics if `layout.css` no longer declares every color token. A unit test runs this against the
/// real stylesheet, so that can only happen in a build whose tests failed.
pub fn shipped_tokens() -> &'static ShippedTokens {
    static TOKENS: OnceLock<ShippedTokens> = OnceLock::new();
    TOKENS.get_or_init(|| {
        parse_shipped_stylesheet(SHIPPED_STYLESHEET)
            .expect("layout.css declares every color token and both font stacks")
    })
}

fn parse_shipped_stylesheet(css: &str) -> Option<ShippedTokens> {
    let light_block = block_after(css, ":root[data-theme='light'] {")?;
    let dark_block = block_after(css, ":root[data-theme='dark'] {")?;
    let light = declarations(light_block);
    let dark = declarations(dark_block);

    let read = |values: &BTreeMap<&str, &str>, fallback: Option<&TokenSet>| {
        let mut tokens = BTreeMap::new();
        for token in ColorToken::ALL {
            let name = format!("--color-{}", token.css_suffix());
            let color = values
                .get(name.as_str())
                .and_then(|value| Color::parse_css(value))
                .or_else(|| fallback.map(|set| set.get(token)))?;
            tokens.insert(token, color);
        }
        Some(TokenSet(tokens))
    };
    let light_tokens = read(&light, None)?;
    // Dark inherits every light token it does not override.
    let dark_tokens = read(&dark, Some(&light_tokens))?;
    Some(ShippedTokens {
        light: light_tokens,
        dark: dark_tokens,
        font_ui: (*light.get("--font-ui")?).to_owned(),
        font_display: (*light.get("--font-display")?).to_owned(),
    })
}

fn block_after<'a>(css: &'a str, selector: &str) -> Option<&'a str> {
    let start = css.find(selector)? + selector.len();
    let end = css[start..].find('}')?;
    Some(&css[start..start + end])
}

fn declarations(block: &str) -> BTreeMap<&str, &str> {
    block
        .split(';')
        .filter_map(|declaration| {
            let declaration = strip_comments(declaration);
            let (name, value) = declaration.split_once(':')?;
            Some((name.trim(), value.trim()))
        })
        .filter(|(name, _)| name.starts_with("--"))
        .collect()
}

fn strip_comments(text: &str) -> &str {
    // A declaration is preceded at most by a comment that ends before it starts.
    match text.rfind("*/") {
        Some(end) => &text[end + 2..],
        None => text,
    }
}

// ----- The document ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum ThemeCoverage {
    #[default]
    Both,
    Light,
    Dark,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ThemeDocument {
    pub version: u32,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    /// Where a copy came from. Recorded for people; `FontNest` does not act on it.
    #[serde(default)]
    #[allow(dead_code)]
    pub cloned_from: Option<String>,
    #[serde(default, rename = "$schema")]
    #[allow(dead_code)]
    // Accepted so editors can point at a schema; FontNest does not read it.
    pub schema: Option<String>,
    #[serde(default)]
    pub appearance: ThemeCoverage,
    #[serde(default)]
    pub light: AppearanceDocument,
    #[serde(default)]
    pub dark: AppearanceDocument,
    #[serde(default)]
    pub radius: RadiusDocument,
    #[serde(default)]
    pub spacing: Option<f64>,
    #[serde(default)]
    pub fonts: FontsDocument,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AppearanceDocument {
    #[serde(default)]
    pub colors: BTreeMap<ColorToken, Color>,
    #[serde(default)]
    pub paint: BTreeMap<Region, PaintDocument>,
    #[serde(default)]
    pub shadow: ShadowsDocument,
}

/// The parts of the window a theme can paint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum Region {
    /// Behind everything. No text sits on it directly.
    Ground,
    Navigation,
    /// The current view's area. It is filled like the ground unless a theme paints it, so text
    /// in a view never sits straight on a ground image by accident.
    View,
}

impl Region {
    const ALL: [Self; 3] = [Self::Ground, Self::Navigation, Self::View];

    const fn css_suffix(self) -> &'static str {
        match self {
            Self::Ground => "ground",
            Self::Navigation => "navigation",
            Self::View => "view",
        }
    }

    /// What the region is painted with when a theme says nothing, matching the shipped look.
    #[allow(clippy::unnecessary_wraps)] // Kept optional so a region can be left unfilled later.
    const fn default_fill(self) -> Option<ColorToken> {
        match self {
            Self::Ground | Self::View => Some(ColorToken::Bg),
            Self::Navigation => Some(ColorToken::Panel),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PaintDocument {
    #[serde(default)]
    pub color: Option<ColorRef>,
    #[serde(default)]
    pub gradient: Option<GradientDocument>,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub fit: ImageFit,
    #[serde(default)]
    pub position: ImagePosition,
    /// A color laid over an image. Text-bearing regions need one so their text never sits on
    /// the raw image.
    #[serde(default)]
    pub tint: Option<ColorRef>,
    /// Backdrop blur, in pixels, applied to whatever shows through the region.
    #[serde(default)]
    pub blur: Option<f64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ImageFit {
    #[default]
    Cover,
    Contain,
    Tile,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ImagePosition {
    #[default]
    Center,
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl ImagePosition {
    const fn css(self) -> &'static str {
        match self {
            Self::Center => "center",
            Self::Top => "center top",
            Self::Bottom => "center bottom",
            Self::Left => "left center",
            Self::Right => "right center",
            Self::TopLeft => "left top",
            Self::TopRight => "right top",
            Self::BottomLeft => "left bottom",
            Self::BottomRight => "right bottom",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GradientKind {
    #[default]
    Linear,
    Radial,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct GradientDocument {
    #[serde(default)]
    pub kind: GradientKind,
    #[serde(default)]
    pub angle: Option<f64>,
    pub stops: Vec<GradientStopDocument>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum GradientStopDocument {
    Color(ColorRef),
    Placed(PlacedStop),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlacedStop {
    pub color: ColorRef,
    /// Percent along the gradient, 0 to 100.
    pub at: f64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ShadowsDocument {
    #[serde(default)]
    pub floating: Option<Vec<ShadowLayer>>,
    #[serde(default)]
    pub sticky: Option<Vec<ShadowLayer>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ShadowLayer {
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub blur: f64,
    #[serde(default)]
    pub spread: f64,
    pub color: ColorRef,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RadiusDocument {
    pub xs: Option<f64>,
    pub sm: Option<f64>,
    pub md: Option<f64>,
    pub lg: Option<f64>,
    pub xl: Option<f64>,
    pub shell: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FontsDocument {
    #[serde(default)]
    pub ui: Option<FontChoice>,
    #[serde(default)]
    pub display: Option<FontChoice>,
}

/// An installed family name, or font files in the theme's folder.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FontChoice {
    One(String),
    Files(Vec<String>),
}

/// Parses and checks a theme's text.
///
/// # Errors
///
/// Returns a message naming the line, the column and what was wrong.
pub fn parse_document(text: &str) -> Result<ThemeDocument, String> {
    let document: ThemeDocument = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if document.version != THEME_VERSION {
        return Err(format!(
            "this theme says version {}, and this FontNest reads version {THEME_VERSION}",
            document.version
        ));
    }
    check_text("name", &document.name, MAX_NAME_CHARS)?;
    if let Some(description) = &document.description {
        if description.chars().count() > MAX_DESCRIPTION_CHARS {
            return Err(format!(
                "the description is longer than {MAX_DESCRIPTION_CHARS} characters"
            ));
        }
    }
    Ok(document)
}

fn check_text(field: &str, value: &str, limit: usize) -> Result<(), String> {
    let count = value.trim().chars().count();
    if count == 0 {
        return Err(format!("`{field}` is empty"));
    }
    if count > limit {
        return Err(format!("`{field}` is longer than {limit} characters"));
    }
    if value.chars().any(char::is_control) {
        return Err(format!("`{field}` contains control characters"));
    }
    Ok(())
}

// ----- Resolving ------------------------------------------------------------------------------

/// What a theme's images and font files turn into once Rust has read and checked them.
pub trait ThemeAssets {
    /// Reads, validates and registers an image named relative to the theme's folder.
    ///
    /// # Errors
    ///
    /// Says why the image cannot be used.
    fn image(&mut self, relative: &str) -> Result<LoadedImage, String>;

    /// Reads, validates and registers a font file named relative to the theme's folder.
    ///
    /// # Errors
    ///
    /// Says why the font cannot be used.
    fn font(&mut self, relative: &str) -> Result<LoadedFont, String>;
}

#[derive(Debug, Clone)]
pub struct LoadedImage {
    pub url: String,
    /// The darkest and lightest colors in the image measured at a small size, which is close to
    /// what a blurred region shows and is what contrast is checked against.
    pub darkest: Color,
    pub lightest: Color,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct ThemeFontFace {
    /// The synthetic family the face is registered under.
    pub family: String,
    pub url: String,
    pub weight: String,
    pub style: String,
}

#[derive(Debug, Clone)]
pub struct LoadedFont {
    pub face: ThemeFontFace,
}

/// A theme ready for the web view: the stylesheet to apply and the font faces it names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct ResolvedTheme {
    pub id: String,
    pub name: String,
    pub coverage: ThemeCoverage,
    /// Generated by Rust from typed values. Empty for the shipped theme.
    pub css: String,
    pub fonts: Vec<ThemeFontFace>,
    /// Each appearance's resolved colors by token name, for mods.
    #[ts(type = "Record<string, string>")]
    pub light_colors: BTreeMap<String, String>,
    #[ts(type = "Record<string, string>")]
    pub dark_colors: BTreeMap<String, String>,
}

/// The shipped theme, which needs no stylesheet of its own.
#[must_use]
pub fn builtin_theme() -> ResolvedTheme {
    let shipped = shipped_tokens();
    ResolvedTheme {
        id: BUILTIN_THEME_ID.to_owned(),
        name: "Quiet Ledger".to_owned(),
        coverage: ThemeCoverage::Both,
        css: String::new(),
        fonts: Vec::new(),
        light_colors: shipped.light.by_document_name(),
        dark_colors: shipped.dark.by_document_name(),
    }
}

struct ResolvedPaint {
    css: String,
    /// Colors that can end up behind text in this region.
    backdrops: Vec<Color>,
    blur: Option<f64>,
}

/// Turns a checked document into CSS, refusing it if text would be unreadable anywhere.
///
/// # Errors
///
/// Returns every problem found, each in a sentence the theme's author can act on.
pub fn resolve(
    id: &str,
    document: &ThemeDocument,
    assets: &mut dyn ThemeAssets,
) -> Result<ResolvedTheme, Vec<String>> {
    let shipped = shipped_tokens();
    let mut problems = Vec::new();
    let mut css = String::new();
    let mut colors_by_appearance = BTreeMap::new();

    for appearance in Appearance::BOTH {
        let section = match appearance {
            Appearance::Light => &document.light,
            Appearance::Dark => &document.dark,
        };
        let tokens = shipped
            .for_appearance(appearance)
            .with_overrides(&section.colors);
        let mut block = String::new();
        for token in ColorToken::ALL {
            if let Some(color) = section.colors.get(&token) {
                let _ = writeln!(block, "  --color-{}: {};", token.css_suffix(), color.css());
            }
        }

        let mut region_backdrops: BTreeMap<Region, Vec<Color>> = BTreeMap::new();
        let ground = paint_region(Region::Ground, section, &tokens, &[], assets, &mut problems);
        let ground_backdrops = ground.as_ref().map_or_else(
            || vec![tokens.get(ColorToken::Bg)],
            |paint| paint.backdrops.clone(),
        );
        for region in Region::ALL {
            let painted = if region == Region::Ground {
                ground.as_ref().map(|paint| ResolvedPaint {
                    css: paint.css.clone(),
                    backdrops: paint.backdrops.clone(),
                    blur: paint.blur,
                })
            } else {
                paint_region(
                    region,
                    section,
                    &tokens,
                    &ground_backdrops,
                    assets,
                    &mut problems,
                )
            };
            let backdrops = match &painted {
                Some(paint) => paint.backdrops.clone(),
                None => match region.default_fill() {
                    Some(token) => vec![tokens.get(token).over(ground_backdrops[0])],
                    None => ground_backdrops.clone(),
                },
            };
            if let Some(paint) = painted {
                let _ = writeln!(block, "  --paint-{}: {};", region.css_suffix(), paint.css);
                if let Some(blur) = paint.blur {
                    let _ = writeln!(
                        block,
                        "  --blur-{}: blur({}px);",
                        region.css_suffix(),
                        number(blur)
                    );
                }
            }
            region_backdrops.insert(region, backdrops);
        }

        check_contrast(appearance, &tokens, &region_backdrops, &mut problems);
        write_shadows(&mut block, &section.shadow, &mut problems);

        if !block.is_empty() {
            let _ = write!(
                css,
                "html:root[data-theme='{}'] {{\n{block}  color: var(--color-text);\n}}\n",
                appearance.css_name()
            );
        }
        colors_by_appearance.insert(appearance, tokens.by_document_name());
    }

    let mut shared = String::new();
    write_radius(&mut shared, &document.radius, &mut problems);
    write_spacing(&mut shared, document.spacing, &mut problems);
    let fonts = write_fonts(&mut shared, &document.fonts, shipped, assets, &mut problems);
    if !shared.is_empty() {
        let _ = write!(css, "html:root {{\n{shared}}}\n");
    }

    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(ResolvedTheme {
        id: id.to_owned(),
        name: document.name.trim().to_owned(),
        coverage: document.appearance,
        css,
        fonts,
        light_colors: colors_by_appearance
            .remove(&Appearance::Light)
            .unwrap_or_default(),
        dark_colors: colors_by_appearance
            .remove(&Appearance::Dark)
            .unwrap_or_default(),
    })
}

fn paint_region(
    region: Region,
    section: &AppearanceDocument,
    tokens: &TokenSet,
    ground: &[Color],
    assets: &mut dyn ThemeAssets,
    problems: &mut Vec<String>,
) -> Option<ResolvedPaint> {
    let paint = section.paint.get(&region)?;
    let name = region_label(region);
    let fills = [
        paint.color.is_some(),
        paint.gradient.is_some(),
        paint.image.is_some(),
    ]
    .into_iter()
    .filter(|set| *set)
    .count();
    if fills > 1 {
        problems.push(format!(
            "the {name} paint sets more than one of color, gradient and image"
        ));
        return None;
    }
    if paint.tint.is_some() && paint.image.is_none() {
        problems.push(format!("the {name} paint has a tint but no image to tint"));
    }
    let blur = match paint.blur {
        Some(blur) if !(0.0..=64.0).contains(&blur) || !blur.is_finite() => {
            problems.push(format!("the {name} blur must be between 0 and 64 pixels"));
            None
        }
        other => other,
    };
    // A region shows the ground through any translucency; the ground itself sits on the
    // window's own background color.
    let behind: Vec<Color> = if ground.is_empty() {
        vec![tokens.get(ColorToken::Bg)]
    } else {
        ground.to_vec()
    };
    let fallback = tokens.get(ColorToken::Bg);

    let (css, backdrops) = if let Some(color) = paint.color {
        let resolved = color.resolve(tokens);
        (color.css(), composite_all(resolved, &behind))
    } else if let Some(gradient) = &paint.gradient {
        match gradient_css(gradient, tokens) {
            Ok((css, samples)) => {
                let backdrops = samples
                    .into_iter()
                    .flat_map(|sample| composite_all(sample, &behind))
                    .collect();
                (css, backdrops)
            }
            Err(problem) => {
                problems.push(format!("the {name} gradient {problem}"));
                return None;
            }
        }
    } else if let Some(image) = &paint.image {
        let loaded = match assets.image(image) {
            Ok(loaded) => loaded,
            Err(problem) => {
                problems.push(format!("the {name} image `{image}` {problem}"));
                return None;
            }
        };
        if region != Region::Ground && paint.tint.is_none() {
            problems.push(format!(
                "the {name} has text on it, so its image needs a `tint` color laid over it"
            ));
            return None;
        }
        let mut layers = String::new();
        let mut backdrops = Vec::new();
        for extreme in [loaded.darkest, loaded.lightest] {
            let shown = extreme.over(fallback);
            match paint.tint {
                Some(tint) => backdrops.push(tint.resolve(tokens).over(shown)),
                None => backdrops.push(shown),
            }
        }
        if let Some(tint) = paint.tint {
            let tint = tint.css();
            let _ = write!(layers, "linear-gradient({tint}, {tint}), ");
        }
        let (size, repeat) = match paint.fit {
            ImageFit::Cover => ("cover", "no-repeat"),
            ImageFit::Contain => ("contain", "no-repeat"),
            ImageFit::Tile => ("auto", "repeat"),
        };
        let _ = write!(
            layers,
            "url(\"{}\") {} / {size} {repeat}, var(--color-bg)",
            loaded.url,
            paint.position.css()
        );
        (layers, backdrops)
    } else {
        // Blur alone keeps the region's usual fill.
        let token = region.default_fill()?;
        let color = tokens.get(token);
        (ColorRef::Token(token).css(), composite_all(color, &behind))
    };
    Some(ResolvedPaint {
        css,
        backdrops,
        blur,
    })
}

fn composite_all(color: Color, behind: &[Color]) -> Vec<Color> {
    if color.is_opaque() {
        return vec![color];
    }
    behind
        .iter()
        .map(|&backdrop| color.over(backdrop))
        .collect()
}

fn gradient_css(
    gradient: &GradientDocument,
    tokens: &TokenSet,
) -> Result<(String, Vec<Color>), String> {
    let count = gradient.stops.len();
    if !(2..=MAX_GRADIENT_STOPS).contains(&count) {
        return Err(format!("needs between 2 and {MAX_GRADIENT_STOPS} stops"));
    }
    let mut stops = Vec::with_capacity(count);
    let mut previous = 0.0_f64;
    for (index, stop) in gradient.stops.iter().enumerate() {
        let (color, at) = match stop {
            GradientStopDocument::Color(color) => {
                #[allow(clippy::cast_precision_loss)] // At most eight stops.
                let at = index as f64 / (count - 1) as f64 * 100.0;
                (*color, at)
            }
            GradientStopDocument::Placed(placed) => (placed.color, placed.at),
        };
        if !(0.0..=100.0).contains(&at) || !at.is_finite() {
            return Err("stop positions must be between 0 and 100".to_owned());
        }
        if at < previous {
            return Err("stop positions must not go backwards".to_owned());
        }
        previous = at;
        stops.push((color, at));
    }
    let listed = stops
        .iter()
        .map(|(color, at)| format!("{} {}%", color.css(), number(*at)))
        .collect::<Vec<_>>()
        .join(", ");
    let css = match gradient.kind {
        GradientKind::Linear => {
            let angle = gradient.angle.unwrap_or(180.0);
            if !angle.is_finite() || !(-360.0..=360.0).contains(&angle) {
                return Err("angle must be between -360 and 360 degrees".to_owned());
            }
            format!("linear-gradient({}deg, {listed})", number(angle))
        }
        GradientKind::Radial => {
            if gradient.angle.is_some() {
                return Err("is radial, and a radial gradient has no angle".to_owned());
            }
            format!("radial-gradient(circle at center, {listed})")
        }
    };
    let mut samples = Vec::new();
    for pair in stops.windows(2) {
        let (from, to) = (pair[0].0.resolve(tokens), pair[1].0.resolve(tokens));
        for step in 0..=GRADIENT_SAMPLES_PER_SEGMENT {
            #[allow(clippy::cast_precision_loss)] // Sixteen steps.
            let t = step as f64 / GRADIENT_SAMPLES_PER_SEGMENT as f64;
            samples.push(from.mix(to, t));
        }
    }
    Ok((css, samples))
}

fn check_contrast(
    appearance: Appearance,
    tokens: &TokenSet,
    regions: &BTreeMap<Region, Vec<Color>>,
    problems: &mut Vec<String>,
) {
    let mode = appearance.css_name();
    let mut report = |subject: String, ratio: f64, needed: f64| {
        problems.push(format!(
            "in {mode} mode, {subject} has a contrast of {ratio:.2}:1 and needs {needed}:1"
        ));
    };

    // Text that sits straight on a region.
    for (region, backdrops) in regions {
        if *region == Region::Ground {
            continue;
        }
        for text_token in ColorToken::TEXT {
            let text = tokens.get(text_token);
            let ratio = backdrops
                .iter()
                .map(|&backdrop| contrast_ratio(text.over(backdrop), backdrop))
                .fold(f64::INFINITY, f64::min);
            if !meets(ratio, AA_TEXT) {
                report(
                    format!(
                        "`{}` text on the {}",
                        text_token.document_name(),
                        region_label(*region)
                    ),
                    ratio,
                    AA_TEXT,
                );
            }
        }
    }

    // Text on a surface, over anything that can show through the surface.
    let backdrops: Vec<Color> = regions.values().flatten().copied().collect();
    for surface_token in ColorToken::SURFACES {
        let surface = tokens.get(surface_token);
        for text_token in ColorToken::TEXT {
            let ratio = worst_contrast(tokens.get(text_token), surface, &backdrops);
            if !meets(ratio, AA_TEXT) {
                report(
                    format!(
                        "`{}` text on the `{}` color",
                        text_token.document_name(),
                        surface_token.document_name()
                    ),
                    ratio,
                    AA_TEXT,
                );
            }
        }
        for state in ColorToken::STATES {
            let ratio = worst_contrast(tokens.get(state), surface, &backdrops);
            if !meets(ratio, AA_LARGE_OR_UI) {
                report(
                    format!(
                        "`{}` on the `{}` color",
                        state.document_name(),
                        surface_token.document_name()
                    ),
                    ratio,
                    AA_LARGE_OR_UI,
                );
            }
        }
    }

    let accent = tokens.get(ColorToken::Accent);
    let ratio = worst_contrast(tokens.get(ColorToken::AccentInk), accent, &backdrops);
    if !meets(ratio, AA_TEXT) {
        report(
            "`accentInk` on the `accent` color".to_owned(),
            ratio,
            AA_TEXT,
        );
    }
    for surface_token in [ColorToken::Bg, ColorToken::Surface, ColorToken::Panel] {
        let ratio = worst_contrast(
            tokens.get(ColorToken::Focus),
            tokens.get(surface_token),
            &backdrops,
        );
        if !meets(ratio, AA_LARGE_OR_UI) {
            report(
                format!(
                    "the `focus` ring on the `{}` color",
                    surface_token.document_name()
                ),
                ratio,
                AA_LARGE_OR_UI,
            );
        }
    }

    // A destructive action must never read as an ordinary one.
    let danger = tokens.get(ColorToken::Danger);
    if !reads_differently(danger, accent) {
        problems.push(format!(
            "in {mode} mode, `danger` is too close to `accent`; a destructive action has to look different from an ordinary one"
        ));
    }
}

/// Whether two colors are told apart by hue or by lightness.
fn reads_differently(first: Color, second: Color) -> bool {
    let (h1, s1) = hue_and_saturation(first);
    let (h2, s2) = hue_and_saturation(second);
    let hue_gap = (h1 - h2).abs().min(360.0 - (h1 - h2).abs());
    let both_colorful = s1 > 0.2 && s2 > 0.2;
    (both_colorful && hue_gap >= 30.0)
        || (s1 - s2).abs() > 0.25
        || contrast_ratio(first, second) >= 1.5
}

fn hue_and_saturation(color: Color) -> (f64, f64) {
    let (r, g, b) = (
        f64::from(color.r) / 255.0,
        f64::from(color.g) / 255.0,
        f64::from(color.b) / 255.0,
    );
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let saturation = if max <= f64::EPSILON {
        0.0
    } else {
        delta / max
    };
    if delta <= f64::EPSILON {
        return (0.0, saturation);
    }
    let hue = if (max - r).abs() <= f64::EPSILON {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if (max - g).abs() <= f64::EPSILON {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    (hue, saturation)
}

const fn region_label(region: Region) -> &'static str {
    match region {
        Region::Ground => "ground",
        Region::Navigation => "navigation",
        Region::View => "view area",
    }
}

fn write_shadows(block: &mut String, shadows: &ShadowsDocument, problems: &mut Vec<String>) {
    for (name, layers) in [("floating", &shadows.floating), ("sticky", &shadows.sticky)] {
        let Some(layers) = layers else { continue };
        if layers.is_empty() || layers.len() > MAX_SHADOW_LAYERS {
            problems.push(format!(
                "the {name} shadow needs between 1 and {MAX_SHADOW_LAYERS} layers"
            ));
            continue;
        }
        let mut parts = Vec::with_capacity(layers.len());
        for layer in layers {
            let lengths = [layer.x, layer.y, layer.blur, layer.spread];
            if lengths
                .iter()
                .any(|value| !value.is_finite() || value.abs() > 128.0)
                || layer.blur < 0.0
            {
                problems.push(format!(
                    "the {name} shadow has an offset, blur or spread outside -128 to 128 pixels"
                ));
                continue;
            }
            parts.push(format!(
                "{}px {}px {}px {}px {}",
                number(layer.x),
                number(layer.y),
                number(layer.blur),
                number(layer.spread),
                layer.color.css()
            ));
        }
        let _ = writeln!(block, "  --shadow-{name}: {};", parts.join(", "));
    }
}

fn write_radius(shared: &mut String, radius: &RadiusDocument, problems: &mut Vec<String>) {
    for (name, value) in [
        ("xs", radius.xs),
        ("sm", radius.sm),
        ("md", radius.md),
        ("lg", radius.lg),
        ("xl", radius.xl),
        ("shell", radius.shell),
    ] {
        let Some(value) = value else { continue };
        if !value.is_finite() || !(0.0..=48.0).contains(&value) {
            problems.push(format!("radius `{name}` must be between 0 and 48 pixels"));
            continue;
        }
        let _ = writeln!(shared, "  --radius-{name}: {}px;", number(value));
    }
}

/// The shipped spacing scale, which `spacing` multiplies.
const SPACE_SCALE: [(&str, f64); 7] = [
    ("xs", 4.0),
    ("sm", 8.0),
    ("md", 12.0),
    ("lg", 16.0),
    ("xl", 20.0),
    ("2xl", 24.0),
    ("3xl", 32.0),
];

fn write_spacing(shared: &mut String, spacing: Option<f64>, problems: &mut Vec<String>) {
    let Some(scale) = spacing else { return };
    if !scale.is_finite() || !(0.75..=1.5).contains(&scale) {
        problems.push("`spacing` must be between 0.75 and 1.5".to_owned());
        return;
    }
    for (name, base) in SPACE_SCALE {
        let _ = writeln!(
            shared,
            "  --space-{name}: {}px;",
            number((base * scale).round())
        );
    }
}

fn write_fonts(
    shared: &mut String,
    fonts: &FontsDocument,
    shipped: &ShippedTokens,
    assets: &mut dyn ThemeAssets,
    problems: &mut Vec<String>,
) -> Vec<ThemeFontFace> {
    let mut faces = Vec::new();
    for (role, choice, fallback) in [
        ("ui", &fonts.ui, shipped.font_ui.as_str()),
        ("display", &fonts.display, shipped.font_display.as_str()),
    ] {
        let Some(choice) = choice else { continue };
        let family = match choice {
            FontChoice::One(value) if is_font_file(value) => load_fonts(
                role,
                std::slice::from_ref(value),
                assets,
                &mut faces,
                problems,
            ),
            FontChoice::One(family) => match family_name(family) {
                Ok(family) => Some(family),
                Err(problem) => {
                    problems.push(format!("the {role} font {problem}"));
                    None
                }
            },
            FontChoice::Files(files) => load_fonts(role, files, assets, &mut faces, problems),
        };
        if let Some(family) = family {
            let _ = writeln!(shared, "  --font-{role}: \"{family}\", {fallback};");
        }
    }
    faces
}

fn load_fonts(
    role: &str,
    files: &[String],
    assets: &mut dyn ThemeAssets,
    faces: &mut Vec<ThemeFontFace>,
    problems: &mut Vec<String>,
) -> Option<String> {
    if files.is_empty() || files.len() > MAX_FONT_FILES {
        problems.push(format!(
            "the {role} font lists between 1 and {MAX_FONT_FILES} files"
        ));
        return None;
    }
    let mut family = None;
    for file in files {
        if !is_font_file(file) {
            problems.push(format!(
                "the {role} font `{file}` is not a .ttf or .otf file"
            ));
            continue;
        }
        match assets.font(file) {
            Ok(loaded) => {
                // Every file of one role shares the first file's family, so weights stack.
                let shared_family = family.get_or_insert_with(|| loaded.face.family.clone());
                faces.push(ThemeFontFace {
                    family: shared_family.clone(),
                    ..loaded.face
                });
            }
            Err(problem) => problems.push(format!("the {role} font `{file}` {problem}")),
        }
    }
    family
}

fn is_font_file(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    std::path::Path::new(&lower)
        .extension()
        .is_some_and(|extension| extension == "ttf" || extension == "otf")
}

fn family_name(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    let count = trimmed.chars().count();
    if count == 0 || count > MAX_NAME_CHARS {
        return Err(format!(
            "family name must be between 1 and {MAX_NAME_CHARS} characters"
        ));
    }
    let allowed = |character: char| {
        character.is_alphanumeric() || matches!(character, ' ' | '-' | '_' | '.' | '&' | '\'')
    };
    if !trimmed.chars().all(allowed) {
        return Err("family name may use letters, digits, spaces and - _ . & ' only".to_owned());
    }
    Ok(trimmed.to_owned())
}

/// A number written the way CSS reads it, without a trailing `.0`.
fn number(value: f64) -> String {
    let rounded = (value * 1000.0).round() / 1000.0;
    let text = format!("{rounded}");
    text.strip_suffix(".0")
        .map_or(text.clone(), ToOwned::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoAssets;

    impl ThemeAssets for NoAssets {
        fn image(&mut self, _relative: &str) -> Result<LoadedImage, String> {
            Ok(LoadedImage {
                url: "http://fontnest-theme.localhost/0000000000000000000000000000000000000000"
                    .to_owned(),
                darkest: Color::opaque(10, 10, 12),
                lightest: Color::opaque(60, 55, 50),
            })
        }

        fn font(&mut self, relative: &str) -> Result<LoadedFont, String> {
            Ok(LoadedFont {
                face: ThemeFontFace {
                    family: format!("FontNestPreview-{}", relative.len()),
                    url: "http://fontnest-preview.localhost/x".to_owned(),
                    weight: "400".to_owned(),
                    style: "normal".to_owned(),
                },
            })
        }
    }

    fn resolve_text(text: &str) -> Result<ResolvedTheme, Vec<String>> {
        let document = parse_document(text).map_err(|error| vec![error])?;
        resolve("user:test", &document, &mut NoAssets)
    }

    #[test]
    fn the_shipped_stylesheet_declares_every_token_and_both_font_stacks() {
        let shipped = parse_shipped_stylesheet(SHIPPED_STYLESHEET).expect("layout.css parses");
        assert_eq!(
            shipped.light.get(ColorToken::Bg),
            Color::opaque(0xf4, 0xf3, 0xef)
        );
        assert_eq!(
            shipped.dark.get(ColorToken::Bg),
            Color::opaque(0x11, 0x12, 0x10)
        );
        assert!(shipped.font_ui.starts_with("Geist"));
        assert!(shipped.font_display.contains("Instrument Serif"));
    }

    #[test]
    fn the_shipped_theme_passes_its_own_contrast_floor() {
        let theme = resolve_text(r#"{ "version": 1, "name": "Same as shipped" }"#);
        assert!(theme.is_ok(), "{theme:?}");
    }

    #[test]
    fn unknown_keys_and_tokens_are_errors_not_silence() {
        let typo = parse_document(r#"{ "version": 1, "name": "x", "colour": {} }"#);
        assert!(typo.unwrap_err().contains("unknown field `colour`"));
        let token = parse_document(
            r##"{ "version": 1, "name": "x", "dark": { "colors": { "txt": "#ffffff" } } }"##,
        );
        assert!(token.unwrap_err().contains("txt"));
        let newer = parse_document(r#"{ "version": 2, "name": "x" }"#);
        assert!(newer.unwrap_err().contains("version 2"));
    }

    #[test]
    fn unreadable_text_is_refused_with_the_pair_named() {
        let problems = resolve_text(
            r##"{ "version": 1, "name": "Low", "light": { "colors": { "muted": "#bbbbbb" } } }"##,
        )
        .unwrap_err();
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("`muted` text on the `surface` color")),
            "{problems:?}"
        );
    }

    #[test]
    fn glass_over_a_dark_image_passes_and_over_a_bright_ground_does_not() {
        let glass = r##"{
            "version": 1, "name": "Glass", "appearance": "dark",
            "dark": {
                "colors": { "surface": "#14111ee6", "panel": "#120f1ae0" },
                "paint": {
                    "ground": { "image": "images/night.jpg" },
                    "navigation": { "color": "#0d0b12cc", "blur": 24 }
                }
            }
        }"##;
        let theme = resolve_text(glass).expect("dark glass over a dark image is readable");
        assert!(
            theme
                .css
                .contains("--paint-ground: url(\"http://fontnest-theme.localhost/")
        );
        assert!(theme.css.contains("--blur-navigation: blur(24px);"));

        let bright = glass.replace(r#""image": "images/night.jpg""#, r##""color": "#ffffff""##);
        let problems = resolve_text(&bright).unwrap_err();
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("in dark mode")),
            "{problems:?}"
        );
    }

    #[test]
    fn text_bearing_regions_need_a_tint_over_an_image() {
        let problems = resolve_text(
            r#"{ "version": 1, "name": "x", "dark": { "paint": { "navigation": { "image": "images/a.png" } } } }"#,
        )
        .unwrap_err();
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("needs a `tint`"))
        );
    }

    #[test]
    fn gradients_are_sampled_between_stops() {
        let theme = resolve_text(
            r##"{ "version": 1, "name": "x", "dark": { "paint": {
                "navigation": { "gradient": { "angle": 170, "stops": ["#1a1612", { "color": "panel", "at": 100 }] } }
            } } }"##,
        )
        .expect("a dark gradient behind light text");
        assert!(theme.css.contains(
            "--paint-navigation: linear-gradient(170deg, #1a1612 0%, var(--color-panel) 100%);"
        ));
    }

    #[test]
    fn fonts_radius_and_spacing_become_variables() {
        let theme = resolve_text(
            r#"{ "version": 1, "name": "x", "radius": { "md": 6 }, "spacing": 1.25,
                 "fonts": { "ui": ["fonts/A-Regular.ttf", "fonts/A-Bold.ttf"], "display": "Fraunces" } }"#,
        )
        .expect("valid");
        assert!(theme.css.contains("--radius-md: 6px;"));
        assert!(theme.css.contains("--space-md: 15px;"));
        assert!(
            theme
                .css
                .contains("--font-ui: \"FontNestPreview-19\", Geist")
        );
        assert!(
            theme
                .css
                .contains("--font-display: \"Fraunces\", 'Instrument Serif'")
        );
        assert_eq!(theme.fonts.len(), 2);
        assert!(
            theme
                .fonts
                .iter()
                .all(|face| face.family == "FontNestPreview-19")
        );
    }

    #[test]
    fn out_of_range_values_are_refused() {
        let problems =
            resolve_text(r#"{ "version": 1, "name": "x", "radius": { "md": 400 }, "spacing": 3 }"#)
                .unwrap_err();
        assert_eq!(problems.len(), 2, "{problems:?}");
        let font = resolve_text(r#"{ "version": 1, "name": "x", "fonts": { "ui": "Bad\"; }" } }"#)
            .unwrap_err();
        assert!(font[0].contains("family name"));
    }

    #[test]
    fn danger_has_to_read_differently_from_the_accent() {
        let problems = resolve_text(
            r##"{ "version": 1, "name": "x", "light": { "colors": { "danger": "#33352f" } } }"##,
        )
        .unwrap_err();
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("too close to `accent`")),
            "{problems:?}"
        );
    }
}

//! `keys.json` and the commands it binds.
//!
//! Every action the interface offers to keys, the command palette and mods has one `CommandId`.
//! The defaults below apply unless `keys.json` rebinds them; binding a chord to `null` frees it.
//! One chord is reserved and cannot be rebound: Ctrl+Alt+Shift+Escape puts the shipped theme,
//! layout and keys back, so a customization can never leave the person without a way out.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub const KEYS_VERSION: u32 = 1;
pub const RESET_CHORD: &str = "ctrl+alt+shift+escape";
const MAX_BINDINGS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum CommandId {
    #[serde(rename = "palette.open")]
    PaletteOpen,
    #[serde(rename = "library.focusSearch")]
    LibraryFocusSearch,
    #[serde(rename = "library.clearSearch")]
    LibraryClearSearch,
    #[serde(rename = "view.library")]
    ViewLibrary,
    #[serde(rename = "view.discover")]
    ViewDiscover,
    #[serde(rename = "view.duplicates")]
    ViewDuplicates,
    #[serde(rename = "view.preview")]
    ViewPreview,
    #[serde(rename = "view.settings")]
    ViewSettings,
    #[serde(rename = "view.whatsNew")]
    ViewWhatsNew,
    #[serde(rename = "catalogue.rescan")]
    CatalogueRescan,
    #[serde(rename = "fonts.import")]
    FontsImport,
    #[serde(rename = "fonts.previewFile")]
    FontsPreviewFile,
    #[serde(rename = "selection.togglePinned")]
    SelectionTogglePinned,
    #[serde(rename = "sidebar.toggle")]
    SidebarToggle,
    #[serde(rename = "controls.toggle")]
    ControlsToggle,
    #[serde(rename = "appearance.toggle")]
    AppearanceToggle,
    #[serde(rename = "theme.next")]
    ThemeNext,
    #[serde(rename = "theme.previous")]
    ThemePrevious,
    #[serde(rename = "layout.next")]
    LayoutNext,
    #[serde(rename = "layout.previous")]
    LayoutPrevious,
    #[serde(rename = "customize.openFolder")]
    CustomizeOpenFolder,
    #[serde(rename = "customize.reset")]
    CustomizeReset,
    #[serde(rename = "mods.reload")]
    ModsReload,
}

impl CommandId {
    #[cfg(test)]
    pub const ALL: [Self; 23] = [
        Self::PaletteOpen,
        Self::LibraryFocusSearch,
        Self::LibraryClearSearch,
        Self::ViewLibrary,
        Self::ViewDiscover,
        Self::ViewDuplicates,
        Self::ViewPreview,
        Self::ViewSettings,
        Self::ViewWhatsNew,
        Self::CatalogueRescan,
        Self::FontsImport,
        Self::FontsPreviewFile,
        Self::SelectionTogglePinned,
        Self::SidebarToggle,
        Self::ControlsToggle,
        Self::AppearanceToggle,
        Self::ThemeNext,
        Self::ThemePrevious,
        Self::LayoutNext,
        Self::LayoutPrevious,
        Self::CustomizeOpenFolder,
        Self::CustomizeReset,
        Self::ModsReload,
    ];

    /// Whether a mod may ask for this command from a click handler.
    ///
    /// Font-changing commands are on the list because all they do is open the same review the
    /// person would open themselves; nothing is installed until they confirm there. Commands that
    /// change the person's own setup (theme, layout, reset, the customization folder) are not.
    #[must_use]
    pub const fn requestable_by_mods(self) -> bool {
        match self {
            Self::PaletteOpen
            | Self::LibraryFocusSearch
            | Self::LibraryClearSearch
            | Self::ViewLibrary
            | Self::ViewDiscover
            | Self::ViewDuplicates
            | Self::ViewPreview
            | Self::ViewSettings
            | Self::ViewWhatsNew
            | Self::CatalogueRescan
            | Self::FontsImport
            | Self::FontsPreviewFile
            | Self::SelectionTogglePinned
            | Self::SidebarToggle
            | Self::ControlsToggle => true,
            Self::AppearanceToggle
            | Self::ThemeNext
            | Self::ThemePrevious
            | Self::LayoutNext
            | Self::LayoutPrevious
            | Self::CustomizeOpenFolder
            | Self::CustomizeReset
            | Self::ModsReload => false,
        }
    }

    /// The name documents use.
    #[cfg(test)]
    #[must_use]
    pub fn document_name(self) -> String {
        serde_json::to_value(self)
            .ok()
            .and_then(|value| value.as_str().map(ToOwned::to_owned))
            .unwrap_or_default()
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        serde_json::from_value(serde_json::Value::String(name.to_owned())).ok()
    }
}

/// A normalized key chord: modifiers in a fixed order, then one key, all lowercase.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, TS)]
#[ts(export, export_to = "../../src/lib/bindings/", type = "string")]
pub struct KeyChord(String);

impl KeyChord {
    /// Parses a chord such as `Ctrl+Shift+L`, `/` or `alt+f4`.
    ///
    /// # Errors
    ///
    /// Says what is wrong with the chord.
    pub fn parse(text: &str) -> Result<Self, String> {
        let lower = text.trim().to_lowercase();
        if lower.is_empty() || lower.chars().count() > 40 {
            return Err(format!("`{text}` is not a key chord"));
        }
        // `ctrl++` binds the plus key, so split on `+` only between non-empty parts.
        let mut parts: Vec<&str> = Vec::new();
        let mut rest = lower.as_str();
        while let Some(index) = rest.find('+') {
            if index == 0 {
                break;
            }
            parts.push(&rest[..index]);
            rest = &rest[index + 1..];
        }
        parts.push(rest);
        let (key, modifiers) = parts
            .split_last()
            .ok_or_else(|| format!("`{text}` has no key"))?;
        let (mut ctrl, mut alt, mut shift, mut meta) = (false, false, false, false);
        for modifier in modifiers {
            let flag = match *modifier {
                "ctrl" | "control" => &mut ctrl,
                "alt" | "option" => &mut alt,
                "shift" => &mut shift,
                "meta" | "cmd" | "command" | "win" | "super" => &mut meta,
                other => {
                    return Err(format!(
                        "`{other}` in `{text}` is not a modifier; use ctrl, alt, shift or meta"
                    ));
                }
            };
            if *flag {
                return Err(format!("`{text}` names the same modifier twice"));
            }
            *flag = true;
        }
        let key = normalize_key(key)
            .ok_or_else(|| format!("`{key}` in `{text}` is not a key FontNest knows"))?;
        let mut chord = String::new();
        for (on, name) in [
            (ctrl, "ctrl"),
            (alt, "alt"),
            (shift, "shift"),
            (meta, "meta"),
        ] {
            if on {
                chord.push_str(name);
                chord.push('+');
            }
        }
        chord.push_str(&key);
        Ok(Self(chord))
    }

    #[cfg(test)]
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for KeyChord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

fn normalize_key(key: &str) -> Option<String> {
    let named = match key {
        "esc" | "escape" => "escape",
        "enter" | "return" => "enter",
        "tab" => "tab",
        "space" | " " => "space",
        "backspace" => "backspace",
        "delete" | "del" => "delete",
        "up" | "arrowup" => "arrowup",
        "down" | "arrowdown" => "arrowdown",
        "left" | "arrowleft" => "arrowleft",
        "right" | "arrowright" => "arrowright",
        "home" => "home",
        "end" => "end",
        "pageup" => "pageup",
        "pagedown" => "pagedown",
        "insert" => "insert",
        "plus" => "+",
        _ => "",
    };
    if !named.is_empty() {
        return Some(named.to_owned());
    }
    if let Some(number) = key
        .strip_prefix('f')
        .and_then(|rest| rest.parse::<u8>().ok())
    {
        return (1..=24).contains(&number).then(|| format!("f{number}"));
    }
    let mut characters = key.chars();
    match (characters.next(), characters.next()) {
        (Some(character), None) if !character.is_control() && !character.is_whitespace() => {
            Some(character.to_string())
        }
        _ => None,
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct KeysDocument {
    pub version: u32,
    #[serde(default, rename = "$schema")]
    #[allow(dead_code)]
    // Accepted so editors can point at a schema; FontNest does not read it.
    pub schema: Option<String>,
    #[serde(default)]
    pub bindings: BTreeMap<String, Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct KeyBinding {
    pub chord: KeyChord,
    pub command: CommandId,
    /// Whether this binding comes from `keys.json` rather than the defaults.
    pub custom: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct ResolvedKeys {
    pub bindings: Vec<KeyBinding>,
    /// Problems in `keys.json` that did not stop the rest of it applying.
    pub warnings: Vec<String>,
}

const DEFAULT_BINDINGS: [(&str, CommandId); 14] = [
    ("/", CommandId::LibraryFocusSearch),
    ("escape", CommandId::LibraryClearSearch),
    ("ctrl+k", CommandId::PaletteOpen),
    ("ctrl+1", CommandId::ViewLibrary),
    ("ctrl+2", CommandId::ViewDiscover),
    ("ctrl+3", CommandId::ViewDuplicates),
    ("ctrl+,", CommandId::ViewSettings),
    ("ctrl+b", CommandId::SidebarToggle),
    ("ctrl+alt+b", CommandId::ControlsToggle),
    ("ctrl+o", CommandId::FontsPreviewFile),
    ("ctrl+shift+l", CommandId::LayoutNext),
    ("ctrl+shift+t", CommandId::ThemeNext),
    ("ctrl+shift+d", CommandId::AppearanceToggle),
    (RESET_CHORD, CommandId::CustomizeReset),
];

/// The defaults with nothing customized.
#[must_use]
pub fn default_keys() -> ResolvedKeys {
    resolve(None)
}

/// Parses `keys.json`.
///
/// # Errors
///
/// Returns a message for a document that cannot be read at all. Problems with single bindings
/// are warnings on the result instead, so one typo does not undo every other binding.
pub fn parse(text: &str) -> Result<ResolvedKeys, String> {
    let document: KeysDocument = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if document.version != KEYS_VERSION {
        return Err(format!(
            "keys.json says version {}, and this FontNest reads version {KEYS_VERSION}",
            document.version
        ));
    }
    if document.bindings.len() > MAX_BINDINGS {
        return Err(format!(
            "keys.json can hold at most {MAX_BINDINGS} bindings"
        ));
    }
    Ok(resolve(Some(&document)))
}

fn resolve(document: Option<&KeysDocument>) -> ResolvedKeys {
    let reset = KeyChord(RESET_CHORD.to_owned());
    let mut bindings: BTreeMap<KeyChord, (CommandId, bool)> = DEFAULT_BINDINGS
        .iter()
        .filter_map(|(chord, command)| {
            KeyChord::parse(chord)
                .ok()
                .map(|chord| (chord, (*command, false)))
        })
        .collect();
    let mut warnings = Vec::new();
    let mut seen: BTreeMap<KeyChord, String> = BTreeMap::new();

    for (written, command) in document
        .map(|document| &document.bindings)
        .into_iter()
        .flatten()
    {
        let chord = match KeyChord::parse(written) {
            Ok(chord) => chord,
            Err(problem) => {
                warnings.push(problem);
                continue;
            }
        };
        if chord == reset {
            warnings.push(format!(
                "`{written}` is reserved for putting the shipped theme, layout and keys back, and can't be rebound"
            ));
            continue;
        }
        if let Some(first) = seen.insert(chord.clone(), written.clone()) {
            warnings.push(format!(
                "`{first}` and `{written}` are the same chord; only the last one applies"
            ));
        }
        match command {
            None => {
                bindings.remove(&chord);
            }
            Some(name) => match CommandId::parse(name) {
                Some(CommandId::CustomizeReset) => warnings.push(
                    "`customize.reset` stays on its reserved chord and can't be bound elsewhere"
                        .to_owned(),
                ),
                Some(command) => {
                    bindings.insert(chord, (command, true));
                }
                None => warnings.push(format!("`{name}` is not a FontNest command")),
            },
        }
    }

    ResolvedKeys {
        bindings: bindings
            .into_iter()
            .map(|(chord, (command, custom))| KeyBinding {
                chord,
                command,
                custom,
            })
            .collect(),
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords_normalize_their_spelling_and_order() {
        assert_eq!(
            KeyChord::parse("Shift+Ctrl+L").unwrap().as_str(),
            "ctrl+shift+l"
        );
        assert_eq!(KeyChord::parse("ctrl++").unwrap().as_str(), "ctrl++");
        assert_eq!(KeyChord::parse("Esc").unwrap().as_str(), "escape");
        assert_eq!(KeyChord::parse("cmd+F12").unwrap().as_str(), "meta+f12");
        for bad in ["", "ctrl+", "hyper+k", "ctrl+ctrl+k", "ctrl+enterr", "f30"] {
            assert!(KeyChord::parse(bad).is_err(), "{bad} should be refused");
        }
    }

    #[test]
    fn every_command_round_trips_through_its_document_name() {
        for command in CommandId::ALL {
            assert_eq!(CommandId::parse(&command.document_name()), Some(command));
        }
    }

    #[test]
    fn the_defaults_keep_slash_for_search_and_the_reset_chord() {
        let keys = default_keys();
        let find = |chord: &str| {
            keys.bindings
                .iter()
                .find(|binding| binding.chord.as_str() == chord)
                .map(|binding| binding.command)
        };
        assert_eq!(find("/"), Some(CommandId::LibraryFocusSearch));
        assert_eq!(find(RESET_CHORD), Some(CommandId::CustomizeReset));
    }

    #[test]
    fn custom_bindings_override_free_and_warn() {
        let keys = parse(
            r#"{ "version": 1, "bindings": {
            "ctrl+k": null,
            "Ctrl+P": "palette.open",
            "ctrl+p": "view.discover",
            "ctrl+alt+shift+escape": "view.library",
            "ctrl+j": "no.such.command",
            "ctrl+q": "customize.reset"
        } }"#,
        )
        .expect("readable");
        let find = |chord: &str| {
            keys.bindings
                .iter()
                .find(|binding| binding.chord.as_str() == chord)
                .map(|binding| binding.command)
        };
        assert_eq!(find("ctrl+k"), None);
        assert!(find("ctrl+p").is_some());
        assert_eq!(find(RESET_CHORD), Some(CommandId::CustomizeReset));
        assert_eq!(keys.warnings.len(), 4, "{:?}", keys.warnings);
    }

    #[test]
    fn mods_cannot_request_changes_to_the_persons_setup() {
        assert!(CommandId::FontsImport.requestable_by_mods());
        assert!(!CommandId::CustomizeReset.requestable_by_mods());
        assert!(!CommandId::ThemeNext.requestable_by_mods());
    }
}

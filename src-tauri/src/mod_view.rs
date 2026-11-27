//! The panel a mod describes, checked before the web view draws it.
//!
//! A mod's `render` returns a tree of plain objects built with the `fontnest` module's helpers.
//! It arrives here as JSON and is parsed by hand against a closed list of node types, so an
//! unknown node, an unknown property or a value of the wrong kind is an error that names where in
//! the tree it was. Colors are turned into CSS here, from typed values. Nothing the mod wrote
//! reaches the web view as markup or as a style string.
//!
//! Mods may use raw hex colors as well as theme colors. Text whose contrast falls below WCAG AA
//! against its background is reported as a warning rather than refused: a mod is one panel the
//! person chose to install, and the fixed surfaces never take a mod's colors.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::{Map, Value};
use ts_rs::TS;

use crate::customize_color::{AA_LARGE_OR_UI, AA_TEXT, Color, contrast_ratio, meets};
use crate::customize_theme::{Appearance, ColorRef, ColorToken, TokenSet};
use crate::font_identity::{IdentityKind, is_well_formed};

pub const MAX_NODES: usize = 1500;
const MAX_DEPTH: usize = 24;
const MAX_TEXT_CHARS: usize = 2000;
const MAX_LABEL_CHARS: usize = 120;
const MAX_ACTION_CHARS: usize = 64;

const ICONS: [&str; 28] = [
    "alert",
    "bookmark",
    "check",
    "chevron",
    "close",
    "copy",
    "cut",
    "duplicates",
    "filter",
    "folder",
    "font",
    "library",
    "maximize",
    "minimize",
    "moon",
    "monitor",
    "more",
    "paste",
    "plus",
    "refresh",
    "restore",
    "search",
    "select-all",
    "settings",
    "sidebar",
    "sparkle",
    "sun",
    "upload",
];

/// A color for both appearances, already CSS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct ModColor {
    pub light: String,
    pub dark: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum TextSize {
    Micro,
    Label,
    Body,
    Title,
    Heading,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Ghost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum Alignment {
    Start,
    Center,
    End,
    Stretch,
    Between,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct BoxStyle {
    pub gap: Option<u32>,
    pub padding: Option<u32>,
    pub radius: Option<u32>,
    pub background: Option<ModColor>,
    pub border: Option<ModColor>,
    pub align: Option<Alignment>,
    pub justify: Option<Alignment>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum ModNode {
    Panel {
        title: Option<String>,
        subtitle: Option<String>,
        #[serde(flatten)]
        style: BoxStyle,
        children: Vec<ModNode>,
    },
    Column {
        #[serde(flatten)]
        style: BoxStyle,
        children: Vec<ModNode>,
    },
    #[serde(rename_all = "camelCase")]
    Row {
        id: Option<String>,
        on_click: Option<String>,
        selected: bool,
        #[serde(flatten)]
        style: BoxStyle,
        children: Vec<ModNode>,
    },
    List {
        label: Option<String>,
        children: Vec<ModNode>,
    },
    Text {
        text: String,
        size: TextSize,
        weight: Option<u16>,
        color: Option<ModColor>,
        mono: bool,
        truncate: bool,
    },
    #[serde(rename_all = "camelCase")]
    Button {
        id: String,
        label: String,
        on_click: String,
        variant: ButtonVariant,
        icon: Option<String>,
        disabled: bool,
    },
    #[serde(rename_all = "camelCase")]
    Chip {
        id: Option<String>,
        label: String,
        on_click: Option<String>,
        selected: bool,
    },
    #[serde(rename_all = "camelCase")]
    Toggle {
        id: String,
        label: String,
        checked: bool,
        on_change: String,
    },
    #[serde(rename_all = "camelCase")]
    Field {
        id: String,
        label: String,
        value: String,
        placeholder: Option<String>,
        on_input: Option<String>,
        on_submit: Option<String>,
        multiline: bool,
    },
    Specimen {
        family: String,
        text: Option<String>,
        size: u32,
        weight: Option<u16>,
        italic: bool,
    },
    Divider,
    Icon {
        name: String,
        size: u32,
        color: Option<ModColor>,
    },
    Spacer {
        size: u32,
    },
}

/// What kind of event a node answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EventKind {
    Click,
    Change,
    Input,
    Submit,
}

/// The actions a rendered tree declared, by node id, so an event naming anything else is refused.
pub type ActionTable = BTreeMap<(String, EventKind), String>;

#[derive(Debug, Clone, PartialEq)]
pub struct CheckedTree {
    pub root: ModNode,
    pub actions: ActionTable,
    pub warnings: Vec<String>,
}

struct Parser<'a> {
    nodes: usize,
    actions: ActionTable,
    ids: BTreeSet<String>,
    warnings: Vec<String>,
    appearance: Appearance,
    light: &'a TokenSet,
    dark: &'a TokenSet,
}

/// Parses and checks what a mod's `render` returned.
///
/// # Errors
///
/// Returns a message naming where in the tree the first problem is.
pub fn check(
    value: &Value,
    appearance: Appearance,
    light: &TokenSet,
    dark: &TokenSet,
) -> Result<CheckedTree, String> {
    let mut parser = Parser {
        nodes: 0,
        actions: ActionTable::new(),
        ids: BTreeSet::new(),
        warnings: Vec::new(),
        appearance,
        light,
        dark,
    };
    let tokens = parser.tokens();
    let base = tokens.get(ColorToken::Panel);
    let root = parser.node(value, "render()", 1, base)?;
    Ok(CheckedTree {
        root,
        actions: parser.actions,
        warnings: parser.warnings,
    })
}

impl Parser<'_> {
    fn tokens(&self) -> &TokenSet {
        match self.appearance {
            Appearance::Light => self.light,
            Appearance::Dark => self.dark,
        }
    }

    #[allow(clippy::too_many_lines)] // One arm per node type reads better than a table of closures.
    fn node(
        &mut self,
        value: &Value,
        path: &str,
        depth: usize,
        background: Color,
    ) -> Result<ModNode, String> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(format!("a panel can hold at most {MAX_NODES} nodes"));
        }
        if depth > MAX_DEPTH {
            return Err(format!(
                "{path}: panels can nest at most {MAX_DEPTH} levels deep"
            ));
        }
        if let Value::String(text) = value {
            // A bare string is shorthand for body text.
            return Ok(ModNode::Text {
                text: bounded(path, text, MAX_TEXT_CHARS)?,
                size: TextSize::Body,
                weight: None,
                color: None,
                mono: false,
                truncate: false,
            });
        }
        let object = value
            .as_object()
            .ok_or_else(|| format!("{path}: expected a node, found {}", kind_of(value)))?;
        let kind = object
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{path}: a node needs a `type`"))?;
        let path = format!("{path} ({kind})");
        let fields = Fields {
            object,
            path: &path,
        };
        match kind {
            "panel" => {
                fields.only(&[
                    "title",
                    "subtitle",
                    "children",
                    "gap",
                    "padding",
                    "radius",
                    "background",
                    "border",
                    "align",
                    "justify",
                ])?;
                let style = Self::box_style(&fields)?;
                let surface = self.surface(style.background.as_ref(), background);
                Ok(ModNode::Panel {
                    title: fields.text("title", MAX_LABEL_CHARS)?,
                    subtitle: fields.text("subtitle", MAX_LABEL_CHARS)?,
                    children: self.children(&fields, depth, surface)?,
                    style,
                })
            }
            "column" => {
                fields.only(&[
                    "children",
                    "gap",
                    "padding",
                    "radius",
                    "background",
                    "border",
                    "align",
                    "justify",
                ])?;
                let style = Self::box_style(&fields)?;
                let surface = self.surface(style.background.as_ref(), background);
                Ok(ModNode::Column {
                    children: self.children(&fields, depth, surface)?,
                    style,
                })
            }
            "row" => {
                fields.only(&[
                    "id",
                    "onClick",
                    "selected",
                    "children",
                    "gap",
                    "padding",
                    "radius",
                    "background",
                    "border",
                    "align",
                    "justify",
                ])?;
                let style = Self::box_style(&fields)?;
                let surface = self.surface(style.background.as_ref(), background);
                let id = fields.text("id", MAX_LABEL_CHARS)?;
                let on_click = fields.action("onClick")?;
                if on_click.is_some() && id.is_none() {
                    return Err(format!("{path}: a row with `onClick` needs an `id`"));
                }
                if let (Some(id), Some(action)) = (&id, &on_click) {
                    self.declare(&path, id, EventKind::Click, action)?;
                }
                Ok(ModNode::Row {
                    selected: fields.flag("selected")?,
                    children: self.children(&fields, depth, surface)?,
                    id,
                    on_click,
                    style,
                })
            }
            "list" => {
                fields.only(&["label", "children"])?;
                Ok(ModNode::List {
                    label: fields.text("label", MAX_LABEL_CHARS)?,
                    children: self.children(&fields, depth, background)?,
                })
            }
            "text" => {
                fields.only(&["text", "size", "weight", "color", "mono", "truncate"])?;
                let size = match fields.string("size")? {
                    None | Some("body") => TextSize::Body,
                    Some("micro") => TextSize::Micro,
                    Some("label") => TextSize::Label,
                    Some("title") => TextSize::Title,
                    Some("heading") => TextSize::Heading,
                    Some(other) => {
                        return Err(format!(
                            "{path}: `{other}` is not a text size; use micro, label, body, title or heading"
                        ));
                    }
                };
                let color = fields.color("color")?;
                let text = fields.required_text("text", MAX_TEXT_CHARS)?;
                self.check_text_contrast(&path, &text, color.as_ref(), background, size);
                Ok(ModNode::Text {
                    text,
                    size,
                    weight: fields
                        .whole("weight", 100, 900)?
                        .map(|weight| u16::try_from(weight).unwrap_or(400)),
                    color: color.map(Self::to_css),
                    mono: fields.flag("mono")?,
                    truncate: fields.flag("truncate")?,
                })
            }
            "button" => {
                fields.only(&["id", "label", "onClick", "variant", "icon", "disabled"])?;
                let id = fields.required_text("id", MAX_LABEL_CHARS)?;
                let on_click = fields
                    .action("onClick")?
                    .ok_or_else(|| format!("{path}: a button needs `onClick`"))?;
                self.declare(&path, &id, EventKind::Click, &on_click)?;
                let variant = match fields.string("variant")? {
                    None | Some("secondary") => ButtonVariant::Secondary,
                    Some("primary") => ButtonVariant::Primary,
                    Some("ghost") => ButtonVariant::Ghost,
                    Some(other) => {
                        return Err(format!(
                            "{path}: `{other}` is not a button variant; use primary, secondary or ghost"
                        ));
                    }
                };
                Ok(ModNode::Button {
                    label: fields.required_text("label", MAX_LABEL_CHARS)?,
                    icon: fields.icon("icon")?,
                    disabled: fields.flag("disabled")?,
                    id,
                    on_click,
                    variant,
                })
            }
            "chip" => {
                fields.only(&["id", "label", "onClick", "selected"])?;
                let id = fields.text("id", MAX_LABEL_CHARS)?;
                let on_click = fields.action("onClick")?;
                match (&id, &on_click) {
                    (Some(id), Some(action)) => {
                        self.declare(&path, id, EventKind::Click, action)?;
                    }
                    (None, Some(_)) => {
                        return Err(format!("{path}: a chip with `onClick` needs an `id`"));
                    }
                    _ => {}
                }
                Ok(ModNode::Chip {
                    label: fields.required_text("label", MAX_LABEL_CHARS)?,
                    selected: fields.flag("selected")?,
                    id,
                    on_click,
                })
            }
            "toggle" => {
                fields.only(&["id", "label", "checked", "onChange"])?;
                let id = fields.required_text("id", MAX_LABEL_CHARS)?;
                let on_change = fields
                    .action("onChange")?
                    .ok_or_else(|| format!("{path}: a toggle needs `onChange`"))?;
                self.declare(&path, &id, EventKind::Change, &on_change)?;
                Ok(ModNode::Toggle {
                    label: fields.required_text("label", MAX_LABEL_CHARS)?,
                    checked: fields.flag("checked")?,
                    id,
                    on_change,
                })
            }
            "field" => {
                fields.only(&[
                    "id",
                    "label",
                    "value",
                    "placeholder",
                    "onInput",
                    "onSubmit",
                    "multiline",
                ])?;
                let id = fields.required_text("id", MAX_LABEL_CHARS)?;
                let on_input = fields.action("onInput")?;
                let on_submit = fields.action("onSubmit")?;
                if let Some(action) = &on_input {
                    self.declare(&path, &id, EventKind::Input, action)?;
                }
                if let Some(action) = &on_submit {
                    self.declare(&path, &id, EventKind::Submit, action)?;
                }
                Ok(ModNode::Field {
                    label: fields.required_text("label", MAX_LABEL_CHARS)?,
                    value: fields.text("value", MAX_TEXT_CHARS)?.unwrap_or_default(),
                    placeholder: fields.text("placeholder", MAX_LABEL_CHARS)?,
                    multiline: fields.flag("multiline")?,
                    id,
                    on_input,
                    on_submit,
                })
            }
            "specimen" => {
                fields.only(&["family", "text", "size", "weight", "italic"])?;
                let family = fields.required_text("family", 64)?;
                if !is_well_formed(IdentityKind::Family, &family) {
                    return Err(format!(
                        "{path}: `family` must be a family id from ctx.catalogue"
                    ));
                }
                Ok(ModNode::Specimen {
                    family,
                    text: fields.text("text", 400)?,
                    size: fields.whole("size", 8, 200)?.unwrap_or(24),
                    weight: fields
                        .whole("weight", 1, 1000)?
                        .map(|weight| u16::try_from(weight).unwrap_or(400)),
                    italic: fields.flag("italic")?,
                })
            }
            "divider" => {
                fields.only(&[])?;
                Ok(ModNode::Divider)
            }
            "icon" => {
                fields.only(&["name", "size", "color"])?;
                let name = fields
                    .icon("name")?
                    .ok_or_else(|| format!("{path}: an icon needs a `name`"))?;
                let color = fields.color("color")?;
                Ok(ModNode::Icon {
                    name,
                    size: fields.whole("size", 12, 32)?.unwrap_or(16),
                    color: color.map(Self::to_css),
                })
            }
            "spacer" => {
                fields.only(&["size"])?;
                Ok(ModNode::Spacer {
                    size: fields.whole("size", 0, 96)?.unwrap_or(8),
                })
            }
            other => Err(format!(
                "{path}: `{other}` is not a node type; use panel, column, row, list, text, button, chip, toggle, field, specimen, divider, icon or spacer"
            )),
        }
    }

    fn children(
        &mut self,
        fields: &Fields<'_>,
        depth: usize,
        background: Color,
    ) -> Result<Vec<ModNode>, String> {
        let Some(children) = fields.object.get("children") else {
            return Ok(Vec::new());
        };
        let children = children
            .as_array()
            .ok_or_else(|| format!("{}: `children` must be a list", fields.path))?;
        children
            .iter()
            .enumerate()
            .filter(|(_, child)| !child.is_null() && child != &&Value::Bool(false))
            .map(|(index, child)| {
                self.node(
                    child,
                    &format!("{} > {}", fields.path, index + 1),
                    depth + 1,
                    background,
                )
            })
            .collect()
    }

    fn box_style(fields: &Fields<'_>) -> Result<BoxStyle, String> {
        let align = |key: &str| -> Result<Option<Alignment>, String> {
            Ok(match fields.string(key)? {
                None => None,
                Some("start") => Some(Alignment::Start),
                Some("center") => Some(Alignment::Center),
                Some("end") => Some(Alignment::End),
                Some("stretch") => Some(Alignment::Stretch),
                Some("between") => Some(Alignment::Between),
                Some(other) => {
                    return Err(format!("{}: `{other}` is not an alignment", fields.path));
                }
            })
        };
        Ok(BoxStyle {
            gap: fields.whole("gap", 0, 64)?,
            padding: fields.whole("padding", 0, 64)?,
            radius: fields.whole("radius", 0, 32)?,
            background: fields.color("background")?.map(Self::to_css),
            border: fields.color("border")?.map(Self::to_css),
            align: align("align")?,
            justify: align("justify")?,
        })
    }

    /// The color a node's children sit on.
    fn surface(&self, background: Option<&ModColor>, behind: Color) -> Color {
        background
            .and_then(|color| {
                let css = match self.appearance {
                    Appearance::Light => &color.light,
                    Appearance::Dark => &color.dark,
                };
                self.css_to_color(css)
            })
            .map_or(behind, |color| color.over(behind))
    }

    fn css_to_color(&self, css: &str) -> Option<Color> {
        if let Some(token) = css
            .strip_prefix("var(--color-")
            .and_then(|rest| rest.strip_suffix(')'))
        {
            return ColorToken::ALL
                .into_iter()
                .find(|candidate| candidate.css_suffix() == token)
                .map(|token| self.tokens().get(token));
        }
        Color::parse_hex(css).ok()
    }

    fn to_css(color: InputColor) -> ModColor {
        match color {
            InputColor::Same(color) => ModColor {
                light: color.css(),
                dark: color.css(),
            },
            InputColor::Pair { light, dark } => ModColor {
                light: light.css(),
                dark: dark.css(),
            },
        }
    }

    fn check_text_contrast(
        &mut self,
        path: &str,
        text: &str,
        color: Option<&InputColor>,
        background: Color,
        size: TextSize,
    ) {
        let tokens = self.tokens();
        let foreground = match color {
            None => tokens.get(ColorToken::Text),
            Some(InputColor::Same(color)) => color.resolve(tokens),
            Some(InputColor::Pair { light, dark }) => match self.appearance {
                Appearance::Light => light.resolve(tokens),
                Appearance::Dark => dark.resolve(tokens),
            },
        };
        let threshold = if size == TextSize::Heading {
            AA_LARGE_OR_UI
        } else {
            AA_TEXT
        };
        let ratio = contrast_ratio(foreground.over(background), background);
        if !meets(ratio, threshold) {
            let excerpt: String = text.chars().take(24).collect();
            self.warnings.push(format!(
                "{path}: \"{excerpt}\" has a contrast of {ratio:.2}:1 here and needs {threshold}:1 to stay readable"
            ));
        }
    }

    fn declare(
        &mut self,
        path: &str,
        id: &str,
        kind: EventKind,
        action: &str,
    ) -> Result<(), String> {
        if !self.ids.insert(format!("{kind:?}:{id}")) {
            return Err(format!("{path}: the id `{id}` is used by two controls"));
        }
        self.actions
            .insert((id.to_owned(), kind), action.to_owned());
        Ok(())
    }
}

/// A color as a mod writes it: one value for both appearances, or a pair.
#[derive(Debug, Clone, Copy)]
enum InputColor {
    Same(ColorRef),
    Pair { light: ColorRef, dark: ColorRef },
}

struct Fields<'a> {
    object: &'a Map<String, Value>,
    path: &'a str,
}

impl Fields<'_> {
    fn only(&self, allowed: &[&str]) -> Result<(), String> {
        match self
            .object
            .keys()
            .find(|key| *key != "type" && !allowed.contains(&key.as_str()))
        {
            Some(key) => Err(format!(
                "{}: `{key}` is not a property of this node{}",
                self.path,
                if allowed.is_empty() {
                    String::new()
                } else {
                    format!("; it takes {}", allowed.join(", "))
                }
            )),
            None => Ok(()),
        }
    }

    fn string(&self, key: &str) -> Result<Option<&str>, String> {
        match self.object.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) => Ok(Some(text)),
            Some(other) => Err(format!(
                "{}: `{key}` must be text, not {}",
                self.path,
                kind_of(other)
            )),
        }
    }

    fn text(&self, key: &str, limit: usize) -> Result<Option<String>, String> {
        self.string(key)?
            .map(|text| bounded(&format!("{} `{key}`", self.path), text, limit))
            .transpose()
    }

    fn required_text(&self, key: &str, limit: usize) -> Result<String, String> {
        self.text(key, limit)?
            .ok_or_else(|| format!("{}: `{key}` is required", self.path))
    }

    fn action(&self, key: &str) -> Result<Option<String>, String> {
        let action = self.text(key, MAX_ACTION_CHARS)?;
        if action.as_deref().is_some_and(str::is_empty) {
            return Err(format!("{}: `{key}` is empty", self.path));
        }
        Ok(action)
    }

    fn flag(&self, key: &str) -> Result<bool, String> {
        match self.object.get(key) {
            None | Some(Value::Null) => Ok(false),
            Some(Value::Bool(flag)) => Ok(*flag),
            Some(other) => Err(format!(
                "{}: `{key}` must be true or false, not {}",
                self.path,
                kind_of(other)
            )),
        }
    }

    fn whole(&self, key: &str, low: u32, high: u32) -> Result<Option<u32>, String> {
        match self.object.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Number(number)) => {
                let value = number
                    .as_f64()
                    .filter(|value| value.is_finite())
                    .unwrap_or(f64::NAN);
                if !(f64::from(low)..=f64::from(high)).contains(&value) {
                    return Err(format!(
                        "{}: `{key}` must be between {low} and {high}",
                        self.path
                    ));
                }
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                // Range-checked above.
                let whole = value.round() as u32;
                Ok(Some(whole))
            }
            Some(other) => Err(format!(
                "{}: `{key}` must be a number, not {}",
                self.path,
                kind_of(other)
            )),
        }
    }

    fn color(&self, key: &str) -> Result<Option<InputColor>, String> {
        let parse = |text: &str| {
            ColorRef::parse(text).map_err(|problem| format!("{}: `{key}`: {problem}", self.path))
        };
        match self.object.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) => Ok(Some(InputColor::Same(parse(text)?))),
            Some(Value::Object(pair)) => {
                if pair.keys().any(|name| name != "light" && name != "dark") {
                    return Err(format!(
                        "{}: `{key}` takes `light` and `dark` only",
                        self.path
                    ));
                }
                let side = |name: &str| {
                    pair.get(name)
                        .and_then(Value::as_str)
                        .ok_or_else(|| {
                            format!("{}: `{key}` needs both `light` and `dark`", self.path)
                        })
                        .and_then(&parse)
                };
                Ok(Some(InputColor::Pair {
                    light: side("light")?,
                    dark: side("dark")?,
                }))
            }
            Some(other) => Err(format!(
                "{}: `{key}` must be a color, not {}",
                self.path,
                kind_of(other)
            )),
        }
    }

    fn icon(&self, key: &str) -> Result<Option<String>, String> {
        match self.string(key)? {
            None => Ok(None),
            Some(name) if ICONS.contains(&name) => Ok(Some(name.to_owned())),
            Some(name) => Err(format!(
                "{}: `{name}` is not an icon; use one of {}",
                self.path,
                ICONS.join(", ")
            )),
        }
    }
}

fn bounded(path: &str, text: &str, limit: usize) -> Result<String, String> {
    if text.chars().count() > limit {
        return Err(format!("{path}: text is longer than {limit} characters"));
    }
    Ok(text
        .chars()
        .filter(|character| !character.is_control() || *character == '\n')
        .collect())
}

fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "true or false",
        Value::Number(_) => "a number",
        Value::String(_) => "text",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::customize_theme::shipped_tokens;

    fn checked(value: &Value) -> Result<CheckedTree, String> {
        let shipped = shipped_tokens();
        check(value, Appearance::Dark, &shipped.light, &shipped.dark)
    }

    #[test]
    fn a_panel_parses_with_its_actions() {
        let tree = checked(&serde_json::json!({
            "type": "panel", "title": "Notes",
            "children": [
                { "type": "row", "id": "family:1", "onClick": "open", "children": ["Plain text"] },
                { "type": "button", "id": "save", "label": "Save", "onClick": "save", "variant": "primary" },
                { "type": "field", "id": "note", "label": "Note", "value": "", "onInput": "type" },
                null, false
            ]
        }))
        .expect("valid");
        assert_eq!(
            tree.actions
                .get(&("save".to_owned(), EventKind::Click))
                .map(String::as_str),
            Some("save")
        );
        assert_eq!(
            tree.actions
                .get(&("note".to_owned(), EventKind::Input))
                .map(String::as_str),
            Some("type")
        );
        let ModNode::Panel { children, .. } = tree.root else {
            panic!("a panel")
        };
        assert_eq!(children.len(), 3, "null and false are skipped");
    }

    #[test]
    fn unknown_nodes_and_properties_name_where_they_are() {
        let error =
            checked(&serde_json::json!({ "type": "panel", "children": [ { "type": "iframe" } ] }))
                .unwrap_err();
        assert!(error.contains("render() (panel) > 1"), "{error}");
        let error = checked(&serde_json::json!({ "type": "text", "text": "x", "onClick": "y" }))
            .unwrap_err();
        assert!(error.contains("`onClick` is not a property"), "{error}");
        let error = checked(
            &serde_json::json!({ "type": "specimen", "family": "C:/Windows/Fonts/arial.ttf" }),
        )
        .unwrap_err();
        assert!(error.contains("family id"), "{error}");
    }

    #[test]
    fn hex_colors_are_allowed_and_low_contrast_is_a_warning() {
        let tree = checked(&serde_json::json!({
            "type": "column", "background": "#ffffff",
            "children": [
                { "type": "text", "text": "Unreadable", "color": "#eeeeee" },
                { "type": "text", "text": "Fine", "color": { "light": "#111111", "dark": "#111111" } }
            ]
        }))
        .expect("hex is allowed");
        assert_eq!(tree.warnings.len(), 1, "{:?}", tree.warnings);
        assert!(tree.warnings[0].contains("Unreadable"));
        let ModNode::Column { style, .. } = tree.root else {
            panic!("a column")
        };
        assert_eq!(
            style.background,
            Some(ModColor {
                light: "#ffffff".to_owned(),
                dark: "#ffffff".to_owned()
            })
        );
    }

    #[test]
    fn theme_color_names_become_variables() {
        let tree = checked(&serde_json::json!({ "type": "text", "text": "x", "color": "accent" }))
            .expect("valid");
        let ModNode::Text { color, .. } = tree.root else {
            panic!("text")
        };
        assert_eq!(
            color.map(|color| color.dark),
            Some("var(--color-accent)".to_owned())
        );
    }

    #[test]
    fn two_controls_cannot_share_an_id() {
        let error = checked(&serde_json::json!({ "type": "column", "children": [
            { "type": "button", "id": "a", "label": "A", "onClick": "x" },
            { "type": "button", "id": "a", "label": "B", "onClick": "y" }
        ] }))
        .unwrap_err();
        assert!(error.contains("used by two controls"));
    }

    #[test]
    fn the_node_limit_holds() {
        let many: Vec<Value> = (0..=MAX_NODES)
            .map(|_| Value::String("x".to_owned()))
            .collect();
        let error =
            checked(&serde_json::json!({ "type": "column", "children": many })).unwrap_err();
        assert!(error.contains("at most"));
    }
}

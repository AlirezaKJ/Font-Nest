//! Layout documents: `layouts/<name>.json`.
//!
//! A layout arranges the window below the title bar as a tree of rows, columns and stacks whose
//! leaves are `FontNest`'s own regions: the navigation rail, the current view, and mod panels. The
//! leaves are a closed list on purpose. A layout can move, size, hide and paint regions; it cannot
//! put arbitrary content in the window, and it cannot lose the view or make the window unusable
//! at the smallest size it allows.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::customize_theme::{ColorRef, GradientDocument};

pub const LAYOUT_VERSION: u32 = 1;
pub const BUILTIN_STANDARD_ID: &str = "builtin:standard";
pub const BUILTIN_FOCUS_ID: &str = "builtin:focus";

/// The smallest content area the window allows: its 520 x 480 minimum, less the 48 px title bar.
pub const MIN_CONTENT_WIDTH: u32 = 520;
pub const MIN_CONTENT_HEIGHT: u32 = 432;

const MAX_DEPTH: usize = 6;
const MAX_CHILDREN: usize = 8;
const MAX_NODES: usize = 64;
const MAX_ID_CHARS: usize = 32;

/// How narrow and short each region can get before it stops working.
const NAVIGATION_MIN: (u32, u32) = (56, 320);
const VIEW_MIN: (u32, u32) = (264, 240);
const MOD_MIN: (u32, u32) = (176, 160);

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct LayoutDocument {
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
    pub root: NodeDocument,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum NodeDocument {
    Row(ContainerDocument),
    Column(ContainerDocument),
    Stack(StackDocument),
    Navigation(RegionDocument),
    View(RegionDocument),
    Mod(ModDocument),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ContainerDocument {
    pub id: String,
    pub children: Vec<NodeDocument>,
    #[serde(default)]
    pub gap: Option<f64>,
    #[serde(default)]
    pub padding: Option<f64>,
    #[serde(default)]
    pub size: Option<SizeDocument>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub paint: Option<NodePaintDocument>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct StackDocument {
    pub id: String,
    pub children: Vec<NodeDocument>,
    #[serde(default)]
    pub active: Option<String>,
    #[serde(default)]
    pub size: Option<SizeDocument>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub paint: Option<NodePaintDocument>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RegionDocument {
    pub id: String,
    #[serde(default)]
    pub size: Option<SizeDocument>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub paint: Option<NodePaintDocument>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ModDocument {
    pub id: String,
    #[serde(rename = "mod")]
    pub mod_name: String,
    #[serde(default)]
    pub size: Option<SizeDocument>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub paint: Option<NodePaintDocument>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SizeDocument {
    #[serde(default)]
    pub px: Option<f64>,
    #[serde(default)]
    pub weight: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NodePaintDocument {
    #[serde(default)]
    pub color: Option<ColorRef>,
    #[serde(default)]
    pub gradient: Option<GradientDocument>,
    #[serde(default)]
    pub border: Option<BorderDocument>,
    #[serde(default)]
    pub radius: Option<f64>,
    #[serde(default)]
    pub shadow: Option<ShadowName>,
    #[serde(default)]
    pub blur: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BorderDocument {
    pub width: f64,
    pub color: ColorRef,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShadowName {
    None,
    Floating,
    Sticky,
}

// ----- The resolved tree the web view renders -------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct LayoutSize {
    pub px: Option<u32>,
    pub weight: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct LayoutBox {
    pub id: String,
    pub size: LayoutSize,
    pub min: Option<u32>,
    pub max: Option<u32>,
    /// CSS declarations generated from typed values. Empty when the node is unpainted.
    pub style: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum LayoutNode {
    Row {
        #[serde(flatten)]
        frame: LayoutBox,
        gap: u32,
        children: Vec<LayoutNode>,
    },
    Column {
        #[serde(flatten)]
        frame: LayoutBox,
        gap: u32,
        children: Vec<LayoutNode>,
    },
    Stack {
        #[serde(flatten)]
        frame: LayoutBox,
        active: Option<String>,
        children: Vec<LayoutNode>,
    },
    Navigation {
        #[serde(flatten)]
        frame: LayoutBox,
    },
    View {
        #[serde(flatten)]
        frame: LayoutBox,
    },
    Mod {
        #[serde(flatten)]
        frame: LayoutBox,
        #[serde(rename = "mod")]
        mod_name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct ResolvedLayout {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub root: LayoutNode,
}

/// A mod panel the shipped layouts dock without being told to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, TS, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum ModPlace {
    #[default]
    Right,
    Left,
    /// Only where a layout puts it.
    None,
}

/// Parses and checks a layout's text.
///
/// # Errors
///
/// Returns every problem found.
pub fn parse(id: &str, text: &str) -> Result<ResolvedLayout, Vec<String>> {
    let document: LayoutDocument =
        serde_json::from_str(text).map_err(|error| vec![error.to_string()])?;
    resolve(id, &document)
}

/// Checks a parsed layout and builds the tree the web view renders.
///
/// # Errors
///
/// Returns every problem found.
pub fn resolve(id: &str, document: &LayoutDocument) -> Result<ResolvedLayout, Vec<String>> {
    let mut problems = Vec::new();
    if document.version != LAYOUT_VERSION {
        return Err(vec![format!(
            "this layout says version {}, and this FontNest reads version {LAYOUT_VERSION}",
            document.version
        )]);
    }
    let name = document.name.trim();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        problems.push("`name` must be 1 to 64 characters".to_owned());
    }

    let mut walk = Walk::default();
    let root = walk.node(&document.root, 1, None, &mut problems);
    if walk.views != 1 {
        problems.push(format!(
            "a layout needs exactly one `view` block, and this one has {}",
            walk.views
        ));
    }
    if walk.navigations > 1 {
        problems.push("a layout can show the navigation at most once".to_owned());
    }
    if walk.nodes > MAX_NODES {
        problems.push(format!("a layout can have at most {MAX_NODES} nodes"));
    }
    if let Some(root) = &root {
        let (width, height) = minimum(root);
        if width > MIN_CONTENT_WIDTH {
            problems.push(format!(
                "this layout needs at least {width} px of width, and the window can be as narrow as {MIN_CONTENT_WIDTH} px; give something a smaller size or a weight"
            ));
        }
        if height > MIN_CONTENT_HEIGHT {
            problems.push(format!(
                "this layout needs at least {height} px of height, and the window can be as short as {MIN_CONTENT_HEIGHT} px below the title bar"
            ));
        }
    }
    match root {
        Some(root) if problems.is_empty() => Ok(ResolvedLayout {
            id: id.to_owned(),
            name: name.to_owned(),
            description: document
                .description
                .as_ref()
                .map(|text| text.chars().take(280).collect()),
            root,
        }),
        _ => Err(problems),
    }
}

#[derive(Default)]
struct Walk {
    ids: BTreeSet<String>,
    views: usize,
    navigations: usize,
    nodes: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Parent {
    Row,
    Column,
    Stack,
}

impl Walk {
    #[allow(clippy::too_many_lines)] // One arm per node type reads better split up than not.
    fn node(
        &mut self,
        node: &NodeDocument,
        depth: usize,
        parent: Option<Parent>,
        problems: &mut Vec<String>,
    ) -> Option<LayoutNode> {
        self.nodes += 1;
        if depth > MAX_DEPTH {
            problems.push(format!("layouts can nest at most {MAX_DEPTH} levels deep"));
            return None;
        }
        match node {
            NodeDocument::Row(container) | NodeDocument::Column(container) => {
                let is_row = matches!(node, NodeDocument::Row(_));
                let frame = self.frame(
                    &container.id,
                    container.size.as_ref(),
                    container.min,
                    container.max,
                    container.paint.as_ref(),
                    container.padding,
                    problems,
                );
                let gap = whole("gap", container.gap.unwrap_or(0.0), 0..=64, problems);
                let children = self.children(
                    &container.id,
                    &container.children,
                    depth,
                    if is_row { Parent::Row } else { Parent::Column },
                    problems,
                );
                let frame = frame?;
                Some(if is_row {
                    LayoutNode::Row {
                        frame,
                        gap,
                        children,
                    }
                } else {
                    LayoutNode::Column {
                        frame,
                        gap,
                        children,
                    }
                })
            }
            NodeDocument::Stack(stack) => {
                let frame = self.frame(
                    &stack.id,
                    stack.size.as_ref(),
                    stack.min,
                    stack.max,
                    stack.paint.as_ref(),
                    None,
                    problems,
                );
                let children =
                    self.children(&stack.id, &stack.children, depth, Parent::Stack, problems);
                if let Some(active) = &stack.active {
                    if !children.iter().any(|child| node_id(child) == active) {
                        problems.push(format!(
                            "stack `{}` makes `{active}` active, which is not one of its children",
                            stack.id
                        ));
                    }
                }
                Some(LayoutNode::Stack {
                    frame: frame?,
                    active: stack.active.clone(),
                    children,
                })
            }
            NodeDocument::Navigation(region) => {
                self.navigations += 1;
                if !matches!(parent, Some(Parent::Row | Parent::Stack)) {
                    problems.push(
                        "the navigation is a vertical rail, so it has to sit in a row or a stack"
                            .to_owned(),
                    );
                }
                let frame = self.region_frame(region, problems)?;
                Some(LayoutNode::Navigation { frame })
            }
            NodeDocument::View(region) => {
                self.views += 1;
                let frame = self.region_frame(region, problems)?;
                Some(LayoutNode::View { frame })
            }
            NodeDocument::Mod(panel) => {
                if !is_mod_name(&panel.mod_name) {
                    problems.push(format!(
                        "`{}` is not a mod name; mod folders use lowercase letters, digits and hyphens",
                        panel.mod_name.chars().take(48).collect::<String>()
                    ));
                }
                let frame = self.frame(
                    &panel.id,
                    panel.size.as_ref(),
                    panel.min,
                    panel.max,
                    panel.paint.as_ref(),
                    None,
                    problems,
                )?;
                Some(LayoutNode::Mod {
                    frame,
                    mod_name: panel.mod_name.clone(),
                })
            }
        }
    }

    fn children(
        &mut self,
        id: &str,
        children: &[NodeDocument],
        depth: usize,
        parent: Parent,
        problems: &mut Vec<String>,
    ) -> Vec<LayoutNode> {
        if children.is_empty() || children.len() > MAX_CHILDREN {
            problems.push(format!(
                "`{id}` needs between 1 and {MAX_CHILDREN} children"
            ));
        }
        children
            .iter()
            .take(MAX_CHILDREN)
            .filter_map(|child| self.node(child, depth + 1, Some(parent), problems))
            .collect()
    }

    fn region_frame(
        &mut self,
        region: &RegionDocument,
        problems: &mut Vec<String>,
    ) -> Option<LayoutBox> {
        self.frame(
            &region.id,
            region.size.as_ref(),
            region.min,
            region.max,
            region.paint.as_ref(),
            None,
            problems,
        )
    }

    #[allow(clippy::too_many_arguments)] // Every node kind shares these; a struct would only move them.
    fn frame(
        &mut self,
        id: &str,
        size: Option<&SizeDocument>,
        min: Option<f64>,
        max: Option<f64>,
        paint: Option<&NodePaintDocument>,
        padding: Option<f64>,
        problems: &mut Vec<String>,
    ) -> Option<LayoutBox> {
        if !is_node_id(id) {
            problems.push(format!(
                "`{}` is not a node id; use 1 to {MAX_ID_CHARS} lowercase letters, digits and hyphens",
                id.chars().take(40).collect::<String>()
            ));
            return None;
        }
        if !self.ids.insert(id.to_owned()) {
            problems.push(format!("the id `{id}` is used twice"));
        }
        let size = match size {
            None => LayoutSize {
                px: None,
                weight: None,
            },
            Some(SizeDocument {
                px: Some(px),
                weight: None,
            }) => LayoutSize {
                px: Some(whole(&format!("`{id}` size"), *px, 40..=1600, problems)),
                weight: None,
            },
            Some(SizeDocument {
                px: None,
                weight: Some(weight),
            }) => {
                if !weight.is_finite() || !(0.1..=20.0).contains(weight) {
                    problems.push(format!("`{id}` weight must be between 0.1 and 20"));
                }
                LayoutSize {
                    px: None,
                    weight: Some(weight.clamp(0.1, 20.0)),
                }
            }
            Some(_) => {
                problems.push(format!("`{id}` size sets exactly one of `px` and `weight`"));
                LayoutSize {
                    px: None,
                    weight: None,
                }
            }
        };
        let min = min.map(|value| whole(&format!("`{id}` min"), value, 0..=4000, problems));
        let max = max.map(|value| whole(&format!("`{id}` max"), value, 0..=4000, problems));
        if let (Some(min), Some(max)) = (min, max) {
            if min > max {
                problems.push(format!("`{id}` has a min larger than its max"));
            }
        }
        let style = paint_style(id, paint, padding, problems);
        Some(LayoutBox {
            id: id.to_owned(),
            size,
            min,
            max,
            style,
        })
    }
}

fn paint_style(
    id: &str,
    paint: Option<&NodePaintDocument>,
    padding: Option<f64>,
    problems: &mut Vec<String>,
) -> String {
    let mut style = String::new();
    if let Some(padding) = padding {
        let padding = whole(&format!("`{id}` padding"), padding, 0..=64, problems);
        let _ = write!(style, "padding: {padding}px;");
    }
    let Some(paint) = paint else { return style };
    match (&paint.color, &paint.gradient) {
        (Some(_), Some(_)) => {
            problems.push(format!("`{id}` paint sets both a color and a gradient"));
        }
        (Some(color), None) => {
            let _ = write!(style, "background: {};", color.css());
        }
        (None, Some(gradient)) => match gradient_css(gradient) {
            Ok(css) => {
                let _ = write!(style, "background: {css};");
            }
            Err(problem) => problems.push(format!("`{id}` gradient {problem}")),
        },
        (None, None) => {}
    }
    if let Some(border) = &paint.border {
        let width = whole(
            &format!("`{id}` border width"),
            border.width,
            0..=8,
            problems,
        );
        let _ = write!(style, "border: {width}px solid {};", border.color.css());
    }
    if let Some(radius) = paint.radius {
        let radius = whole(&format!("`{id}` radius"), radius, 0..=48, problems);
        let _ = write!(style, "border-radius: {radius}px; overflow: hidden;");
    }
    match paint.shadow {
        Some(ShadowName::Floating) => style.push_str("box-shadow: var(--shadow-floating);"),
        Some(ShadowName::Sticky) => style.push_str("box-shadow: var(--shadow-sticky);"),
        Some(ShadowName::None) | None => {}
    }
    if let Some(blur) = paint.blur {
        let blur = whole(&format!("`{id}` blur"), blur, 0..=64, problems);
        let _ = write!(
            style,
            "backdrop-filter: blur({blur}px); -webkit-backdrop-filter: blur({blur}px);"
        );
    }
    style
}

/// Layout gradients take colors only: a node shows no text of its own, so there is nothing to
/// check them against, and the regions inside paint their own surfaces.
fn gradient_css(gradient: &GradientDocument) -> Result<String, String> {
    use crate::customize_theme::{GradientKind, GradientStopDocument};

    if !(2..=8).contains(&gradient.stops.len()) {
        return Err("needs between 2 and 8 stops".to_owned());
    }
    let count = gradient.stops.len();
    let mut stops = Vec::with_capacity(count);
    for (index, stop) in gradient.stops.iter().enumerate() {
        let (color, at) = match stop {
            GradientStopDocument::Color(color) => {
                #[allow(clippy::cast_precision_loss)] // At most eight stops.
                let at = index as f64 / (count - 1) as f64 * 100.0;
                (*color, at)
            }
            GradientStopDocument::Placed(placed) => (placed.color, placed.at),
        };
        if !at.is_finite() || !(0.0..=100.0).contains(&at) {
            return Err("stop positions must be between 0 and 100".to_owned());
        }
        stops.push(format!("{} {}%", color.css(), at.round()));
    }
    Ok(match gradient.kind {
        GradientKind::Linear => {
            let angle = gradient.angle.unwrap_or(180.0);
            if !angle.is_finite() || !(-360.0..=360.0).contains(&angle) {
                return Err("angle must be between -360 and 360 degrees".to_owned());
            }
            format!(
                "linear-gradient({}deg, {})",
                angle.round(),
                stops.join(", ")
            )
        }
        GradientKind::Radial => format!("radial-gradient(circle at center, {})", stops.join(", ")),
    })
}

/// A whole number of pixels inside `range`, clamped and reported when it was outside.
fn whole(
    what: &str,
    value: f64,
    range: std::ops::RangeInclusive<u32>,
    problems: &mut Vec<String>,
) -> u32 {
    let (low, high) = (f64::from(*range.start()), f64::from(*range.end()));
    if !value.is_finite() || value < low || value > high {
        problems.push(format!("{what} must be between {low} and {high}"));
    }
    let clamped = if value.is_finite() {
        value.round().clamp(low, high)
    } else {
        low
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Clamped into `range`.
    let pixels = clamped as u32;
    pixels
}

fn node_id(node: &LayoutNode) -> &str {
    match node {
        LayoutNode::Row { frame, .. }
        | LayoutNode::Column { frame, .. }
        | LayoutNode::Stack { frame, .. }
        | LayoutNode::Navigation { frame }
        | LayoutNode::View { frame }
        | LayoutNode::Mod { frame, .. } => &frame.id,
    }
}

const fn frame_of(node: &LayoutNode) -> &LayoutBox {
    match node {
        LayoutNode::Row { frame, .. }
        | LayoutNode::Column { frame, .. }
        | LayoutNode::Stack { frame, .. }
        | LayoutNode::Navigation { frame }
        | LayoutNode::View { frame }
        | LayoutNode::Mod { frame, .. } => frame,
    }
}

/// The smallest width and height a node can take and still work.
fn minimum(node: &LayoutNode) -> (u32, u32) {
    let frame = frame_of(node);
    let padding = padding_of(&frame.style);
    let (width, height) = match node {
        LayoutNode::Row { gap, children, .. } => {
            let gaps = gap.saturating_mul(
                u32::try_from(children.len().saturating_sub(1)).unwrap_or(u32::MAX),
            );
            children
                .iter()
                .map(minimum)
                .fold((gaps, 0), |(width, height), (w, h)| {
                    (width.saturating_add(w), height.max(h))
                })
        }
        LayoutNode::Column { gap, children, .. } => {
            let gaps = gap.saturating_mul(
                u32::try_from(children.len().saturating_sub(1)).unwrap_or(u32::MAX),
            );
            children
                .iter()
                .map(minimum)
                .fold((0, gaps), |(width, height), (w, h)| {
                    (width.max(w), height.saturating_add(h))
                })
        }
        LayoutNode::Stack { children, .. } => children
            .iter()
            .map(minimum)
            .fold((0, 32), |(width, height), (w, h)| {
                (width.max(w), height.max(h.saturating_add(32)))
            }),
        LayoutNode::Navigation { .. } => NAVIGATION_MIN,
        LayoutNode::View { .. } => VIEW_MIN,
        LayoutNode::Mod { .. } => MOD_MIN,
    };
    let fixed = frame.size.px.unwrap_or(0);
    let width = width
        .saturating_add(padding.saturating_mul(2))
        .max(frame.min.unwrap_or(0))
        .max(fixed);
    let height = height
        .saturating_add(padding.saturating_mul(2))
        .max(frame.min.unwrap_or(0));
    (width, height)
}

fn padding_of(style: &str) -> u32 {
    style
        .strip_prefix("padding: ")
        .and_then(|rest| rest.split_once("px;"))
        .and_then(|(value, _)| value.parse().ok())
        .unwrap_or(0)
}

#[must_use]
pub fn is_node_id(id: &str) -> bool {
    let count = id.chars().count();
    (1..=MAX_ID_CHARS).contains(&count)
        && id.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        })
        && !id.starts_with('-')
}

/// A mod's folder name: lowercase letters, digits and hyphens, starting with a letter or digit.
#[must_use]
pub fn is_mod_name(name: &str) -> bool {
    let count = name.chars().count();
    (1..=48).contains(&count)
        && name.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        })
        && !name.starts_with('-')
}

/// The shipped layouts.
#[must_use]
pub fn builtin_layouts() -> Vec<ResolvedLayout> {
    let standard = r#"{ "version": 1, "name": "Standard", "description": "The navigation rail beside the view.", "root": { "type": "row", "id": "root", "children": [
        { "type": "navigation", "id": "navigation" },
        { "type": "view", "id": "view", "size": { "weight": 1 } }
    ] } }"#;
    let focus = r#"{ "version": 1, "name": "Focus", "description": "The view on its own. Open the command palette with Ctrl+K to get around.", "root": { "type": "row", "id": "root", "children": [
        { "type": "view", "id": "view", "size": { "weight": 1 } }
    ] } }"#;
    [(BUILTIN_STANDARD_ID, standard), (BUILTIN_FOCUS_ID, focus)]
        .into_iter()
        .filter_map(|(id, text)| parse(id, text).ok())
        .collect()
}

/// Docks enabled mods into a shipped layout: one stack on each side that has any.
#[must_use]
pub fn with_docked_mods(layout: &ResolvedLayout, docked: &[(String, ModPlace)]) -> ResolvedLayout {
    let LayoutNode::Row {
        frame,
        gap,
        children,
    } = &layout.root
    else {
        return layout.clone();
    };
    let dock = |place: ModPlace, id: &str| {
        let panels: Vec<LayoutNode> = docked
            .iter()
            .filter(|(_, wanted)| *wanted == place)
            .map(|(name, _)| LayoutNode::Mod {
                frame: LayoutBox {
                    id: format!("mod-{name}"),
                    size: LayoutSize {
                        px: None,
                        weight: None,
                    },
                    min: None,
                    max: None,
                    style: String::new(),
                },
                mod_name: name.clone(),
            })
            .collect();
        (!panels.is_empty()).then(|| LayoutNode::Stack {
            frame: LayoutBox {
                id: id.to_owned(),
                size: LayoutSize {
                    px: None,
                    weight: Some(0.3),
                },
                min: Some(MOD_MIN.0),
                max: Some(360),
                style:
                    "border-left: 1px solid var(--color-border); background: var(--color-panel);"
                        .to_owned(),
            },
            active: None,
            children: panels,
        })
    };
    let mut row = Vec::with_capacity(children.len() + 2);
    let left = dock(ModPlace::Left, "dock-left");
    let right = dock(ModPlace::Right, "dock-right");
    for child in children {
        row.push(child.clone());
        if matches!(child, LayoutNode::Navigation { .. }) {
            row.extend(left.clone());
        }
    }
    if !children
        .iter()
        .any(|child| matches!(child, LayoutNode::Navigation { .. }))
    {
        if let Some(left) = left {
            row.insert(0, left);
        }
    }
    row.extend(right);
    ResolvedLayout {
        id: layout.id.clone(),
        name: layout.name.clone(),
        description: layout.description.clone(),
        root: LayoutNode::Row {
            frame: frame.clone(),
            gap: *gap,
            children: row,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problems(text: &str) -> Vec<String> {
        parse("user:test", text).expect_err("the layout should be refused")
    }

    #[test]
    fn the_shipped_layouts_are_valid() {
        let layouts = builtin_layouts();
        assert_eq!(layouts.len(), 2);
        assert_eq!(layouts[0].id, BUILTIN_STANDARD_ID);
    }

    #[test]
    fn a_layout_without_its_view_is_refused() {
        let found = problems(
            r#"{ "version": 1, "name": "x", "root": { "type": "row", "id": "r", "children": [ { "type": "navigation", "id": "n" } ] } }"#,
        );
        assert!(
            found
                .iter()
                .any(|problem| problem.contains("exactly one `view`")),
            "{found:?}"
        );
    }

    #[test]
    fn typos_are_reported() {
        let found = problems(
            r#"{ "version": 1, "name": "x", "root": { "type": "row", "id": "r", "childs": [] } }"#,
        );
        assert!(
            found[0].contains("unknown field `childs`")
                || found[0].contains("missing field `children`"),
            "{found:?}"
        );
        let found =
            problems(r#"{ "version": 1, "name": "x", "root": { "type": "grid", "id": "r" } }"#);
        assert!(found[0].contains("unknown variant `grid`"), "{found:?}");
    }

    #[test]
    fn a_layout_too_wide_for_the_smallest_window_is_refused() {
        let found = problems(
            r#"{ "version": 1, "name": "x", "root": { "type": "row", "id": "r", "children": [
            { "type": "navigation", "id": "n", "size": { "px": 240 } },
            { "type": "view", "id": "v" },
            { "type": "mod", "id": "m", "mod": "notes", "size": { "px": 300 } }
        ] } }"#,
        );
        assert!(
            found.iter().any(|problem| problem.contains("px of width")),
            "{found:?}"
        );
    }

    #[test]
    fn the_navigation_cannot_sit_in_a_column() {
        let found = problems(
            r#"{ "version": 1, "name": "x", "root": { "type": "column", "id": "r", "children": [
            { "type": "navigation", "id": "n" }, { "type": "view", "id": "v" }
        ] } }"#,
        );
        assert!(
            found
                .iter()
                .any(|problem| problem.contains("vertical rail")),
            "{found:?}"
        );
    }

    #[test]
    fn paint_becomes_css_from_typed_values() {
        let layout = parse("user:test", r#"{ "version": 1, "name": "x", "root": { "type": "row", "id": "r", "gap": 8, "padding": 8, "children": [
            { "type": "view", "id": "v", "paint": { "radius": 14, "shadow": "floating", "border": { "width": 1, "color": "border" } } }
        ] } }"#).expect("valid");
        let LayoutNode::Row {
            frame,
            gap,
            children,
        } = layout.root
        else {
            panic!("a row")
        };
        assert_eq!(gap, 8);
        assert_eq!(frame.style, "padding: 8px;");
        let LayoutNode::View { frame } = &children[0] else {
            panic!("a view")
        };
        assert!(frame.style.contains("border-radius: 14px;"));
        assert!(
            frame
                .style
                .contains("border: 1px solid var(--color-border);")
        );
    }

    #[test]
    fn duplicate_ids_and_bad_mod_names_are_refused() {
        let found = problems(
            r#"{ "version": 1, "name": "x", "root": { "type": "row", "id": "r", "children": [
            { "type": "view", "id": "r" }, { "type": "mod", "id": "m", "mod": "../escape" }
        ] } }"#,
        );
        assert!(found.iter().any(|problem| problem.contains("used twice")));
        assert!(
            found
                .iter()
                .any(|problem| problem.contains("not a mod name"))
        );
    }

    #[test]
    fn docked_mods_land_beside_the_navigation_and_on_the_right() {
        let standard = builtin_layouts().remove(0);
        let docked = with_docked_mods(
            &standard,
            &[
                ("notes".to_owned(), ModPlace::Right),
                ("tags".to_owned(), ModPlace::Left),
            ],
        );
        let LayoutNode::Row { children, .. } = docked.root else {
            panic!("a row")
        };
        let kinds: Vec<&str> = children.iter().map(node_id).collect();
        assert_eq!(kinds, ["navigation", "dock-left", "view", "dock-right"]);
    }
}

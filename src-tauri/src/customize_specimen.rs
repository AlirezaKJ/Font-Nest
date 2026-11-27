//! Specimen templates: `specimens/<name>.json`.
//!
//! A template is a list of blocks the preview view sets in the family being looked at: single
//! lines, waterfalls, paragraphs and type scales. Templates name no family. They are rendered in
//! whichever family is open, the same way the type tester compares cuts across a family, so a
//! template can never stand in one font for another.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub const SPECIMEN_VERSION: u32 = 1;
const MAX_BLOCKS: usize = 24;
const MAX_TEXT_CHARS: usize = 4000;
const MAX_WATERFALL_SIZES: usize = 16;
const MAX_FEATURES: usize = 24;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SpecimenDocument {
    version: u32,
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default, rename = "$schema")]
    #[allow(dead_code)] // Accepted so editors can point at a schema.
    schema: Option<String>,
    /// Read as plain values first: serde cannot refuse unknown keys across `flatten`, so
    /// [`block_from_value`] checks them by hand before the typed parse.
    blocks: Vec<serde_json::Value>,
}

const STYLE_KEYS: [&str; 8] = [
    "text",
    "weight",
    "italic",
    "tracking",
    "lineHeight",
    "features",
    "align",
    "uppercase",
];

fn block_from_value(number: usize, value: serde_json::Value) -> Result<SpecimenBlock, String> {
    let kind = value
        .get("type")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let own: &[&str] = match kind.as_str() {
        "line" => &["size"],
        "waterfall" => &["sizes"],
        "paragraph" => &["size", "columns"],
        "scale" => &["base", "ratio", "steps"],
        "label" => &["text"],
        _ => &[],
    };
    if let Some(object) = value.as_object() {
        let styled = kind != "label";
        if let Some(key) = object.keys().find(|key| {
            key.as_str() != "type"
                && !own.contains(&key.as_str())
                && !(styled && STYLE_KEYS.contains(&key.as_str()))
        }) {
            return Err(format!("block {number}: unknown field `{key}`"));
        }
    }
    serde_json::from_value(value).map_err(|error| format!("block {number}: {error}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum SpecimenAlign {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct SpecimenStyle {
    /// `{sample}` stands for the person's own specimen text. Empty means the sample alone.
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub weight: Option<u16>,
    #[serde(default)]
    pub italic: Option<bool>,
    /// Letter spacing in em, from -0.2 to 0.5.
    #[serde(default)]
    pub tracking: Option<f64>,
    #[serde(default)]
    pub line_height: Option<f64>,
    /// OpenType features as four-character tags, each set to a value from 0 to 99.
    #[serde(default)]
    pub features: Option<BTreeMap<String, u8>>,
    #[serde(default)]
    pub align: Option<SpecimenAlign>,
    #[serde(default)]
    pub uppercase: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum SpecimenBlock {
    Line {
        size: f64,
        #[serde(flatten)]
        style: SpecimenStyle,
    },
    Waterfall {
        sizes: Vec<f64>,
        #[serde(flatten)]
        style: SpecimenStyle,
    },
    Paragraph {
        size: f64,
        #[serde(default)]
        columns: Option<u8>,
        #[serde(flatten)]
        style: SpecimenStyle,
    },
    Scale {
        base: f64,
        ratio: f64,
        steps: u8,
        #[serde(flatten)]
        style: SpecimenStyle,
    },
    Label {
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct SpecimenTemplate {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub builtin: bool,
    pub blocks: Vec<SpecimenBlock>,
}

/// Parses and checks a template.
///
/// # Errors
///
/// Returns every problem found.
pub fn parse(id: &str, text: &str, builtin: bool) -> Result<SpecimenTemplate, Vec<String>> {
    let document: SpecimenDocument =
        serde_json::from_str(text).map_err(|error| vec![error.to_string()])?;
    let mut problems = Vec::new();
    if document.version != SPECIMEN_VERSION {
        return Err(vec![format!(
            "this template says version {}, and this FontNest reads version {SPECIMEN_VERSION}",
            document.version
        )]);
    }
    let name = document.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 64 {
        problems.push("`name` must be 1 to 64 characters".to_owned());
    }
    if document.blocks.is_empty() || document.blocks.len() > MAX_BLOCKS {
        problems.push(format!("a template has between 1 and {MAX_BLOCKS} blocks"));
    }
    let mut blocks = Vec::with_capacity(document.blocks.len());
    for (index, value) in document.blocks.into_iter().take(MAX_BLOCKS).enumerate() {
        match block_from_value(index + 1, value) {
            Ok(block) => {
                check_block(index + 1, &block, &mut problems);
                blocks.push(block);
            }
            Err(problem) => problems.push(problem),
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(SpecimenTemplate {
        id: id.to_owned(),
        name,
        description: document
            .description
            .map(|text| text.chars().take(280).collect()),
        builtin,
        blocks,
    })
}

fn check_size(number: usize, what: &str, value: f64, problems: &mut Vec<String>) {
    if !value.is_finite() || !(6.0..=400.0).contains(&value) {
        problems.push(format!(
            "block {number}: {what} must be between 6 and 400 pixels"
        ));
    }
}

fn check_block(number: usize, block: &SpecimenBlock, problems: &mut Vec<String>) {
    let size = |what: &str, value: f64, problems: &mut Vec<String>| {
        check_size(number, what, value, problems);
    };
    let style = match block {
        SpecimenBlock::Line { size: value, style } => {
            size("size", *value, problems);
            style
        }
        SpecimenBlock::Paragraph {
            size: value,
            columns,
            style,
        } => {
            size("size", *value, problems);
            if columns.is_some_and(|columns| !(1..=3).contains(&columns)) {
                problems.push(format!("block {number}: columns must be 1, 2 or 3"));
            }
            style
        }
        SpecimenBlock::Waterfall { sizes, style } => {
            if sizes.is_empty() || sizes.len() > MAX_WATERFALL_SIZES {
                problems.push(format!(
                    "block {number}: a waterfall lists 1 to {MAX_WATERFALL_SIZES} sizes"
                ));
            }
            for value in sizes {
                size("every waterfall size", *value, problems);
            }
            style
        }
        SpecimenBlock::Scale {
            base,
            ratio,
            steps,
            style,
        } => {
            size("base", *base, problems);
            if !ratio.is_finite() || !(1.05..=2.0).contains(ratio) {
                problems.push(format!("block {number}: ratio must be between 1.05 and 2"));
            }
            if !(2..=12).contains(steps) {
                problems.push(format!("block {number}: steps must be between 2 and 12"));
            }
            style
        }
        SpecimenBlock::Label { text } => {
            if text.trim().is_empty() || text.chars().count() > 120 {
                problems.push(format!("block {number}: a label is 1 to 120 characters"));
            }
            return;
        }
    };
    check_style(number, style, problems);
}

fn check_style(number: usize, style: &SpecimenStyle, problems: &mut Vec<String>) {
    if let Some(text) = &style.text {
        if text.chars().count() > MAX_TEXT_CHARS {
            problems.push(format!(
                "block {number}: text is longer than {MAX_TEXT_CHARS} characters"
            ));
        }
    }
    if style
        .weight
        .is_some_and(|weight| !(1..=1000).contains(&weight))
    {
        problems.push(format!("block {number}: weight must be between 1 and 1000"));
    }
    if style
        .tracking
        .is_some_and(|tracking| !tracking.is_finite() || !(-0.2..=0.5).contains(&tracking))
    {
        problems.push(format!(
            "block {number}: tracking must be between -0.2 and 0.5 em"
        ));
    }
    if style
        .line_height
        .is_some_and(|height| !height.is_finite() || !(0.7..=3.0).contains(&height))
    {
        problems.push(format!(
            "block {number}: lineHeight must be between 0.7 and 3"
        ));
    }
    if let Some(features) = &style.features {
        if features.len() > MAX_FEATURES {
            problems.push(format!("block {number}: at most {MAX_FEATURES} features"));
        }
        for (tag, value) in features {
            let valid_tag = tag.len() == 4
                && tag
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric());
            if !valid_tag {
                problems.push(format!(
                    "block {number}: `{tag}` is not a four-character feature tag"
                ));
            }
            if *value > 99 {
                problems.push(format!("block {number}: feature `{tag}` is set above 99"));
            }
        }
    }
}

const BUILTINS: [(&str, &str); 4] = [
    (
        "builtin:waterfall",
        r#"{ "version": 1, "name": "Waterfall", "description": "The sample at every size from display to caption.",
             "blocks": [ { "type": "waterfall", "sizes": [96, 72, 56, 40, 32, 24, 18, 14, 12] } ] }"#,
    ),
    (
        "builtin:paragraph",
        r#"{ "version": 1, "name": "Paragraph", "description": "Running text at reading sizes.",
             "blocks": [
               { "type": "label", "text": "Body, 16 px" },
               { "type": "paragraph", "size": 16, "lineHeight": 1.55, "text": "{sample}. A typeface earns its place in running text: even colour, a steady rhythm from word to word, and figures that sit with the letters around them, 1234567890. Set long enough, a paragraph shows what a single line hides." },
               { "type": "label", "text": "Small, 13 px, two columns" },
               { "type": "paragraph", "size": 13, "lineHeight": 1.5, "columns": 2, "text": "{sample}. Small sizes test the spacing and the apertures. Counters that close up, joins that clot and letters that collide all show here first, long before they show at display sizes. Read it at arm's length." }
             ] }"#,
    ),
    (
        "builtin:poster",
        r#"{ "version": 1, "name": "Poster", "description": "Display sizes, tight and loose.",
             "blocks": [
               { "type": "line", "size": 160, "lineHeight": 0.95, "tracking": -0.03, "text": "Aa" },
               { "type": "line", "size": 72, "lineHeight": 1, "tracking": -0.02 },
               { "type": "line", "size": 28, "tracking": 0.12, "uppercase": true, "weight": 600 }
             ] }"#,
    ),
    (
        "builtin:type-scale",
        r#"{ "version": 1, "name": "Type scale", "description": "A modular scale from body size up.",
             "blocks": [ { "type": "scale", "base": 16, "ratio": 1.25, "steps": 7 } ] }"#,
    ),
];

/// The shipped templates.
#[must_use]
pub fn builtin_templates() -> Vec<SpecimenTemplate> {
    BUILTINS
        .iter()
        .filter_map(|(id, text)| parse(id, text, true).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shipped_template_is_valid() {
        assert_eq!(builtin_templates().len(), BUILTINS.len());
    }

    #[test]
    fn bad_values_are_named_by_block() {
        let problems = parse(
            "user:x",
            r#"{ "version": 1, "name": "x", "blocks": [
                { "type": "line", "size": 2 },
                { "type": "scale", "base": 16, "ratio": 9, "steps": 1 },
                { "type": "line", "size": 20, "features": { "liga!": 1 } }
            ] }"#,
            false,
        )
        .unwrap_err();
        assert_eq!(problems.len(), 4, "{problems:?}");
        assert!(problems[0].starts_with("block 1:"));
    }

    #[test]
    fn unknown_block_fields_are_refused() {
        let problems = parse(
            "user:x",
            r#"{ "version": 1, "name": "x", "blocks": [ { "type": "line", "size": 20, "colour": "red" } ] }"#,
            false,
        )
        .unwrap_err();
        assert!(problems[0].contains("colour"), "{problems:?}");
    }
}

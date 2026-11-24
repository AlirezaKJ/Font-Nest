//! The version stamp on the JSON documents `FontNest` keeps beside its ledger.
//!
//! `preferences.json` and `window-state.json` each carry a `version`. A build that finds a version
//! newer than the one it writes is looking at a document a later `FontNest` owns: the shape may be
//! one this build cannot read, and writing its own over it would destroy what that later build
//! expects to find when it runs again. Both stores ask here before they act on a document, the same
//! way the ledger refuses a schema from the future and leaves the file as it was.

use std::path::Path;

use serde::Deserialize;

/// Only the stamp. Everything else in a newer document may be a shape this build cannot parse,
/// and that must not stop it recognizing whose document it is.
#[derive(Deserialize)]
struct Stamp {
    version: u32,
}

/// The version a document's text declares, when it declares one.
#[must_use]
pub fn declared_version(contents: &str) -> Option<u32> {
    serde_json::from_str::<Stamp>(contents)
        .ok()
        .map(|stamp| stamp.version)
}

/// Whether the document at `path` was written by a build newer than `supported`. A missing or
/// unreadable document is not: there is nothing in it a later build could lose.
#[must_use]
pub fn written_by_newer_build(path: &Path, supported: u32) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|contents| declared_version(&contents))
        .is_some_and(|version| version > supported)
}

#[cfg(test)]
mod tests {
    use super::{declared_version, written_by_newer_build};

    #[test]
    fn the_stamp_is_read_whatever_the_rest_of_the_document_holds() {
        assert_eq!(
            declared_version(r#"{"version":7,"theme":{"aShape":"from later"}}"#),
            Some(7)
        );
        assert_eq!(declared_version(r#"{"theme":"dark"}"#), None);
        assert_eq!(declared_version(r#"{"version":"2"}"#), None);
        assert_eq!(declared_version("not json"), None);
    }

    #[test]
    fn only_a_later_version_belongs_to_a_later_build() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let path = directory.path().join("document.json");

        assert!(!written_by_newer_build(&path, 1), "a missing document");
        std::fs::write(&path, r#"{"version":1}"#).expect("the fixture");
        assert!(!written_by_newer_build(&path, 1), "this build's own");
        std::fs::write(&path, r#"{"version":0}"#).expect("the fixture");
        assert!(!written_by_newer_build(&path, 1), "an older build's");
        std::fs::write(&path, r#"{"version":2}"#).expect("the fixture");
        assert!(written_by_newer_build(&path, 1), "a newer build's");
    }
}

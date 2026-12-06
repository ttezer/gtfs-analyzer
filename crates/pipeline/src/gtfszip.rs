//! Shared ZIP access helpers used by the pipeline and SDK.
//!
//! Keep ZIP construction and the small amount of entry-name policy in one module so
//! every validation stage uses the same `zip` version and naming rules.

use std::io::Cursor;

pub type Archive<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;

/// Opens an archive over borrowed input bytes without taking ownership or copying them.
pub fn open(bytes: &[u8]) -> Result<Archive<'_>, zip::result::ZipError> {
    zip::ZipArchive::new(Cursor::new(bytes))
}

/// Whether an entry is a macOS resource-fork sidecar rather than GTFS content.
pub(crate) fn is_macos_metadata_entry(normalized_name: &str) -> bool {
    normalized_name == "__MACOSX" || normalized_name.starts_with("__MACOSX/")
}

/// Returns the wrapper directory when the feed is contained in one top-level folder.
pub(crate) fn detect_wrapped_root(entry_names: &[String]) -> Option<String> {
    let normalized: Vec<String> = entry_names
        .iter()
        .map(|name| name.replace('\\', "/"))
        .collect();
    let txt = || {
        normalized
            .iter()
            .filter(|name| name.ends_with(".txt") && !is_macos_metadata_entry(name))
    };

    if txt().any(|name| !name.contains('/')) {
        return None;
    }

    let mut prefix: Option<&str> = None;
    for name in txt() {
        let (directory, rest) = name.split_once('/')?;
        if rest.contains('/') {
            return None;
        }
        match prefix {
            None => prefix = Some(directory),
            Some(current) if current == directory => {}
            Some(_) => return None,
        }
    }

    let directory = prefix?;
    crate::k1_parse::REQUIRED_FILES
        .iter()
        .all(|file| {
            normalized
                .iter()
                .any(|name| name == &format!("{directory}/{file}"))
        })
        .then(|| format!("{directory}/"))
}

/// Keeps the real ZIP path for K2 when K1 removed a wrapped-feed prefix.
pub(crate) fn zip_entry_name(raw_name: &str, entry_name: &str) -> Option<String> {
    (raw_name != entry_name).then(|| entry_name.to_string())
}

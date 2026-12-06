//! Reads back what is in a library folder: the parts imported so far.
//!
//! The symbol library is the source of truth. Each part is one
//! `  (symbol "NAME" ...` block (the same layout the merge code writes); the
//! footprint and 3D model are looked up next to it.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::merge::SYMBOL_LIB;
use crate::pipeline::{PRETTY_DIR, SHAPES_DIR};

/// One part in the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryPart {
    pub name: String,
    pub manufacturer: String,
    pub description: String,
    /// Footprint name from the symbol's `Footprint` property, without any
    /// library prefix.
    pub footprint: String,
    /// The footprint file, when it exists in the `.pretty` folder.
    pub footprint_file: Option<PathBuf>,
    /// Whether the footprint refers to a 3D model.
    pub has_3d: bool,
    pub modified: Option<SystemTime>,
}

/// The parts listed in `<library_dir>/Libdock_Parts.kicad_sym`, sorted by
/// name. A missing or unreadable library is an empty list.
pub fn scan(library_dir: &Path) -> Vec<LibraryPart> {
    let Ok(text) = fs::read_to_string(library_dir.join(SYMBOL_LIB)) else {
        return Vec::new();
    };
    let pretty = library_dir.join(PRETTY_DIR);
    let shapes = library_dir.join(SHAPES_DIR);

    let mut parts: Vec<LibraryPart> = Vec::new();
    let mut current: Option<LibraryPart> = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("  (symbol ") {
            if let Some(name) = quoted_or_word(rest) {
                current = Some(LibraryPart {
                    name,
                    manufacturer: String::new(),
                    description: String::new(),
                    footprint: String::new(),
                    footprint_file: None,
                    has_3d: false,
                    modified: None,
                });
            }
        } else if line == "  )" {
            if let Some(part) = current.take() {
                parts.push(part);
            }
        } else if let (Some(part), Some(rest)) =
            (current.as_mut(), line.strip_prefix("    (property "))
        {
            let Some(key) = quoted_or_word(rest) else {
                continue;
            };
            let after_key = rest[rest.find('"').map_or(0, |i| i + 1)..]
                .split_once('"')
                .map(|(_, tail)| tail.trim_start())
                .unwrap_or("");
            let Some(value) = quoted_or_word(after_key) else {
                continue;
            };
            match key.as_str() {
                "Manufacturer_Name" => part.manufacturer = value,
                "ki_description" | "Description" => {
                    if part.description.is_empty() {
                        part.description = value;
                    }
                }
                "Footprint" => {
                    part.footprint = value.rsplit(':').next().unwrap_or("").to_string();
                }
                _ => {}
            }
        }
    }

    for part in &mut parts {
        if !part.footprint.is_empty() {
            let file = pretty.join(format!("{}.kicad_mod", part.footprint));
            if let Ok(meta) = fs::metadata(&file) {
                part.modified = meta.modified().ok();
                part.has_3d = fs::read_to_string(&file)
                    .map(|text| text.contains("(model"))
                    .unwrap_or(false);
                part.footprint_file = Some(file);
            }
        }
        if !part.has_3d {
            part.has_3d = shapes.join(format!("{}.stp", part.name)).exists();
        }
    }
    parts.sort_by_key(|part| part.name.to_ascii_lowercase());
    parts
}

/// A `"quoted string"` (with `\"` and `\\` escapes) or a bare word at the
/// start of `text`.
fn quoted_or_word(text: &str) -> Option<String> {
    let text = text.trim_start();
    if let Some(rest) = text.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => out.push(chars.next()?),
                '"' => return Some(out),
                other => out.push(other),
            }
        }
        None
    } else {
        let word: String = text
            .chars()
            .take_while(|c| !c.is_whitespace() && *c != ')' && *c != '(')
            .collect();
        (!word.is_empty()).then_some(word)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seed;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("libdock-library-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn missing_library_is_empty() {
        let dir = scratch("missing");
        assert!(scan(&dir).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_parts_from_the_seeded_symbol_library() {
        let dir = scratch("seed");
        fs::write(dir.join(SYMBOL_LIB), seed::SYMBOL_LIB_SAMPLE.join("\n")).unwrap();
        let parts = scan(&dir);
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].name, "NE555DR");
        assert_eq!(parts[0].manufacturer, "Texas Instruments");
        assert_eq!(parts[0].description, "Single Precision Timer");
        assert_eq!(parts[0].footprint, "SOIC127P600X175-8N");
        assert!(parts[0].footprint_file.is_none());
        assert!(!parts[0].has_3d);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn finds_the_footprint_file_and_its_3d_model() {
        let dir = scratch("files");
        fs::write(dir.join(SYMBOL_LIB), seed::SYMBOL_LIB_SAMPLE.join("\n")).unwrap();
        fs::create_dir_all(dir.join(PRETTY_DIR)).unwrap();
        fs::write(
            dir.join(PRETTY_DIR).join("SOIC127P600X175-8N.kicad_mod"),
            "(footprint \"x\" (model \"a.stp\"))",
        )
        .unwrap();
        let parts = scan(&dir);
        assert!(parts[0].footprint_file.is_some());
        assert!(parts[0].has_3d);
        assert!(parts[0].modified.is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn quoted_values_handle_escapes_and_bare_words() {
        assert_eq!(
            quoted_or_word(r#""a \"b\" c" tail"#).as_deref(),
            Some(r#"a "b" c"#)
        );
        assert_eq!(
            quoted_or_word("NE555DR (in_bom yes)").as_deref(),
            Some("NE555DR")
        );
        assert_eq!(quoted_or_word("\"unterminated"), None);
    }
}

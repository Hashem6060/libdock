use std::fs;
use std::path::Path;

use crate::seed;

/// Canonical filenames used by the original KiCad integration.
pub const LEGACY_LIB: &str = "Libdock_Parts.lib";
pub const SYMBOL_LIB: &str = "Libdock_Parts.kicad_sym";
pub const DOC_LIB: &str = "Libdock_Parts.dcm";

/// Merge a downloaded `.lib` fragment into `Libdock_Parts.lib`.
///
/// The original uses `#SamacSys ECAD Model <part>` and `#End Library` as
/// record markers. It skips a part when the marker already exists and,
/// depending on the user preference, either replaces the old record or leaves
/// it untouched.
pub fn merge_legacy_lib(path: &Path, fragment: &str, overwrite: bool) -> Result<bool, String> {
    let marker = record_marker(fragment).ok_or("legacy library fragment has no SamacSys marker")?;
    let existing = read_or_seed(path, seed::LEGACY_LIB_SAMPLE)?;
    let (updated, changed) = merge_blocks(
        &existing,
        &legacy_block(fragment),
        &marker,
        "#SamacSys ECAD Model ",
        "#End Library",
        "#End Library",
        overwrite,
    );
    write_all(path, updated.as_bytes())?;
    Ok(changed)
}

/// Merge a downloaded `.kicad_sym` fragment into `Libdock_Parts.kicad_sym`.
///
/// Symbols are delimited by lines beginning with `  (symbol ` and their
/// matching two-space `  )`. The outer closing parenthesis of the library is
/// kept at the end of the file.
pub fn merge_symbol_lib(path: &Path, fragment: &str, overwrite: bool) -> Result<bool, String> {
    let marker = symbol_name(fragment).ok_or("symbol fragment has no symbol name")?;
    let existing = read_or_seed(path, seed::SYMBOL_LIB_SAMPLE)?;
    let (updated, changed) = merge_blocks(
        &existing,
        &symbol_block(fragment),
        &marker,
        "  (symbol ",
        "  )",
        ")",
        overwrite,
    );
    write_all(path, updated.as_bytes())?;
    Ok(changed)
}

/// Merge a downloaded `.dcm` fragment into `Libdock_Parts.dcm`.
pub fn merge_doc_lib(path: &Path, fragment: &str, overwrite: bool) -> Result<bool, String> {
    let marker = doc_marker(fragment).ok_or("documentation fragment has no $CMP marker")?;
    let existing = read_or_seed(path, seed::DOC_LIB_SAMPLE)?;
    let (updated, changed) = merge_blocks(
        &existing,
        &doc_block(fragment),
        &marker,
        "$CMP ",
        "$ENDCMP",
        "#End Doc Library",
        overwrite,
    );
    write_all(path, updated.as_bytes())?;
    Ok(changed)
}

fn read_or_seed(path: &Path, sample: &[&str]) -> Result<String, String> {
    if path.exists() {
        return fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {}", path.display(), e));
    }
    let mut content = sample.join("\n");
    content.push('\n');
    Ok(content)
}

/// Create the three library files from the original loader's sample records
/// when they do not exist yet, so a library that is registered in KiCad before
/// the first import opens without errors.
pub fn ensure_seeds(library_dir: &Path) -> Result<(), String> {
    for (name, sample) in [
        (LEGACY_LIB, seed::LEGACY_LIB_SAMPLE),
        (SYMBOL_LIB, seed::SYMBOL_LIB_SAMPLE),
        (DOC_LIB, seed::DOC_LIB_SAMPLE),
    ] {
        let path = library_dir.join(name);
        if !path.exists() {
            let mut content = sample.join("\n");
            content.push('\n');
            write_all(&path, content.as_bytes())?;
        }
    }
    Ok(())
}

fn write_all(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {}", parent.display(), e))?;
    }
    fs::write(path, bytes).map_err(|e| format!("cannot write {}: {}", path.display(), e))
}

fn record_marker(fragment: &str) -> Option<String> {
    for line in fragment.lines() {
        let line = line.trim_end();
        if let Some(rest) = line.strip_prefix("#SamacSys ECAD Model ") {
            return Some(rest.trim().to_string());
        }
    }
    None
}

fn doc_marker(fragment: &str) -> Option<String> {
    for line in fragment.lines() {
        if let Some(rest) = line.trim_start().strip_prefix("$CMP ") {
            return Some(rest.trim().to_string());
        }
    }
    None
}

fn symbol_name(fragment: &str) -> Option<String> {
    for line in fragment.lines() {
        if let Some(rest) = line.trim_start().strip_prefix("(symbol ") {
            if let Some(name) = rest.split_whitespace().next() {
                return Some(name.trim_matches('"').to_string());
            }
        }
    }
    None
}

/// Return the printable record lines, dropping the library header and footer.
fn legacy_block(fragment: &str) -> Vec<String> {
    let lines: Vec<String> = fragment.lines().map(str::to_string).collect();
    let header = lines
        .iter()
        .position(|l| l.starts_with("EESchema-LIBRARY Version "))
        .map(|i| i + 2)
        .unwrap_or(0);
    let end = lines
        .iter()
        .position(|l| l.trim() == "#End Library")
        .unwrap_or(lines.len());
    lines[header..end].to_vec()
}

/// Return one symbol block, using the same `  )` terminator as the original.
fn symbol_block(fragment: &str) -> Vec<String> {
    let lines: Vec<String> = fragment.lines().map(str::to_string).collect();
    let start = lines
        .iter()
        .position(|l| l.trim_start().starts_with("(symbol "))
        .unwrap_or(0);
    let mut end = lines.len();
    for (i, line) in lines.iter().enumerate().skip(start + 1) {
        if line.trim_end() == "  )" {
            end = i + 1;
            break;
        }
    }
    lines[start..end].to_vec()
}

fn doc_block(fragment: &str) -> Vec<String> {
    let lines: Vec<String> = fragment.lines().map(str::to_string).collect();
    let start = lines
        .iter()
        .position(|l| l.trim_start().starts_with("$CMP "))
        .unwrap_or(0);
    let end = lines
        .iter()
        .position(|l| l.trim() == "$ENDCMP")
        .map(|i| i + 1)
        .unwrap_or(lines.len());
    lines[start..end].to_vec()
}

/// Replace a marker-delimited block if `overwrite` is set, otherwise append it
/// before the library footer. The marker comparison ignores surrounding quotes
/// so a KiCad symbol name `"NE555DR"` matches the EPW name `NE555DR`.
fn merge_blocks(
    existing: &str,
    block: &[String],
    marker: &str,
    start_prefix: &str,
    end_marker: &str,
    footer: &str,
    overwrite: bool,
) -> (String, bool) {
    let mut lines: Vec<String> = existing.lines().map(str::to_string).collect();
    let start = lines.iter().position(|l| {
        // Keep leading whitespace: the KiCad symbol prefix itself starts with
        // two spaces, exactly as in the original IL comparison.
        let t = l.trim_end();
        if !t.starts_with(start_prefix) {
            return false;
        }
        let candidate = t[start_prefix.len()..].trim();
        candidate
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_matches('"')
            == marker
    });

    if let Some(start) = start {
        if !overwrite {
            return (existing.to_string(), false);
        }
        let mut end = start + 1;
        while end < lines.len() && lines[end].trim() != end_marker {
            end += 1;
        }
        if end < lines.len() {
            end += 1;
        }
        lines.splice(start..end, block.iter().cloned());
    } else {
        if lines.last().map(|l| l.trim()) == Some(footer) {
            lines.pop();
        }
        if !lines.is_empty() && !lines.last().map(|l| l.trim()).unwrap_or("").is_empty() {
            lines.push(String::new());
        }
        lines.extend(block.iter().cloned());
        lines.push(footer.to_string());
    }

    let mut result = lines.join("\n");
    result.push('\n');
    (result, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbol_marker_ignores_quotes() {
        let frag = "(kicad_symbol_lib\n  (symbol \"NE555DR\" (in_bom yes)\n  )\n)\n";
        let existing = "(kicad_symbol_lib\n  (symbol \"NE555DR\" old\n  )\n)\n";
        let (out, _changed) = merge_blocks(
            existing,
            &symbol_block(frag),
            "NE555DR",
            "  (symbol ",
            "  )",
            ")",
            true,
        );
        assert!(out.contains("(in_bom yes)"));
        assert!(!out.contains("old"));
    }

    #[test]
    fn appends_inside_symbol_library() {
        let lib = "(kicad_symbol_lib\n  (symbol \"OLD\"\n  )\n)\n";
        let frag = "(kicad_symbol_lib\n  (symbol \"NEW\"\n  )\n)\n";
        let (out, _changed) = merge_blocks(
            lib,
            &symbol_block(frag),
            "NEW",
            "  (symbol ",
            "  )",
            ")",
            false,
        );
        assert!(out.contains("(symbol \"OLD\""));
        assert!(out.contains("(symbol \"NEW\""));
        assert!(out.trim_end().ends_with(')'));
    }

    #[test]
    fn legacy_footer_not_duplicated() {
        let lib = "EESchema-LIBRARY Version 2.3\n#encoding utf-8\n#End Library\n";
        let frag = "EESchema-LIBRARY Version 2.3\n#encoding utf-8\n#SamacSys ECAD Model NEW\nDEF NEW\nENDDEF\n#End Library\n";
        let (out, _changed) = merge_blocks(
            lib,
            &legacy_block(frag),
            "NEW",
            "#SamacSys ECAD Model ",
            "#End Library",
            "#End Library",
            false,
        );
        assert_eq!(out.matches("#End Library").count(), 1);
    }
}

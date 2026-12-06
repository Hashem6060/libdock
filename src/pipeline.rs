use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::config::{Destination, Settings};
use crate::epw::EpwMeta;
use crate::kicad;
use crate::merge;
use crate::zipio::{self, StagedFiles};

/// Canonical subdirectories created by the KiCad settings form.
pub const PRETTY_DIR: &str = "Libdock_Parts.pretty";
pub const SHAPES_DIR: &str = "Libdock_Parts.3dshapes";

#[derive(Debug, Default)]
pub struct ProcessReport {
    pub part: String,
    pub version: String,
    pub legacy_added: bool,
    pub symbol_added: bool,
    pub doc_added: bool,
    pub legacy_skipped: bool,
    pub symbol_skipped: bool,
    pub doc_skipped: bool,
    pub footprint: Option<PathBuf>,
    pub model3d: Option<PathBuf>,
    pub three_d_only: bool,
    /// What happened when the library was registered in KiCad's tables, if
    /// that is switched on.
    pub registration: Option<String>,
}

impl ProcessReport {
    fn added(&mut self, which: &str, path: &Path) {
        match which {
            "legacy" => self.legacy_added = true,
            "symbol" => self.symbol_added = true,
            "doc" => self.doc_added = true,
            _ => {}
        }
        let _ = path;
    }

    fn skipped(&mut self, which: &str) {
        match which {
            "legacy" => self.legacy_skipped = true,
            "symbol" => self.symbol_skipped = true,
            "doc" => self.doc_skipped = true,
            _ => {}
        }
    }

    /// Human-readable summary, mirroring the tray messages of the original.
    pub fn summary(&self) -> String {
        let mut lines = Vec::new();
        if self.three_d_only {
            lines.push(format!(
                "3D Model Only: {}",
                self.model3d
                    .as_deref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default()
            ));
            return lines.join("\n");
        }
        lines.push(format!("Part {} processed", self.part));
        if self.legacy_added {
            lines.push(format!(
                "Part {} added to {}.",
                self.part,
                merge::LEGACY_LIB
            ));
        }
        if self.symbol_added {
            lines.push(format!(
                "Part {} added to {}.",
                self.part,
                merge::SYMBOL_LIB
            ));
        }
        if self.doc_added {
            lines.push(format!("Part {} added to {}.", self.part, merge::DOC_LIB));
        }
        if self.legacy_skipped || self.symbol_skipped || self.doc_skipped {
            let mut skipped = Vec::new();
            if self.legacy_skipped {
                skipped.push(merge::LEGACY_LIB);
            }
            if self.symbol_skipped {
                skipped.push(merge::SYMBOL_LIB);
            }
            if self.doc_skipped {
                skipped.push(merge::DOC_LIB);
            }
            lines.push(format!(
                "Already present and not overwritten: {}",
                skipped.join(", ")
            ));
        }
        if let Some(footprint) = &self.footprint {
            lines.push(format!("Footprint: {}", footprint.display()));
        }
        if let Some(model) = &self.model3d {
            lines.push(format!("3D model: {}", model.display()));
        }
        if !self.version.is_empty() {
            lines.push(format!("Version: {}", self.version));
        }
        if let Some(registration) = &self.registration {
            lines.push(registration.clone());
        }
        lines.join("\n")
    }
}

/// Process one downloaded `LIB_*.zip`, importing it into the KiCad library.
pub fn process_download(zip_path: &Path, settings: &Settings) -> Result<ProcessReport, String> {
    // KiCad resolves the footprint's (model ...) path itself, so it must not
    // depend on the directory this process was started from.
    let configured = settings.library_dir();
    let absolute_dir = std::path::absolute(&configured)
        .map_err(|e| format!("cannot resolve {}: {}", configured.display(), e))?;
    let library_dir = &absolute_dir;
    let pretty_dir = library_dir.join(PRETTY_DIR);
    let shapes_dir = library_dir.join(SHAPES_DIR);
    fs::create_dir_all(&pretty_dir)
        .map_err(|e| format!("cannot create {}: {}", pretty_dir.display(), e))?;
    fs::create_dir_all(&shapes_dir)
        .map_err(|e| format!("cannot create {}: {}", shapes_dir.display(), e))?;

    let staged = zipio::stage_zip_with_retries(
        zip_path,
        &settings.downloads_dir,
        3,
        Duration::from_millis(500),
    )?;

    let zip_stem = zip_path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("Download");

    if staged.epw.is_none() && !staged.model3d.is_empty() {
        // The original stops here: 3D-only downloads remain in the downloads
        // folder and are never copied into the KiCad library tree.
        let model3d = staged
            .model3d
            .iter()
            .rev()
            .find(|path| {
                path.extension()
                    .and_then(|value| value.to_str())
                    .map(|value| value.eq_ignore_ascii_case("stp"))
                    .unwrap_or(false)
            })
            .cloned();
        return Ok(ProcessReport {
            part: zip_stem.to_string(),
            model3d,
            three_d_only: true,
            ..ProcessReport::default()
        });
    }

    let epw = staged
        .epw
        .as_deref()
        .ok_or_else(|| "Download did not contain a valid EPW File.".to_string())?;
    let fallback = epw
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or(zip_stem);
    let meta = EpwMeta::parse_file(epw, fallback)?;
    let mut report = ProcessReport {
        part: meta.part.clone(),
        version: meta.version.clone(),
        ..ProcessReport::default()
    };

    // The original copies the last /3D/*.stp entry into Libdock_Parts.3dshapes.
    let models = copy_3d_models(&staged, &shapes_dir);
    report.model3d = models.last().cloned();
    let stp_name = report
        .model3d
        .as_deref()
        .and_then(|path| path.file_name())
        .and_then(|value| value.to_str())
        .map(str::to_string);

    if let Some(footprint) = staged.footprint.as_deref() {
        let text = read_text(footprint)?;
        let rewritten = rewrite_model_line(
            &text,
            &model_prefix(settings, library_dir),
            stp_name.as_deref(),
        );
        let target_name = footprint
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("footprint.kicad_mod");
        let target = pretty_dir.join(target_name);
        fs::write(&target, rewritten)
            .map_err(|e| format!("cannot write {}: {}", target.display(), e))?;
        report.footprint = Some(target);
    }

    if let Some(legacy) = staged.legacy.as_deref() {
        let target = library_dir.join(merge::LEGACY_LIB);
        let text = read_text(legacy)?;
        match merge::merge_legacy_lib(&target, &text, settings.overwrite) {
            Ok(true) => report.added("legacy", &target),
            Ok(false) => report.skipped("legacy"),
            Err(error) => return Err(error),
        }
    }
    if let Some(symbol) = staged.symbol.as_deref() {
        let target = library_dir.join(merge::SYMBOL_LIB);
        let text = read_text(symbol)?;
        match merge::merge_symbol_lib(&target, &text, settings.overwrite) {
            Ok(true) => report.added("symbol", &target),
            Ok(false) => report.skipped("symbol"),
            Err(error) => return Err(error),
        }
    }
    if let Some(doc) = staged.doc.as_deref() {
        let target = library_dir.join(merge::DOC_LIB);
        let text = read_text(doc)?;
        match merge::merge_doc_lib(&target, &text, settings.overwrite) {
            Ok(true) => report.added("doc", &target),
            Ok(false) => report.skipped("doc"),
            Err(error) => return Err(error),
        }
    }

    // Everything staged has been merged into the library; don't leave the
    // extracted copies behind in the downloads folder.
    let leftovers = [
        &staged.epw,
        &staged.footprint,
        &staged.legacy,
        &staged.symbol,
        &staged.doc,
    ];
    for path in leftovers.into_iter().flatten().chain(&staged.model3d) {
        let _ = fs::remove_file(path);
    }
    if settings.register_in_kicad {
        report.registration = Some(match kicad::register(settings) {
            Ok(done) => done.summary(),
            // The library itself was imported; only the KiCad table entry failed.
            Err(error) => format!("Could not register the library in KiCad: {}", error),
        });
    }

    Ok(report)
}

fn read_text(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn copy_3d_models(staged: &StagedFiles, shapes_dir: &Path) -> Vec<PathBuf> {
    // Only the last /3D/*.stp entry is kept: that single file is copied into Libdock_Parts.3dshapes.
    let source = match staged.model3d.iter().rev().find(|path| {
        path.extension()
            .and_then(|value| value.to_str())
            .map(|value| value.eq_ignore_ascii_case("stp"))
            .unwrap_or(false)
    }) {
        Some(path) => path,
        None => return Vec::new(),
    };
    let name = match source.file_name().and_then(|value| value.to_str()) {
        Some(value) => value,
        None => return Vec::new(),
    };
    let target = shapes_dir.join(name);
    match fs::copy(source, &target) {
        Ok(_) => vec![target],
        Err(_) => Vec::new(),
    }
}

/// The start of every model path KiCad is given: the folder holding the STEP
/// files, ending with a separator. A global library uses its absolute path
/// (backslashes doubled, as KiCad expects inside the quoted string); a project
/// library uses `${KIPRJMOD}` so the project can be moved or shared.
pub fn model_prefix(settings: &Settings, library_dir: &Path) -> String {
    match settings.destination {
        Destination::Project => {
            let subdir = settings.project_library_subdir.replace('\\', "/");
            let subdir = subdir.trim_matches('/');
            if subdir.is_empty() {
                format!("${{KIPRJMOD}}/{}/", SHAPES_DIR)
            } else {
                format!("${{KIPRJMOD}}/{}/{}/", subdir, SHAPES_DIR)
            }
        }
        Destination::Global => format!(
            "{}\\\\{}\\\\",
            library_dir.to_string_lossy().replace('\\', "\\\\"),
            SHAPES_DIR
        ),
    }
}

/// Rewrite the `(model ...)` line of a downloaded footprint.
///
/// The path is replaced with
/// `<library directory>\\Libdock_Parts.3dshapes\\<model file>`; `model_prefix`
/// supplies everything before the file name. Only the path is replaced:
/// the `(at ...)`, `(scale ...)`, `(rotate ...)` lines and the closing `)` that
/// follow belong to the same `(model` block and must stay inside it.
pub fn rewrite_model_line(text: &str, model_prefix: &str, stp_name: Option<&str>) -> String {
    let mut out = Vec::new();

    for line in text.lines() {
        if line.trim_start().starts_with("(model ") {
            let (path, rest) = split_model_line(line);
            let name = stp_name
                .map(str::to_string)
                .unwrap_or_else(|| path.rsplit(['/', '\\']).next().unwrap_or("").to_string());
            out.push(format!("  (model \"{}{}\"{}", model_prefix, name, rest));
        } else {
            out.push(line.to_string());
        }
    }
    let mut result = out.join("\n");
    result.push('\n');
    result
}

/// Split a `(model <path>` line into the path (quoted or bare, as Samac writes
/// it) and whatever follows the path on the same line.
fn split_model_line(line: &str) -> (String, &str) {
    let rest = line
        .trim_start()
        .strip_prefix("(model")
        .unwrap_or("")
        .trim_start();
    if let Some(quoted) = rest.strip_prefix('"') {
        return match quoted.find('"') {
            Some(end) => (quoted[..end].to_string(), &quoted[end + 1..]),
            None => (quoted.to_string(), ""),
        };
    }
    let end = rest
        .find(|c: char| c.is_whitespace() || c == ')')
        .unwrap_or(rest.len());
    (rest[..end].to_string(), &rest[end..])
}

#[cfg(test)]
mod tests {
    use super::{model_prefix, rewrite_model_line};
    use crate::config::{Destination, Settings};
    use std::path::Path;

    // The block exactly as Samac ships it: bare file name, then the placement
    // lines, then the closing paren of the (model block.
    const SAMAC_FOOTPRINT: &str = "(module X (layer F.Cu)\r\n  (model part.stp\r\n    (at (xyz 0 -0.05 0.004))\r\n    (scale (xyz 1 1 1))\r\n    (rotate (xyz -90 0 -180))\r\n  )\r\n)\r\n";

    fn balanced(text: &str) -> bool {
        text.matches('(').count() == text.matches(')').count()
    }

    fn global(dir: &str) -> String {
        model_prefix(&Settings::default(), Path::new(dir))
    }

    #[test]
    fn model_path_is_replaced_and_block_stays_balanced() {
        assert!(balanced(SAMAC_FOOTPRINT));
        let out = rewrite_model_line(SAMAC_FOOTPRINT, &global(r"C:\KiCad"), Some("NEW.stp"));
        assert!(out.contains(
            "  (model \"C:\\\\KiCad\\\\Libdock_Parts.3dshapes\\\\NEW.stp\"\n    (at (xyz 0 -0.05 0.004))"
        ));
        assert!(!out.contains("part.stp"));
        assert!(balanced(&out), "model block must stay balanced:\n{}", out);
    }

    #[test]
    fn model_name_comes_from_bare_or_quoted_path_when_not_given() {
        let bare = rewrite_model_line(SAMAC_FOOTPRINT, &global(r"C:\KiCad"), None);
        assert!(bare.contains(r#"Libdock_Parts.3dshapes\\part.stp""#));
        let quoted = "(module X\n  (model \"old/dir/other.stp\"\n  )\n)\n";
        let out = rewrite_model_line(quoted, &global(r"C:\KiCad"), None);
        assert!(out.contains(r#"Libdock_Parts.3dshapes\\other.stp""#));
        assert!(balanced(&out));
    }

    #[test]
    fn project_libraries_use_kiprjmod_so_the_project_stays_portable() {
        let settings = Settings {
            destination: Destination::Project,
            project_library_subdir: "libs\\libdock".to_string(),
            ..Settings::default()
        };
        let prefix = model_prefix(&settings, Path::new(r"C:\Projects\Unified X\libs\libdock"));
        assert_eq!(prefix, "${KIPRJMOD}/libs/libdock/Libdock_Parts.3dshapes/");
        let out = rewrite_model_line(SAMAC_FOOTPRINT, &prefix, Some("NEW.stp"));
        assert!(out.contains("(model \"${KIPRJMOD}/libs/libdock/Libdock_Parts.3dshapes/NEW.stp\""));
        assert!(!out.contains("Projects") && balanced(&out));
    }
}

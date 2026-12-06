use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use zip::ZipArchive;

/// Files extracted from a SamacSys download archive.
#[derive(Debug, Default, Clone)]
pub struct StagedFiles {
    pub epw: Option<PathBuf>,
    pub model3d: Vec<PathBuf>,
    pub footprint: Option<PathBuf>,
    pub legacy: Option<PathBuf>,
    pub symbol: Option<PathBuf>,
    pub doc: Option<PathBuf>,
}

fn segment(name: &str, wanted: &str) -> bool {
    name.split('/')
        .any(|part| part.eq_ignore_ascii_case(wanted))
}

fn safe_basename(name: &str) -> Option<String> {
    let normalized = name.replace('\\', "/");
    Path::new(&normalized)
        .file_name()
        .and_then(|value| value.to_str())
        .filter(|value| !value.is_empty() && *value != "." && *value != "..")
        .map(str::to_string)
}

fn extract_entry(
    archive: &mut ZipArchive<File>,
    index: usize,
    staging_dir: &Path,
    files: &mut StagedFiles,
) -> Result<(), String> {
    let mut entry = archive
        .by_index(index)
        .map_err(|e| format!("cannot read ZIP entry {}: {}", index, e))?;
    if entry.is_dir() {
        return Ok(());
    }

    let name = entry.name().replace('\\', "/");
    let base = match safe_basename(&name) {
        Some(value) => value,
        None => return Ok(()),
    };
    let lower = base.to_ascii_lowercase();

    let is_epw = lower.ends_with(".epw");
    let is_3d = segment(&name, "3D");
    let is_kicad = segment(&name, "KiCad")
        && (lower.ends_with(".kicad_mod")
            || lower.ends_with(".kicad_sym")
            || lower.ends_with(".lib")
            || lower.ends_with(".dcm"));

    if !is_epw && !is_3d && !is_kicad {
        return Ok(());
    }

    let target = staging_dir.join(&base);
    {
        let mut output = File::create(&target)
            .map_err(|e| format!("cannot create {}: {}", target.display(), e))?;
        io::copy(&mut entry, &mut output).map_err(|e| format!("cannot extract {}: {}", name, e))?;
    }

    if is_epw {
        files.epw = Some(target);
    } else if is_3d {
        files.model3d.push(target);
    } else if lower.ends_with(".kicad_mod") {
        files.footprint = Some(target);
    } else if lower.ends_with(".kicad_sym") {
        files.symbol = Some(target);
    } else if lower.ends_with(".lib") {
        files.legacy = Some(target);
    } else if lower.ends_with(".dcm") {
        files.doc = Some(target);
    }
    Ok(())
}

/// Extract only the entries the KiCad import consumes.
///
/// The original retries every second while `IsZipFileReady` fails, which
/// happens when a browser is still writing the download. `attempts` mirrors
/// that behaviour in a bounded way for the headless clone.
pub fn stage_zip_with_retries(
    zip_path: &Path,
    staging_dir: &Path,
    attempts: usize,
    delay: Duration,
) -> Result<StagedFiles, String> {
    fs::create_dir_all(staging_dir)
        .map_err(|e| format!("cannot create {}: {}", staging_dir.display(), e))?;

    let mut last_error = String::new();
    for attempt in 0..attempts.max(1) {
        match stage_zip(zip_path, staging_dir) {
            Ok(files) => return Ok(files),
            Err(error) => {
                last_error = error;
                if attempt + 1 < attempts.max(1) {
                    thread::sleep(delay);
                }
            }
        }
    }
    Err(last_error)
}

fn stage_zip(zip_path: &Path, staging_dir: &Path) -> Result<StagedFiles, String> {
    let file =
        File::open(zip_path).map_err(|e| format!("cannot open {}: {}", zip_path.display(), e))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| format!("{} is not a valid ZIP: {}", zip_path.display(), e))?;

    let mut files = StagedFiles::default();
    for index in 0..archive.len() {
        extract_entry(&mut archive, index, staging_dir, &mut files)?;
    }
    Ok(files)
}

/// What the GUI preview needs from a model archive, read in memory.
#[derive(Debug, Default, Clone)]
pub struct ArchivePreview {
    /// Text of the archive's KiCad `.kicad_mod`, when it has one.
    pub footprint: Option<String>,
    /// Size of the archive's `/3D/*.stp` model in bytes.
    pub step_bytes: Option<u64>,
}

/// Read the footprint text and the STEP size from ZIP bytes without writing
/// anything to disk.
pub fn preview_zip(bytes: &[u8]) -> Result<ArchivePreview, String> {
    let mut archive =
        ZipArchive::new(io::Cursor::new(bytes)).map_err(|e| format!("not a valid ZIP: {}", e))?;
    let mut preview = ArchivePreview::default();
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|e| format!("cannot read ZIP entry {}: {}", index, e))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().replace('\\', "/");
        let lower = name.to_ascii_lowercase();
        if preview.footprint.is_none() && segment(&name, "KiCad") && lower.ends_with(".kicad_mod") {
            let mut data = Vec::new();
            io::Read::read_to_end(&mut entry, &mut data)
                .map_err(|e| format!("cannot read {}: {}", name, e))?;
            preview.footprint = Some(String::from_utf8_lossy(&data).into_owned());
        } else if segment(&name, "3D") && lower.ends_with(".stp") {
            preview.step_bytes = Some(entry.size());
        }
    }
    Ok(preview)
}

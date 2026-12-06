//! Makes the imported library visible to KiCad by listing it in KiCad's
//! library tables: the global `sym-lib-table` / `fp-lib-table` in KiCad's
//! settings folder, or the pair of tables inside a project folder.
//!
//! Only the one `Libdock_Parts` entry is ever added or updated. Before an
//! existing table is first modified it is copied to `<table>.libdock.bak`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::config::{Destination, Settings};
use crate::merge::{self, SYMBOL_LIB};
use crate::pipeline::{PRETTY_DIR, SHAPES_DIR};

/// Nickname KiCad shows for the library, for example `Libdock_Parts:NE555DR`.
pub const LIBRARY_NAME: &str = "Libdock_Parts";
const DESCRIPTION: &str = "Component Search Engine models";
const BACKUP_SUFFIX: &str = "libdock.bak";
const SYMBOL_TABLE: &str = "sym-lib-table";
const FOOTPRINT_TABLE: &str = "fp-lib-table";

/// KiCad settings folders (`.../kicad/10.0`), newest version first.
pub fn detect_config_dirs() -> Vec<PathBuf> {
    let root = if cfg!(windows) {
        env::var("APPDATA")
            .ok()
            .map(|dir| PathBuf::from(dir).join("kicad"))
    } else {
        env::var("XDG_CONFIG_HOME")
            .ok()
            .map(|dir| PathBuf::from(dir).join("kicad"))
            .or_else(|| {
                env::var("HOME")
                    .ok()
                    .map(|dir| PathBuf::from(dir).join(".config").join("kicad"))
            })
    };
    root.map(|root| detect_in(&root)).unwrap_or_default()
}

fn detect_in(root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<(Vec<u32>, PathBuf)> = Vec::new();
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();
            let version: Option<Vec<u32>> = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.split('.').map(|part| part.parse().ok()).collect());
            if let Some(version) = version {
                if path.is_dir() {
                    found.push((version, path));
                }
            }
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().map(|(_, path)| path).collect()
}

/// Where the library entries go and what they point at.
#[derive(Debug, Clone)]
pub struct Target {
    pub symbol_table: PathBuf,
    pub footprint_table: PathBuf,
    pub symbol_uri: String,
    pub footprint_uri: String,
    /// For messages: "KiCad 10.0" or "project Unified X".
    pub label: String,
}

/// Work out the tables and entries for the current settings.
pub fn target(settings: &Settings) -> Result<Target, String> {
    match settings.destination {
        Destination::Global => {
            let config = settings
                .kicad_config_dir
                .clone()
                .or_else(|| detect_config_dirs().into_iter().next())
                .ok_or_else(|| {
                    "KiCad's settings folder was not found; choose it in Settings".to_string()
                })?;
            if !config.is_dir() {
                return Err(format!(
                    "KiCad settings folder {} does not exist",
                    config.display()
                ));
            }
            let library = std::path::absolute(settings.library_dir())
                .map_err(|e| format!("cannot resolve the library folder: {}", e))?;
            let label = config
                .file_name()
                .map(|name| format!("KiCad {}", name.to_string_lossy()))
                .unwrap_or_else(|| "KiCad".to_string());
            Ok(Target {
                symbol_table: config.join(SYMBOL_TABLE),
                footprint_table: config.join(FOOTPRINT_TABLE),
                symbol_uri: to_slash(&library.join(SYMBOL_LIB)),
                footprint_uri: to_slash(&library.join(PRETTY_DIR)),
                label,
            })
        }
        Destination::Project => {
            let project = &settings.project_dir;
            if project.as_os_str().is_empty() || !project.is_dir() {
                return Err("Choose the KiCad project folder in Settings".to_string());
            }
            let subdir = settings
                .project_library_subdir
                .replace('\\', "/")
                .trim_matches('/')
                .to_string();
            let base = if subdir.is_empty() {
                "${KIPRJMOD}".to_string()
            } else {
                format!("${{KIPRJMOD}}/{}", subdir)
            };
            let name = project
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            Ok(Target {
                symbol_table: project.join(SYMBOL_TABLE),
                footprint_table: project.join(FOOTPRINT_TABLE),
                symbol_uri: format!("{}/{}", base, SYMBOL_LIB),
                footprint_uri: format!("{}/{}", base, PRETTY_DIR),
                label: format!("project {}", name),
            })
        }
    }
}

/// Is the library listed, pointing at the right place?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub symbols: bool,
    pub footprints: bool,
}

impl Status {
    pub fn complete(self) -> bool {
        self.symbols && self.footprints
    }
}

pub fn status(target: &Target) -> Status {
    Status {
        symbols: has_entry(&target.symbol_table, &target.symbol_uri),
        footprints: has_entry(&target.footprint_table, &target.footprint_uri),
    }
}

fn has_entry(table: &Path, uri: &str) -> bool {
    let wanted = format!("(uri \"{}\")", escape(uri));
    fs::read_to_string(table)
        .map(|text| {
            text.lines()
                .any(|line| is_entry(line) && line.contains(&wanted))
        })
        .unwrap_or(false)
}

/// What [`register`] did.
#[derive(Debug, Clone)]
pub struct Registration {
    pub label: String,
    /// Table files that were created or changed.
    pub changed: Vec<PathBuf>,
}

impl Registration {
    pub fn summary(&self) -> String {
        if self.changed.is_empty() {
            format!("{} is already registered in {}.", LIBRARY_NAME, self.label)
        } else {
            format!(
                "Registered {} in {}. Restart KiCad (or reopen the project) to see it.",
                LIBRARY_NAME, self.label
            )
        }
    }
}

/// Add or update the `Libdock_Parts` entries in the symbol and footprint
/// tables. Safe to repeat.
pub fn register(settings: &Settings) -> Result<Registration, String> {
    let target = target(settings)?;
    ensure_library(&settings.library_dir())?;
    let mut changed = Vec::new();
    for (table, header, uri) in [
        (&target.symbol_table, "sym_lib_table", &target.symbol_uri),
        (
            &target.footprint_table,
            "fp_lib_table",
            &target.footprint_uri,
        ),
    ] {
        if upsert_file(table, header, uri)? {
            changed.push(table.clone());
        }
    }
    Ok(Registration {
        label: target.label,
        changed,
    })
}

/// Create the library's folders and files if they are not there yet, so the
/// table entries never point at something missing.
fn ensure_library(library_dir: &Path) -> Result<(), String> {
    for folder in [PRETTY_DIR, SHAPES_DIR] {
        let path = library_dir.join(folder);
        fs::create_dir_all(&path)
            .map_err(|e| format!("cannot create {}: {}", path.display(), e))?;
    }
    merge::ensure_seeds(library_dir)
}

fn upsert_file(table: &Path, header: &str, uri: &str) -> Result<bool, String> {
    let existing = fs::read_to_string(table).unwrap_or_default();
    let (text, changed) = upsert_entry(&existing, header, &entry_line(uri))
        .map_err(|e| format!("{}: {}", table.display(), e))?;
    if !changed {
        return Ok(false);
    }
    if let Some(parent) = table.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {}", parent.display(), e))?;
    }
    if table.is_file() {
        let name = table
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let backup = table.with_file_name(format!("{}.{}", name, BACKUP_SUFFIX));
        if !backup.exists() {
            fs::copy(table, &backup)
                .map_err(|e| format!("cannot back up {}: {}", table.display(), e))?;
        }
    }
    fs::write(table, text).map_err(|e| format!("cannot write {}: {}", table.display(), e))?;
    Ok(true)
}

fn entry_line(uri: &str) -> String {
    format!(
        "\t(lib (name \"{}\") (type \"KiCad\") (uri \"{}\") (options \"\") (descr \"{}\"))",
        LIBRARY_NAME,
        escape(uri),
        DESCRIPTION
    )
}

fn is_entry(line: &str) -> bool {
    line.trim_start()
        .starts_with(&format!("(lib (name \"{}\")", LIBRARY_NAME))
}

/// Insert or replace the entry line in a library table's text. Returns the new
/// text and whether anything changed.
fn upsert_entry(text: &str, header: &str, entry: &str) -> Result<(String, bool), String> {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();

    if let Some(index) = lines.iter().position(|line| is_entry(line)) {
        if lines[index].trim() == entry.trim() {
            return Ok((text.to_string(), false));
        }
        lines[index] = entry.to_string();
    } else if text.trim().is_empty() {
        lines = vec![
            format!("({}", header),
            "\t(version 7)".to_string(),
            entry.to_string(),
            ")".to_string(),
        ];
    } else if let Some(last) = lines.iter().rposition(|line| line.trim() == ")") {
        lines.insert(last, entry.to_string());
    } else {
        return Err(
            "unrecognised library table format; add the library in KiCad instead".to_string(),
        );
    }
    Ok((lines.join(newline) + newline, true))
}

fn escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn to_slash(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "(sym_lib_table\n\t(version 7)\n\t(lib (name \"KiCad\") (type \"Table\") (uri \"x\") (options \"\") (descr \"d\"))\n)\n";

    fn scratch(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("ll-kicad-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn adds_one_entry_inside_the_table_and_is_idempotent() {
        let entry = entry_line("C:/Lib/Libdock_Parts.kicad_sym");
        let (once, changed) = upsert_entry(TABLE, "sym_lib_table", &entry).unwrap();
        assert!(changed);
        assert_eq!(once.matches("Libdock_Parts").count(), 2); // name + uri
                                                              // The entry sits before the closing paren, after KiCad's own entry.
        assert!(once.find("\"KiCad\"").unwrap() < once.find("Libdock_Parts").unwrap());
        assert!(once.trim_end().ends_with(')'));

        let (twice, changed_again) = upsert_entry(&once, "sym_lib_table", &entry).unwrap();
        assert!(!changed_again);
        assert_eq!(twice, once);
    }

    #[test]
    fn a_moved_library_updates_its_entry_instead_of_duplicating_it() {
        let (first, _) = upsert_entry(
            TABLE,
            "sym_lib_table",
            &entry_line("C:/Old/Libdock_Parts.kicad_sym"),
        )
        .unwrap();
        let (moved, changed) = upsert_entry(
            &first,
            "sym_lib_table",
            &entry_line("D:/New/Libdock_Parts.kicad_sym"),
        )
        .unwrap();
        assert!(changed);
        assert_eq!(moved.matches("(name \"Libdock_Parts\")").count(), 1);
        assert!(moved.contains("D:/New/") && !moved.contains("C:/Old/"));
    }

    #[test]
    fn keeps_crlf_line_endings_and_creates_missing_tables() {
        let crlf = TABLE.replace('\n', "\r\n");
        let (text, _) = upsert_entry(&crlf, "sym_lib_table", &entry_line("x")).unwrap();
        assert!(text.contains("\r\n") && !text.replace("\r\n", "").contains('\n'));

        let (fresh, changed) = upsert_entry("", "fp_lib_table", &entry_line("x")).unwrap();
        assert!(changed && fresh.starts_with("(fp_lib_table\n\t(version 7)"));
        assert!(upsert_entry(
            "garbage without a closing line",
            "fp_lib_table",
            &entry_line("x")
        )
        .is_err());
    }

    #[test]
    fn project_entries_use_kiprjmod_and_a_missing_table_is_created() {
        let dir = scratch("project");
        let settings = Settings {
            destination: Destination::Project,
            project_dir: dir.clone(),
            project_library_subdir: "libs\\libdock".to_string(),
            ..Settings::default()
        };

        let target = target(&settings).unwrap();
        assert_eq!(
            target.symbol_uri,
            "${KIPRJMOD}/libs/libdock/Libdock_Parts.kicad_sym"
        );
        assert_eq!(
            target.footprint_uri,
            "${KIPRJMOD}/libs/libdock/Libdock_Parts.pretty"
        );
        assert!(!status(&target).symbols);

        let done = register(&settings).unwrap();
        assert_eq!(done.changed.len(), 2);
        assert!(status(&target).complete());
        let table = fs::read_to_string(dir.join("fp-lib-table")).unwrap();
        assert!(table.starts_with("(fp_lib_table"));
        // Registering again changes nothing.
        assert!(register(&settings).unwrap().changed.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn global_registration_backs_up_the_original_table_once() {
        let dir = scratch("global");
        let config = dir.join("kicad").join("10.0");
        fs::create_dir_all(&config).unwrap();
        fs::write(config.join("sym-lib-table"), TABLE).unwrap();
        fs::write(
            config.join("fp-lib-table"),
            TABLE.replace("sym_lib_table", "fp_lib_table"),
        )
        .unwrap();

        let mut settings = Settings {
            global_library_dir: dir.join("lib"),
            kicad_config_dir: Some(config.clone()),
            ..Settings::default()
        };
        register(&settings).unwrap();
        settings.global_library_dir = dir.join("elsewhere");
        register(&settings).unwrap();

        let backup = fs::read_to_string(config.join("sym-lib-table.libdock.bak")).unwrap();
        assert_eq!(backup, TABLE, "the backup is the untouched original");
        let table = fs::read_to_string(config.join("sym-lib-table")).unwrap();
        assert!(table.contains("elsewhere") && !table.contains("/lib/Libdock_Parts"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn finds_kicad_versions_newest_first() {
        let dir = scratch("detect");
        for version in ["9.0", "10.0", "8.0", "not-a-version"] {
            fs::create_dir_all(dir.join(version)).unwrap();
        }
        let names: Vec<String> = detect_in(&dir)
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["10.0", "9.0", "8.0"]);
        let _ = fs::remove_dir_all(&dir);
    }
}

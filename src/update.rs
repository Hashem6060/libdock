//! Update check and self-update from the project's GitHub releases.
//!
//! The newest published release is read from the GitHub API and compared with
//! the running version. On Windows the program can also replace its own
//! executable: the release's `...-x86_64-pc-windows-msvc.zip` is downloaded,
//! `libdock.exe` is taken out of it, the running executable is renamed to
//! `libdock.exe.old` (Windows allows renaming a running program, not deleting
//! it) and the new one is moved into place. The old file is removed on the next
//! start. Other systems are told about the update and pointed to the release
//! page.

use std::env;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

const REPO: &str = "Hashem6060/libdock";
/// Version of the running program.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// Refuse release archives larger than this.
const MAX_ARCHIVE_BYTES: u64 = 200 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Release {
    pub version: String,
    pub page_url: String,
    /// Release notes as written on GitHub.
    pub notes: String,
    asset: Option<Asset>,
}

#[derive(Debug, Clone)]
struct Asset {
    name: String,
    url: String,
}

impl Release {
    /// Whether this program can install the release itself.
    pub fn installable(&self) -> bool {
        self.asset.is_some()
    }
}

/// Suffix of the release archive built for this system, if the program can
/// update itself here.
fn asset_suffix() -> Option<&'static str> {
    match (env::consts::OS, env::consts::ARCH) {
        ("windows", "x86_64") => Some("x86_64-pc-windows-msvc.zip"),
        _ => None,
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .user_agent(format!("libdock/{}", CURRENT))
        .build()
        .into()
}

/// Ask GitHub for the newest release. `Some` only when it is newer than the
/// running version.
pub fn check() -> Result<Option<Release>, String> {
    let url = format!("https://api.github.com/repos/{}/releases/latest", REPO);
    let mut response = agent()
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|error| format!("cannot reach GitHub: {}", error))?;
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|error| format!("cannot read GitHub's answer: {}", error))?;
    parse_release(&text, CURRENT, asset_suffix())
}

fn parse_release(
    json: &str,
    current: &str,
    suffix: Option<&str>,
) -> Result<Option<Release>, String> {
    let value: Value = serde_json::from_str(json)
        .map_err(|error| format!("cannot read GitHub's answer: {}", error))?;
    let tag = value["tag_name"]
        .as_str()
        .ok_or("GitHub's answer has no release tag")?;
    let version = tag.trim_start_matches('v').to_string();
    if !is_newer(&version, current) {
        return Ok(None);
    }
    let asset = suffix.and_then(|suffix| {
        value["assets"]
            .as_array()?
            .iter()
            .find_map(|asset| {
                let name = asset["name"].as_str()?;
                name.ends_with(suffix).then(|| Asset {
                    name: name.to_string(),
                    url: asset["browser_download_url"]
                        .as_str()
                        .unwrap_or("")
                        .to_string(),
                })
            })
            .filter(|asset| asset.url.starts_with("https://"))
    });
    Ok(Some(Release {
        page_url: value["html_url"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| format!("https://github.com/{}/releases/latest", REPO)),
        notes: value["body"].as_str().unwrap_or("").trim().to_string(),
        version,
        asset,
    }))
}

/// Dotted numeric versions compared part by part; anything after `-` or `+`
/// (pre-release or build tags) is ignored.
pub fn is_newer(latest: &str, current: &str) -> bool {
    fn parts(version: &str) -> Vec<u64> {
        version
            .trim_start_matches('v')
            .split(['-', '+'])
            .next()
            .unwrap_or("")
            .split('.')
            .map(|part| part.parse().unwrap_or(0))
            .collect()
    }
    let (mut latest, mut current) = (parts(latest), parts(current));
    let len = latest.len().max(current.len());
    latest.resize(len, 0);
    current.resize(len, 0);
    latest > current
}

/// Download `release` and replace the running executable with it. The new
/// version runs after the program is restarted ([`relaunch`]).
pub fn install(release: &Release) -> Result<(), String> {
    let asset = release.asset.as_ref().ok_or_else(|| {
        "this release has no build for this system; download it from the release page".to_string()
    })?;
    let mut response = agent()
        .get(&asset.url)
        .call()
        .map_err(|error| format!("cannot download {}: {}", asset.name, error))?;
    let archive = response
        .body_mut()
        .with_config()
        .limit(MAX_ARCHIVE_BYTES)
        .read_to_vec()
        .map_err(|error| format!("cannot download {}: {}", asset.name, error))?;
    let executable = extract_executable(&archive)?;
    let current = env::current_exe()
        .map_err(|error| format!("cannot find the running program: {}", error))?;
    swap_executable(&current, &executable)
}

/// `libdock.exe` from the release archive, wherever it sits in it.
fn extract_executable(archive: &[u8]) -> Result<Vec<u8>, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(archive))
        .map_err(|error| format!("the update archive is damaged: {}", error))?;
    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .map_err(|error| format!("the update archive is damaged: {}", error))?;
        let is_executable = entry
            .enclosed_name()
            .and_then(|path| path.file_name().map(|name| name == "libdock.exe"))
            .unwrap_or(false);
        if !is_executable {
            continue;
        }
        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .map_err(|error| format!("the update archive is damaged: {}", error))?;
        if !bytes.starts_with(b"MZ") {
            return Err("the update archive does not hold a Windows program".to_string());
        }
        return Ok(bytes);
    }
    Err("the update archive does not contain libdock.exe".to_string())
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

/// Put `new_bytes` where `current` is. The running file is renamed aside
/// first, and renamed back if the new one cannot be moved in.
fn swap_executable(current: &Path, new_bytes: &[u8]) -> Result<(), String> {
    let old = sibling(current, ".old");
    let staged = sibling(current, ".new");
    let denied = |error: std::io::Error| {
        format!(
            "cannot update {}: {} (reinstall from the release page if the folder is not writable)",
            current.display(),
            error
        )
    };
    let _ = fs::remove_file(&old);
    fs::write(&staged, new_bytes).map_err(denied)?;
    if let Err(error) = fs::rename(current, &old) {
        let _ = fs::remove_file(&staged);
        return Err(denied(error));
    }
    if let Err(error) = fs::rename(&staged, current) {
        let _ = fs::rename(&old, current);
        let _ = fs::remove_file(&staged);
        return Err(denied(error));
    }
    Ok(())
}

/// Delete the executable left behind by the previous update.
pub fn remove_old_executable() {
    if let Ok(current) = env::current_exe() {
        let _ = fs::remove_file(sibling(&current, ".old"));
    }
}

/// Start the (updated) program again with the arguments of this run.
pub fn relaunch() -> Result<(), String> {
    let current = env::current_exe()
        .map_err(|error| format!("cannot find the running program: {}", error))?;
    std::process::Command::new(current)
        .args(env::args().skip(1))
        .spawn()
        .map_err(|error| format!("cannot restart: {}", error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn versions_compare_numerically_not_as_text() {
        assert!(is_newer("0.1.10", "0.1.9"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(is_newer("0.2", "0.1.5"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.1.0-beta.1"));
        assert!(!is_newer("0.0.9", "0.1.0"));
    }

    fn release_json(tag: &str) -> String {
        format!(
            r#"{{"tag_name":"{tag}","html_url":"https://github.com/o/r/releases/tag/{tag}","body":" Notes ",
            "assets":[
              {{"name":"libdock-{tag}-setup.exe","browser_download_url":"https://example.com/setup.exe"}},
              {{"name":"libdock-{tag}-x86_64-pc-windows-msvc.zip","browser_download_url":"https://example.com/win.zip"}},
              {{"name":"libdock-{tag}-aarch64-apple-darwin.tar.gz","browser_download_url":"https://example.com/mac.tar.gz"}}
            ]}}"#
        )
    }

    #[test]
    fn a_newer_release_picks_the_archive_for_this_system() {
        let release = parse_release(
            &release_json("v0.2.0"),
            "0.1.0",
            Some("x86_64-pc-windows-msvc.zip"),
        )
        .unwrap()
        .expect("newer release");
        assert_eq!(release.version, "0.2.0");
        assert_eq!(release.notes, "Notes");
        assert_eq!(release.asset.unwrap().url, "https://example.com/win.zip");
    }

    #[test]
    fn same_or_older_release_is_not_an_update() {
        assert!(parse_release(&release_json("v0.1.0"), "0.1.0", None)
            .unwrap()
            .is_none());
        assert!(parse_release(&release_json("v0.1.0"), "0.3.0", None)
            .unwrap()
            .is_none());
    }

    #[test]
    fn unsupported_system_still_reports_the_update_without_an_archive() {
        let release = parse_release(&release_json("v0.2.0"), "0.1.0", None)
            .unwrap()
            .unwrap();
        assert!(!release.installable());
    }

    fn zip_with(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in entries {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn the_executable_is_found_inside_the_release_folder() {
        let archive = zip_with(&[
            ("libdock-v0.2.0/README.md", b"readme"),
            ("libdock-v0.2.0/libdock.exe", b"MZ-new-program"),
        ]);
        assert_eq!(extract_executable(&archive).unwrap(), b"MZ-new-program");
    }

    #[test]
    fn an_archive_without_a_windows_program_is_rejected() {
        let missing = zip_with(&[("libdock-v0.2.0/README.md", b"readme")]);
        assert!(extract_executable(&missing).is_err());
        let wrong = zip_with(&[("libdock.exe", b"#!/bin/sh")]);
        assert!(extract_executable(&wrong).is_err());
    }

    #[test]
    fn swapping_keeps_the_old_file_aside_and_the_new_one_in_place() {
        let dir = env::temp_dir().join(format!("libdock-update-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("libdock.exe");
        fs::write(&exe, b"old").unwrap();
        fs::write(dir.join("libdock.exe.old"), b"stale").unwrap();

        swap_executable(&exe, b"new").unwrap();

        assert_eq!(fs::read(&exe).unwrap(), b"new");
        assert_eq!(fs::read(dir.join("libdock.exe.old")).unwrap(), b"old");
        assert!(!dir.join("libdock.exe.new").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}

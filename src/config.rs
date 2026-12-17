use std::env;
use std::fs;
use std::path::{Path, PathBuf};

/// Where imported parts are saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destination {
    /// One library folder shared by every KiCad project, registered in KiCad's
    /// own (global) library tables.
    Global,
    /// A library folder inside one KiCad project, registered in that project's
    /// library tables and referenced with `${KIPRJMOD}` so the project stays
    /// portable.
    Project,
}

impl Destination {
    fn name(self) -> &'static str {
        match self {
            Self::Global => "Global",
            Self::Project => "Project",
        }
    }
}

/// Default library folder inside a project, relative to the project folder.
pub const DEFAULT_PROJECT_SUBDIR: &str = "libs/libdock";

/// Runtime settings. `libraries.xml` and `settings.xml` keep the layout the
/// original WinForms application wrote; the destination, registration and
/// ZIP options are clone extensions stored alongside.
#[derive(Debug, Clone)]
pub struct Settings {
    pub destination: Destination,
    /// Library folder used by the global destination.
    pub global_library_dir: PathBuf,
    /// KiCad project folder used by the project destination (may be empty).
    pub project_dir: PathBuf,
    /// Library folder inside the project, relative to `project_dir`.
    pub project_library_subdir: String,
    /// Add the library to KiCad's library tables after every import.
    pub register_in_kicad: bool,
    /// KiCad settings folder holding the global tables; `None` means the
    /// newest one found.
    pub kicad_config_dir: Option<PathBuf>,
    pub downloads_dir: PathBuf,
    /// Keep the downloaded `LIB_*.zip` after a successful import.
    pub keep_zip: bool,
    pub show_instructions: bool,
    pub ecad_tool: String,
    pub user_id: String,
    pub email: String,
    pub overwrite: bool,
    /// Dark colour theme (the light theme when false).
    pub dark_mode: bool,
    /// Show search results as a grid of cards instead of a list.
    pub grid_view: bool,
    /// Look for a newer release on GitHub when the GUI starts.
    pub check_updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            destination: Destination::Global,
            global_library_dir: default_global_library_dir(),
            project_dir: PathBuf::new(),
            project_library_subdir: DEFAULT_PROJECT_SUBDIR.to_string(),
            register_in_kicad: true,
            kicad_config_dir: None,
            downloads_dir: default_downloads_dir(),
            keep_zip: true,
            show_instructions: true,
            ecad_tool: "KiCad EDA".to_string(),
            user_id: String::new(),
            email: String::new(),
            overwrite: false,
            dark_mode: true,
            grid_view: false,
            check_updates: true,
        }
    }
}

/// Default directory for the two XML settings files. The original uses
/// `Application.UserAppDataPath\..\libraries.xml`; this clone uses a portable
/// equivalent under `%APPDATA%\libdock` on Windows.
pub fn default_config_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(appdata) = env::var("APPDATA") {
            return PathBuf::from(appdata).join("libdock");
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(home) = env::var("XDG_CONFIG_HOME") {
            return PathBuf::from(home).join("libdock");
        }
        if let Ok(home) = env::var("HOME") {
            return PathBuf::from(home).join(".config").join("libdock");
        }
    }
    PathBuf::from(".")
}

fn home_dir() -> Option<PathBuf> {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    env::var(variable).ok().map(PathBuf::from)
}

pub fn default_downloads_dir() -> PathBuf {
    match home_dir() {
        Some(home) => home.join("Downloads"),
        None => PathBuf::from("downloads"),
    }
}

/// `Documents\KiCad\libdock`, next to the folder KiCad keeps its own user
/// libraries in.
pub fn default_global_library_dir() -> PathBuf {
    match home_dir() {
        Some(home) => home.join("Documents").join("KiCad").join("libdock"),
        None => PathBuf::from("libdock"),
    }
}

impl Settings {
    /// Folder the library files (`Libdock_Parts.*`) are written to.
    pub fn library_dir(&self) -> PathBuf {
        match self.destination {
            Destination::Global => self.global_library_dir.clone(),
            Destination::Project => {
                // Push the subfolder part by part so a "libs/libdock" entry gets
                // the platform's separators.
                let mut path = self.project_dir.clone();
                for part in self.project_library_subdir.split(['/', '\\']) {
                    if !part.is_empty() {
                        path.push(part);
                    }
                }
                path
            }
        }
    }

    /// Use a plain library folder (the `--library-dir` option).
    pub fn use_global_dir(&mut self, dir: PathBuf) {
        self.destination = Destination::Global;
        self.global_library_dir = dir;
    }

    /// Load `libraries.xml` and `settings.xml` from `config_dir`. Missing files
    /// are treated as empty; invalid values fall back to defaults.
    pub fn load(config_dir: &Path) -> Self {
        let mut settings = Self::default();

        let kicad_path = config_dir.join("libraries.xml");
        if let Ok(xml) = fs::read_to_string(&kicad_path) {
            let value = |tag: &str| xml_value(&xml, tag).map(|v| v.trim().to_string());
            let nonempty = |tag: &str| value(tag).filter(|v| !v.is_empty());

            if let Some(show) = value("ShowInstruction") {
                settings.show_instructions = show == "1";
            }
            if let Some(flag) = value("RegisterInKiCad") {
                settings.register_in_kicad = flag == "1";
            }
            settings.kicad_config_dir = nonempty("KiCadConfigDirectory").map(PathBuf::from);

            match nonempty("Destination").as_deref() {
                Some("Project") => {
                    settings.destination = Destination::Project;
                    settings.project_dir = nonempty("ProjectDirectory")
                        .map(PathBuf::from)
                        .unwrap_or_default();
                    settings.project_library_subdir = nonempty("ProjectSubdirectory")
                        .unwrap_or_else(|| DEFAULT_PROJECT_SUBDIR.to_string());
                    if let Some(dir) = nonempty("GlobalDirectory") {
                        settings.global_library_dir = PathBuf::from(dir);
                    }
                }
                Some("Global") => {
                    if let Some(dir) = nonempty("GlobalDirectory").or_else(|| nonempty("Directory"))
                    {
                        settings.global_library_dir = PathBuf::from(dir);
                    }
                    settings.project_dir = nonempty("ProjectDirectory")
                        .map(PathBuf::from)
                        .unwrap_or_default();
                    if let Some(sub) = nonempty("ProjectSubdirectory") {
                        settings.project_library_subdir = sub;
                    }
                }
                // Files written by the original application only know one
                // folder. When it sits inside a KiCad project, treat it as that
                // project's library; otherwise it is the global one.
                _ => {
                    if let Some(dir) = nonempty("Directory").map(PathBuf::from) {
                        match project_containing(&dir) {
                            Some((project, subdir)) => {
                                settings.destination = Destination::Project;
                                settings.project_dir = project;
                                settings.project_library_subdir = subdir;
                            }
                            None => settings.global_library_dir = dir,
                        }
                    }
                }
            }
        }

        let main_path = config_dir.join("settings.xml");
        if let Ok(xml) = fs::read_to_string(&main_path) {
            if let Some(v) = xml_value(&xml, "DownloadsFolder") {
                if !v.trim().is_empty() {
                    settings.downloads_dir = PathBuf::from(v.trim());
                }
            }
            if let Some(v) = xml_value(&xml, "YourEcadTool") {
                if !v.trim().is_empty() {
                    settings.ecad_tool = v.trim().to_string();
                }
            }
            if let Some(v) = xml_value(&xml, "userID") {
                settings.user_id = v.trim().to_string();
            }
            if let Some(v) = xml_value(&xml, "emailAddress") {
                settings.email = v.trim().to_string();
            }
            if let Some(v) = xml_value(&xml, "KeepZip") {
                settings.keep_zip = v.trim() != "0";
            }
            if let Some(v) = xml_value(&xml, "Theme") {
                settings.dark_mode = !v.trim().eq_ignore_ascii_case("light");
            }
            if let Some(v) = xml_value(&xml, "ResultsView") {
                settings.grid_view = v.trim().eq_ignore_ascii_case("grid");
            }
            if let Some(v) = xml_value(&xml, "CheckUpdates") {
                settings.check_updates = v.trim() != "0";
            }
        }

        settings
    }

    /// Write both configuration files, mirroring the original settings forms.
    pub fn save(&self, config_dir: &Path) -> Result<(), std::io::Error> {
        fs::create_dir_all(config_dir)?;

        let kicad = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
             <!--libdock library settings-->\n\
             <Settings>\n  <Libraries>\n    <Directory>{}</Directory>\n    <ShowInstruction>{}</ShowInstruction>\n    <Destination>{}</Destination>\n    <GlobalDirectory>{}</GlobalDirectory>\n    <ProjectDirectory>{}</ProjectDirectory>\n    <ProjectSubdirectory>{}</ProjectSubdirectory>\n    <RegisterInKiCad>{}</RegisterInKiCad>\n    <KiCadConfigDirectory>{}</KiCadConfigDirectory>\n  </Libraries>\n</Settings>\n",
            xml_escape(&self.library_dir().to_string_lossy()),
            if self.show_instructions { "1" } else { "0" },
            self.destination.name(),
            xml_escape(&self.global_library_dir.to_string_lossy()),
            xml_escape(&self.project_dir.to_string_lossy()),
            xml_escape(&self.project_library_subdir),
            if self.register_in_kicad { "1" } else { "0" },
            xml_escape(
                &self
                    .kicad_config_dir
                    .as_deref()
                    .map(|dir| dir.to_string_lossy().into_owned())
                    .unwrap_or_default()
            ),
        );
        fs::write(config_dir.join("libraries.xml"), kicad)?;

        let main = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
             <Settings>\n  <DownloadsFolder>{}</DownloadsFolder>\n  <YourEcadTool>{}</YourEcadTool>\n  <AutoStart>False</AutoStart>\n  <userID>{}</userID>\n  <emailAddress>{}</emailAddress>\n  <KeepZip>{}</KeepZip>\n  <Theme>{}</Theme>\n  <ResultsView>{}</ResultsView>\n  <CheckUpdates>{}</CheckUpdates>\n</Settings>\n",
            xml_escape(&self.downloads_dir.to_string_lossy()),
            xml_escape(&self.ecad_tool),
            xml_escape(&self.user_id),
            xml_escape(&self.email),
            if self.keep_zip { "1" } else { "0" },
            if self.dark_mode { "Dark" } else { "Light" },
            if self.grid_view { "Grid" } else { "List" },
            if self.check_updates { "1" } else { "0" },
        );
        fs::write(config_dir.join("settings.xml"), main)?;
        Ok(())
    }
}

/// The nearest folder above `dir` that holds a KiCad project (`*.kicad_pro`),
/// and `dir` relative to it with forward slashes.
fn project_containing(dir: &Path) -> Option<(PathBuf, String)> {
    for ancestor in dir.ancestors().skip(1).take(8) {
        if has_project_file(ancestor) {
            let relative = dir.strip_prefix(ancestor).ok()?;
            let subdir = relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            return Some((ancestor.to_path_buf(), subdir));
        }
    }
    None
}

/// Does `dir` contain a KiCad project file?
pub fn has_project_file(dir: &Path) -> bool {
    fs::read_dir(dir)
        .map(|entries| {
            entries.flatten().any(|entry| {
                entry
                    .path()
                    .extension()
                    .map(|ext| ext.eq_ignore_ascii_case("kicad_pro"))
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn xml_value(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{}>", tag);
    let close = format!("</{}>", tag);
    let start = xml.find(&open)? + open.len();
    let end = xml.get(start..)?.find(&close)? + start;
    Some(unescape(xml.get(start..end)?))
}

fn unescape(value: &str) -> String {
    value
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("ll-config-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reads_nested_setting() {
        let xml = "<Settings><Libraries><Directory>C:\\Lib</Directory><ShowInstruction>1</ShowInstruction></Libraries></Settings>";
        assert_eq!(xml_value(xml, "Directory").as_deref(), Some("C:\\Lib"));
        assert_eq!(xml_value(xml, "ShowInstruction").as_deref(), Some("1"));
    }

    #[test]
    fn project_destination_round_trips_and_resolves_inside_the_project() {
        let dir = scratch("roundtrip");
        let settings = Settings {
            destination: Destination::Project,
            project_dir: dir.join("My & Project"),
            project_library_subdir: "libs/libdock".to_string(),
            register_in_kicad: false,
            keep_zip: false,
            kicad_config_dir: Some(dir.join("kicad").join("10.0")),
            dark_mode: false,
            grid_view: true,
            check_updates: false,
            ..Settings::default()
        };
        settings.save(&dir).unwrap();

        let loaded = Settings::load(&dir);
        assert_eq!(loaded.destination, Destination::Project);
        assert_eq!(loaded.project_dir, settings.project_dir);
        assert_eq!(
            loaded.library_dir(),
            settings.project_dir.join("libs/libdock")
        );
        assert!(!loaded.register_in_kicad);
        assert!(!loaded.keep_zip);
        assert!(!loaded.dark_mode);
        assert!(!loaded.check_updates);
        assert!(loaded.grid_view);
        assert_eq!(loaded.kicad_config_dir, settings.kicad_config_dir);
        // The legacy <Directory> element still names the effective library.
        let xml = fs::read_to_string(dir.join("libraries.xml")).unwrap();
        assert_eq!(
            xml_value(&xml, "Directory").map(PathBuf::from),
            Some(settings.library_dir())
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn single_folder_files_from_the_original_app_infer_the_destination() {
        let dir = scratch("legacy");
        let project = dir.join("Unified X");
        fs::create_dir_all(project.join("libs").join("libdock")).unwrap();
        fs::write(project.join("Unified X.kicad_pro"), "{}").unwrap();
        let write = |library: &Path| {
            fs::write(
                dir.join("libraries.xml"),
                format!(
                    "<Settings><Libraries><Directory>{}</Directory></Libraries></Settings>",
                    library.display()
                ),
            )
            .unwrap();
        };

        write(&project.join("libs").join("libdock"));
        let inside = Settings::load(&dir);
        assert_eq!(inside.destination, Destination::Project);
        assert_eq!(inside.project_dir, project);
        assert_eq!(inside.project_library_subdir, "libs/libdock");

        let elsewhere = dir.join("plain");
        write(&elsewhere);
        let outside = Settings::load(&dir);
        assert_eq!(outside.destination, Destination::Global);
        assert_eq!(outside.global_library_dir, elsewhere);
        let _ = fs::remove_dir_all(&dir);
    }
}

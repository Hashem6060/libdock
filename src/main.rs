mod browser;
mod config;
mod epw;
mod footprint;
mod gui;
mod kicad;
mod library;
mod merge;
mod pipeline;
mod preview;
mod seed;
mod update;
mod watcher;
mod web;
mod zipio;

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use config::Settings;
use web::Client;

fn help() -> &'static str {
    "libdock - download parts from Component Search Engine into a KiCad library\n\n\
      Usage:\n  \
        libdock [OPTIONS] [ZIP ...]\n\n\
      Website options:\n  \
        --search <TERM>       Search Component Search Engine; returns refs for AI selection\n  \
        --part <REF>          Show part metadata and SamacSys part ID\n  \
        --download <REF>      Download the model ZIP and import it into KiCad (needs an account)\n  \
        --page <N>            With --search, result page to show (25 per page, default: 1)\n  \
        --manufacturer <NAME> With --search, only show this manufacturer (names are in the JSON output)\n  \
        --json                Emit machine-readable JSON\n  \
        --no-import           With --download, save the ZIP but do not import it\n\n\
      The egui GUI searches with paging and a manufacturer filter, shows model\n\
      availability badges, and has a Download button per result that fetches the\n\
      part and imports it into KiCad. Library folders live in the Settings screen.\n\
      The site serves at most 40 pages (1000 results) per query; narrow with\n\
      --manufacturer or a longer search term beyond that.\n\n\
      Local processing options:\n  \
        --config-dir <DIR>     Directory holding libraries.xml / settings.xml\n  \
        --library-dir <DIR>    Folder of the global library (overrides libraries.xml)\n  \
        --project <DIR>        Save into <DIR>/libs/libdock of this KiCad project; 3D models\n                                use ${KIPRJMOD} so the project stays portable\n  \
        --register             Add the library to KiCad's library tables after importing\n  \
        --downloads-dir <DIR>  Watch/staging folder for downloaded ZIPs\n  \
        --interval <SECONDS>   Poll interval for --watch (default: 2)\n  \
        --overwrite            Replace existing library records\n  \
        --no-instructions      Set ShowInstruction to 0\n  \
        --save-config          Write the effective settings and exit\n  \
        --gui                  Open the egui/eframe GUI\n  \
        --watch                Run the headless polling watcher\n  \
        --version              Show the version\n  \
        --check-update         Check GitHub for a newer version\n  \
        --update              Install the newest version (Windows; elsewhere shows the download page)\n  \
        --help                 Show this help\n\n\
      Website requests go through an embedded browser (Microsoft Edge, Google\n\
      Chrome or Chromium must be installed; set LIBDOCK_BROWSER to pick one). If\n\
      the site asks for a check, a browser window opens so you can complete it.\n\
      The site serves downloads only to signed-in accounts: set LIBDOCK_EMAIL and\n\
      LIBDOCK_PASSWORD with your free Component Search Engine login.\n\
      REF can be a /part-view/ URL, PART_NUMBER|MANUFACTURER, a part number,\n\
      or a numeric SamacSys part ID.\n\n\
      With one or more ZIP paths the files are processed once and the program exits.\n\
      On Windows, starting with no arguments opens the GUI; use --watch for\n\
      the headless watcher."
}

#[derive(Default)]
struct Args {
    zips: Vec<PathBuf>,
    config_dir: Option<PathBuf>,
    library_dir: Option<PathBuf>,
    project: Option<PathBuf>,
    register: bool,
    downloads_dir: Option<PathBuf>,
    interval: u64,
    overwrite: bool,
    no_instructions: bool,
    save_config: bool,
    watch: bool,
    gui: bool,
    check_update: bool,
    update: bool,
    help: bool,
    version: bool,
    search: Option<String>,
    part: Option<String>,
    download: Option<String>,
    page: usize,
    manufacturer: Option<String>,
    json: bool,
    no_import: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        interval: 2,
        page: 1,
        ..Args::default()
    };
    let mut iter = env::args().skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--help" | "-h" => args.help = true,
            "--version" | "-V" => args.version = true,
            "--overwrite" => args.overwrite = true,
            "--no-instructions" => args.no_instructions = true,
            "--save-config" => args.save_config = true,
            "--watch" => args.watch = true,
            "--gui" => args.gui = true,
            "--check-update" => args.check_update = true,
            "--update" => args.update = true,
            "--json" => args.json = true,
            "--no-import" => args.no_import = true,
            "--search" => args.search = Some(next_value(&mut iter, "--search")?),
            "--part" => args.part = Some(next_value(&mut iter, "--part")?),
            "--download" => args.download = Some(next_value(&mut iter, "--download")?),
            "--config-dir" => {
                args.config_dir = Some(PathBuf::from(next_value(&mut iter, "--config-dir")?));
            }
            "--library-dir" => {
                args.library_dir = Some(PathBuf::from(next_value(&mut iter, "--library-dir")?));
            }
            "--project" => {
                args.project = Some(PathBuf::from(next_value(&mut iter, "--project")?));
            }
            "--register" => args.register = true,
            "--downloads-dir" => {
                args.downloads_dir = Some(PathBuf::from(next_value(&mut iter, "--downloads-dir")?));
            }
            "--interval" => {
                let value = next_value(&mut iter, "--interval")?;
                args.interval = value
                    .parse::<u64>()
                    .map_err(|_| format!("invalid interval: {}", value))?;
            }
            "--page" => {
                let value = next_value(&mut iter, "--page")?;
                args.page = value
                    .parse::<usize>()
                    .ok()
                    .filter(|page| *page >= 1)
                    .ok_or_else(|| format!("invalid page: {}", value))?;
            }
            "--manufacturer" => {
                args.manufacturer = Some(next_value(&mut iter, "--manufacturer")?);
            }
            value if value.starts_with('-') => return Err(format!("unknown option: {}", value)),
            value => args.zips.push(PathBuf::from(value)),
        }
    }
    Ok(args)
}

fn next_value(iter: &mut impl Iterator<Item = String>, option: &str) -> Result<String, String> {
    iter.next()
        .ok_or_else(|| format!("{} requires a value", option))
}

fn web_command(args: &Args) -> Option<&'static str> {
    let mut commands = Vec::new();
    if args.search.is_some() {
        commands.push("search");
    }
    if args.part.is_some() {
        commands.push("part");
    }
    if args.download.is_some() {
        commands.push("download");
    }
    match commands.len() {
        0 => None,
        1 => Some(commands[0]),
        _ => Some("conflict"),
    }
}

fn fail(json: bool, command: &str, error: String) -> ExitCode {
    if json {
        println!("{}", web::error_json(command, &error));
    } else {
        eprintln!("error: {}", error);
    }
    ExitCode::FAILURE
}

fn run_web_command(command: &str, args: &Args, settings: &Settings) -> ExitCode {
    match command {
        "search" => {
            let term = args.search.as_deref().unwrap_or_default();
            let manufacturer = args.manufacturer.as_deref();
            match Client::new().and_then(|client| client.search(term, args.page, manufacturer)) {
                Ok(page) => {
                    if args.json {
                        println!("{}", web::search_json(term, &page));
                    } else if page.results.is_empty() {
                        println!("No parts found for {}.", term);
                    } else {
                        println!(
                            "{} of {} result(s) for {} (page {} of {}):",
                            page.results.len(),
                            page.total,
                            term,
                            page.page,
                            page.pages
                        );
                        for result in &page.results {
                            println!(
                                "[{}] {} - {}\n    {}\n    ref: {}",
                                result.uid,
                                result.part_number,
                                result.manufacturer,
                                result.description,
                                result.reference()
                            );
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(error) => fail(args.json, command, error),
            }
        }
        "part" => {
            let reference = args.part.as_deref().unwrap_or_default();
            match Client::new().and_then(|client| client.part_detail(reference)) {
                Ok(part) => {
                    if args.json {
                        println!("{}", web::part_json(&part));
                    } else {
                        println!(
                            "{} - {} (SamacSys ID {})",
                            part.part_number, part.manufacturer, part.samac_id
                        );
                        println!("Description: {}", part.description);
                        println!("Page: {}", part.part_url);
                    }
                    ExitCode::SUCCESS
                }
                Err(error) => fail(args.json, command, error),
            }
        }
        "download" => {
            let reference = args.download.as_deref().unwrap_or_default();
            let client = match Client::new() {
                Ok(client) => client,
                Err(error) => return fail(args.json, command, error),
            };
            if let (Ok(email), Ok(password)) =
                (env::var("LIBDOCK_EMAIL"), env::var("LIBDOCK_PASSWORD"))
            {
                match client.sign_in(&email, &password) {
                    Ok(web::SignIn::SignedIn) => eprintln!("Signed in as {}.", email),
                    Ok(web::SignIn::Unavailable(reason)) => {
                        eprintln!("note: {}; downloading without signing in", reason)
                    }
                    Err(error) => return fail(args.json, command, error),
                }
            }
            let download = match client.download(reference, &settings.downloads_dir) {
                Ok(download) => download,
                Err(error) => return fail(args.json, command, error),
            };
            let mut report = None;
            if !args.no_import {
                match pipeline::process_download(&download.path, settings) {
                    Ok(value) => {
                        if !settings.keep_zip {
                            let _ = std::fs::remove_file(&download.path);
                        }
                        report = Some(value)
                    }
                    Err(error) => return fail(args.json, command, error),
                }
            }
            if args.json {
                println!(
                    "{}",
                    web::download_json(&download, report.is_some(), report.as_ref())
                );
            } else {
                println!(
                    "Downloaded {} ({} bytes) to {}",
                    download.part_number,
                    download.bytes,
                    download.path.display()
                );
                if let Some(report) = &report {
                    println!("{}", report.summary());
                } else {
                    println!("Import skipped (--no-import).");
                }
            }
            ExitCode::SUCCESS
        }
        _ => fail(
            args.json,
            "web",
            "use only one of --search, --part, or --download".to_string(),
        ),
    }
}

fn run_update_command(install: bool) -> ExitCode {
    let release = match update::check() {
        Ok(Some(release)) => release,
        Ok(None) => {
            println!("libdock {} is up to date.", update::CURRENT);
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("error: {}", error);
            return ExitCode::FAILURE;
        }
    };
    println!(
        "libdock {} is available (you have {}).\n{}",
        release.version,
        update::CURRENT,
        release.page_url
    );
    if !release.notes.is_empty() {
        println!("\nWhat's new:\n{}\n", release.notes);
    }
    if !install {
        println!("Run libdock --update to install it.");
        return ExitCode::SUCCESS;
    }
    if !release.installable() {
        eprintln!(
            "error: libdock cannot update itself on this system; download it from the page above"
        );
        return ExitCode::FAILURE;
    }
    match update::install(&release) {
        Ok(()) => {
            println!(
                "Updated to libdock {}. Run it again to use the new version.",
                release.version
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {}", error);
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let _browser = browser::ShutdownGuard;
    update::remove_old_executable();
    let args = match parse_args() {
        Ok(value) => value,
        Err(error) => {
            eprintln!("error: {}\n\n{}", error, help());
            return ExitCode::FAILURE;
        }
    };
    if args.help {
        println!("{}", help());
        return ExitCode::SUCCESS;
    }
    if args.version {
        println!("libdock {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if args.check_update || args.update {
        return run_update_command(args.update);
    }

    if let Some(command) = web_command(&args) {
        let config_dir = args
            .config_dir
            .clone()
            .unwrap_or_else(config::default_config_dir);
        let mut settings = Settings::load(&config_dir);
        apply_overrides(&mut settings, &args);
        // Registering edits KiCad's own library tables, so on the command line
        // it is opt-in; the GUI exposes it as a saved setting.
        settings.register_in_kicad = args.register;
        return run_web_command(command, &args, &settings);
    }

    let config_dir = args
        .config_dir
        .clone()
        .unwrap_or_else(config::default_config_dir);
    let mut settings = Settings::load(&config_dir);
    apply_overrides(&mut settings, &args);
    if args.no_instructions {
        settings.show_instructions = false;
    }

    if args.save_config {
        if let Err(error) = settings.save(&config_dir) {
            eprintln!("error saving settings: {}", error);
            return ExitCode::FAILURE;
        }
        println!("Saved settings in {}", config_dir.display());
        return ExitCode::SUCCESS;
    }

    let no_args = env::args().len() == 1;
    let launch_gui = args.gui || (cfg!(windows) && no_args && args.zips.is_empty() && !args.watch);
    if launch_gui {
        return gui::run(&config_dir, settings);
    }
    settings.register_in_kicad = args.register;

    if args.watch || (args.zips.is_empty() && !cfg!(windows)) {
        if let Err(error) = watcher::run(&settings, Duration::from_secs(args.interval.max(1))) {
            eprintln!("error: {}", error);
            return ExitCode::FAILURE;
        }
        return ExitCode::SUCCESS;
    }

    let mut failed = false;
    for zip in &args.zips {
        match pipeline::process_download(zip, &settings) {
            Ok(report) => println!("{}\n---", report.summary()),
            Err(error) => {
                eprintln!("failed to process {}: {}", zip.display(), error);
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Command-line choices that override the saved settings.
fn apply_overrides(settings: &mut Settings, args: &Args) {
    // This clone deliberately ignores YourEcadTool: only the KiCad branch is
    // implemented, so the value is pinned to the string the original compares.
    settings.ecad_tool = "KiCad EDA".to_string();
    if let Some(dir) = &args.library_dir {
        settings.use_global_dir(dir.clone());
    }
    if let Some(dir) = &args.project {
        settings.destination = config::Destination::Project;
        settings.project_dir = dir.clone();
    }
    if let Some(dir) = &args.downloads_dir {
        settings.downloads_dir = dir.clone();
    }
    settings.overwrite = args.overwrite;
    // The registration choice is applied by the callers: it must survive
    // --save-config and the GUI, but not command-line imports.
}

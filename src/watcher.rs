use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::config::Settings;
use crate::pipeline::{self, ProcessReport};

/// Shared log messages produced by a background watcher.
pub type LogSink = Arc<Mutex<Vec<String>>>;

pub fn new_log_sink() -> LogSink {
    Arc::new(Mutex::new(Vec::new()))
}

pub fn push_log(sink: &LogSink, message: impl Into<String>) {
    if let Ok(mut log) = sink.lock() {
        log.push(message.into());
    }
}

/// The original `LL.processdownload` only accepts names beginning with
/// `LIB_` and ending in `.zip`; `.partial` downloads are skipped.
pub fn is_candidate(path: &Path) -> bool {
    let name = match path.file_name().and_then(|value| value.to_str()) {
        Some(value) => value,
        None => return false,
    };
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".partial") || !lower.ends_with(".zip") {
        return false;
    }
    lower.starts_with("lib_")
}

/// Polling watcher used by the CLI.
pub fn run(settings: &Settings, interval: Duration) -> Result<(), String> {
    fs::create_dir_all(&settings.downloads_dir)
        .map_err(|e| format!("cannot watch {}: {}", settings.downloads_dir.display(), e))?;

    let sink: LogSink = Arc::new(Mutex::new(Vec::new()));
    let mut seen = HashSet::new();
    println!("Watching {}", settings.downloads_dir.display());
    loop {
        if let Err(error) = scan_once(settings, &mut seen, &sink) {
            push_log(&sink, format!("watch scan failed: {}", error));
        }
        drain_stdout(&sink);
        thread::sleep(interval);
    }
}

fn drain_stdout(sink: &LogSink) {
    if let Ok(mut log) = sink.lock() {
        for message in log.drain(..) {
            println!("{}\n---", message);
        }
    }
}

/// A stoppable background watcher, used by the GUI.
pub struct WatcherHandle {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl WatcherHandle {
    pub fn start(settings: Settings, interval: Duration, sink: LogSink) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = thread::spawn(move || {
            let mut seen = HashSet::new();
            push_log(
                &sink,
                format!("Watching {}", settings.downloads_dir.display()),
            );
            while !flag.load(Ordering::Relaxed) {
                if let Err(error) = scan_once(&settings, &mut seen, &sink) {
                    push_log(&sink, format!("watch scan failed: {}", error));
                }
                thread::sleep(interval);
            }
            push_log(&sink, "Watcher stopped.");
        });
        Self {
            stop,
            thread: Some(thread),
        }
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }

    #[allow(dead_code)]
    pub fn is_running(&self) -> bool {
        self.thread.is_some()
    }
}

impl Drop for WatcherHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

fn scan_once(
    settings: &Settings,
    seen: &mut HashSet<String>,
    sink: &LogSink,
) -> Result<(), String> {
    fs::create_dir_all(&settings.downloads_dir)
        .map_err(|e| format!("cannot read {}: {}", settings.downloads_dir.display(), e))?;

    let entries = fs::read_dir(&settings.downloads_dir)
        .map_err(|e| format!("cannot read {}: {}", settings.downloads_dir.display(), e))?;

    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot read directory entry: {}", e))?;
        let path = entry.path();
        if !path.is_file() || !is_candidate(&path) {
            continue;
        }
        let key = path.to_string_lossy().into_owned();
        if !seen.insert(key) {
            continue;
        }

        match pipeline::process_download(&path, settings) {
            Ok(report) => {
                push_log(sink, report.summary());
                log_processed(settings, &path, &report);
            }
            Err(error) => push_log(
                sink,
                format!("failed to process {}: {}", path.display(), error),
            ),
        }
    }
    Ok(())
}

fn log_processed(settings: &Settings, zip_path: &Path, report: &ProcessReport) {
    let log_path = settings.library_dir().join("libdock.log");
    let line = format!(
        "{}\t{}\t{}",
        zip_path.display(),
        report.part,
        report.summary().replace('\n', "; ")
    );
    use std::io::Write;
    if let Ok(mut file) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
    {
        let _ = writeln!(file, "{}", line);
    }
}

#[cfg(test)]
mod tests {
    use super::is_candidate;
    use std::path::Path;

    #[test]
    fn filters_download_names() {
        assert!(is_candidate(Path::new("LIB_NE555DR.zip")));
        assert!(!is_candidate(Path::new("LIB_NE555DR.zip.partial")));
        assert!(!is_candidate(Path::new("part.zip")));
        assert!(!is_candidate(Path::new("LIB_NE555DR.epw")));
    }
}

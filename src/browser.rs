//! Embedded browser used for every request to the Component Search Engine.
//!
//! The site sits behind a Cloudflare challenge that plain HTTP clients cannot
//! pass, however they present themselves. libdock therefore drives a real
//! Chromium-family browser (Microsoft Edge, Google Chrome or Chromium) over the
//! DevTools Protocol: the browser opens the site, passes the check, and every
//! search, part page, preview and model download is then fetched from inside
//! that page, so it carries the browser's cookies and TLS identity.
//!
//! One browser is started on first use and shared by the whole process. Its
//! window sits off-screen; it is brought forward only when the site asks for a
//! check a person has to complete, and hidden again afterwards.
//! `LIBDOCK_BROWSER` selects the executable.

use std::env;
use std::fs;
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tungstenite::client::client_with_config;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Message, WebSocket};

/// Wait this long for the check to pass by itself before showing the window.
const REVEAL_AFTER: Duration = Duration::from_secs(8);
/// Give a person this long to complete a check shown in the window.
const CHALLENGE_TIMEOUT: Duration = Duration::from_secs(300);
/// Longest a single in-page request may take.
const FETCH_TIMEOUT_MS: u64 = 115_000;
const OFFSCREEN: i64 = -32_000;

pub struct Request<'a> {
    pub url: &'a str,
    pub referer: Option<&'a str>,
    pub accept: &'a str,
    /// An `application/x-www-form-urlencoded` body; makes the request a POST.
    pub body: Option<String>,
}

pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
    pub content_type: String,
    /// Final URL after redirects.
    pub url: String,
}

static BROWSER: Mutex<Option<Browser>> = Mutex::new(None);

/// Fetch `request` from inside the shared browser. `home` is the site's home
/// page; it is opened first so the request runs on the site's origin.
pub fn fetch(home: &str, request: &Request) -> Result<Response, String> {
    let mut guard = BROWSER.lock().unwrap_or_else(|error| error.into_inner());
    if guard.is_none() {
        *guard = Some(Browser::launch()?);
    }
    let browser = guard.as_mut().expect("browser was just launched");
    let result = browser.fetch(home, request);
    if result.is_err() && !browser.is_running() {
        // The browser was closed (for example by the person looking at it);
        // the next request starts a fresh one.
        *guard = None;
    }
    result
}

/// Close the shared browser and delete its profile. Safe to call at any time.
pub fn shutdown() {
    *BROWSER.lock().unwrap_or_else(|error| error.into_inner()) = None;
}

/// Closes the browser when dropped; hold one in `main`.
pub struct ShutdownGuard;

impl Drop for ShutdownGuard {
    fn drop(&mut self) {
        shutdown();
    }
}

struct Browser {
    child: Child,
    profile: PathBuf,
    socket: WebSocket<TcpStream>,
    next_id: u64,
    session: String,
    window: i64,
    /// Origin the work tab is on and has passed the check for.
    origin: Option<String>,
    broken: bool,
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self
            .socket
            .get_ref()
            .set_read_timeout(Some(Duration::from_secs(2)));
        let _ = self.cmd("Browser.close", json!({}), false);
        let _ = self.child.kill();
        let _ = self.child.wait();
        for _ in 0..10 {
            if fs::remove_dir_all(&self.profile).is_ok() || !self.profile.exists() {
                break;
            }
            thread::sleep(Duration::from_millis(200));
        }
    }
}

impl Browser {
    fn launch() -> Result<Self, String> {
        let executable = find_browser()?;
        let profile = env::temp_dir().join(format!("libdock-browser-{}", std::process::id()));
        let _ = fs::remove_dir_all(&profile);
        fs::create_dir_all(&profile)
            .map_err(|error| format!("cannot create {}: {}", profile.display(), error))?;

        let spawned = Command::new(&executable)
            .arg(format!("--user-data-dir={}", profile.display()))
            .args([
                "--remote-debugging-port=0",
                "--no-first-run",
                "--no-default-browser-check",
                "--mute-audio",
                "--disable-background-timer-throttling",
                "--disable-renderer-backgrounding",
                "--disable-backgrounding-occluded-windows",
                "--window-position=-32000,-32000",
                "--window-size=1000,760",
                "about:blank",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let mut child = match spawned {
            Ok(child) => child,
            Err(error) => {
                let _ = fs::remove_dir_all(&profile);
                return Err(format!("cannot start {}: {}", executable.display(), error));
            }
        };

        let socket = match open_socket(&mut child, &profile) {
            Ok(socket) => socket,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_dir_all(&profile);
                return Err(error);
            }
        };

        // From here on `Drop` closes the browser and removes the profile.
        let mut browser = Self {
            child,
            profile,
            socket,
            next_id: 0,
            session: String::new(),
            window: 0,
            origin: None,
            broken: false,
        };
        browser.attach()?;
        Ok(browser)
    }

    /// Attach to the browser's first tab and find its window.
    fn attach(&mut self) -> Result<(), String> {
        let targets = self.cmd("Target.getTargets", json!({}), false)?;
        let target_id = targets["targetInfos"]
            .as_array()
            .and_then(|infos| {
                infos
                    .iter()
                    .find(|info| info["type"] == "page")
                    .and_then(|info| info["targetId"].as_str())
            })
            .map(str::to_string);
        let target_id = match target_id {
            Some(id) => id,
            None => self.cmd("Target.createTarget", json!({"url": "about:blank"}), false)?
                ["targetId"]
                .as_str()
                .ok_or("the browser opened no tab")?
                .to_string(),
        };
        let attached = self.cmd(
            "Target.attachToTarget",
            json!({"targetId": target_id, "flatten": true}),
            false,
        )?;
        self.session = attached["sessionId"]
            .as_str()
            .ok_or("the browser gave no tab session")?
            .to_string();
        let window = self.cmd(
            "Browser.getWindowForTarget",
            json!({"targetId": target_id}),
            false,
        )?;
        self.window = window["windowId"].as_i64().unwrap_or(0);
        Ok(())
    }

    fn is_running(&mut self) -> bool {
        !self.broken && matches!(self.child.try_wait(), Ok(None))
    }

    /// Send one DevTools command and wait for its reply. `session` addresses
    /// the work tab; otherwise the browser itself.
    fn cmd(&mut self, method: &str, params: Value, session: bool) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        let mut message = json!({"id": id, "method": method, "params": params});
        if session {
            message["sessionId"] = json!(self.session);
        }
        if let Err(error) = self.socket.send(Message::Text(message.to_string().into())) {
            self.broken = true;
            return Err(format!("lost the connection to the browser: {}", error));
        }
        loop {
            let reply = match self.socket.read() {
                Ok(reply) => reply,
                Err(error) => {
                    self.broken = true;
                    return Err(format!("lost the connection to the browser: {}", error));
                }
            };
            let Message::Text(text) = reply else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<Value>(text.as_str()) else {
                continue;
            };
            if value.get("id").and_then(Value::as_u64) != Some(id) {
                continue; // an event or an answer to something else
            }
            if let Some(error) = value.get("error") {
                return Err(format!(
                    "browser command {} failed: {}",
                    method,
                    error["message"].as_str().unwrap_or("unknown error")
                ));
            }
            return Ok(value["result"].clone());
        }
    }

    /// Run a script in the work tab, waiting for a returned promise.
    fn evaluate(&mut self, expression: &str) -> Result<Value, String> {
        let result = self.cmd(
            "Runtime.evaluate",
            json!({"expression": expression, "awaitPromise": true, "returnByValue": true}),
            true,
        )?;
        if let Some(details) = result.get("exceptionDetails") {
            return Err(format!(
                "page script failed: {}",
                details["exception"]["description"]
                    .as_str()
                    .or_else(|| details["text"].as_str())
                    .unwrap_or("unknown error")
            ));
        }
        Ok(result["result"]["value"].clone())
    }

    fn set_window_visible(&mut self, visible: bool) -> Result<(), String> {
        let (left, top) = if visible {
            (100, 60)
        } else {
            (OFFSCREEN, OFFSCREEN)
        };
        self.cmd(
            "Browser.setWindowBounds",
            json!({
                "windowId": self.window,
                "bounds": {
                    "left": left, "top": top, "width": 1000, "height": 760,
                    "windowState": "normal"
                }
            }),
            false,
        )?;
        if visible {
            self.cmd("Page.bringToFront", json!({}), true)?;
        }
        Ok(())
    }

    /// Open the site's home page and wait until the Cloudflare check is over.
    fn open_site(&mut self, home: &str) -> Result<(), String> {
        self.origin = None;
        let origin = origin_of(home);
        self.cmd("Page.navigate", json!({"url": home}), true)?;

        let started = Instant::now();
        let mut shown = false;
        let outcome = loop {
            thread::sleep(Duration::from_millis(400));
            if self.broken {
                break Err("the browser was closed".to_string());
            }
            if let Ok(Value::String(state)) = self
                .evaluate("location.href + '\\n' + document.readyState + '\\n' + document.title")
            {
                let mut parts = state.splitn(3, '\n');
                let href = parts.next().unwrap_or("");
                let ready = parts.next().unwrap_or("");
                let title = parts.next().unwrap_or("");
                if href.starts_with(&origin) && ready != "loading" && !is_challenge_title(title) {
                    break Ok(());
                }
            }
            let elapsed = started.elapsed();
            if !shown && elapsed > REVEAL_AFTER {
                eprintln!(
                    "libdock: the site wants a browser check; complete it in the browser window that just opened"
                );
                shown = self.set_window_visible(true).is_ok();
            }
            if elapsed > CHALLENGE_TIMEOUT {
                break Err(
                    "the site's browser check was not completed; try again and finish the check in the browser window"
                        .to_string(),
                );
            }
        };
        if shown {
            let _ = self.set_window_visible(false);
        }
        outcome?;
        self.origin = Some(origin);
        Ok(())
    }

    fn fetch(&mut self, home: &str, request: &Request) -> Result<Response, String> {
        if self.origin.as_deref() != Some(origin_of(home).as_str()) {
            self.open_site(home)?;
        }
        let (mut response, mut challenged) = self.fetch_once(request)?;
        if challenged && request.body.is_none() {
            // The clearance expired; pass the check again and retry once.
            self.open_site(home)?;
            (response, challenged) = self.fetch_once(request)?;
        }
        if challenged {
            self.origin = None;
        }
        Ok(response)
    }

    /// One request from inside the page. The flag tells whether the answer is
    /// a Cloudflare challenge page.
    fn fetch_once(&mut self, request: &Request) -> Result<(Response, bool), String> {
        let mut options = json!({
            "headers": {"Accept": request.accept},
            "credentials": "include",
            "redirect": "follow",
        });
        if let Some(body) = &request.body {
            options["method"] = json!("POST");
            options["headers"]["Content-Type"] = json!("application/x-www-form-urlencoded");
            options["body"] = json!(body);
        }
        let script = format!(
            r#"(async () => {{
  const url = {url};
  const referer = {referer};
  const options = {options};
  const control = new AbortController();
  const timer = setTimeout(() => control.abort(), {timeout});
  options.signal = control.signal;
  try {{
    if (referer && new URL(referer).origin === location.origin) options.referrer = referer;
    const response = await fetch(url, options);
    const blob = await response.blob();
    const data = await new Promise((resolve, reject) => {{
      const reader = new FileReader();
      reader.onload = () => resolve(reader.result);
      reader.onerror = () => reject(reader.error);
      reader.readAsDataURL(blob);
    }});
    return JSON.stringify({{
      status: response.status,
      type: response.headers.get('content-type') || '',
      url: response.url,
      mitigated: response.headers.get('cf-mitigated') || '',
      data: data.slice(data.indexOf(',') + 1),
    }});
  }} catch (error) {{
    return JSON.stringify({{ error: String(error) }});
  }} finally {{
    clearTimeout(timer);
  }}
}})()"#,
            url = json!(request.url),
            referer = json!(request.referer),
            options = options,
            timeout = FETCH_TIMEOUT_MS,
        );
        let value = self.evaluate(&script)?;
        let text = value.as_str().ok_or("the browser returned no response")?;
        let reply: Value = serde_json::from_str(text)
            .map_err(|error| format!("cannot read the browser's response: {}", error))?;
        if let Some(error) = reply["error"].as_str() {
            return Err(format!("request to {} failed: {}", request.url, error));
        }
        let status = reply["status"].as_u64().unwrap_or(0) as u16;
        let body = base64_decode(reply["data"].as_str().unwrap_or(""))?;
        let challenged = matches!(status, 403 | 429 | 503)
            && (reply["mitigated"] == "challenge" || looks_like_challenge(&body));
        Ok((
            Response {
                status,
                body,
                content_type: reply["type"].as_str().unwrap_or("").to_string(),
                url: reply["url"].as_str().unwrap_or("").to_string(),
            },
            challenged,
        ))
    }
}

fn is_challenge_title(title: &str) -> bool {
    title.contains("Just a moment") || title.contains("Attention Required")
}

fn looks_like_challenge(body: &[u8]) -> bool {
    let head = &body[..body.len().min(16 * 1024)];
    let text = String::from_utf8_lossy(head);
    text.contains("Just a moment") || text.contains("challenges.cloudflare.com")
}

/// `https://host:port` of a URL.
fn origin_of(url: &str) -> String {
    match url.find("://") {
        Some(scheme_end) => {
            let rest = &url[scheme_end + 3..];
            let host_end = rest.find('/').unwrap_or(rest.len());
            url[..scheme_end + 3 + host_end].to_string()
        }
        None => url.to_string(),
    }
}

fn open_socket(
    child: &mut Child,
    profile: &std::path::Path,
) -> Result<WebSocket<TcpStream>, String> {
    let port_file = profile.join("DevToolsActivePort");
    let started = Instant::now();
    let contents = loop {
        if let Ok(text) = fs::read_to_string(&port_file) {
            if text.lines().count() >= 2 {
                break text;
            }
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!("the browser exited at startup ({})", status));
        }
        if started.elapsed() > Duration::from_secs(30) {
            return Err("the browser did not open its debugging port".to_string());
        }
        thread::sleep(Duration::from_millis(100));
    };
    let mut lines = contents.lines();
    let port = lines.next().unwrap_or("").trim();
    let path = lines.next().unwrap_or("").trim();

    let stream = TcpStream::connect(format!("127.0.0.1:{}", port))
        .map_err(|error| format!("cannot reach the browser: {}", error))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(150)))
        .map_err(|error| format!("cannot configure the browser connection: {}", error))?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(1 << 30))
        .max_frame_size(Some(1 << 30));
    let (socket, _) = client_with_config(
        format!("ws://127.0.0.1:{}{}", port, path),
        stream,
        Some(config),
    )
    .map_err(|error| format!("cannot talk to the browser: {}", error))?;
    Ok(socket)
}

fn find_browser() -> Result<PathBuf, String> {
    if let Ok(path) = env::var("LIBDOCK_BROWSER") {
        let path = PathBuf::from(path.trim());
        return if path.is_file() {
            Ok(path)
        } else {
            Err(format!(
                "LIBDOCK_BROWSER points to {}, which is not a file",
                path.display()
            ))
        };
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        for variable in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
            if let Ok(root) = env::var(variable) {
                let root = PathBuf::from(root);
                candidates.push(root.join(r"Microsoft\Edge\Application\msedge.exe"));
                candidates.push(root.join(r"Google\Chrome\Application\chrome.exe"));
                candidates.push(root.join(r"Chromium\Application\chrome.exe"));
            }
        }
    } else if cfg!(target_os = "macos") {
        for app in [
            "Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "Google Chrome.app/Contents/MacOS/Google Chrome",
            "Chromium.app/Contents/MacOS/Chromium",
        ] {
            candidates.push(PathBuf::from("/Applications").join(app));
        }
    } else {
        let names = [
            "microsoft-edge",
            "microsoft-edge-stable",
            "google-chrome",
            "google-chrome-stable",
            "chromium",
            "chromium-browser",
        ];
        if let Some(path) = env::var_os("PATH") {
            for dir in env::split_paths(&path) {
                for name in names {
                    candidates.push(dir.join(name));
                }
            }
        }
    }
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| {
            "no Chromium-based browser found; install Microsoft Edge or Google Chrome, or set LIBDOCK_BROWSER to its executable"
                .to_string()
        })
}

fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() / 4 * 3);
    let mut accumulator = 0u32;
    let mut bits = 0u32;
    for byte in input.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b'\r' | b'\n' => continue,
            _ => return Err("the browser returned malformed data".to_string()),
        } as u32;
        accumulator = (accumulator << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((accumulator >> bits) as u8);
            accumulator &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_handles_every_padding_length() {
        assert_eq!(base64_decode("").unwrap(), b"");
        assert_eq!(base64_decode("TQ==").unwrap(), b"M");
        assert_eq!(base64_decode("TWE=").unwrap(), b"Ma");
        assert_eq!(base64_decode("TWFu").unwrap(), b"Man");
        assert_eq!(base64_decode("UEsDBP8A").unwrap(), b"PK\x03\x04\xff\x00");
        assert!(base64_decode("TW!u").is_err());
    }

    #[test]
    fn origin_drops_path_and_keeps_port() {
        assert_eq!(
            origin_of("https://componentsearchengine.com/"),
            "https://componentsearchengine.com"
        );
        assert_eq!(
            origin_of("http://127.0.0.1:8080/x?y=1"),
            "http://127.0.0.1:8080"
        );
        assert_eq!(origin_of("https://example.com"), "https://example.com");
    }
}

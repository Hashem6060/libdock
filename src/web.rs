//! Programmatic access to the Component Search Engine website.
//!
//! Search and model download both work without an account: the site only needs
//! the cookies its first response sets plus a `Referer` header. Optional
//! overrides: `LIBDOCK_BASE_URL`, `LIBDOCK_MAX_DOWNLOAD_MB`.

use std::cell::Cell;
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const DEFAULT_BASE_URL: &str = "https://componentsearchengine.com";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const ACCEPT_HTML: &str =
    "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8";
const MAX_DOWNLOAD_MB: u64 = 256;

#[derive(Debug, Clone)]
pub struct SearchResult {
    pub uid: String,
    pub part_number: String,
    pub manufacturer: String,
    pub description: String,
    pub package: String,
    pub url: String,
    /// SamacSys part ID taken from the row's preview-image URL. Empty when the
    /// site shows no preview for the part. The preview images and the model
    /// download are keyed by this ID.
    pub samac_id: String,
    /// The site's "Symbol and footprint available" marker. When true both the
    /// schematic symbol and the PCB footprint can be downloaded.
    pub ecad_model: bool,
    /// The site's "3D model available" marker.
    pub model3d: bool,
}

impl SearchResult {
    /// Stable identifier accepted by `--part` and `--download`.
    pub fn reference(&self) -> String {
        if self.url.is_empty() {
            format!(
                "/part-view/{}/{}",
                url_encode(&self.part_number),
                url_encode(&self.manufacturer)
            )
        } else {
            self.url.clone()
        }
    }
}

/// A fetched model archive that has not been written to disk yet.
#[derive(Debug, Clone)]
pub struct ModelZip {
    pub bytes: Vec<u8>,
    pub part_number: String,
    pub samac_id: String,
    pub part_url: String,
    pub url: String,
}

/// Results the site shows per page.
pub const SEARCH_PAGE_SIZE: usize = 25;
/// The site serves no result rows beyond this page; narrow the query with the
/// manufacturer filter instead.
pub const MAX_SEARCH_PAGES: usize = 40;

/// One page of search results plus the paging and filter data the site shows
/// above its result table.
#[derive(Debug, Clone, Default)]
pub struct SearchPage {
    pub results: Vec<SearchResult>,
    /// Matches the site reports for the whole query, for example "22754 results".
    pub total: usize,
    pub page: usize,
    /// Pages the site will actually serve (at most `MAX_SEARCH_PAGES`).
    pub pages: usize,
    /// Names offered by the site's "Filter by Manufacturer" list.
    pub manufacturers: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct PartDetail {
    pub samac_id: String,
    pub part_number: String,
    pub manufacturer: String,
    pub description: String,
    pub part_url: String,
}

#[derive(Debug, Clone)]
pub struct Download {
    pub path: PathBuf,
    pub bytes: usize,
    pub url: String,
    pub part_number: String,
    pub samac_id: String,
    pub part_url: String,
}

/// Stateful HTTP client backed by the platform `curl` executable.
///
/// The Component Search Engine site is protected by a WAF that fingerprints
/// TLS/HTTP stacks. The Windows `curl.exe` shipped with the OS is accepted, so
/// this client drives it with an explicit cookie jar instead of embedding a
/// username or password in the executable.
pub struct Client {
    base_url: String,
    session_ready: Cell<bool>,
    work_dir: PathBuf,
    cookie_file: PathBuf,
    body_file: PathBuf,
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.work_dir);
    }
}

impl Client {
    pub fn new() -> Result<Self, String> {
        let base_url = env::var("LIBDOCK_BASE_URL")
            .unwrap_or_else(|_| DEFAULT_BASE_URL.to_string())
            .trim()
            .trim_end_matches('/')
            .to_string();
        if !(base_url.starts_with("https://") || base_url.starts_with("http://")) {
            return Err("LIBDOCK_BASE_URL must start with http:// or https://".to_string());
        }

        let current = env::current_dir()
            .map_err(|error| format!("cannot determine current directory: {}", error))?;
        // Clients run on several threads at once, so the folder name needs a
        // counter: the process ID and the time can repeat within a millisecond,
        // and one client's cleanup would then delete another's folder.
        static NEXT_CLIENT: AtomicUsize = AtomicUsize::new(0);
        let unique = format!(
            ".libdock-web-{}-{}",
            std::process::id(),
            NEXT_CLIENT.fetch_add(1, Ordering::Relaxed)
        );
        let work_dir = current.join(unique);
        fs::create_dir_all(&work_dir)
            .map_err(|error| format!("cannot create {}: {}", work_dir.display(), error))?;
        let cookie_file = work_dir.join("cookies.txt");
        let body_file = work_dir.join("response.bin");
        fs::File::create(&cookie_file)
            .map_err(|error| format!("cannot create {}: {}", cookie_file.display(), error))?;

        Ok(Self {
            base_url,
            session_ready: Cell::new(false),
            work_dir,
            cookie_file,
            body_file,
        })
    }

    fn home_url(&self) -> String {
        format!("{}/", self.base_url)
    }

    fn resolve(&self, url: &str) -> String {
        if url.starts_with("//") {
            format!("https:{}", url)
        } else if url.starts_with("http://") || url.starts_with("https://") {
            url.to_string()
        } else if url.starts_with('/') {
            format!("{}{}", self.base_url, url)
        } else {
            format!("{}/{}", self.base_url, url)
        }
    }

    fn curl_executable() -> &'static str {
        if cfg!(windows) {
            "curl.exe"
        } else {
            "curl"
        }
    }

    /// Low-level curl call. All requests share one cookie jar.
    fn curl_request(
        &self,
        url: &str,
        referer: Option<&str>,
        accept: &str,
    ) -> Result<(u16, Vec<u8>, String, String), String> {
        self.run_curl(url, referer, accept, &[], None)
    }

    /// Run curl. `form` values are URL-encoded by curl and read from files named
    /// in a curl config file, so they stay off the command line; `password`, if
    /// given, is piped to curl's stdin as the `password` field, so it never
    /// appears on a command line or on disk.
    fn run_curl(
        &self,
        url: &str,
        referer: Option<&str>,
        accept: &str,
        form: &[(&str, &str)],
        password: Option<&str>,
    ) -> Result<(u16, Vec<u8>, String, String), String> {
        let url = self.resolve(url);
        let cookie = self.cookie_file.to_string_lossy().into_owned();
        let body = self.body_file.to_string_lossy().into_owned();
        let mut command = Command::new(Self::curl_executable());
        command
            .args(["-sS", "-L", "--connect-timeout", "20", "--max-time", "120"])
            .args([
                "-b",
                cookie.as_str(),
                "-c",
                cookie.as_str(),
                "-o",
                body.as_str(),
            ])
            .args(["-w", "%{http_code}\n%{content_type}\n%{url_effective}"])
            .args(["-A", USER_AGENT])
            .args(["-H", format!("Accept: {}", accept).as_str()])
            .args(["-H", "Accept-Language: en-US,en;q=0.9"])
            .args(["-H", "Upgrade-Insecure-Requests: 1"]);
        if let Some(referer) = referer {
            command.args(["-e", referer]);
        }
        if !form.is_empty() {
            let config_path = self.work_dir.join("curl-config.txt");
            let mut config = String::new();
            for (index, (key, value)) in form.iter().enumerate() {
                let value_path = self.work_dir.join(format!("form-{}", index));
                fs::write(&value_path, value)
                    .map_err(|error| format!("cannot prepare form data: {}", error))?;
                config.push_str(&format!(
                    "data-urlencode = \"{}@{}\"\n",
                    key,
                    value_path.to_string_lossy().replace('\\', "/")
                ));
            }
            fs::write(&config_path, config)
                .map_err(|error| format!("cannot prepare curl config: {}", error))?;
            command.arg("--config").arg(&config_path);
        }
        if password.is_some() {
            command.args(["--data-urlencode", "password@-"]);
        }
        command.arg(&url);

        let _ = fs::File::create(&self.body_file);
        let spawn_error = |error: std::io::Error| {
            format!(
                "cannot run {}: {} (curl must be installed and on PATH)",
                Self::curl_executable(),
                error
            )
        };
        let output = match password {
            None => command.output().map_err(spawn_error)?,
            Some(password) => {
                command
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped());
                let mut child = command.spawn().map_err(spawn_error)?;
                if let Some(mut stdin) = child.stdin.take() {
                    stdin
                        .write_all(password.as_bytes())
                        .map_err(|error| format!("cannot send the password to curl: {}", error))?;
                }
                child.wait_with_output().map_err(spawn_error)?
            }
        };
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("curl request to {} failed: {}", url, stderr.trim()));
        }

        let meta = String::from_utf8_lossy(&output.stdout);
        let mut lines = meta.lines();
        let status = lines
            .next()
            .unwrap_or("")
            .trim()
            .parse::<u16>()
            .map_err(|_| format!("could not read HTTP status for {}", url))?;
        let content_type = lines.next().unwrap_or("").trim().to_string();
        let effective_url = lines.next().unwrap_or("").trim().to_string();
        let body = fs::read(&self.body_file)
            .map_err(|error| format!("cannot read response body: {}", error))?;
        Ok((status, body, content_type, effective_url))
    }

    /// The site's WAF commonly answers the very first top-level navigation with
    /// an HTTP 403 challenge page while still setting `__cf_bm`. Subsequent
    /// requests with that cookie succeed, so the status of this one is ignored.
    fn ensure_session(&self) -> Result<(), String> {
        if self.session_ready.get() {
            return Ok(());
        }
        let _ = self.curl_request(&self.home_url(), None, ACCEPT_HTML)?;
        self.session_ready.set(true);
        Ok(())
    }

    fn raw_get(
        &self,
        url: &str,
        referer: Option<&str>,
        accept: &str,
    ) -> Result<(u16, Vec<u8>, String, String), String> {
        self.curl_request(url, referer, accept)
    }

    fn request_html(&self, url: &str, referer: Option<&str>) -> Result<String, String> {
        let (status, body, _, _) = self.raw_get(url, referer, ACCEPT_HTML)?;
        if status >= 400 {
            return Err(format!(
                "GET {} returned HTTP {}",
                self.resolve(url),
                status
            ));
        }
        Ok(String::from_utf8_lossy(&body).into_owned())
    }

    fn get_html(&self, url: &str, referer: Option<&str>) -> Result<String, String> {
        self.ensure_session()?;
        self.request_html(url, referer)
    }

    /// Sign in to a Component Search Engine account. Downloads do not need
    /// one; this exists for the day the site starts requiring it. When the
    /// site's sign-in page is offline (it shows a maintenance page) this
    /// reports [`SignIn::Unavailable`] instead of failing, so the caller can
    /// carry on anonymously.
    pub fn sign_in(&self, email: &str, password: &str) -> Result<SignIn, String> {
        let email = email.trim();
        if email.is_empty() || password.is_empty() {
            return Err("enter both an email address and a password".to_string());
        }
        let home = self.home_url();
        let signin_url = self.resolve("/signin");
        let html = self.get_html(&signin_url, Some(&home))?;
        let csrf = match hidden_input_value(&html, "_csrf") {
            Some(token) => token,
            None => {
                return Ok(SignIn::Unavailable(
                    "the site's sign-in page is not available right now".to_string(),
                ))
            }
        };
        let return_url = hidden_input_value(&html, "returnUrl").unwrap_or_else(|| "/".to_string());
        let form = [
            ("email", email),
            ("keepMe", "on"),
            ("_csrf", csrf.as_str()),
            ("returnUrl", return_url.as_str()),
        ];
        let (status, body, _, effective_url) = self.run_curl(
            &signin_url,
            Some(&signin_url),
            ACCEPT_HTML,
            &form,
            Some(password),
        )?;
        let body = String::from_utf8_lossy(&body);
        let looks_like_form =
            body.contains("id=\"signin-form\"") || body.contains("id='signin-form'");
        // A successful sign-in redirects to `/`, which the WAF still answers
        // with a 403 challenge page; that case is not a failed sign-in.
        let challenge_page =
            body.contains("Just a moment") || body.contains("challenges.cloudflare.com");
        let landed_home = effective_url
            .trim_end_matches('/')
            .eq_ignore_ascii_case(home.trim_end_matches('/'));
        if looks_like_form || (status >= 400 && !(challenge_page && landed_home)) {
            return Err("sign-in failed; check the email and password".to_string());
        }
        Ok(SignIn::SignedIn)
    }

    /// Search the public catalogue, one page (up to 25 results) at a time.
    /// `manufacturer` applies the site's "Filter by Manufacturer" list. The
    /// site serves at most `MAX_SEARCH_PAGES` pages for any query.
    pub fn search(
        &self,
        term: &str,
        page: usize,
        manufacturer: Option<&str>,
    ) -> Result<SearchPage, String> {
        let term = term.trim();
        if term.is_empty() {
            return Err("search term cannot be empty".to_string());
        }
        let page = page.max(1);
        let mut url = format!("{}/search?term={}", self.base_url, url_encode(term));
        if let Some(name) = manufacturer.map(str::trim).filter(|name| !name.is_empty()) {
            url.push_str("&manufacturer=");
            url.push_str(&url_encode(name));
        }
        if page > 1 {
            url.push_str(&format!("&page={}", page));
        }
        let home = self.home_url();
        let html = self.get_html(&url, Some(&home))?;
        Ok(parse_search_page(&html, page))
    }

    /// Fetch part detail, including the SamacSys part ID the download needs.
    pub fn part_detail(&self, reference: &str) -> Result<PartDetail, String> {
        let part_url = self.resolve_reference(reference)?;
        let home = self.home_url();
        let html = self.get_html(&part_url, Some(&home))?;
        let mut detail = parse_part_detail(&html)
            .ok_or_else(|| "could not parse the part detail page".to_string())?;
        detail.part_url = part_url;
        Ok(detail)
    }

    fn resolve_reference(&self, reference: &str) -> Result<String, String> {
        let value = reference.trim();
        if value.is_empty() {
            return Err("part reference cannot be empty".to_string());
        }
        if value.starts_with("http://") || value.starts_with("https://") {
            return Ok(value.to_string());
        }
        if value.contains("/part-view/") {
            return Ok(self.resolve(value));
        }
        if let Some((part, manufacturer)) = value.split_once('|') {
            if part.trim().is_empty() || manufacturer.trim().is_empty() {
                return Err("use the form PART_NUMBER|MANUFACTURER".to_string());
            }
            return Ok(format!(
                "{}/part-view/{}/{}",
                self.base_url,
                url_encode(part.trim()),
                url_encode(manufacturer.trim())
            ));
        }

        let results = self.search(value, 1, None)?.results;
        let chosen = results
            .iter()
            .find(|result| result.part_number.eq_ignore_ascii_case(value))
            .or_else(|| results.first())
            .ok_or_else(|| format!("no parts found for {}", value))?;
        Ok(self.resolve(&chosen.reference()))
    }

    /// Resolve a part, download its model ZIP into `downloads_dir`, and return
    /// the saved path for `pipeline::process_download`.
    ///
    /// No account is needed: the endpoint behind the site's "Download Model"
    /// button serves the ZIP to any session that carries the cookies set by
    /// the site's first response and a `Referer`.
    pub fn download(&self, reference: &str, downloads_dir: &Path) -> Result<Download, String> {
        let model = self.fetch_model(reference)?;
        Self::save_model(&model, downloads_dir)
    }

    /// Resolve a part and fetch its model ZIP into memory. The GUI uses this to
    /// preview the real footprint before anything is imported.
    pub fn fetch_model(&self, reference: &str) -> Result<ModelZip, String> {
        let value = reference.trim();
        let (detail, part_url) = if !value.is_empty() && value.chars().all(|c| c.is_ascii_digit()) {
            (
                PartDetail {
                    samac_id: value.to_string(),
                    part_number: value.to_string(),
                    ..PartDetail::default()
                },
                String::new(),
            )
        } else {
            let url = self.resolve_reference(value)?;
            if url.contains("/model-request/") {
                return Err(format!(
                    "{} has no model on the site (only a model request page), so there is nothing to download",
                    value
                ));
            }
            let home = self.home_url();
            let html = self.get_html(&url, Some(&home))?;
            let mut detail = parse_part_detail(&html)
                .ok_or_else(|| "could not parse the part detail page".to_string())?;
            detail.part_url = url.clone();
            (detail, url)
        };

        if detail.samac_id.is_empty() {
            return Err("part detail did not expose a SamacSys part ID".to_string());
        }

        let download_url = model_download_url(&self.base_url, &detail.samac_id, &part_url);
        let referer = if part_url.is_empty() {
            self.home_url()
        } else {
            part_url.clone()
        };
        let (bytes, content_type) = self.get_binary(&download_url, Some(&referer))?;
        if !is_zip(&bytes) {
            return Err(format!(
                "download endpoint did not return a ZIP ({} bytes, content type {}); the part may have no downloadable model",
                bytes.len(),
                content_type
            ));
        }
        Ok(ModelZip {
            bytes,
            part_number: detail.part_number,
            samac_id: detail.samac_id,
            part_url,
            url: download_url,
        })
    }

    /// Write a fetched model ZIP into `downloads_dir` under a `LIB_*.zip` name.
    pub fn save_model(model: &ModelZip, downloads_dir: &Path) -> Result<Download, String> {
        fs::create_dir_all(downloads_dir)
            .map_err(|error| format!("cannot create {}: {}", downloads_dir.display(), error))?;
        let stem = format!(
            "LIB_{}_{}",
            safe_filename(&model.part_number),
            safe_filename(&model.samac_id)
        );
        let mut target = downloads_dir.join(format!("{}.zip", stem));
        if target.exists() {
            let millis = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            target = downloads_dir.join(format!("{}_{}.zip", stem, millis));
        }
        let partial = target.with_extension("partial");
        fs::write(&partial, &model.bytes)
            .map_err(|error| format!("cannot write {}: {}", partial.display(), error))?;
        fs::rename(&partial, &target).map_err(|error| {
            format!(
                "cannot rename {} to {}: {}",
                partial.display(),
                target.display(),
                error
            )
        })?;

        Ok(Download {
            path: target,
            bytes: model.bytes.len(),
            url: model.url.clone(),
            part_number: model.part_number.clone(),
            samac_id: model.samac_id.clone(),
            part_url: model.part_url.clone(),
        })
    }

    /// URL of the site's 800x800 render of the part's 3D model.
    pub fn model_image_url(&self, samac_id: &str) -> String {
        format!("{}/2D/0/{}.png", self.base_url, url_encode(samac_id))
    }

    /// URL of the site's small footprint picture.
    pub fn footprint_image_url(&self, samac_id: &str) -> String {
        format!(
            "{}/footprint.php?partID={}",
            self.base_url,
            url_encode(samac_id)
        )
    }

    /// Fetch a preview PNG from the site.
    pub fn fetch_image(&self, url: &str) -> Result<Vec<u8>, String> {
        self.ensure_session()?;
        let home = self.home_url();
        let (status, bytes, _, _) =
            self.raw_get(url, Some(&home), "image/png,image/*;q=0.8,*/*;q=0.5")?;
        if status >= 400 {
            return Err(format!(
                "preview {} returned HTTP {}",
                self.resolve(url),
                status
            ));
        }
        if !bytes.starts_with(b"\x89PNG") {
            return Err(format!("preview {} is not a PNG image", self.resolve(url)));
        }
        Ok(bytes)
    }

    fn get_binary(&self, url: &str, referer: Option<&str>) -> Result<(Vec<u8>, String), String> {
        self.ensure_session()?;
        let accept = "application/zip,application/x-zip,application/octet-stream,*/*";
        let (status, bytes, content_type, _) = self.raw_get(url, referer, accept)?;
        if status >= 400 {
            return Err(format!(
                "download {} returned HTTP {}",
                self.resolve(url),
                status
            ));
        }
        let limit_mb = env::var("LIBDOCK_MAX_DOWNLOAD_MB")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(MAX_DOWNLOAD_MB)
            .max(1);
        let max_bytes = limit_mb.saturating_mul(1024 * 1024) as usize;
        if bytes.len() > max_bytes {
            return Err(format!(
                "download is {} bytes, above the {} MB limit; raise LIBDOCK_MAX_DOWNLOAD_MB if needed",
                bytes.len(),
                limit_mb
            ));
        }
        Ok((bytes, content_type))
    }
}

fn is_zip(bytes: &[u8]) -> bool {
    bytes.len() >= 4
        && bytes[0] == b'P'
        && bytes[1] == b'K'
        && matches!((bytes[2], bytes[3]), (3, 4) | (5, 6) | (7, 8))
}

fn safe_filename(value: &str) -> String {
    let mut out = String::new();
    for c in value.chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
            out.push(c);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "PART".to_string()
    } else {
        trimmed.to_string()
    }
}

fn url_encode(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::new();
    for byte in value.as_bytes() {
        match *byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char)
            }
            _ => {
                out.push('%');
                out.push(HEX[(byte >> 4) as usize] as char);
                out.push(HEX[(byte & 0x0f) as usize] as char);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Small HTML helpers. The site's markup is stable and shallow, so this avoids
// pulling a full DOM/selector engine into the build.
// ---------------------------------------------------------------------------

fn find_tag_end(html: &str, start: usize) -> Option<usize> {
    let bytes = html.as_bytes();
    let mut quote = 0u8;
    let mut index = start + 1;
    while index < bytes.len() {
        let byte = bytes[index];
        if quote != 0 {
            if byte == quote {
                quote = 0;
            }
        } else if byte == b'"' || byte == b'\'' {
            quote = byte;
        } else if byte == b'>' {
            return Some(index);
        }
        index += 1;
    }
    None
}

fn find_open_tag<'a>(html: &'a str, tag: &str, from: usize) -> Option<(usize, usize, &'a str)> {
    let lower = html.to_ascii_lowercase();
    let needle = format!("<{}", tag.to_ascii_lowercase());
    let mut position = from.min(html.len());
    while let Some(relative) = lower.get(position..)?.find(&needle) {
        let start = position + relative;
        let after_name = start + needle.len();
        let next = html.as_bytes().get(after_name).copied();
        let name_continues = next
            .map(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            .unwrap_or(false);
        if name_continues {
            position = after_name;
            continue;
        }
        let end = find_tag_end(html, start)?;
        return Some((start, end, &html[start..=end]));
    }
    None
}

fn find_close_tag<'a>(html: &'a str, tag: &str, from: usize) -> Option<(usize, usize, &'a str)> {
    let lower = html.to_ascii_lowercase();
    let needle = format!("</{}>", tag.to_ascii_lowercase());
    let start = from + lower.get(from..)?.find(&needle)?;
    let end = start + needle.len();
    Some((start, end, &html[start..end]))
}

fn tag_attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let wanted = name.to_ascii_lowercase();
    let mut position = 0;
    while let Some(relative) = lower.get(position..)?.find(&wanted) {
        let index = position + relative;
        let before_ok = index == 0
            || tag
                .as_bytes()
                .get(index - 1)
                .map(|byte| byte.is_ascii_whitespace())
                .unwrap_or(false);
        let after_ok = lower
            .as_bytes()
            .get(index + wanted.len())
            .map(|byte| *byte == b'=')
            .unwrap_or(false);
        if before_ok && after_ok {
            let rest = tag[index + wanted.len() + 1..].trim_start();
            if let Some(rest) = rest.strip_prefix('"') {
                let end = rest.find('"')?;
                return Some(unescape_html(&rest[..end]));
            }
            if let Some(rest) = rest.strip_prefix('\'') {
                let end = rest.find('\'')?;
                return Some(unescape_html(&rest[..end]));
            }
            let end = rest
                .find(|c: char| c.is_whitespace() || c == '>')
                .unwrap_or(rest.len());
            return Some(unescape_html(&rest[..end]));
        }
        position = index + wanted.len();
    }
    None
}

struct TagInfo<'a> {
    open: &'a str,
    inner: &'a str,
}

fn find_tag_with_class<'a>(
    html: &'a str,
    tag: &str,
    class_token: &str,
    from: usize,
) -> Option<(usize, TagInfo<'a>)> {
    let mut position = from;
    loop {
        let (start, open_end, open) = find_open_tag(html, tag, position)?;
        let has_class = tag_attr(open, "class")
            .map(|classes| {
                classes
                    .split_whitespace()
                    .any(|value| value.eq_ignore_ascii_case(class_token))
            })
            .unwrap_or(false);
        if has_class {
            let (_, close_end, _) = find_close_tag(html, tag, open_end + 1)?;
            return Some((
                start,
                TagInfo {
                    open,
                    inner: &html[open_end + 1..close_end],
                },
            ));
        }
        position = open_end + 1;
    }
}

fn clean_text(value: &str) -> String {
    strip_tags(value)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn strip_tags(value: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in value.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    unescape_html(&out)
}

fn unescape_html(value: &str) -> String {
    let mut out = String::new();
    let mut position = 0;
    while let Some(relative) = value[position..].find('&') {
        let start = position + relative;
        out.push_str(&value[position..start]);
        let rest = &value[start + 1..];
        let end = rest.find(';').unwrap_or(0);
        if end == 0 || end > 16 {
            out.push('&');
            position = start + 1;
            continue;
        }
        let entity = &rest[..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ if entity.starts_with('#') => {
                entity[1..].parse::<u32>().ok().and_then(char::from_u32)
            }
            _ => None,
        };
        match decoded {
            Some(c) => out.push(c),
            None => {
                out.push('&');
                out.push_str(entity);
                out.push(';');
            }
        }
        position = start + 1 + end + 1;
    }
    out.push_str(&value[position..]);
    out
}

/// Result of [`Client::sign_in`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignIn {
    SignedIn,
    /// The site's sign-in is not available (for example under maintenance).
    Unavailable(String),
}

fn hidden_input_value(html: &str, name: &str) -> Option<String> {
    let mut position = 0;
    loop {
        let (_, end, open) = find_open_tag(html, "input", position)?;
        if tag_attr(open, "name").as_deref() == Some(name) {
            return Some(tag_attr(open, "value").unwrap_or_default());
        }
        position = end + 1;
    }
}

/// URL the site's "Download Model" button ends up at (after an analytics
/// redirect). `from` is the part page the button was clicked on.
fn model_download_url(base_url: &str, samac_id: &str, part_url: &str) -> String {
    let path = part_url.strip_prefix(base_url).unwrap_or(part_url);
    let mut url = format!("{}/partApi/model/download?", base_url);
    if path.starts_with('/') {
        url.push_str("from=");
        url.push_str(&url_encode(path));
        url.push('&');
    }
    url.push_str("id=");
    url.push_str(&url_encode(samac_id));
    url
}

fn parse_search_page(html: &str, page: usize) -> SearchPage {
    let results = parse_search_results(html);
    let total = parse_total(html).unwrap_or(results.len());
    SearchPage {
        pages: total.div_ceil(SEARCH_PAGE_SIZE).min(MAX_SEARCH_PAGES),
        results,
        total,
        page,
        manufacturers: parse_manufacturers(html),
    }
}

/// The "Showing 25 of 22754 results" line above the table.
fn parse_total(html: &str) -> Option<usize> {
    let (_, tag) = find_tag_with_class(html, "p", "j-results-count", 0)?;
    let text = clean_text(tag.inner);
    let (_, after) = text.split_once(" of ")?;
    after
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == ',' || *c == '.')
        .filter(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .ok()
}

/// Options of the site's `manufacturerId` filter list.
fn parse_manufacturers(html: &str) -> Vec<String> {
    let mut position = 0;
    let select = loop {
        let (_, end, open) = match find_open_tag(html, "select", position) {
            Some(value) => value,
            None => return Vec::new(),
        };
        if tag_attr(open, "name").as_deref() == Some("manufacturerId") {
            match find_close_tag(html, "select", end + 1) {
                Some((close, _, _)) => break &html[end + 1..close],
                None => return Vec::new(),
            }
        }
        position = end + 1;
    };
    let mut names = Vec::new();
    let mut position = 0;
    while let Some((_, end, open)) = find_open_tag(select, "option", position) {
        position = end + 1;
        if let Some(value) = tag_attr(open, "value") {
            let value = value.trim();
            if !value.is_empty() {
                names.push(value.to_string());
            }
        }
    }
    names
}

fn parse_search_results(html: &str) -> Vec<SearchResult> {
    let mut results = Vec::new();
    let mut position = 0;
    while let Some((_, open_end, open)) = find_open_tag(html, "tr", position) {
        position = open_end + 1;
        let uid = match tag_attr(open, "data-uid") {
            Some(value) => value,
            None => continue,
        };
        let (_, close_end, _) = match find_close_tag(html, "tr", open_end + 1) {
            Some(value) => value,
            None => break,
        };
        let row = &html[open_end + 1..close_end];
        let part = match find_tag_with_class(row, "a", "part-number", 0) {
            Some((_, tag)) => tag,
            None => continue,
        };
        let part_number = clean_text(part.inner);
        if part_number.is_empty() {
            continue;
        }
        let url = tag_attr(part.open, "href").unwrap_or_default();
        let samac_id = find_open_tag(row, "img", 0)
            .and_then(|(_, _, open)| tag_attr(open, "data-images"))
            .map(|value| samac_id_from_images(&value))
            .unwrap_or_default();
        let manufacturer = find_tag_with_class(row, "span", "grey-text", 0)
            .map(|(_, tag)| clean_text(tag.inner))
            .unwrap_or_default();
        let description = find_tag_with_class(row, "span", "td-description", 0)
            .map(|(_, tag)| clean_text(tag.inner))
            .unwrap_or_default();
        let package = find_tag_with_class(row, "span", "td-package-category", 0)
            .map(|(_, tag)| clean_text(tag.inner))
            .unwrap_or_default();
        // The action column contains `aria-label` markers for the model types
        // included in the download. "not available" rows deliberately do not
        // contain the positive marker text.
        let availability = find_tag_with_class(row, "td", "td-col-7", 0)
            .map(|(_, tag)| tag.inner)
            .unwrap_or("");
        let ecad_model = availability.contains("Symbol and footprint available");
        let model3d = availability.contains("3D model available");
        results.push(SearchResult {
            uid,
            samac_id,
            part_number,
            manufacturer,
            description,
            package,
            url,
            ecad_model,
            model3d,
        });
        position = close_end;
    }
    results
}

/// The row's `data-images` attribute is a JSON list whose first entry is the
/// 3D render, `.../2D/0/<SamacSys part ID>.png`. Returns the ID, or an empty
/// string when the site has no preview (`[null,null,null]`).
fn samac_id_from_images(value: &str) -> String {
    let rest = match value.find("/2D/") {
        Some(index) => &value[index + 4..],
        None => return String::new(),
    };
    let rest = match rest.split_once('/') {
        Some((_, after)) => after,
        None => return String::new(),
    };
    rest.chars().take_while(|c| c.is_ascii_digit()).collect()
}

fn parse_part_detail(html: &str) -> Option<PartDetail> {
    let (_, headline) = find_tag_with_class(html, "h1", "part-headline", 0)?;
    let samac_id = tag_attr(headline.open, "data-samac-id").unwrap_or_default();
    let manufacturer = find_tag_with_class(headline.inner, "span", "manufacturer-title", 0)
        .map(|(_, tag)| {
            clean_text(tag.inner)
                .trim_start_matches('-')
                .trim()
                .to_string()
        })
        .unwrap_or_default();
    let full_headline = clean_text(headline.inner);
    let part_number = if manufacturer.is_empty() {
        full_headline.trim().to_string()
    } else {
        let marker = format!("- {}", manufacturer);
        full_headline
            .rsplit_once(&marker)
            .map(|(part, _)| part.trim().to_string())
            .unwrap_or_else(|| full_headline.trim().to_string())
    };
    let description = find_tag_with_class(html, "span", "part-description", 0)
        .map(|(_, tag)| clean_text(tag.inner))
        .unwrap_or_default();
    Some(PartDetail {
        samac_id,
        part_number,
        manufacturer,
        description,
        part_url: String::new(),
    })
}

// ---------------------------------------------------------------------------
// Structured output helpers. These keep JSON output dependency-free.
// ---------------------------------------------------------------------------

pub fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < '\u{20}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_bool(value: bool) -> &'static str {
    if value {
        "true"
    } else {
        "false"
    }
}

pub fn error_json(command: &str, error: &str) -> String {
    format!(
        "{{\"ok\":false,\"command\":{},\"error\":{}}}",
        json_string(command),
        json_string(error)
    )
}

pub fn search_json(query: &str, page: &SearchPage) -> String {
    let items: Vec<String> = page
        .results
        .iter()
        .map(|result| {
            format!(
                "{{\"uid\":{},\"samac_id\":{},\"part_number\":{},\"manufacturer\":{},\"description\":{},\"package\":{},\"ecad_model\":{},\"model3d\":{},\"ref\":{}}}",
                json_string(&result.uid),
                json_string(&result.samac_id),
                json_string(&result.part_number),
                json_string(&result.manufacturer),
                json_string(&result.description),
                json_string(&result.package),
                json_bool(result.ecad_model),
                json_bool(result.model3d),
                json_string(&result.reference())
            )
        })
        .collect();
    let manufacturers: Vec<String> = page
        .manufacturers
        .iter()
        .map(|name| json_string(name))
        .collect();
    format!(
        "{{\"ok\":true,\"command\":\"search\",\"query\":{},\"count\":{},\"total\":{},\"page\":{},\"pages\":{},\"manufacturers\":[{}],\"results\":[{}]}}",
        json_string(query),
        page.results.len(),
        page.total,
        page.page,
        page.pages,
        manufacturers.join(","),
        items.join(",")
    )
}

pub fn part_json(part: &PartDetail) -> String {
    format!(
        "{{\"ok\":true,\"command\":\"part\",\"samac_id\":{},\"part_number\":{},\"manufacturer\":{},\"description\":{},\"part_url\":{}}}",
        json_string(&part.samac_id),
        json_string(&part.part_number),
        json_string(&part.manufacturer),
        json_string(&part.description),
        json_string(&part.part_url)
    )
}

pub fn download_json(
    download: &Download,
    imported: bool,
    report: Option<&crate::pipeline::ProcessReport>,
) -> String {
    let report_json = match report {
        Some(report) => format!(
            "{{\"part\":{},\"version\":{},\"summary\":{},\"legacy_added\":{},\"symbol_added\":{},\"doc_added\":{},\"footprint\":{},\"model3d\":{},\"three_d_only\":{}}}",
            json_string(&report.part),
            json_string(&report.version),
            json_string(&report.summary()),
            json_bool(report.legacy_added),
            json_bool(report.symbol_added),
            json_bool(report.doc_added),
            match &report.footprint {
                Some(path) => json_string(&path.to_string_lossy()),
                None => "null".to_string(),
            },
            match &report.model3d {
                Some(path) => json_string(&path.to_string_lossy()),
                None => "null".to_string(),
            },
            json_bool(report.three_d_only)
        ),
        None => "null".to_string(),
    };
    format!(
        "{{\"ok\":true,\"command\":\"download\",\"part_number\":{},\"samac_id\":{},\"file\":{},\"bytes\":{},\"url\":{},\"part_url\":{},\"imported\":{},\"processed\":{}}}",
        json_string(&download.part_number),
        json_string(&download.samac_id),
        json_string(&download.path.to_string_lossy()),
        download.bytes,
        json_string(&download.url),
        json_string(&download.part_url),
        json_bool(imported),
        report_json
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH_ROW: &str = r#"
        <tr id='row-0' data-uid="919306">
          <td class="td-col-1 image-cell">
            <img class="j-part-image thumb-image lazy" src="/no-image.svg" data-images="[&#34;https://componentsearchengine.com/2D/0/6648.png&#34;,null,null]">
          </td>
          <td class="td-col-2">
            <div class="part-info-wrapper">
              <div class="part-number-manuf-wrapper">
                <a href="/part-view/NE555DR/Texas%20Instruments" class="part-number">NE555DR</a>
                <span class="grey-text">Texas Instruments</span>
              </div>
            </div>
          </td>
          <td class="td-col-4"><span class="td-description">Single Precision Timer</span></td>
          <td class="td-col-5"><span class="td-package-category">Small Outline Pack</span></td>
          <td class="td-col-7">
            <span class="model-icon-wrapper">
              <a aria-label="3D model available"><i class="icon-model"></i></a>
            </span>
            <span class="ecad-icon-wrapper">
              <a aria-label="Symbol and footprint available"><i class="icon-pcb"></i></a>
            </span>
          </td>
        </tr>
    "#;

    const PART_HTML: &str = r#"
        <h1 class="part-headline" data-samac-id="6648">
          NE555DR
          <span class="manufacturer-title">- Texas Instruments</span>
        </h1>
        <span class="part-description">Single Precision Timer</span>
    "#;

    #[test]
    fn parses_search_results() {
        let results = parse_search_results(SEARCH_ROW);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].uid, "919306");
        assert_eq!(results[0].part_number, "NE555DR");
        assert_eq!(results[0].manufacturer, "Texas Instruments");
        assert_eq!(results[0].description, "Single Precision Timer");
        assert_eq!(results[0].package, "Small Outline Pack");
        assert_eq!(
            results[0].reference(),
            "/part-view/NE555DR/Texas%20Instruments"
        );
        assert!(results[0].ecad_model);
        assert_eq!(results[0].samac_id, "6648");
        assert!(results[0].model3d);
    }

    #[test]
    fn reads_samac_id_from_preview_urls() {
        assert_eq!(
            samac_id_from_images(r#"["https://x.test/2D/0/423264.png",null,null]"#),
            "423264"
        );
        assert_eq!(samac_id_from_images("[null,null,null]"), "");
    }

    #[test]
    fn parses_unavailable_model_markers() {
        let html = r#"
            <tr data-uid="42">
              <td class="td-col-2"><a href="/part-view/ABC/Brand" class="part-number">ABC</a></td>
              <td class="td-col-7">
                <a aria-label="3D model not available"><i class="icon-model disabled"></i></a>
                <a aria-label="Symbol and footprint not available"><i class="icon-pcb disabled"></i></a>
              </td>
            </tr>
        "#;
        let results = parse_search_results(html);
        assert_eq!(results.len(), 1);
        assert!(!results[0].ecad_model);
        assert!(!results[0].model3d);
    }

    #[test]
    fn parses_part_detail() {
        let detail = parse_part_detail(PART_HTML).expect("part detail");
        assert_eq!(detail.samac_id, "6648");
        assert_eq!(detail.part_number, "NE555DR");
        assert_eq!(detail.manufacturer, "Texas Instruments");
        assert_eq!(detail.description, "Single Precision Timer");
    }

    #[test]
    fn reads_total_pages_and_manufacturers() {
        let html = format!(
            r#"<p class="results-count j-results-count">Showing <strong>25</strong> of <strong>22754 results</strong></p>
            <select name="language"><option value="en">English</option></select>
            <select name="manufacturerId" id="manufacturerId">
              <option value="">Select Manufacturer</option>
              <option value="Altium"> Altium </option>
              <option value="Texas &amp; Co"> Texas &amp; Co </option>
            </select>{}"#,
            SEARCH_ROW
        );
        let page = parse_search_page(&html, 2);
        assert_eq!(page.total, 22754);
        assert_eq!(page.page, 2);
        // 22754 / 25 is 911 pages, but the site only serves 40.
        assert_eq!(page.pages, MAX_SEARCH_PAGES);
        assert_eq!(page.manufacturers, vec!["Altium", "Texas & Co"]);
        assert_eq!(page.results.len(), 1);

        let small = parse_search_page(
            r#"<p class="results-count j-results-count">Showing <strong>25</strong> of <strong>30 results</strong></p>"#,
            1,
        );
        assert_eq!(small.pages, 2);
    }

    #[test]
    fn empty_page_has_no_pages() {
        let page = parse_search_page("<html></html>", 1);
        assert_eq!(page.total, 0);
        assert_eq!(page.pages, 0);
        assert!(page.manufacturers.is_empty());
    }

    #[test]
    fn builds_model_download_url() {
        assert_eq!(
            model_download_url(
                "https://x.test",
                "6648",
                "https://x.test/part-view/NE555DR/Texas%20Instruments"
            ),
            "https://x.test/partApi/model/download?from=%2Fpart-view%2FNE555DR%2FTexas%2520Instruments&id=6648"
        );
        assert_eq!(
            model_download_url("https://x.test", "6648", ""),
            "https://x.test/partApi/model/download?id=6648"
        );
    }

    #[test]
    fn encodes_urls_and_json() {
        assert_eq!(url_encode("TI/NE555 D"), "TI%2FNE555%20D");
        assert_eq!(json_string("a\"b\n"), "\"a\\\"b\\n\"");
        assert!(is_zip(b"PK\x03\x04rest"));
    }
}

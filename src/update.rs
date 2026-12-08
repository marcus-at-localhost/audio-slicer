//! Checking GitHub for a newer version of the program.
//!
//! One unauthenticated request to the public releases list of the repository, made on a
//! background thread, never while the window waits. The answer is cached on disk with
//! its ETag: a repeated check asks "changed since?" (`If-None-Match`), and GitHub's
//! "304 Not Modified" answer does not count against its hourly limit for anonymous
//! requests. The automatic check runs at most once a day and can be switched off; the
//! button checks at once. Nothing is downloaded or installed by the program: a newer
//! version is announced with its release notes and the release page opens in the
//! browser.
//!
//! Only the program's version goes out (in the User-Agent); no file names, no settings.

use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

/// The repository whose releases are checked.
pub const REPO: &str = "marcus-at-localhost/audio-slicer";
/// The releases list of the GitHub API (newest first, drafts only for the owner).
const API_URL: &str = "https://api.github.com/repos/marcus-at-localhost/audio-slicer/releases?per_page=30";
/// The page with every published version.
pub const RELEASES_PAGE: &str = "https://github.com/marcus-at-localhost/audio-slicer/releases";
/// The complete list of changes, version by version.
pub const CHANGELOG_PAGE: &str = "https://github.com/marcus-at-localhost/audio-slicer/blob/main/CHANGELOG.md";
/// The automatic check runs at most this often (seconds).
pub const CHECK_EVERY_S: u64 = 24 * 3600;

/// The version of this program, from Cargo.toml.
pub fn current() -> Version {
    parse_version(env!("CARGO_PKG_VERSION")).unwrap_or(Version { major: 0, minor: 0, patch: 0, release: true })
}

/// A version number `major.minor.patch`; a pre-release (`1.2.0-beta`) sorts before the
/// release of the same number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    /// false for a pre-release (`-beta`, `-rc.1` …).
    pub release: bool,
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.release {
            write!(f, " (pre-release)")?;
        }
        Ok(())
    }
}

/// Reads "v0.4.0", "0.4.0", "0.4" or "v1.2.3-beta.1".
pub fn parse_version(s: &str) -> Option<Version> {
    let s = s.trim();
    let s = s.strip_prefix(['v', 'V']).unwrap_or(s);
    let (num, pre) = match s.split_once(['-', '+']) {
        Some((n, rest)) => (n, s.as_bytes()[n.len()] == b'-' && !rest.is_empty()),
        None => (s, false),
    };
    let mut parts = num.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().map_or(Some(0), |p| p.parse().ok())?;
    let patch = parts.next().map_or(Some(0), |p| p.parse().ok())?;
    if parts.next().is_some() {
        return None;
    }
    Some(Version { major, minor, patch, release: !pre })
}

/// One published version as GitHub lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    pub tag: String,
    /// The release page on github.com (only addresses inside the repository are kept).
    pub url: String,
    /// The release notes (Markdown, from CHANGELOG.md since 0.4.0).
    pub notes: String,
    /// Publication day, YYYY-MM-DD.
    pub date: String,
}

/// What the releases list says about this program.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// Every published version newer than this one, newest first.
    pub newer: Vec<Release>,
    /// The entry of this very version, for "What's new in this version".
    pub this: Option<Release>,
}

impl Found {
    pub fn newest(&self) -> Option<&Release> {
        self.newer.first()
    }
}

/// Sorts the releases list against `current`. Drafts and pre-releases are left out, so
/// a test build never reaches anyone.
pub fn evaluate(json: &str, current: Version) -> Result<Found, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("GitHub sent an answer that cannot be read ({e})"))?;
    let list = v.as_array().ok_or("GitHub sent an answer that cannot be read (no list of releases)")?;
    let page_prefix = format!("https://github.com/{REPO}/");
    let mut found = Found::default();
    for r in list {
        if r["draft"].as_bool().unwrap_or(false) || r["prerelease"].as_bool().unwrap_or(false) {
            continue;
        }
        let tag = r["tag_name"].as_str().unwrap_or_default();
        let Some(version) = parse_version(tag).filter(|v| v.release) else { continue };
        let url = r["html_url"].as_str().filter(|u| u.starts_with(&page_prefix)).unwrap_or(RELEASES_PAGE).to_string();
        let date = r["published_at"].as_str().unwrap_or_default().chars().take(10).collect();
        let rel = Release { version, tag: tag.to_string(), url, notes: r["body"].as_str().unwrap_or_default().to_string(), date };
        if version > current {
            found.newer.push(rel);
        } else if version == current {
            found.this = Some(rel);
        }
    }
    found.newer.sort_by(|a, b| b.version.cmp(&a.version));
    Ok(found)
}

// ------------------------------------------------------------------ release notes

/// One line of release notes, ready to draw.
#[derive(Clone, Debug, PartialEq)]
pub enum NoteLine {
    Heading(String),
    Bullet(String),
    Text(String),
}

/// Turns the Markdown of a release into plain lines: headings, bullets and text. Links
/// keep their text, emphasis and code marks go, GitHub's automatic "Full Changelog"
/// line and HTML comments are left out (the buttons below the notes lead there).
pub fn note_lines(md: &str) -> Vec<NoteLine> {
    let mut out = Vec::new();
    let mut in_comment = false;
    for raw in md.lines() {
        let line = raw.trim();
        if in_comment {
            in_comment = !line.contains("-->");
            continue;
        }
        if line.starts_with("<!--") {
            in_comment = !line.contains("-->");
            continue;
        }
        if line.is_empty() || line.contains("Full Changelog") || line == "## What's Changed" {
            continue;
        }
        if let Some(h) = line.strip_prefix('#') {
            out.push(NoteLine::Heading(plain(h.trim_start_matches('#').trim())));
        } else if let Some(b) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            out.push(NoteLine::Bullet(plain(b)));
        } else if raw.starts_with("  ") && matches!(out.last(), Some(NoteLine::Bullet(_))) {
            // A wrapped bullet continues on the next, indented line.
            if let Some(NoteLine::Bullet(b)) = out.last_mut() {
                b.push(' ');
                b.push_str(&plain(line));
            }
        } else {
            out.push(NoteLine::Text(plain(line)));
        }
    }
    out
}

/// Markdown inline marks out: `[text](url)` -> text, `**`, `__` and backticks removed.
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        match (after.find("]("), after.find(')')) {
            (Some(close), Some(end)) if close < end => {
                out.push_str(&rest[..open]);
                out.push_str(&after[..close]);
                rest = &after[end + 1..];
            }
            _ => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.replace("**", "").replace("__", "").replace('`', "")
}

// ------------------------------------------------------------------ settings and cache

/// The update settings, kept in %APPDATA%\vinyl-slicer\updates.txt.
#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    /// Check by itself, at most once a day, and announce a newer version.
    pub auto: bool,
    /// When GitHub last answered (Unix seconds).
    pub last_check: u64,
    /// The ETag of the cached answer.
    pub etag: String,
    /// A version the person chose to skip: no announcement for it (the group still lists it).
    pub skip: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self { auto: true, last_check: 0, etag: String::new(), skip: String::new() }
    }
}

impl Prefs {
    pub fn parse(text: &str) -> Self {
        let mut p = Prefs::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            match k.trim() {
                "auto" => p.auto = !matches!(v, "0" | "false" | "no" | "off"),
                "last_check" => p.last_check = v.parse().unwrap_or(0),
                "etag" => p.etag = v.to_string(),
                "skip" => p.skip = v.to_string(),
                _ => {}
            }
        }
        p
    }

    pub fn to_text(&self) -> String {
        format!("auto={}\nlast_check={}\netag={}\nskip={}\n", if self.auto { 1 } else { 0 }, self.last_check, self.etag, self.skip)
    }

    pub fn load() -> Self {
        std::fs::read_to_string(prefs_path()).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    pub fn save(&self) {
        let p = prefs_path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(p, self.to_text());
    }

    /// Whether the automatic check is due at `now` (Unix seconds).
    pub fn due(&self, now: u64) -> bool {
        self.auto && now.saturating_sub(self.last_check) >= CHECK_EVERY_S
    }

    /// Whether `r` is announced (not the version the person skipped).
    pub fn announces(&self, r: &Release) -> bool {
        parse_version(&self.skip) != Some(r.version)
    }
}

fn prefs_path() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("vinyl-slicer").join("updates.txt")
}

fn cache_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("vinyl-slicer").join("github-releases.json")
}

pub fn now_s() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The answer of the last check, read from disk without asking GitHub (start-up).
pub fn cached() -> Option<Found> {
    let text = std::fs::read_to_string(cache_path()).ok()?;
    evaluate(&text, current()).ok()
}

// ------------------------------------------------------------------ the check itself

/// The result of one check, handed from the background thread to the window.
#[derive(Clone, Debug)]
pub struct Checked {
    pub found: Result<Found, String>,
    /// The ETag to keep, when GitHub answered.
    pub etag: Option<String>,
    /// Whether the person pressed the button (an automatic check stays quiet on errors).
    pub manual: bool,
}

/// Asks GitHub for the releases list; blocks, so call it on a background thread.
pub fn check(etag: &str, manual: bool) -> Checked {
    let cache = cache_path();
    let have_cache = cache.exists();
    match fetch(if have_cache { etag } else { "" }) {
        Ok(Fetched::Changed { body, etag }) => {
            if let Some(d) = cache.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let _ = std::fs::write(&cache, &body);
            Checked { found: evaluate(&body, current()), etag: Some(etag), manual }
        }
        Ok(Fetched::NotModified) => {
            let found = std::fs::read_to_string(&cache).map_err(|e| e.to_string()).and_then(|t| evaluate(&t, current()));
            Checked { found, etag: Some(etag.to_string()), manual }
        }
        Err(e) => Checked { found: Err(e), etag: None, manual },
    }
}

enum Fetched {
    Changed { body: String, etag: String },
    NotModified,
}

fn fetch(etag: &str) -> Result<Fetched, String> {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build())
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut req = agent
        .get(API_URL)
        .header("User-Agent", &format!("vinyl-slicer/{} (update check)", env!("CARGO_PKG_VERSION")))
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28");
    if !etag.is_empty() {
        req = req.header("If-None-Match", etag);
    }
    let mut r = req.call().map_err(|e| format!("No connection to GitHub ({e}). Check the internet connection and try again."))?;
    match r.status().as_u16() {
        200 => {
            let etag = r.headers().get("etag").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
            let body = r.body_mut().with_config().limit(4 * 1024 * 1024).read_to_string().map_err(|e| format!("GitHub's answer broke off ({e})"))?;
            Ok(Fetched::Changed { body, etag })
        }
        304 => Ok(Fetched::NotModified),
        403 | 429 => Err("GitHub answers too many requests from this network right now. Try again in an hour.".into()),
        404 => Err("The releases list was not found on GitHub (404).".into()),
        s => Err(format!("GitHub answered with status {s}. Try again later.")),
    }
}

// ------------------------------------------------------------------ links

/// Opens a web address in the standard browser (only http and https).
pub fn open_in_browser(url: &str) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(format!("Not a web address: {url}"));
    }
    #[cfg(windows)]
    {
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn ShellExecuteW(hwnd: isize, op: *const u16, file: *const u16, params: *const u16, dir: *const u16, show: i32) -> isize;
        }
        const SW_SHOWNORMAL: i32 = 1;
        let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let (op, file) = (wide("open"), wide(url));
        // SAFETY: both strings are NUL-terminated UTF-16 and live until the call returns.
        let r = unsafe { ShellExecuteW(0, op.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
        if r <= 32 { Err(format!("The browser could not be opened (code {r}).")) } else { Ok(()) }
    }
    #[cfg(not(windows))]
    {
        let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        std::process::Command::new(opener).arg(url).spawn().map(|_| ()).map_err(|e| format!("The browser could not be opened ({e})."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        parse_version(s).unwrap()
    }

    #[test]
    fn versions_are_read_and_ordered() {
        assert_eq!(v("v0.4.0"), Version { major: 0, minor: 4, patch: 0, release: true });
        assert_eq!(v("1.2"), Version { major: 1, minor: 2, patch: 0, release: true });
        assert!(!v("v1.0.0-beta.2").release);
        assert!(v("1.0.0+build7").release, "build metadata is no pre-release");
        assert!(v("v0.10.0") > v("v0.9.3"));
        assert!(v("1.0.0") > v("1.0.0-rc.1"));
        assert!(v("0.3.1") > v("0.3.0"));
        assert_eq!(parse_version("latest"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
        assert_eq!(current().to_string(), env!("CARGO_PKG_VERSION"));
    }

    const LIST: &str = r###"[
        {"tag_name":"v0.6.0-beta","draft":false,"prerelease":true,"html_url":"https://github.com/marcus-at-localhost/audio-slicer/releases/tag/v0.6.0-beta","body":"x","published_at":"2026-12-30T10:00:00Z"},
        {"tag_name":"v0.7.0","draft":true,"prerelease":false,"html_url":"https://github.com/marcus-at-localhost/audio-slicer/releases/tag/v0.7.0","body":"x","published_at":null},
        {"tag_name":"v0.4.1","draft":false,"prerelease":false,"html_url":"https://github.com/marcus-at-localhost/audio-slicer/releases/tag/v0.4.1","body":"fix","published_at":"2026-12-12T09:00:00Z"},
        {"tag_name":"v0.5.0","draft":false,"prerelease":false,"html_url":"https://evil.example/download","body":"## Added\n- more","published_at":"2026-12-20T09:00:00Z"},
        {"tag_name":"v0.4.0","draft":false,"prerelease":false,"html_url":"https://github.com/marcus-at-localhost/audio-slicer/releases/tag/v0.4.0","body":"this","published_at":"2026-12-08T09:00:00Z"},
        {"tag_name":"v0.3.0","draft":false,"prerelease":false,"html_url":"https://github.com/marcus-at-localhost/audio-slicer/releases/tag/v0.3.0","body":"old","published_at":"2026-12-07T23:43:00Z"}
    ]"###;

    #[test]
    fn newer_releases_are_found_newest_first_without_drafts_or_prereleases() {
        let f = evaluate(LIST, v("0.4.0")).unwrap();
        let tags: Vec<_> = f.newer.iter().map(|r| r.tag.as_str()).collect();
        assert_eq!(tags, ["v0.5.0", "v0.4.1"]);
        assert_eq!(f.newest().unwrap().date, "2026-12-20");
        assert_eq!(f.this.as_ref().unwrap().notes, "this");
        // A link outside the repository is never opened; the releases page stands in.
        assert_eq!(f.newer[0].url, RELEASES_PAGE);
        assert!(f.newer[1].url.ends_with("/releases/tag/v0.4.1"));

        let latest = evaluate(LIST, v("0.5.0")).unwrap();
        assert!(latest.newer.is_empty(), "nothing newer than the newest release");
        assert!(evaluate("{\"message\":\"Not Found\"}", v("0.4.0")).is_err());
        assert!(evaluate("not json", v("0.4.0")).is_err());
    }

    #[test]
    fn release_notes_become_plain_lines() {
        let md = "## Added\n\n- **Check for updates** in the [Updates](https://x) group\n  and in the background\n* `Skip` a version\n<!-- hidden\nstill hidden -->\nPlain text\n\n**Full Changelog**: https://github.com/a/b/compare/v0.3.0...v0.4.0";
        assert_eq!(
            note_lines(md),
            vec![
                NoteLine::Heading("Added".into()),
                NoteLine::Bullet("Check for updates in the Updates group and in the background".into()),
                NoteLine::Bullet("Skip a version".into()),
                NoteLine::Text("Plain text".into()),
            ]
        );
        assert_eq!(plain("a [b] c"), "a [b] c");
    }

    /// The version in Cargo.toml has its section in CHANGELOG.md (the release workflow
    /// needs it as release text), and it reads as clean lines in the program.
    #[test]
    fn this_version_has_its_change_log_section() {
        let log = include_str!("../CHANGELOG.md");
        let head = format!("## [{}] - ", env!("CARGO_PKG_VERSION"));
        let start = log.find(&head).unwrap_or_else(|| panic!("CHANGELOG.md needs a section \"{head}YYYY-MM-DD\""));
        let rest = &log[start + head.len()..];
        let body = &rest[rest.find('\n').unwrap()..];
        let body = &body[..body.find("\n## [").unwrap_or(body.len())];
        let lines = note_lines(body);
        assert!(lines.iter().any(|l| matches!(l, NoteLine::Bullet(_))), "the section lists changes");
        assert!(!lines.iter().any(|l| matches!(l, NoteLine::Text(t) if t.starts_with('[') || t.contains("]: http"))), "no link definitions leak in");
        for l in &lines {
            if let NoteLine::Bullet(b) = l {
                assert!(!b.contains("**") && !b.contains("  "), "bullet read cleanly: {b}");
            }
        }
    }

    /// Asks the real GitHub twice: the second time with the ETag, which must come back
    /// as "not modified" and still give the same answer. Network: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn live_check_against_github() {
        let first = check("", true);
        let found = first.found.expect("GitHub answered");
        let etag = first.etag.expect("an ETag");
        assert!(!etag.is_empty());
        eprintln!("newer: {:?}", found.newer.iter().map(|r| &r.tag).collect::<Vec<_>>());
        eprintln!("this: {:?}", found.this.as_ref().map(|r| (&r.tag, &r.date)));
        assert!(matches!(fetch(&etag), Ok(Fetched::NotModified)), "the ETag gives 304");
        let second = check(&etag, true);
        assert_eq!(second.found.unwrap(), found);
    }

    #[test]
    fn settings_survive_a_round_trip_and_decide_when_to_check() {
        let p = Prefs { auto: false, last_check: 1_765_000_000, etag: "W/\"abc\"".into(), skip: "0.5.0".into() };
        assert_eq!(Prefs::parse(&p.to_text()), p);
        assert_eq!(Prefs::parse(""), Prefs::default());
        assert!(Prefs::default().auto, "the automatic check is on until switched off");

        let mut p = Prefs { last_check: 1000, ..Prefs::default() };
        assert!(!p.due(1000 + CHECK_EVERY_S - 1));
        assert!(p.due(1000 + CHECK_EVERY_S));
        p.auto = false;
        assert!(!p.due(u64::MAX), "switched off: never by itself");

        let f = evaluate(LIST, v("0.4.0")).unwrap();
        let p = Prefs { skip: "0.5.0".into(), ..Prefs::default() };
        assert!(!p.announces(&f.newer[0]));
        assert!(p.announces(&f.newer[1]));
    }
}

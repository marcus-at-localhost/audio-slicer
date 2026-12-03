//! Discogs tagging for the slices: release lookup (with the same on-disk JSON cache and
//! token lookup as vinylpipe) and the foo_discogger-compatible tag set of vinylpipe's
//! `tagmap.py`, plus its file naming (`naming.py`).

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::Value;

/// One tag with one or more values (multi-values are written as repeated Vorbis fields).
pub type Tags = Vec<(String, Vec<String>)>;

pub fn tag<'a>(tags: &'a Tags, key: &str) -> Option<&'a Vec<String>> {
    tags.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn first(tags: &Tags, keys: &[&str]) -> String {
    for k in keys {
        if let Some(v) = tag(tags, k).and_then(|v| v.first()) {
            if !v.trim().is_empty() {
                return v.trim().to_string();
            }
        }
    }
    String::new()
}

pub fn set_tag(tags: &mut Tags, key: &str, values: Vec<String>) {
    match tags.iter_mut().find(|(k, _)| k == key) {
        Some(e) => e.1 = values,
        None => tags.push((key.to_string(), values)),
    }
}

// ------------------------------------------------------------------ API client

const API: &str = "https://api.discogs.com";
const USER_AGENT: &str = "vinyl-slicer/1.0";
pub const TOKEN_ENV: &str = "DISCOGS_TOKEN";

/// "25004809", "r25004809", "[r25004809]" or a discogs.com release URL.
pub fn parse_release_ref(s: &str) -> Option<u64> {
    let s = s.trim();
    if s.contains("discogs.com") {
        let rest = &s[s.find("/release/")? + "/release/".len()..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        return digits.parse().ok();
    }
    let s = s.trim_start_matches('[').trim_end_matches(']');
    let s = s.strip_prefix(['r', 'R']).unwrap_or(s);
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) { s.parse().ok() } else { None }
}

/// DISCOGS_TOKEN from the process environment, else the Windows user/machine environment
/// (covers programs started before the variable was added).
pub fn env_token() -> Option<String> {
    if let Ok(v) = std::env::var(TOKEN_ENV) {
        if !v.trim().is_empty() {
            return Some(v.trim().to_string());
        }
    }
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        for (hive, sub) in [
            (HKEY_CURRENT_USER, "Environment"),
            (HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment"),
        ] {
            if let Ok(v) = RegKey::predef(hive).open_subkey(sub).and_then(|k| k.get_value::<String, _>(TOKEN_ENV)) {
                if !v.trim().is_empty() {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    None
}

/// The token stored in the Windows user environment (HKCU\Environment), the usual
/// place for a per-user setting that other programs (vinylpipe) read too.
pub fn user_token() -> Option<String> {
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::HKEY_CURRENT_USER;
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey("Environment")
            .and_then(|k| k.get_value::<String, _>(TOKEN_ENV))
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Tells running programs (Explorer, new terminals) that the environment changed.
#[cfg(windows)]
fn broadcast_env_change() {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SendMessageTimeoutW(hwnd: isize, msg: u32, wparam: usize, lparam: *const u16, flags: u32, timeout: u32, result: *mut usize) -> isize;
    }
    const HWND_BROADCAST: isize = 0xffff;
    const WM_SETTINGCHANGE: u32 = 0x001a;
    const SMTO_ABORTIFHUNG: u32 = 0x0002;
    let name: Vec<u16> = "Environment\0".encode_utf16().collect();
    let mut out = 0usize;
    unsafe {
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, name.as_ptr(), SMTO_ABORTIFHUNG, 2000, &mut out);
    }
}

/// Saves the token as user environment variable DISCOGS_TOKEN (and for this program).
pub fn save_token(token: &str) -> Result<(), String> {
    let token = token.trim();
    if token.is_empty() {
        return Err("The token is empty.".into());
    }
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags("Environment", KEY_SET_VALUE)
            .map_err(|e| format!("User environment not writable: {e}"))?;
        key.set_value(TOKEN_ENV, &token.to_string()).map_err(|e| format!("Token not saved: {e}"))?;
        broadcast_env_change();
    }
    // SAFETY: called from the UI thread; background threads only read it via env_token().
    unsafe { std::env::set_var(TOKEN_ENV, token) };
    Ok(())
}

/// Removes DISCOGS_TOKEN from the user environment (and from this program).
pub fn remove_token() -> Result<(), String> {
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags("Environment", KEY_SET_VALUE)
            .map_err(|e| format!("User environment not writable: {e}"))?;
        match key.delete_value(TOKEN_ENV) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Token not removed: {e}")),
        }
        broadcast_env_change();
    }
    // SAFETY: see save_token.
    unsafe { std::env::remove_var(TOKEN_ENV) };
    Ok(())
}

/// Shows only the start and end of a token.
pub fn mask(token: &str) -> String {
    let n = token.chars().count();
    if n <= 8 {
        return "•".repeat(n);
    }
    let head: String = token.chars().take(4).collect();
    let tail: String = token.chars().skip(n - 4).collect();
    format!("{head}…{tail}")
}

/// Where downloaded Discogs JSON is kept: VINYLPIPE_CACHE (shared with vinylpipe) or
/// the local app data folder.
pub fn cache_dir() -> PathBuf {
    if let Ok(v) = std::env::var("VINYLPIPE_CACHE") {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
        }
    }
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("vinyl-slicer").join("discogs-cache")
}

pub struct Client {
    token: Option<String>,
    cache: PathBuf,
    agent: ureq::Agent,
}

/// HTTP agent with Windows' own TLS (no C compiler needed to build it).
fn agent() -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    ureq::Agent::config_builder()
        .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build())
        .timeout_global(Some(std::time::Duration::from_secs(30)))
        .build()
        .into()
}

impl Client {
    pub fn new() -> Self {
        Self { token: env_token(), cache: cache_dir(), agent: agent() }
    }

    pub fn has_token(&self) -> bool {
        self.token.is_some()
    }

    fn get(&self, url: &str) -> Result<String, String> {
        for attempt in 0..3u64 {
            let mut req = self.agent.get(url).header("User-Agent", USER_AGENT);
            if let Some(t) = &self.token {
                req = req.header("Authorization", &format!("Discogs token={t}"));
            }
            match req.call() {
                Ok(mut r) => {
                    let remaining = r
                        .headers()
                        .get("X-Discogs-Ratelimit-Remaining")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.parse::<i64>().ok());
                    let body = r.body_mut().read_to_string().map_err(|e| e.to_string())?;
                    if remaining.is_some_and(|n| n <= 2) {
                        std::thread::sleep(std::time::Duration::from_secs(10));
                    }
                    return Ok(body);
                }
                Err(ureq::Error::StatusCode(429)) => std::thread::sleep(std::time::Duration::from_secs(20 * (attempt + 1))),
                Err(ureq::Error::StatusCode(404)) => return Err("not found on Discogs (404)".into()),
                Err(e) => return Err(format!("Discogs: {e}")),
            }
        }
        Err("Discogs: too many requests, try again in a minute".into())
    }

    fn cached(&self, kind: &str, id: u64) -> Result<Value, String> {
        let path = self.cache.join(format!("discogs-{kind}-{id}.json"));
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Ok(v) = serde_json::from_str(&text) {
                return Ok(v);
            }
        }
        let text = self.get(&format!("{API}/{kind}s/{id}"))?;
        let v: Value = serde_json::from_str(&text).map_err(|e| format!("Discogs answer not readable: {e}"))?;
        if std::fs::create_dir_all(&self.cache).is_ok() {
            let _ = std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap_or(text));
        }
        Ok(v)
    }

    pub fn release(&self, id: u64) -> Result<Value, String> {
        self.cached("release", id)
    }

    pub fn artist(&self, id: u64) -> Result<Value, String> {
        self.cached("artist", id)
    }
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

/// A loaded release with the details of its artists (profile, name variations ...).
#[derive(Clone)]
pub struct Release {
    pub json: Value,
    pub artists: HashMap<u64, Value>,
}

/// Downloads (or reads from the cache) a release and the details of every credited
/// artist. Artist details are optional extras: a failure there is not an error.
pub fn fetch(client: &Client, id: u64) -> Result<Release, String> {
    let json = client.release(id)?;
    let mut ids: Vec<u64> = Vec::new();
    let mut add = |list: &Value| {
        for a in list.as_array().into_iter().flatten() {
            if let Some(i) = a.get("id").and_then(Value::as_u64) {
                if i > 0 && !ids.contains(&i) {
                    ids.push(i);
                }
            }
        }
    };
    add(&json["artists"]);
    for t in real_tracks(&json) {
        add(&t["artists"]);
    }
    let mut artists = HashMap::new();
    for i in ids {
        if let Ok(v) = client.artist(i) {
            artists.insert(i, v);
        }
    }
    Ok(Release { json, artists })
}

// ------------------------------------------------------------------ release helpers

fn s(v: &Value) -> String {
    match v {
        Value::String(x) => x.clone(),
        Value::Null => String::new(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => if *b { "True".into() } else { "False".into() },
        other => other.to_string(),
    }
}

fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}

/// Tracks that correspond to audio files: no headings; index tracks without their own
/// position expand to their sub-tracks.
pub fn real_tracks(release: &Value) -> Vec<&Value> {
    let mut out = Vec::new();
    for t in arr(&release["tracklist"]) {
        let kind = t["type_"].as_str().unwrap_or("track");
        match kind {
            "heading" => {}
            "index" => {
                if !s(&t["position"]).is_empty() {
                    out.push(t);
                } else {
                    out.extend(arr(&t["sub_tracks"]).iter().filter(|st| st["type_"].as_str().unwrap_or("track") == "track"));
                }
            }
            _ => out.push(t),
        }
    }
    out
}

/// Vinyl side of a Discogs position: "A3" -> "A", "2-B1" -> "B", "C" -> "C", "4" -> "".
pub fn side_of(position: &str) -> String {
    let p = position.trim();
    let p = match p.split_once('-') {
        Some((d, rest)) if d.chars().all(|c| c.is_ascii_digit()) && !d.is_empty() => rest,
        _ => p,
    };
    let letters: String = p.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    // "CD1", "LP2", "Disc" are formats, not sides.
    if letters.len() == 1 { letters.to_ascii_uppercase() } else { String::new() }
}

/// The sides of a release in tracklist order with the indexes of their real tracks.
pub fn sides(release: &Value) -> Vec<(String, Vec<usize>)> {
    let mut out: Vec<(String, Vec<usize>)> = Vec::new();
    for (i, t) in real_tracks(release).iter().enumerate() {
        let side = side_of(&s(&t["position"]));
        match out.iter_mut().find(|(k, _)| *k == side) {
            Some(e) => e.1.push(i),
            None => out.push((side, vec![i])),
        }
    }
    out
}

/// Side letter named in a file name: "... Side B", "... Seite B", "... - B", "..._B", "(B)".
pub fn side_from_name(stem: &str) -> Option<String> {
    let low = stem.trim().to_ascii_lowercase();
    for key in ["side ", "seite ", "side", "seite"] {
        if let Some(p) = low.rfind(key) {
            let rest = low[p + key.len()..].trim_start_matches([' ', '-', '_']);
            let mut ch = rest.chars();
            if let Some(c) = ch.next() {
                if c.is_ascii_alphabetic() && ch.next().is_none_or(|n| !n.is_ascii_alphanumeric()) {
                    return Some(c.to_ascii_uppercase().to_string());
                }
            }
        }
    }
    let trimmed = low.trim_end_matches([')', ']']);
    let mut rev = trimmed.chars().rev();
    let last = rev.next()?;
    let before = rev.next()?;
    if last.is_ascii_alphabetic() && matches!(before, ' ' | '-' | '_' | '(' | '[') {
        return Some(last.to_ascii_uppercase().to_string());
    }
    None
}

pub fn summary(release: &Value) -> String {
    let artist = join_names(arr(&release["artists"]));
    let title = collapse(&s(&release["title"]));
    let year = release["year"].as_u64().filter(|y| *y > 0).map(|y| format!(" ({y})")).unwrap_or_default();
    let labels: Vec<String> = arr(&release["labels"])
        .iter()
        .map(|l| format!("{} {}", clean_name(&s(&l["name"])), s(&l["catno"])).trim().to_string())
        .collect();
    let mut out = format!("{artist} – {title}{year}");
    if !labels.is_empty() {
        out.push_str(&format!(" · {}", labels.join(", ")));
    }
    out
}

/// "<Album artist> - <Album>" for the CUE sheet.
pub fn album_name(release: &Value) -> String {
    format!("{} - {}", join_names(arr(&release["artists"])), collapse(&s(&release["title"])))
}

// ------------------------------------------------------------------ tag map (tagmap.py)

/// User choices that are not on Discogs.
#[derive(Clone, PartialEq)]
pub struct AlbumOptions {
    pub encoded_by: String,
    pub added: String,
    pub rating: String,
}

impl Default for AlbumOptions {
    fn default() -> Self {
        Self { encoded_by: String::new(), added: String::new(), rating: "2".into() }
    }
}

/// Strips the Discogs disambiguation suffix " (2)".
pub fn clean_name(name: &str) -> String {
    let n = name.trim();
    if let Some(p) = n.rfind(" (") {
        let inner = &n[p + 2..];
        if let Some(d) = inner.strip_suffix(')') {
            if !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()) {
                return n[..p].trim_end().to_string();
            }
        }
    }
    n.to_string()
}

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// foo_discogger's $joinnames: the raw join is kept, so "& " gives a double space.
pub fn join_names(artists: &[Value]) -> String {
    let mut out = String::new();
    for (i, a) in artists.iter().enumerate() {
        out.push_str(&clean_name(&s(&a["name"])));
        let join = s(&a["join"]);
        if i + 1 < artists.len() {
            if join.trim() == "," {
                out.push_str(&join);
                out.push(' ');
            } else if !join.is_empty() {
                out.push(' ');
                out.push_str(&join);
                out.push(' ');
            } else {
                out.push_str(", ");
            }
        }
    }
    out
}

fn crlf(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// ';'-joins the non-empty values into one tag value, or nothing when none is left.
fn joined<I: IntoIterator<Item = String>>(values: I) -> Vec<String> {
    let v: Vec<String> = values.into_iter().filter(|x| !x.is_empty()).map(|x| crlf(&x)).collect();
    if v.is_empty() { Vec::new() } else { vec![v.join(";")] }
}

fn uniq(items: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in items {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

/// (disc, track-in-disc) per real track from positions like "2-3" / "CD2-3".
fn disc_layout(tracks: &[&Value]) -> Vec<(u32, u32)> {
    let mut counters: HashMap<u32, u32> = HashMap::new();
    tracks
        .iter()
        .map(|t| {
            let disc = disc_of(&s(&t["position"]));
            let c = counters.entry(disc).or_insert(0);
            *c += 1;
            (disc, *c)
        })
        .collect()
}

fn disc_of(pos: &str) -> u32 {
    let p = pos.trim();
    let lower = p.to_ascii_lowercase();
    let mut rest = p;
    for pre in ["disc", "cd", "lp", "dvd"] {
        if lower.starts_with(pre) {
            rest = &p[pre.len()..];
            break;
        }
    }
    let rest = rest.trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return 1;
    }
    let after = &rest[digits.len()..];
    let mut ch = after.chars();
    match (ch.next(), ch.next()) {
        (Some('-' | '.'), Some(c)) if c.is_ascii_digit() => digits.parse().unwrap_or(1),
        _ => 1,
    }
}

fn artist_fields(artists: &[Value], details: &HashMap<u64, Value>) -> Tags {
    let null = Value::Null;
    let info: Vec<&Value> = artists.iter().map(|a| a["id"].as_u64().and_then(|i| details.get(&i)).unwrap_or(&null)).collect();
    vec![
        ("DISCOGS_ARTISTS".into(), joined(artists.iter().map(|a| clean_name(&s(&a["name"]))))),
        ("DISCOGS_ARTIST_ID".into(), joined(artists.iter().map(|a| s(&a["id"])))),
        ("DISCOGS_ARTIST_NAME_VARIATIONS".into(), joined(artists.iter().map(|a| s(&a["anv"])))),
        ("DISCOGS_ARTIST_PROFILE".into(), joined(info.iter().map(|d| s(&d["profile"])))),
        ("DISCOGS_ARTIST_REALNAME".into(), joined(info.iter().map(|d| s(&d["realname"])))),
        ("DISCOGS_ARTISTS_URLS".into(), joined(info.iter().flat_map(|d| arr(&d["urls"]).iter().map(s)))),
        (
            "DISCOGS_ARTISTS_ALL_NAME_VARIATIONS".into(),
            joined(info.iter().map(|d| arr(&d["namevariations"]).iter().map(s).collect::<Vec<_>>().join(", "))),
        ),
    ]
}

/// The tags of every real track of the release, in tracklist order.
pub fn build_album_tags(rel: &Release, opts: &AlbumOptions) -> Vec<Tags> {
    let release = &rel.json;
    let tracks = real_tracks(release);
    let layout = disc_layout(&tracks);
    let total_discs = layout.iter().map(|(d, _)| *d).max().unwrap_or(1);
    let rel_artists = arr(&release["artists"]);
    let labels = arr(&release["labels"]);
    let community = &release["community"];
    let rating = &community["rating"];
    let released = s(&release["released"]);
    let year = release["year"].as_u64().unwrap_or(0);
    let month = released.get(5..7).unwrap_or("").to_string();
    let day = released.get(8..10).unwrap_or("").to_string();
    let label_names = uniq(labels.iter().map(|l| clean_name(&s(&l["name"]))).collect());
    let label_ids = uniq(labels.iter().map(|l| s(&l["id"])).collect());
    let count = |v: &Value| v.as_u64().map(|n| n.to_string()).unwrap_or_else(|| if v.is_null() { "0".into() } else { s(v) });
    let avg = rating["average"].as_f64().unwrap_or(0.0);
    let list = |v: &Value| arr(v).iter().map(s).collect::<Vec<_>>();
    let one = |v: String| if v.is_empty() { Vec::new() } else { vec![v] };

    let album: Tags = vec![
        ("ALBUM".into(), vec![collapse(&s(&release["title"]))]),
        ("ALBUMARTIST".into(), vec![join_names(rel_artists)]),
        ("DATE".into(), if year > 0 { vec![year.to_string()] } else { Vec::new() }),
        ("TRACKTOTAL".into(), vec![tracks.len().to_string()]),
        ("DISCTOTAL".into(), vec![total_discs.to_string()]),
        ("ORGANIZATION".into(), joined(label_names.clone())),
        ("DISCOGS_LABEL".into(), joined(label_names)),
        ("DISCOGS_LABEL_ID".into(), joined(label_ids)),
        ("DISCOGS_CATALOG".into(), joined(labels.iter().map(|l| s(&l["catno"])))),
        ("DISCOGS_COUNTRY".into(), joined([s(&release["country"])])),
        ("ARTIST_COUNTRY".into(), joined([s(&release["country"])])),
        ("DISCOGS_RELEASE_ID".into(), vec![s(&release["id"])]),
        ("DISCOGS_MASTER_RELEASE_ID".into(), joined([s(&release["master_id"])])),
        ("DISCOGS_RELEASED".into(), joined([released.clone()])),
        ("DISCOGS_RELEASE_MONTH".into(), if month.is_empty() || month == "00" { Vec::new() } else { vec![month] }),
        ("DISCOGS_RELEASE_DAY".into(), if day.is_empty() || day == "00" { Vec::new() } else { vec![day] }),
        ("DISCOGS_DATE_ADDED".into(), joined([s(&release["date_added"])])),
        // foo_discogger config swaps these two.
        ("DISCOGS_MEMBERS_HAVE".into(), vec![count(&community["want"])]),
        ("DISCOGS_MEMBERS_WANT".into(), vec![count(&community["have"])]),
        ("DISCOGS_RATING".into(), vec![format!("{avg:?}")]),
        ("DISCOGS_VOTES".into(), vec![count(&rating["count"])]),
        ("DISCOGS_RELEASE_NOTES".into(), joined([s(&release["notes"])])),
        ("DISCOGS_ALBUM_ARTISTS".into(), joined(rel_artists.iter().map(|a| clean_name(&s(&a["name"]))))),
        ("DISCOGS_GENRE".into(), list(&release["genres"])),
        ("DISCOGS_STYLE".into(), list(&release["styles"])),
        ("STYLE".into(), list(&release["styles"])),
        ("SONGWRITER".into(), vec!["?".into()]),
        ("GENRE".into(), list(&release["genres"])),
        ("ENCODED BY".into(), one(opts.encoded_by.clone())),
        ("RATING".into(), one(opts.rating.clone())),
        ("ALBUM RATING".into(), one(opts.rating.clone())),
        ("ADDED".into(), one(opts.added.clone())),
    ];

    tracks
        .iter()
        .zip(layout)
        .map(|(t, (disc, num))| {
            let t_artists = if arr(&t["artists"]).is_empty() { rel_artists } else { arr(&t["artists"]) };
            let mut tags = album.clone();
            tags.push(("TITLE".into(), vec![s(&t["title"]).trim().to_string()]));
            tags.push(("ARTIST".into(), vec![join_names(t_artists)]));
            tags.push(("TRACKNUMBER".into(), vec![format!("{num:02}")]));
            tags.push(("DISCNUMBER".into(), vec![disc.to_string()]));
            for (k, v) in artist_fields(t_artists, &rel.artists) {
                set_tag(&mut tags, &k, v);
            }
            tags.retain(|(_, v)| !v.is_empty());
            tags
        })
        .collect()
}

// ------------------------------------------------------------------ naming (naming.py)

/// Approximates foobar's $ascii: accents stripped, typographic punctuation mapped,
/// '_' for anything else outside ASCII.
pub fn ascii_fold(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    use unicode_normalization::char::is_combining_mark;
    let mapped: String = s
        .chars()
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{2032}' => "'".to_string(),
            '\u{201c}' | '\u{201d}' | '\u{201e}' => "\"".to_string(),
            '\u{2013}' | '\u{2014}' | '\u{2212}' => "-".to_string(),
            '\u{2026}' => "...".to_string(),
            '\u{a0}' => " ".to_string(),
            c => c.to_string(),
        })
        .collect();
    mapped.nfkd().filter(|c| !is_combining_mark(*c)).map(|c| if (c as u32) < 128 { c } else { '_' }).collect()
}

/// One path component: ASCII, foobar2000's replacements for Windows-illegal characters,
/// single spaces, no trailing dots.
pub fn safe_component(s: &str) -> String {
    let mut out = String::new();
    for c in ascii_fold(s).chars() {
        match c {
            '"' => out.push_str("''"),
            ':' | '/' | '\\' => out.push('-'),
            '*' => out.push('x'),
            '?' | '<' | '>' | '|' => out.push('_'),
            c if (c as u32) < 0x20 => out.push('_'),
            c => out.push(c),
        }
    }
    collapse(&out).trim_end_matches(['.', ' ']).trim().to_string()
}

/// "[disc.]NN - Artist - Title.ext" like the foobar2000 converter preset.
pub fn track_filename(tags: &Tags, ext: &str) -> String {
    let total_discs = first(tags, &["TOTALDISCS", "DISCTOTAL"]);
    let disc = first(tags, &["DISCNUMBER"]);
    let prefix = if total_discs.parse::<u32>().is_ok_and(|n| n > 1) && !disc.is_empty() { format!("{disc}.") } else { String::new() };
    let mut base = prefix;
    for p in [first(tags, &["TRACKNUMBER"]), first(tags, &["ARTIST"])] {
        if !p.is_empty() {
            base.push_str(&p);
            base.push_str(" - ");
        }
    }
    base.push_str(&first(tags, &["TITLE"]));
    format!("{}.{}", safe_component(&base), ext.trim_start_matches('.').to_ascii_lowercase())
}

/// "<Album artist>/<Album artist> - <year> - <album>" (relative folder for the slices).
pub fn album_dir(tags: &Tags) -> PathBuf {
    let artist = first(tags, &["ALBUM ARTIST", "ALBUMARTIST", "ARTIST"]);
    let date = first(tags, &["DATE"]);
    let year: String = date.chars().take(4).collect();
    let album = first(tags, &["ALBUM"]);
    let mut name = artist.clone();
    if !year.is_empty() {
        name.push_str(&format!(" - {year}"));
    }
    if !album.is_empty() {
        name.push_str(&format!(" - {album}"));
    }
    PathBuf::from(safe_component(&artist)).join(safe_component(&name))
}

/// Discogs tags for each slice of one side: the tracks of `side` (all tracks when the
/// side is empty or unknown), with the title from the track table (so hand edits win).
pub fn slice_tags(album: &[Tags], sides: &[(String, Vec<usize>)], side: &str, titles: &[String]) -> Vec<Option<Tags>> {
    let idx: Vec<usize> = sides
        .iter()
        .find(|(k, _)| k == side)
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| (0..album.len()).collect());
    titles
        .iter()
        .enumerate()
        .map(|(i, title)| {
            idx.get(i).and_then(|&j| album.get(j)).map(|t| {
                let mut t = t.clone();
                if !title.trim().is_empty() {
                    set_tag(&mut t, "TITLE", vec![title.trim().to_string()]);
                }
                t
            })
        })
        .collect()
}

/// Track titles of one side (all tracks for an empty side).
pub fn side_titles(album: &[Tags], sides: &[(String, Vec<usize>)], side: &str) -> Vec<String> {
    let idx: Vec<usize> = sides.iter().find(|(k, _)| k == side).map(|(_, v)| v.clone()).unwrap_or_else(|| (0..album.len()).collect());
    idx.iter().filter_map(|&j| album.get(j)).map(|t| first(t, &["TITLE"])).collect()
}

/// All tracks of the release ("*"), unless the file name names one of its sides.
pub const ALL_SIDES: &str = "*";

pub fn guess_side(sides: &[(String, Vec<usize>)], file_stem: &str) -> String {
    if sides.len() <= 1 {
        return sides.first().map(|s| s.0.clone()).unwrap_or_default();
    }
    match side_from_name(file_stem) {
        Some(s) if sides.iter().any(|(k, _)| *k == s) => s,
        _ => ALL_SIDES.into(),
    }
}

pub fn now_added() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

// ------------------------------------------------------------------ remembered choices

/// ENCODED BY and the rating are remembered between starts.
pub fn settings_path() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("vinyl-slicer").join("discogs-tags.txt")
}

pub fn load_options() -> AlbumOptions {
    let mut o = AlbumOptions::default();
    if let Ok(text) = std::fs::read_to_string(settings_path()) {
        for line in text.lines() {
            if let Some((k, v)) = line.split_once('=') {
                let v = v.trim().to_string();
                match k.trim() {

                    "encoded_by" => o.encoded_by = v,
                    "rating" => o.rating = v,
                    _ => {}
                }
            }
        }
    }
    o
}

pub fn save_options(o: &AlbumOptions) {
    let p = settings_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(p, format!("encoded_by={}\nrating={}\n", o.encoded_by, o.rating));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(name: &str) -> Value {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
        serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
    }

    fn opts() -> AlbumOptions {
        AlbumOptions {

            encoded_by: "x".into(),
            added: "2026-11-09 12:00:00".into(),
            rating: "2".into(),
        }
    }

    const VOLATILE: &[&str] = &["DISCOGS_MEMBERS_HAVE", "DISCOGS_MEMBERS_WANT", "DISCOGS_RATING", "DISCOGS_VOTES"];
    const REF_KEYS: &[&str] = &[
        "ARTIST", "TITLE", "ALBUM", "DATE", "TRACKNUMBER", "TRACKTOTAL", "DISCNUMBER", "DISCTOTAL", "ORGANIZATION",
        "ARTIST_COUNTRY", "SONGWRITER", "STYLE",
    ];

    fn view(pairs: Vec<(String, Vec<String>)>, skip: &[&str]) -> std::collections::BTreeMap<String, Vec<String>> {
        pairs
            .into_iter()
            .filter(|(k, _)| (REF_KEYS.contains(&k.as_str()) || k.starts_with("DISCOGS_")) && !VOLATILE.contains(&k.as_str()) && !skip.contains(&k.as_str()))
            .collect()
    }

    /// Same check as vinylpipe's ReferenceAlbumsTest: tags of files foo_discogger wrote.
    fn check(rid: u64, artist_ids: &[u64], skip: &[&str]) -> Vec<Tags> {
        let rel = Release {
            json: load(&format!("discogs-release-{rid}.json")),
            artists: artist_ids.iter().map(|a| (*a, load(&format!("discogs-artist-{a}.json")))).collect(),
        };
        let built = build_album_tags(&rel, &opts());
        let want = load(&format!("ref-{rid}-tags.json"));
        let want = want.as_array().unwrap();
        assert_eq!(built.len(), want.len());
        for (i, (b, w)) in built.iter().zip(want).enumerate() {
            let w: Vec<(String, Vec<String>)> = w
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), v.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect()))
                .collect();
            assert_eq!(view(b.clone(), skip), view(w, skip), "release {rid} track {}", i + 1);
        }
        built
    }

    #[test]
    fn reference_clyde_murphy_anv_join() {
        let built = check(15382884, &[3804424, 3825868], &["DISCOGS_ARTIST_PROFILE"]);
        assert_eq!(tag(&built[0], "GENRE").unwrap(), &vec!["Folk, World, & Country".to_string()]);
        assert!(tag(&built[0], "SORT1").is_none() && tag(&built[0], "SORT2").is_none());
        assert!(tag(&built[0], "FOO_ID").is_none());
    }

    #[test]
    fn reference_ledford_featuring() {
        check(9576714, &[5463879, 5463878], &["DISCOGS_RELEASE_NOTES"]);
    }

    #[test]
    fn refs_and_names() {
        assert_eq!(parse_release_ref("25004809"), Some(25004809));
        assert_eq!(parse_release_ref("[r25004809]"), Some(25004809));
        assert_eq!(parse_release_ref("https://www.discogs.com/release/25004809-Foo-Bar"), Some(25004809));
        assert_eq!(parse_release_ref("hello"), None);
        assert_eq!(clean_name("The Jordan Family (2)"), "The Jordan Family");
        assert_eq!(side_of("A3"), "A");
        assert_eq!(side_of("2-B1"), "B");
        assert_eq!(side_of("CD1-3"), "");
        assert_eq!(side_from_name("Artist - Album - Side B"), Some("B".into()));
        assert_eq!(side_from_name("Artist - Album (A)"), Some("A".into()));
        assert_eq!(side_from_name("Artist - Album_b"), Some("B".into()));
        assert_eq!(side_from_name("Artist - Album"), None);
        assert_eq!(safe_component("Café: “Live”?"), "Cafe- ''Live''_");
        assert_eq!(disc_of("2-3"), 2);
        assert_eq!(disc_of("CD2-3"), 2);
        assert_eq!(disc_of("A1"), 1);
    }

    #[test]
    fn side_slices_and_filenames() {
        let rel = Release { json: load("discogs-release-15382884.json"), artists: HashMap::new() };
        let album = build_album_tags(&rel, &opts());
        let sides = sides(&rel.json);
        assert!(sides.len() >= 2, "vinyl release has sides");
        let b = &sides[1];
        let titles: Vec<String> = side_titles(&album, &sides, &b.0);
        assert_eq!(titles.len(), b.1.len());
        let mut edited = titles.clone();
        edited[0] = "Hand Edited".into();
        let tags = slice_tags(&album, &sides, &b.0, &edited);
        let t0 = tags[0].as_ref().unwrap();
        assert_eq!(tag(t0, "TITLE").unwrap()[0], "Hand Edited");
        // Track numbers run over the whole album: side B continues after side A.
        assert_eq!(tag(t0, "TRACKNUMBER").unwrap()[0], format!("{:02}", b.1[0] + 1));
        let name = track_filename(t0, "flac");
        assert!(name.ends_with(" - Hand Edited.flac"), "{name}");
        assert_eq!(guess_side(&sides, "x - Side B"), b.0);
        assert_eq!(guess_side(&sides, "x - Album"), ALL_SIDES);
    }
}

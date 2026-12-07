//! ffmpeg as helper: opens formats the built-in decoder cannot read (Opus, WMA ...)
//! and cuts slices without re-encoding (stream copy, as LosslessCut does).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::discogs::Tags;

/// Hides the console window ffmpeg would otherwise open from the windowed program.
fn command(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c.stdin(Stdio::null());
    c
}

fn config_path() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("vinyl-slicer").join("ffmpeg-path.txt")
}

/// A chosen ffmpeg.exe is remembered between starts.
pub fn remember(path: &Path) {
    let p = config_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(p, path.display().to_string());
}

fn works(exe: &Path) -> bool {
    command(exe).arg("-version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// ffmpeg: the remembered one, next to this program, or on the PATH.
pub fn find() -> Option<PathBuf> {
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(p) = std::fs::read_to_string(config_path()) {
        candidates.push(PathBuf::from(p.trim()));
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        candidates.push(dir.join(name));
    }
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|d| d.join(name)));
    }
    candidates.into_iter().find(|c| c.is_file() && works(c))
}

/// (sample rate, channels) from ffmpeg's description of the first audio stream.
fn probe(exe: &Path, input: &Path) -> Result<(u32, usize), String> {
    let out = command(exe).arg("-hide_banner").arg("-i").arg(input).output().map_err(|e| format!("ffmpeg: {e}"))?;
    let text = String::from_utf8_lossy(&out.stderr);
    let line = text.lines().find(|l| l.contains("Audio:")).ok_or("ffmpeg finds no audio track in the file")?;
    let rate = line
        .split(',')
        .find_map(|p| p.trim().strip_suffix(" Hz").and_then(|n| n.trim().parse().ok()))
        .unwrap_or(44_100);
    let channels = if line.contains(" mono") { 1 } else { 2 };
    Ok((rate, channels))
}

/// Decodes any file ffmpeg can read into interleaved f32 samples.
pub fn decode(input: &Path) -> Result<(u32, usize, Vec<f32>), String> {
    let exe = find().ok_or("ffmpeg not found")?;
    let (rate, channels) = probe(&exe, input)?;
    let out = command(&exe)
        .args(["-v", "error", "-i"])
        .arg(input)
        .args(["-map", "0:a:0", "-ac", &channels.to_string(), "-ar", &rate.to_string(), "-f", "f32le", "-acodec", "pcm_f32le", "-"])
        .output()
        .map_err(|e| format!("ffmpeg: {e}"))?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err(format!("ffmpeg cannot read the file: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let samples = out.stdout.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    Ok((rate, channels, samples))
}

/// Vorbis-style tag names -> ffmpeg's generic names, which every container maps
/// (ID3 for MP3, iTunes atoms for M4A, Vorbis comments for Ogg/Opus/FLAC).
fn generic_key(k: &str) -> String {
    match k {
        "TITLE" => "title",
        "ARTIST" => "artist",
        "ALBUM" => "album",
        "ALBUMARTIST" => "album_artist",
        "DATE" => "date",
        "GENRE" => "genre",
        "ORGANIZATION" => "publisher",
        "DISCNUMBER" => "disc",
        "ENCODED BY" => "encoded_by",
        other => return other.to_string(),
    }
    .to_string()
}

fn metadata_args(tags: &Tags) -> Vec<String> {
    let mut args = Vec::new();
    let get = |k: &str| tags.iter().find(|(x, _)| x == k).and_then(|(_, v)| v.first()).cloned();
    for (k, vs) in tags {
        if k == "TRACKNUMBER" || k == "TRACKTOTAL" {
            continue;
        }
        args.push("-metadata".into());
        args.push(format!("{}={}", generic_key(k), vs.join("; ")));
    }
    if let Some(n) = get("TRACKNUMBER") {
        let total = get("TRACKTOTAL").map(|t| format!("/{t}")).unwrap_or_default();
        args.push("-metadata".into());
        args.push(format!("track={n}{total}"));
    }
    args
}

/// Cuts start..end out of `input` without re-encoding. The cut lands on the codec's
/// frame grid (a few ms for MP3/AAC/Opus); PCM and FLAC cut almost exactly.
pub fn copy_slice(exe: &Path, input: &Path, start: f64, end: f64, title: &str, tags: Option<&Tags>, out: &Path) -> Result<(), String> {
    let mut c = command(exe);
    c.args(["-hide_banner", "-v", "error", "-y", "-ss", &format!("{start:.3}"), "-i"])
        .arg(input)
        .args(["-t", &format!("{:.3}", (end - start).max(0.01)), "-map", "0:a:0", "-c", "copy", "-map_metadata", "-1"]);
    match tags {
        Some(t) => {
            c.args(metadata_args(t));
        }
        None => {
            c.args(["-metadata", &format!("title={title}")]);
        }
    }
    let res = c.arg(out).output().map_err(|e| format!("ffmpeg: {e}"))?;
    if !res.status.success() {
        return Err(format!("ffmpeg: {}", String::from_utf8_lossy(&res.stderr).trim()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_arguments() {
        let tags: Tags = vec![
            ("TITLE".into(), vec!["Song".into()]),
            ("STYLE".into(), vec!["Folk".into(), "Gospel".into()]),
            ("TRACKNUMBER".into(), vec!["06".into()]),
            ("TRACKTOTAL".into(), vec!["10".into()]),
            ("ALBUMARTIST".into(), vec!["A".into()]),
        ];
        let a = metadata_args(&tags);
        assert!(a.contains(&"title=Song".to_string()));
        assert!(a.contains(&"STYLE=Folk; Gospel".to_string()));
        assert!(a.contains(&"track=06/10".to_string()));
        assert!(a.contains(&"album_artist=A".to_string()));
    }
}

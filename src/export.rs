//! Writing slices (FLAC/WAV), the iZotope RX marker list and a CUE sheet.

use std::path::Path;

use crate::audio::AudioData;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Flac,
    Wav,
    /// The source's own format, cut without re-encoding (needs ffmpeg).
    Copy,
}

impl Format {
    /// File extension of the slices; `Copy` keeps the source's extension.
    pub fn ext(self, source: Option<&Path>) -> String {
        match self {
            Format::Flac => "flac".into(),
            Format::Wav => "wav".into(),
            Format::Copy => source
                .and_then(|p| p.extension())
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_else(|| "wav".into()),
        }
    }
}

pub struct Slice {
    pub start: f64,
    pub end: f64,
    pub title: String,
}

/// Windows-safe file name part.
pub fn sanitize(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let s = s.trim().trim_end_matches('.').to_string();
    if s.is_empty() { "Track".into() } else { s }
}

pub fn slice_file_name(nr: usize, title: &str, ext: &str) -> String {
    format!("{:02} - {}.{}", nr, sanitize(title), ext)
}

/// File name of slice `i` (0-based): from its Discogs tags ("NN - Artist - Title") when
/// it has some, else "NN - Title".
pub fn named_slice(i: usize, slice: &Slice, tags: Option<&crate::discogs::Tags>, ext: &str) -> String {
    match tags {
        Some(t) => crate::discogs::track_filename(t, ext),
        None => slice_file_name(i + 1, &slice.title, ext),
    }
}

fn to_ints(a: &AudioData, start: f64, end: f64, bits: u32, fade_s: f64) -> Vec<i32> {
    let ch = a.channels;
    let f0 = ((start * a.rate as f64).round() as usize).min(a.frames());
    let f1 = ((end * a.rate as f64).round() as usize).clamp(f0, a.frames());
    let n = f1 - f0;
    let fade = ((fade_s * a.rate as f64) as usize).min(n / 2);
    let scale = (1i64 << (bits - 1)) as f32;
    let max = (1i64 << (bits - 1)) as f32 - 1.0;
    let mut out = Vec::with_capacity(n * ch);
    for i in 0..n {
        let g = if fade > 0 && i < fade {
            i as f32 / fade as f32
        } else if fade > 0 && n - 1 - i < fade {
            (n - 1 - i) as f32 / fade as f32
        } else {
            1.0
        };
        for c in 0..ch {
            let v = a.samples[(f0 + i) * ch + c] * g * scale;
            out.push(v.round().clamp(-scale, max) as i32);
        }
    }
    out
}

fn vorbis_comment(tags: &[(&str, String)]) -> Vec<u8> {
    let mut b = Vec::new();
    let vendor = b"vinyl-slicer";
    b.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    b.extend_from_slice(vendor);
    b.extend_from_slice(&(tags.len() as u32).to_le_bytes());
    for (k, v) in tags {
        let entry = format!("{k}={v}");
        b.extend_from_slice(&(entry.len() as u32).to_le_bytes());
        b.extend_from_slice(entry.as_bytes());
    }
    b
}

#[allow(clippy::too_many_arguments)]
pub fn write_slice(
    a: &AudioData,
    slice: &Slice,
    nr: usize,
    total: usize,
    fmt: Format,
    fade_s: f64,
    tags: Option<&crate::discogs::Tags>,
    path: &Path,
) -> Result<(), String> {
    if fmt == Format::Copy {
        let src = a.path.as_deref().ok_or("Cutting without re-encoding needs an audio file (not the demo side)")?;
        let exe = crate::ffmpeg::find().ok_or("Cutting without re-encoding needs ffmpeg, which was not found")?;
        return crate::ffmpeg::copy_slice(&exe, src, slice.start, slice.end, &slice.title, tags, path);
    }
    let bits = a.export_bits();
    let ints = to_ints(a, slice.start, slice.end, bits, fade_s);
    match fmt {
        Format::Copy => unreachable!(),
        Format::Wav => {
            let spec = hound::WavSpec {
                channels: a.channels as u16,
                sample_rate: a.rate,
                bits_per_sample: bits as u16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut w = hound::WavWriter::create(path, spec).map_err(|e| e.to_string())?;
            for v in ints {
                w.write_sample(v).map_err(|e| e.to_string())?;
            }
            w.finalize().map_err(|e| e.to_string())?;
        }
        Format::Flac => {
            use flacenc::component::BitRepr;
            use flacenc::error::Verify;
            let config = flacenc::config::Encoder::default()
                .into_verified()
                .map_err(|e| format!("{e:?}"))?;
            let source = flacenc::source::MemSource::from_samples(
                &ints,
                a.channels,
                bits as usize,
                a.rate as usize,
            );
            let mut stream =
                flacenc::encode_with_fixed_block_size(&config, source, config.block_size)
                    .map_err(|e| format!("FLAC-Kodierung fehlgeschlagen: {e:?}"))?;
            let tags = match tags {
                // Discogs tags: multi-values become repeated fields, as foobar2000 writes them.
                Some(t) => {
                    let flat: Vec<(&str, String)> =
                        t.iter().flat_map(|(k, vs)| vs.iter().map(move |v| (k.as_str(), v.clone()))).collect();
                    vorbis_comment(&flat)
                }
                None => vorbis_comment(&[
                    ("TITLE", slice.title.clone()),
                    ("TRACKNUMBER", nr.to_string()),
                    ("TRACKTOTAL", total.to_string()),
                ]),
            };
            if let Ok(block) = flacenc::component::MetadataBlockData::new_unknown(4, &tags) {
                stream.add_metadata_block(block);
            }
            let mut sink = flacenc::bitsink::ByteSink::new();
            stream.write(&mut sink).map_err(|e| format!("{e:?}"))?;
            std::fs::write(path, sink.as_slice()).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ RX marker list

fn rx_time(t: f64) -> String {
    let units = (t.max(0.0) * 1e8).round() as u64;
    let secs = units / 100_000_000;
    let frac = units % 100_000_000;
    format!("{:02}:{:02}:{:02},{:08}", secs / 3600, (secs / 60) % 60, secs % 60, frac)
}

/// Marker list as iZotope RX exports it (regions, "Time" format).
pub fn rx_marker_text(regions: &[(f64, f64)]) -> String {
    let mut s = String::from("Marker file version: 1\r\nTime format: Time\r\n");
    for (i, (a, b)) in regions.iter().enumerate() {
        s.push_str(&format!("Region {}\t{}\t{}\t\r\n", i + 1, rx_time(*a), rx_time(*b)));
    }
    s
}

fn parse_rx_time(t: &str) -> Option<f64> {
    let t = t.trim();
    let (hms, frac) = match t.find([',', '.']) {
        Some(p) => (&t[..p], &t[p + 1..]),
        None => (t, ""),
    };
    let p: Vec<&str> = hms.split(':').collect();
    if p.len() != 3 {
        return None;
    }
    let mut h: i64 = p[0].parse().ok()?;
    let mut m: i64 = p[1].parse().ok()?;
    let s: i64 = p[2].parse().ok()?;
    // RX sometimes writes a time just below a full minute with the minute rounded up
    // and three second digits: "00:24:059,99" means 23:59.99.
    if p[2].len() == 3 && (m > 0 || h > 0) {
        if m == 0 {
            h -= 1;
            m = 59;
        } else {
            m -= 1;
        }
    }
    let f: f64 = if frac.is_empty() { 0.0 } else { format!("0.{frac}").parse().ok()? };
    Some((h * 3600 + m * 60 + s) as f64 + f)
}

/// Regions (start, end) in seconds from an RX marker export; single markers count as
/// regions of length zero.
pub fn parse_rx_markers(text: &str) -> Result<Vec<(f64, f64)>, String> {
    let text = text.trim_start_matches('\u{feff}');
    let mut lines = text.lines();
    if !lines.next().unwrap_or("").starts_with("Marker file version") {
        return Err("Not an RX marker list (first line missing)".into());
    }
    if !lines.next().unwrap_or("").contains("Time") {
        return Err("The marker list must be exported in the \"Time\" format".into());
    }
    let mut out = Vec::new();
    for line in lines {
        let c: Vec<&str> = line.split('\t').collect();
        if c.len() < 2 || c[1].trim().is_empty() {
            continue;
        }
        let a = parse_rx_time(c[1]).ok_or_else(|| format!("Zeit nicht lesbar: {}", line.trim()))?;
        let b = c
            .get(2)
            .filter(|x| !x.trim().is_empty())
            .and_then(|x| parse_rx_time(x))
            .unwrap_or(a);
        out.push((a, b));
    }
    out.sort_by(|x, y| x.0.total_cmp(&y.0));
    Ok(out)
}

// ------------------------------------------------------------------ CUE sheet

/// Seconds -> CD frames, rounded down (as vinylpipe reads RX marker times).
fn cd_frames(t: f64) -> u64 {
    (t.max(0.0) * 75.0 + 1e-6) as u64
}

fn cue_time(f: u64) -> String {
    format!("{:02}:{:02}:{:02}", f / 4500, (f % 4500) / 75, f % 75)
}

/// "<Artist> - <Album>" -> (artist, album); without " - " the whole name is the album.
pub fn split_name(base: &str) -> (String, String) {
    match base.split_once(" - ") {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (String::new(), base.to_string()),
    }
}

/// CUE sheet for the unsliced side, as foobar2000 and LosslessCut read it: UTF-8 with
/// BOM, CRLF, INDEX 00 marks a pause before a track. With placeholder titles it is the
/// same text vinylpipe's `side` step builds from an RX marker list.
pub fn cue_text(file_name: &str, performer: &str, album: &str, slices: &[Slice]) -> String {
    let q = |s: &str| s.replace('"', "'");
    let mut out = Vec::new();
    if !performer.is_empty() {
        out.push(format!("PERFORMER \"{}\"", q(performer)));
    }
    out.push(format!("TITLE \"{}\"", q(album)));
    out.push(format!("FILE \"{}\" WAVE", file_name));
    let mut prev_end = 0;
    for (i, s) in slices.iter().enumerate() {
        let (start, end) = (cd_frames(s.start), cd_frames(s.end));
        out.push(format!("  TRACK {:02} AUDIO", i + 1));
        out.push(format!("    TITLE \"{}\"", q(&s.title)));
        if !performer.is_empty() {
            out.push(format!("    PERFORMER \"{}\"", q(performer)));
        }
        if start > prev_end {
            out.push(format!("    INDEX 00 {}", cue_time(prev_end)));
        }
        out.push(format!("    INDEX 01 {}", cue_time(start)));
        prev_end = end;
    }
    format!("\u{feff}{}\r\n", out.join("\r\n"))
}

fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// LosslessCut project ("<name>-proj.llc"), which LosslessCut loads by itself when the
/// side is opened; it then exports the segments without re-encoding.
pub fn llc_text(file_name: &str, slices: &[Slice]) -> String {
    let mut s = format!("{{\n  \"version\": 1,\n  \"mediaFileName\": {},\n  \"cutSegments\": [\n", json_str(file_name));
    for (i, x) in slices.iter().enumerate() {
        s.push_str(&format!(
            "    {{ \"start\": {:.6}, \"end\": {:.6}, \"name\": {} }}{}\n",
            x.start,
            x.end,
            json_str(&x.title),
            if i + 1 < slices.len() { "," } else { "" }
        ));
    }
    s.push_str("  ]\n}\n");
    s
}

/// Files written beside the side: CUE, LosslessCut project, RX marker list, track names.
pub struct Sidecars {
    pub cue: std::path::PathBuf,
    pub llc: std::path::PathBuf,
    pub markers: std::path::PathBuf,
    pub names: std::path::PathBuf,
}

#[derive(Clone, Copy)]
pub struct SidecarChoice {
    pub cue: bool,
    pub llc: bool,
    pub markers: bool,
}

impl Sidecars {
    /// The chosen files, in the order they are written.
    pub fn chosen(&self, c: SidecarChoice) -> Vec<&Path> {
        let mut v: Vec<&Path> = Vec::new();
        if c.cue {
            v.push(&self.cue);
        }
        if c.llc {
            v.push(&self.llc);
        }
        if c.markers {
            v.push(&self.markers);
        }
        v
    }
}

/// Writes the chosen cut lists beside the side. `name` is "<Artist> - <Album>".
pub fn write_sidecars(audio: &Path, name: &str, slices: &[Slice], c: SidecarChoice) -> Result<Vec<std::path::PathBuf>, String> {
    let paths = sidecars(audio);
    let file = audio.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut written = Vec::new();
    let mut put = |p: &Path, text: String| -> Result<(), String> {
        std::fs::write(p, text).map_err(|e| format!("{}: {e}", p.display()))?;
        written.push(p.to_path_buf());
        Ok(())
    };
    if c.cue {
        let (performer, album) = split_name(name);
        put(&paths.cue, cue_text(&file, &performer, &album, slices))?;
    }
    if c.llc {
        put(&paths.llc, llc_text(&file, slices))?;
    }
    if c.markers {
        put(&paths.markers, rx_marker_text(&slices.iter().map(|s| (s.start, s.end)).collect::<Vec<_>>()))?;
    }
    Ok(written)
}

pub fn sidecars(audio: &Path) -> Sidecars {
    let stem = audio.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    Sidecars {
        cue: audio.with_extension("cue"),
        llc: audio.with_file_name(format!("{stem}-proj.llc")),
        markers: audio.with_extension("txt"),
        names: audio.with_file_name(format!("{stem}-tracks.txt")),
    }
}

/// Track names, one per line, from the list beside the side ("<name>-tracks.txt").
/// Empty lines and a UTF-8 BOM are ignored, numbering like "01" or "1." is dropped,
/// text after a tab counts as a comment (e.g. a time or the artist).
pub fn parse_track_names(text: &str) -> Vec<String> {
    let text = text.trim_start_matches('\u{feff}');
    text.lines()
        .map(|l| {
            let l = l.split('\t').next().unwrap_or("").trim();
            let l = l.strip_prefix('-').unwrap_or(l).trim();
            // "01 Title", "1. Title", "1) Title" -> title
            let no_num = match l.split_once(char::is_whitespace) {
                Some((first, rest)) if first.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ')') && first.chars().any(|c| c.is_ascii_digit()) => rest,
                _ => l,
            };
            no_num.trim().trim_end_matches(',').to_string()
        })
        .filter(|s| !s.is_empty())
        .collect()
}

/// Files written beside the side (cont'd): writes the track names beside it.
pub fn write_track_names(path: &Path, titles: &[String]) -> Result<(), String> {
    std::fs::write(path, format!("{}\r\n", titles.join("\r\n"))).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_names_from_text() {
        let text = "\u{feff}01. First Song\t0:02.23\n- Second Song\n3) Third, Song\n\nJust A Title\n00 Intro\n";
        let names = parse_track_names(text);
        assert_eq!(names, vec!["First Song", "Second Song", "Third, Song", "Just A Title", "Intro"]);
        assert!(parse_track_names("").is_empty());
    }

    #[test]
    fn rx_round_trip() {
        let regions = vec![(0.5, 2.0), (2.5, 5.5), (1439.99, 1441.25)];
        let text = rx_marker_text(&regions);
        assert!(text.starts_with("Marker file version: 1\r\nTime format: Time\r\nRegion 1\t00:00:00,50000000\t"));
        let back = parse_rx_markers(&text).unwrap();
        for (a, b) in regions.iter().zip(back) {
            assert!((a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6);
        }
    }

    #[test]
    fn cue_like_vinylpipe() {
        let slices = vec![
            Slice { start: 0.5, end: 2.0, title: "Track 01".into() },
            Slice { start: 2.5, end: 5.5, title: "Track 02".into() },
        ];
        let (p, a) = split_name("The Testers - Glory Road");
        let cue = cue_text("a.flac", &p, &a, &slices);
        assert_eq!(
            cue,
            "\u{feff}PERFORMER \"The Testers\"\r\nTITLE \"Glory Road\"\r\nFILE \"a.flac\" WAVE\r\n  TRACK 01 AUDIO\r\n    TITLE \"Track 01\"\r\n    PERFORMER \"The Testers\"\r\n    INDEX 00 00:00:00\r\n    INDEX 01 00:00:37\r\n  TRACK 02 AUDIO\r\n    TITLE \"Track 02\"\r\n    PERFORMER \"The Testers\"\r\n    INDEX 00 00:02:00\r\n    INDEX 01 00:02:37\r\n"
        );
    }

    /// A hand-made RX marker list (pauses left out) and the CUE sheet built from it,
    /// as the person sent them: the CUE written here must be the same.
    #[test]
    fn person_markers_give_person_cue() {
        let markers = "Marker file version: 1\nTime format: Time\n\
            Region 1\t00:00:02,46093750\t00:15:27,69758333\t\n\
            Region 2\t00:15:46,07018750\t00:18:059,99997917\t\n\
            Region 3\t00:18:02,53266667\t00:21:02,74289583\t\n\
            Region 4\t00:21:04,77589583\t00:24:03,99520833\t\n\
            Region 5\t00:24:06,23877083\t00:26:39,07456250\t\n\
            Region 6\t00:26:41,40100000\t00:29:08,85947917\t\n\
            Region 7\t00:29:11,57654167\t00:31:48,59850000\t\n";
        let titles = [
            "Successful Christian Living (Sermon)",
            "Jesus Is Coming Soon",
            "Now I Have Everything",
            "Almost Home",
            "The King's Highway",
            "That Same Road",
            "When We March Thru",
        ];
        let slices: Vec<Slice> = parse_rx_markers(markers)
            .unwrap()
            .into_iter()
            .zip(titles)
            .map(|((start, end), t)| Slice { start, end, title: t.into() })
            .collect();
        let (p, a) = split_name("Gray's Pentecostal Church - Successful Christian Living");
        let cue = cue_text("Gray's Pentecostal Church - Successful Christian Living.flac", &p, &a, &slices);
        let expected = [
            ("Successful Christian Living (Sermon)", "00:00:00", "00:02:34"),
            ("Jesus Is Coming Soon", "15:27:52", "15:46:05"),
            ("Now I Have Everything", "17:59:74", "18:02:39"),
            ("Almost Home", "21:02:55", "21:04:58"),
            ("The King's Highway", "24:03:74", "24:06:17"),
            ("That Same Road", "26:39:05", "26:41:30"),
            ("When We March Thru", "29:08:64", "29:11:43"),
        ];
        let mut want = String::from(
            "\u{feff}PERFORMER \"Gray's Pentecostal Church\"\r\nTITLE \"Successful Christian Living\"\r\nFILE \"Gray's Pentecostal Church - Successful Christian Living.flac\" WAVE\r\n",
        );
        for (i, (t, i0, i1)) in expected.iter().enumerate() {
            want.push_str(&format!(
                "  TRACK {:02} AUDIO\r\n    TITLE \"{t}\"\r\n    PERFORMER \"Gray's Pentecostal Church\"\r\n    INDEX 00 {i0}\r\n    INDEX 01 {i1}\r\n",
                i + 1
            ));
        }
        assert_eq!(cue, want);
        // And the marker list written back reads as the same regions.
        let back = parse_rx_markers(&rx_marker_text(&slices.iter().map(|s| (s.start, s.end)).collect::<Vec<_>>())).unwrap();
        for (s, b) in slices.iter().zip(back) {
            assert!((s.start - b.0).abs() < 1e-7 && (s.end - b.1).abs() < 1e-7);
        }
    }

    #[test]
    fn rx_rounded_minute() {
        let r = parse_rx_markers(
            "Marker file version: 1\nTime format: Time\nRegion 1\t00:20:56,01435417\t00:24:059,99997917\t\n",
        )
        .unwrap();
        assert!((r[0].1 - (23.0 * 60.0 + 59.99997917)).abs() < 1e-6);
    }
}

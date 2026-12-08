//! "Check for updates": the Updates group of the inspector, the announcement in the
//! status bar and the background check (see `crate::update`). Nothing here blocks the
//! window: the check runs on its own thread and wakes the window when GitHub answered.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, Button, RichText, Ui, Vec2};

use super::SlicerApp;
use crate::ui::icons;
use crate::ui::theme::{color, metric, size, space};
use crate::ui::widgets::{self as w, Tone};
use crate::update::{self, Found, NoteLine, Prefs};

pub(super) type UpdateSlot = Arc<Mutex<Option<update::Checked>>>;

/// After a failed automatic check, the next try waits this long (no retry storm).
const RETRY_AFTER: Duration = Duration::from_secs(3600);

/// The state of the update check in the window.
pub(super) struct Updates {
    pub prefs: Prefs,
    /// The last answer (from this session or the cache of an earlier one).
    pub found: Option<Found>,
    pub job: Option<UpdateSlot>,
    /// The last check the person started by hand failed with this.
    pub error: Option<String>,
    /// The last check the person started finished (shows "newest version" or the news).
    pub manual_done: bool,
    /// No network at all (the `--screenshot` check).
    pub offline: bool,
    /// The automatic check does not try again before this moment.
    pub next_auto: Instant,
    /// Show and scroll to the Updates group once (status bar announcement clicked).
    pub scroll_to: bool,
}

impl Updates {
    pub fn new(offline: bool) -> Self {
        let (prefs, found) = if offline { (Prefs::default(), None) } else { (Prefs::load(), update::cached()) };
        Self { prefs, found, job: None, error: None, manual_done: false, offline, next_auto: Instant::now(), scroll_to: false }
    }

    /// The newer version to announce in the status bar (not one the person skipped).
    pub fn announced(&self) -> Option<&update::Release> {
        self.found.as_ref()?.newest().filter(|r| self.prefs.announces(r))
    }
}

impl SlicerApp {
    /// Starts a check on a background thread; `manual` when the person pressed the button.
    pub(super) fn start_update_check(&mut self, ctx: &egui::Context, manual: bool) {
        if self.updates.job.is_some() || self.updates.offline {
            return;
        }
        let slot: UpdateSlot = Arc::new(Mutex::new(None));
        let out = slot.clone();
        let etag = self.updates.prefs.etag.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let r = update::check(&etag, manual);
            *out.lock().unwrap() = Some(r);
            ctx.request_repaint();
        });
        if manual {
            self.updates.error = None;
            self.updates.manual_done = false;
        }
        self.updates.job = Some(slot);
    }

    /// Takes the answer of a finished check, and starts the daily automatic one.
    pub(super) fn poll_updates(&mut self, ctx: &egui::Context) {
        let done = self.updates.job.as_ref().and_then(|s| s.lock().unwrap().take());
        if let Some(c) = done {
            self.updates.job = None;
            match c.found {
                Ok(found) => {
                    let before = self.updates.announced().map(|r| r.version);
                    self.updates.found = Some(found);
                    self.updates.prefs.last_check = update::now_s();
                    if let Some(etag) = c.etag {
                        self.updates.prefs.etag = etag;
                    }
                    self.updates.prefs.save();
                    self.updates.manual_done = c.manual;
                    // A background check that found something new says so once in the
                    // status line too; the announcement in the status bar stays.
                    if !c.manual {
                        if let Some(r) = self.updates.announced().filter(|r| Some(r.version) != before) {
                            self.status = format!("Version {} of Vinyl Slicer is available – see Updates in the inspector.", r.version);
                        }
                    }
                }
                Err(e) => {
                    if c.manual {
                        self.updates.error = Some(e);
                    }
                    // A failed automatic check stays quiet and tries again later.
                    self.updates.next_auto = Instant::now() + RETRY_AFTER;
                }
            }
        }
        let u = &self.updates;
        if !u.offline && u.job.is_none() && Instant::now() >= u.next_auto && u.prefs.due(update::now_s()) {
            self.updates.next_auto = Instant::now() + RETRY_AFTER;
            self.start_update_check(ctx, false);
        }
    }

    /// The announcement on the right of the status bar: shown only when a newer version
    /// was found and not skipped. A click opens the Updates group.
    /// Returns true when it was clicked; then call `show_updates`.
    pub(super) fn update_badge(&self, ui: &mut Ui) -> bool {
        let Some(r) = self.updates.announced() else { return false };
        let text = RichText::new(icons::label(Tone::Update.icon(), &format!("Version {} available", r.version))).size(size::SMALL).color(Tone::Update.color());
        ui.add(Button::new(text).frame_when_inactive(false).min_size(Vec2::new(0.0, 22.0)))
            .on_hover_text("A newer version of Vinyl Slicer is published. Click to see what changed and to download it.")
            .clicked()
    }

    /// Opens the inspector at the Updates group.
    pub(super) fn show_updates(&mut self) {
        self.show_inspector = true;
        self.open_updates = true;
        self.updates.scroll_to = true;
    }

    /// The summary on the right of the Updates group header.
    pub(super) fn updates_summary(&self) -> RichText {
        if self.updates.job.is_some() {
            RichText::new("checking …")
        } else if let Some(r) = self.updates.found.as_ref().and_then(|f| f.newest()) {
            RichText::new(format!("{} available", r.version)).color(Tone::Update.color())
        } else {
            RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
        }
    }

    pub(super) fn updates_section(&mut self, ui: &mut Ui) {
        let busy = self.updates.job.is_some();
        w::property(ui, "This version", None, |ui| {
            ui.label(RichText::new(format!("v{}", env!("CARGO_PKG_VERSION"))).font(crate::ui::theme::mono()).color(color::TEXT_STRONG));
        });
        let r = ui
            .add_enabled_ui(!busy, |ui| w::button_wide(ui, icons::REDO, "Check for updates"))
            .inner
            .on_hover_text("Asks GitHub now whether a newer version is published. The window stays usable meanwhile.")
            .on_disabled_hover_text("A check is running.");
        if r.clicked() {
            let ctx = ui.ctx().clone();
            self.start_update_check(&ctx, true);
        }
        let mut auto = self.updates.prefs.auto;
        if ui
            .checkbox(&mut auto, "Check automatically (once a day)")
            .on_hover_text("Asks GitHub in the background at most once a day and shows a note in the status bar when a newer version is out. Only the program's version number is sent.")
            .changed()
        {
            self.updates.prefs.auto = auto;
            self.updates.prefs.save();
        }
        if busy {
            w::busy(ui, "Asking GitHub …");
        } else if let Some(e) = self.updates.error.clone() {
            w::note(ui, Tone::Error, &e);
        }
        let last = self.updates.prefs.last_check;
        if last > 0 {
            w::hint(ui, &format!("Last checked {}", fmt_local(last)));
        }

        let Some(found) = self.updates.found.clone() else {
            if !busy && self.updates.error.is_none() {
                w::hint(ui, "Not checked yet.");
            }
            return;
        };
        ui.add_space(space::XS);
        match found.newest() {
            None => {
                if self.updates.manual_done || last > 0 {
                    w::note(ui, Tone::Success, "You have the newest version.");
                }
                if let Some(this) = &found.this {
                    if !update::note_lines(&this.notes).is_empty() {
                        w::subheading(ui, &format!("What's new in v{}", this.version));
                        notes(ui, std::slice::from_ref(this));
                    }
                }
            }
            Some(newest) => {
                let newest = newest.clone();
                let more = found.newer.len() - 1;
                let text = if more > 0 {
                    format!("Version {} is available ({} newer versions since yours).", newest.version, found.newer.len())
                } else {
                    format!("Version {} is available.", newest.version)
                };
                w::note(ui, Tone::Update, &text);
                if w::button_wide(ui, icons::EXPORT, &format!("Download v{} …", newest.version))
                    .on_hover_text("Opens the release page in your browser. Download vinyl-slicer-windows.zip there, close this program and unpack the new vinyl-slicer.exe over the old one.")
                    .clicked()
                {
                    self.open_link(&newest.url);
                }
                let skipped = !self.updates.prefs.announces(&newest);
                ui.horizontal_wrapped(|ui| {
                    if skipped {
                        w::hint(ui, "Skipped: no note in the status bar for this version.");
                        if w::button(ui, icons::RESET, "Remind me again").clicked() {
                            self.updates.prefs.skip.clear();
                            self.updates.prefs.save();
                        }
                    } else if w::button(ui, icons::CLOSE, "Skip this version")
                        .on_hover_text("No note in the status bar for this version; a newer one is announced again.")
                        .clicked()
                    {
                        self.updates.prefs.skip = newest.version.to_string();
                        self.updates.prefs.save();
                    }
                });
                w::subheading(ui, "What changed");
                notes(ui, &found.newer);
            }
        }
        ui.add_space(space::XS);
        ui.horizontal_wrapped(|ui| {
            if w::button(ui, icons::FILE_TEXT, "All changes").on_hover_text("The complete change log on GitHub").clicked() {
                self.open_link(update::CHANGELOG_PAGE);
            }
            if w::button(ui, icons::LINK, "Releases").on_hover_text("Every published version on GitHub").clicked() {
                self.open_link(update::RELEASES_PAGE);
            }
        });
    }

    /// Opens a web address in the browser; a failure shows in the status bar.
    pub(super) fn open_link(&mut self, url: &str) {
        if let Err(e) = update::open_in_browser(url) {
            self.status = format!("Error: {e}");
        }
    }

    /// egui's own links (`hyperlink_to`) send their address to the window, which this
    /// build does not open by itself; they are opened here instead.
    pub(super) fn route_links(&mut self, ctx: &egui::Context) {
        let urls: Vec<String> = ctx.output_mut(|o| {
            let mut urls = Vec::new();
            o.commands.retain(|c| match c {
                egui::OutputCommand::OpenUrl(u) => {
                    urls.push(u.url.clone());
                    false
                }
                _ => true,
            });
            urls
        });
        for u in urls {
            self.open_link(&u);
        }
    }
}

/// A made-up answer for the review picture (`VINYL_SLICER_SHOT_STATE=update`): one
/// version newer than this one, with notes.
pub(super) fn demo_found() -> Found {
    let mut v = update::current();
    v.minor += 1;
    v.patch = 0;
    Found {
        newer: vec![update::Release {
            version: v,
            tag: format!("v{v}"),
            url: update::RELEASES_PAGE.into(),
            notes: "### Added\n- Example: a new feature of the next version\n- Example: another improvement\n\n### Fixed\n- Example: a corrected detail".into(),
            date: "2026-12-20".into(),
        }],
        this: None,
    }
}

/// The release notes of one or more versions, newest first, in a framed box.
fn notes(ui: &mut Ui, releases: &[update::Release]) {
    egui::Frame::new()
        .fill(color::FIELD)
        .stroke(egui::Stroke::new(1.0, color::DIVIDER))
        .corner_radius(egui::CornerRadius::same(metric::RADIUS))
        .inner_margin(egui::Margin::same(space::S as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // The inspector scrolls; the five newest versions are enough to read here.
            for (i, r) in releases.iter().take(5).enumerate() {
                if i > 0 {
                    ui.add_space(space::S);
                }
                let date = if r.date.is_empty() { String::new() } else { format!("  ·  {}", r.date) };
                ui.label(RichText::new(format!("v{}{date}", r.version)).strong().color(color::TEXT_STRONG));
                let lines = update::note_lines(&r.notes);
                if lines.is_empty() {
                    w::hint(ui, "No notes for this version.");
                }
                for l in lines {
                    match l {
                        NoteLine::Heading(h) => {
                            ui.add_space(2.0);
                            ui.label(RichText::new(h).size(size::SMALL).color(color::TEXT_SECONDARY));
                        }
                        NoteLine::Bullet(b) => {
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = space::XS;
                                ui.label(RichText::new("•").color(color::TEXT_SECONDARY));
                                ui.add(egui::Label::new(RichText::new(b).color(color::TEXT)).wrap());
                            });
                        }
                        NoteLine::Text(t) => {
                            ui.add(egui::Label::new(RichText::new(t).color(color::TEXT)).wrap());
                        }
                    }
                }
            }
            if releases.len() > 5 {
                w::hint(ui, &format!("… and {} older versions under All changes.", releases.len() - 5));
            }
        });
}

/// A Unix time as local "YYYY-MM-DD HH:MM".
fn fmt_local(secs: u64) -> String {
    chrono::DateTime::from_timestamp(secs as i64, 0)
        .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

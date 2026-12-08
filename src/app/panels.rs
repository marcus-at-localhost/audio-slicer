//! Toolbar, inspector, track table, status bar and the empty state of the
//! workstation layout. Built from the shared components in `crate::ui`.

use eframe::egui::{
    self, Align, Align2, Button, CornerRadius, DragValue, Id, Label, Layout, Rect, RichText, ScrollArea, Sense, Slider,
    Stroke, TextEdit, Ui, UiBuilder, Vec2,
};

use super::{ExportStatus, SlicerApp, fmt_time, is_lossy};
use crate::detect::Settings;
use crate::discogs;
use crate::export::Format;
use crate::ui::icons;
use crate::ui::theme::{self, color, metric, size, space};
use crate::ui::widgets::{self as w, Tone};

/// Display modes of the View menu (the blend value in between is kept).
#[derive(Clone, Copy, PartialEq)]
enum ViewMode {
    Waveform,
    Both,
    Spectrogram,
}

const SHORTCUTS: &str = "Waveform\n\
    • Drag a start flag (pointing right) or an end flag (pointing left) to move it\n\
    • Click: select the track and move the playhead\n\
    • Double-click inside a track: split it there\n\
    • Right-click a start flag: join the track with the one before\n\
    • Mouse wheel: zoom · Shift/side wheel or drag: scroll\n\n\
    Keys (when no text field is active)\n\
    • Space: play / pause · Home: to the music start\n\
    • M: split at the playhead · Delete: join the selected track with the one before\n\
    • Ctrl+Z: undo · Ctrl+Y or Ctrl+Shift+Z: redo\n\
    • Esc while dragging a flag: put it back · Up / Down: select the previous / next track\n\
    • Esc: clear the selection";

impl SlicerApp {
    // ------------------------------------------------------------------ toolbar

    pub(super) fn toolbar(&mut self, ui: &mut Ui) {
        // Narrow windows (the 960 px minimum, also when the UI zoom is enlarged) drop the
        // labels of the view controls before anything is clipped.
        let width = ui.available_width();
        let (compact, tight) = (width < 1040.0, width < 820.0);
        ui.horizontal_centered(|ui| {
            let open = if tight { w::icon_button(ui, icons::OPEN, "Open") } else { w::button(ui, icons::OPEN, "Open") };
            if open.on_hover_text("Open a vinyl side (WAV, FLAC, AIFF, MP3, Opus …)").clicked() {
                self.open_dialog();
            }
            let demo = if tight { w::icon_button(ui, icons::DEMO, "Demo side") } else { w::button(ui, icons::DEMO, "Demo") };
            if demo.on_hover_text("Artificial vinyl side with crackle, to try the program").clicked() {
                self.load_demo();
            }
            w::toolbar_divider(ui);

            let has = self.audio.is_some();
            ui.add_enabled_ui(has, |ui| {
                if w::icon_button(ui, icons::TO_START, "Jump to the start of the music (Home)").clicked() {
                    self.player.seek(self.side_start);
                }
                let playing = self.player.is_playing();
                let (icon, text) = if playing { (icons::PAUSE, "Pause") } else { (icons::PLAY, "Play") };
                // Fixed width: the controls to the right never move when the label changes.
                let r = ui
                    .add(Button::new(icons::label(icon, text)).min_size(Vec2::new(88.0, metric::CONTROL_H)))
                    .on_hover_text("Play or pause (Space)");
                if r.clicked() {
                    self.player.toggle();
                }
                // Fixed width as well; compact shows the position only (the length is in
                // the status bar).
                let (pos, w) = match (has, compact) {
                    (true, false) => (format!("{} / {}", fmt_time(self.player.position()), fmt_time(self.duration())), 176.0),
                    (true, true) => (fmt_time(self.player.position()), 96.0),
                    (false, false) => ("–:––.–– / –:––.––".into(), 176.0),
                    (false, true) => ("–:––.––".into(), 96.0),
                };
                ui.add_sized(Vec2::new(w, metric::CONTROL_H), Label::new(RichText::new(pos).font(theme::mono()).color(color::TEXT)))
                    .on_hover_text("Playhead / length of the side");
            });
            w::toolbar_divider(ui);
            ui.add_enabled_ui(has, |ui| {
                let mid = self.view_start + self.view_len / 2.0;
                if w::icon_button(ui, icons::ZOOM_OUT, "Zoom out (mouse wheel)").clicked() {
                    self.zoom_at(mid, 2.0);
                }
                if w::icon_button(ui, icons::ZOOM_IN, "Zoom in (mouse wheel)").clicked() {
                    self.zoom_at(mid, 0.5);
                }
                let fit = if compact { w::icon_button(ui, icons::FIT, "Fit: show the whole side") } else { w::button(ui, icons::FIT, "Fit") };
                if fit.on_hover_text("Show the whole side").clicked() {
                    self.show_range(0.0, self.duration());
                }
                self.view_menu(ui, compact);
            });

            // Undo / redo: every change to the cut list is a step (see history.rs).
            let can_undo = has && self.history.can_undo();
            let can_redo = has && self.history.can_redo();
            let undo_tip = self.history.undo_label().map_or_else(|| "Undo (Ctrl+Z)".to_string(), |l| format!("Undo (Ctrl+Z): {l}"));
            let redo_tip = self.history.redo_label().map_or_else(|| "Redo (Ctrl+Y)".to_string(), |l| format!("Redo (Ctrl+Y): {l}"));
            let r = ui
                .add_enabled_ui(can_undo, |ui| w::icon_button(ui, icons::UNDO, "Undo"))
                .inner
                .on_hover_text(undo_tip)
                .on_disabled_hover_text(if has { "Nothing to undo yet" } else { "Open a side first" });
            if r.clicked() {
                self.undo();
            }
            let r = ui
                .add_enabled_ui(can_redo, |ui| w::icon_button(ui, icons::REDO_STEP, "Redo"))
                .inner
                .on_hover_text(redo_tip)
                .on_disabled_hover_text("Nothing to redo");
            if r.clicked() {
                self.redo();
            }
            w::toolbar_divider(ui);

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let r = ui
                    .add_enabled_ui(has, |ui| w::primary(ui, icons::EXPORT, "Save & export"))
                    .inner
                    .on_hover_text("Cut lists and track files: opens the save options in the inspector")
                    .on_disabled_hover_text("Open a side first");
                if r.clicked() {
                    self.show_inspector = true;
                    self.open_save = true;
                    self.scroll_to_save = true;
                }
                let name = if self.show_inspector { "Hide the inspector" } else { "Show the inspector" };
                let r = ui.add(Button::selectable(self.show_inspector, RichText::new(icons::INSPECTOR).size(16.0)).min_size(Vec2::splat(metric::CONTROL_H)));
                if r.on_hover_text(name).clicked() {
                    self.show_inspector = !self.show_inspector;
                }
            });
        });
    }

    fn view_menu(&mut self, ui: &mut Ui, compact: bool) {
        let menu = egui::containers::menu::MenuButton::new(if compact { icons::VIEW.to_owned() } else { icons::label(icons::VIEW, "View") })
            .config(egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside));
        let (r, _) = menu.ui(ui, |ui| {
            ui.set_min_width(260.0);
            w::subheading(ui, "Display");
            let mut mode = if self.spectro_mix <= 0.0 {
                ViewMode::Waveform
            } else if self.spectro_mix >= 1.0 {
                ViewMode::Spectrogram
            } else {
                ViewMode::Both
            };
            let options = [
                (ViewMode::Waveform, icons::label(icons::WAVEFORM, "Wave")),
                (ViewMode::Both, icons::label(icons::LAYERS, "Both")),
                (ViewMode::Spectrogram, icons::label(icons::CHART, "Spectrum")),
            ];
            if w::segmented(ui, &mut mode, &options) {
                self.spectro_mix = match mode {
                    ViewMode::Waveform => 0.0,
                    ViewMode::Both => 0.5,
                    ViewMode::Spectrogram => 1.0,
                };
            }
            if mode == ViewMode::Both {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Wave").color(color::TEXT_SECONDARY));
                    ui.add(Slider::new(&mut self.spectro_mix, 0.05..=0.95).show_value(false))
                        .on_hover_text("Blend between the waveform and the spectrogram (as in iZotope RX)");
                    ui.label(RichText::new("Spectrum").color(color::TEXT_SECONDARY));
                });
            }
            ui.add_space(space::XS);
            w::subheading(ui, "Detection overlay");
            ui.checkbox(&mut self.show_level, "Level curve, threshold and pauses")
                .on_hover_text("The click-proof level curve the pauses are found with, the groove noise, the threshold and the detected pauses coloured by how sure they are.");
        });
        r.on_hover_text("Waveform, spectrogram and detection overlay");
    }

    // ------------------------------------------------------------------ status bar

    pub(super) fn status_bar(&mut self, ui: &mut Ui) {
        let busy = self.loading.is_some() || self.export_job.is_some() || self.discogs_job.is_some();
        let error = self.status.starts_with("Error") || self.status.contains(" is not a time");
        let info = self.audio.as_ref().map(|a| format!("{} · {} Hz · {} bit · {} ch · {}", a.name, a.rate, a.bits, a.channels, fmt_time(a.duration())));
        let mut badge = false;
        egui::Sides::new().height(28.0).truncate().show(
            ui,
            |ui| {
                if busy {
                    ui.add(egui::Spinner::new().size(14.0).color(color::ACCENT));
                }
                if let Some(e) = &self.player.error {
                    ui.add(Label::new(RichText::new(icons::label(icons::ERROR, &format!("Playback: {e}"))).color(color::ERROR).size(size::SMALL)).truncate());
                }
                let text = if error { RichText::new(icons::label(icons::ERROR, &self.status)).color(color::ERROR) } else { RichText::new(&self.status).color(color::TEXT_SECONDARY) };
                ui.add(Label::new(text.size(size::SMALL)).truncate());
            },
            |ui| {
                if let Some(info) = info {
                    ui.add(Label::new(RichText::new(info).size(size::SMALL).color(color::TEXT_SECONDARY)).truncate());
                }
                // A newer version, found by the check: left of the file facts.
                badge = self.update_badge(ui);
            },
        );
        if badge {
            self.show_updates();
        }
    }

    // ------------------------------------------------------------------ empty state

    pub(super) fn empty_state(&mut self, ui: &mut Ui) {
        let full = ui.available_rect_before_wrap();
        ui.painter().rect_filled(full, 0.0, color::CANVAS);
        let size = Vec2::new(440.0f32.min(full.width() - 32.0), 300.0f32.min(full.height()));
        let inner = Rect::from_center_size(full.center(), size);
        ui.scope_builder(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Center)), |ui| {
            if let Some((name, _)) = &self.loading {
                ui.add_space(space::XL);
                ui.add(egui::Spinner::new().size(32.0).color(color::ACCENT));
                ui.add_space(space::M);
                ui.label(RichText::new("Loading and analysing").font(theme::section()).color(color::TEXT_STRONG));
                ui.label(RichText::new(name).color(color::TEXT_SECONDARY));
                ui.add_space(space::S);
                w::hint(ui, "Decoding, the level curve and the spectrogram take a few seconds for a whole side.");
                return;
            }
            ui.label(RichText::new(icons::WAVEFORM).size(size::HERO_ICON).color(color::TEXT_SECONDARY));
            ui.add_space(space::S);
            ui.label(RichText::new("Drop a vinyl side here").font(theme::section()).color(color::TEXT_STRONG));
            w::hint(ui, "WAV, FLAC, AIFF, MP3, Opus and more. The pauses between the tracks are found automatically.");
            if let Some(e) = self.load_error.clone() {
                ui.add_space(space::S);
                w::note(ui, Tone::Error, &format!("Could not open the file: {e}"));
            }
            ui.add_space(space::L);
            if w::primary(ui, icons::OPEN, "Open side …").clicked() {
                self.open_dialog();
            }
            ui.add_space(space::XS);
            if w::button(ui, icons::DEMO, "Try the demo side").on_hover_text("Artificial vinyl side with crackle").clicked() {
                self.load_demo();
            }
        });
    }

    /// An outline over the whole window while files are dragged over it.
    pub(super) fn drop_overlay(&self, ctx: &egui::Context) {
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if !hovering {
            return;
        }
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("drop_overlay")));
        let rect = ctx.content_rect().shrink(6.0);
        painter.rect_filled(rect, CornerRadius::same(8), theme::alpha(color::CANVAS, 0.75));
        painter.rect_stroke(rect, CornerRadius::same(8), Stroke::new(2.0, color::ACCENT), egui::StrokeKind::Inside);
        painter.text(rect.center(), Align2::CENTER_CENTER, icons::label(icons::OPEN, "Drop to open the side"), theme::section(), color::TEXT_STRONG);
    }

    // ------------------------------------------------------------------ inspector

    pub(super) fn inspector(&mut self, ui: &mut Ui) {
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(ui.available_width() - space::S);
            ui.add_space(space::M);
            self.track_section(ui);
            ui.add_space(space::M);
            ui.separator();

            let summary = if self.audio.is_some() {
                let (_, unsure, _) = self.track_counts();
                let n = self.cuts.len() + 1;
                let t = if unsure > 0 { format!("{n} tracks · {unsure} to check") } else { format!("{n} tracks") };
                Some(RichText::new(t).color(if unsure > 0 { color::WARNING } else { color::TEXT_SECONDARY }))
            } else {
                None
            };
            w::section_header(ui, &mut self.open_detect, icons::SETTINGS, "Detection", summary);
            if self.open_detect {
                self.detection_section(ui);
                ui.add_space(space::M);
            }
            ui.separator();

            let summary = match (&self.discogs, self.discogs_job.is_some()) {
                (_, true) => Some(RichText::new("loading …")),
                (Some(d), _) => Some(RichText::new(&d.album)),
                (None, _) => Some(RichText::new("no release")),
            };
            w::section_header(ui, &mut self.open_discogs, icons::TAGS, "Titles & Discogs", summary);
            if self.open_discogs {
                self.discogs_section(ui);
                ui.add_space(space::M);
            }
            ui.separator();

            let summary = self.audio.as_ref().map(|a| RichText::new(self.format.ext(a.path.as_deref()).to_ascii_uppercase()));
            let r = w::section_header(ui, &mut self.open_save, icons::EXPORT, "Save & export", summary);
            if self.scroll_to_save {
                self.scroll_to_save = false;
                r.scroll_to_me(Some(Align::Min));
            }
            if self.open_save {
                self.save_section(ui);
                ui.add_space(space::M);
            }
            ui.separator();

            // The program itself: version and "Check for updates".
            let summary = Some(self.updates_summary());
            let r = w::section_header(ui, &mut self.open_updates, icons::INFO, "Updates", summary);
            if std::mem::take(&mut self.updates.scroll_to) {
                r.scroll_to_me(Some(Align::Min));
            }
            if self.open_updates {
                self.updates_section(ui);
            }
            ui.add_space(space::L);
        });
    }

    fn track_section(&mut self, ui: &mut Ui) {
        let slices = self.slices();
        let Some(i) = self.selected.filter(|i| *i < slices.len() && self.audio.is_some()) else {
            w::section_title(ui, icons::LIST, "Track");
            ui.add_space(space::XS);
            if self.audio.is_none() {
                w::hint(ui, "Open a side or try the demo. The selected track's title and boundaries appear here.");
            } else {
                w::hint(ui, "Select a track in the waveform or the track list to edit its title and boundaries.");
            }
            return;
        };
        let (s, e) = slices[i];
        ui.horizontal(|ui| {
            w::section_title(ui, icons::LIST, &format!("Track {:02}", i + 1));
            ui.label(RichText::new(format!("of {}", slices.len())).color(color::TEXT_SECONDARY));
        });
        let (tone, text, tip) = self.track_status(i, s);
        w::status(ui, tone, &format!("Start {text}")).on_hover_text(tip);
        ui.add_space(space::XS);

        let focus_title = std::mem::take(&mut self.focus_title_once);
        let mut title_edited = false;
        w::property(ui, "Title", None, |ui| {
            let r = ui.add(TextEdit::singleline(&mut self.titles[i]).id(Id::unique("inspector_title")).desired_width(f32::INFINITY));
            if focus_title {
                r.request_focus();
            }
            // The title is part of the cut list: one history step when editing ends.
            title_edited = r.lost_focus();
        });
        if title_edited {
            self.record(format!("Title of track {:02} changed", i + 1));
        }
        let tip = "Type m:ss.cc, h:mm:ss or seconds. Enter applies, Esc cancels.";
        let start = w::property(ui, "Start", Some(tip), |ui| {
            let (_, v) = w::committed_field(ui, Id::unique(("inspector_start", i)), &fmt_time(s), 104.0, true, true);
            v
        });
        let end = w::property(ui, "End", Some(tip), |ui| {
            let (_, v) = w::committed_field(ui, Id::unique(("inspector_end", i)), &fmt_time(e), 104.0, true, true);
            v
        });
        w::property(ui, "Length", None, |ui| {
            ui.label(RichText::new(fmt_time(e - s)).font(theme::mono()).color(color::TEXT));
        });
        if let Some(t) = start {
            self.type_start(i, &t);
        }
        if let Some(t) = end {
            self.type_end(i, &t);
        }

        ui.add_space(space::XS);
        ui.horizontal_wrapped(|ui| {
            if w::button(ui, icons::PLAY, "Play").on_hover_text("Play from the track start").clicked() {
                self.player.play_range(s, None);
            }
            if i > 0 && w::button(ui, icons::LISTEN, "Transition").on_hover_text("Listen from 4 s before to 4 s after the start").clicked() {
                self.player.play_range(s - 4.0, Some(s + 4.0));
            }
            if w::button(ui, icons::FIT, "Show").on_hover_text("Fit this track into the waveform view").clicked() {
                let pad = ((e - s) * 0.04).max(0.5);
                self.show_range(s - pad, e + pad);
            }
        });
        ui.horizontal_wrapped(|ui| {
            let ph = self.player.position();
            let can_split = ph > s + 0.2 && ph < e - 0.2;
            let r = ui
                .add_enabled_ui(can_split, |ui| w::button(ui, icons::SPLIT, "Split at playhead"))
                .inner
                .on_hover_text("Split this track at the playhead (M)")
                .on_disabled_hover_text("Put the playhead inside this track first, or double-click in the waveform.");
            if r.clicked() {
                self.add_cut(ph);
            }
            if i > 0 {
                let r = w::button(ui, icons::JOIN, "Join with previous")
                    .on_hover_text("Removes this start, so the track joins the one before (Delete, or right-click its start flag).");
                if r.clicked() {
                    self.join_with_previous(i);
                }
            }
        });
    }

    fn detection_section(&mut self, ui: &mut Ui) {
        w::hint(ui, "Pauses are found with a click-proof level curve – clicks and crackle in the pauses do not disturb it.");
        ui.add_space(space::XS);
        let slider_w = |ui: &mut Ui| ui.spacing_mut().slider_width = (ui.available_width() - 72.0).max(80.0);
        w::property(
            ui,
            "Track count",
            Some("If you know the track count (e.g. from Discogs), enter it here: exactly that many cuts are then placed at the clearest pauses. 0 = automatic."),
            |ui| {
                ui.add(DragValue::new(&mut self.settings.track_count).range(0..=60));
                ui.label(RichText::new(if self.settings.track_count == 0 { "automatic" } else { "fixed" }).color(color::TEXT_SECONDARY));
            },
        );
        w::property(
            ui,
            "Sensitivity",
            Some("Where the threshold sits between groove noise (0 %) and typical music level (100 %). Higher = finds dirty pauses too, but more wrong cuts in quiet passages."),
            |ui| {
                slider_w(ui);
                ui.add(Slider::new(&mut self.settings.sensitivity, 0.05..=0.75).custom_formatter(|v, _| format!("{:.0} %", v * 100.0)));
            },
        );
        w::property(ui, "Min. pause", Some("The shortest silence that counts as a pause between tracks."), |ui| {
            slider_w(ui);
            ui.add(Slider::new(&mut self.settings.min_gap, 0.25..=5.0).suffix(" s"));
        });
        w::property(ui, "Min. track", Some("The shortest length a track may have."), |ui| {
            slider_w(ui);
            ui.add(Slider::new(&mut self.settings.min_track, 5.0..=240.0).suffix(" s"));
        });
        w::property(ui, "Pre-roll", Some("How much pause is kept before the first sound of each track."), |ui| {
            slider_w(ui);
            ui.add(Slider::new(&mut self.settings.pre_roll, 0.0..=2.0).suffix(" s"));
        });
        w::property(ui, "Post-roll", Some("How much is kept after each track fades out, before the pause begins."), |ui| {
            slider_w(ui);
            ui.add(Slider::new(&mut self.settings.post_roll, 0.0..=4.0).suffix(" s"));
        });
        w::property(ui, "Pauses", Some("What happens to the pause between two tracks."), |ui| {
            ui.vertical(|ui| {
                ui.radio_value(&mut self.settings.gapless, false, "Leave out")
                    .on_hover_text("Like your RX regions: each track runs from its first sound (minus pre-roll) to its fade-out (plus post-roll). The pause between belongs to no track; in the CUE file it is INDEX 00.");
                ui.radio_value(&mut self.settings.gapless, true, "Gapless")
                    .on_hover_text("The pause stays on the track before; the tracks follow each other without a hole.");
            });
        });
        if self.settings_pending {
            w::note(ui, Tone::Warning, "Settings changed – Detect again replaces the cuts; Undo (Ctrl+Z) brings your hand edits back.");
        }
        ui.horizontal_wrapped(|ui| {
            let r = ui
                .add_enabled_ui(self.audio.is_some(), |ui| w::button(ui, icons::REDO, "Detect again"))
                .inner
                .on_hover_text("Find the pauses again with these settings. Undo (Ctrl+Z) brings the cuts before it back.")
                .on_disabled_hover_text("Open a side first");
            if r.clicked() {
                self.redetect("Detected again");
            }
            if w::button(ui, icons::RESET, "Defaults").on_hover_text("Reset the settings above (the track count stays)").clicked() {
                let count = self.settings.track_count;
                self.settings = Settings { track_count: count, ..Settings::default() };
            }
        });
        if !self.detect_note.is_empty() {
            w::note(ui, Tone::Warning, &self.detect_note.clone());
        }
        if let Some(an) = &self.analysis {
            let (floor, music, threshold) = (an.floor_db, an.music_db, self.threshold_db);
            ui.add_space(space::XS);
            w::subheading(ui, "Result");
            let (sure, unsure, manual) = self.track_counts();
            ui.horizontal_wrapped(|ui| {
                w::status(ui, Tone::Success, &format!("{sure} sure")).on_hover_text("Tracks whose start was found after a clear pause (or the lead-in)");
                w::status(ui, if unsure > 0 { Tone::Warning } else { Tone::Neutral }, &format!("{unsure} to check"))
                    .on_hover_text("Tracks whose start pause is unclear: listen to the transition");
                if manual > 0 {
                    w::status(ui, Tone::Manual, &format!("{manual} by hand"));
                }
            });
            w::hint(ui, &format!("Groove noise {floor:.0} dB · Music {music:.0} dB · Threshold {threshold:.0} dB"));
        }
    }

    // ------------------------------------------------------------------ Discogs

    fn discogs_section(&mut self, ui: &mut Ui) {
        w::hint(ui, "Track titles and tags from a Discogs release.");
        ui.add_space(space::XS);
        let busy = self.discogs_job.is_some();
        let mut load = false;
        w::property(ui, "Release", Some("The release number (e.g. 25004809) or its web address"), |ui| {
            let r = ui.add(
                TextEdit::singleline(&mut self.discogs_ref)
                    .hint_text("number or web address")
                    .desired_width((ui.available_width() - 76.0).max(60.0)),
            );
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let clicked = ui.add_enabled(!busy, Button::new("Load").min_size(Vec2::new(64.0, metric::CONTROL_H))).clicked();
            load = (clicked || enter) && !busy;
        });
        if load {
            self.start_discogs();
        }
        if busy {
            w::busy(ui, "Loading the release …");
        }
        self.token_ui(ui);
        if !self.discogs_error.is_empty() {
            w::note(ui, Tone::Error, &self.discogs_error.clone());
        }

        let mut side_changed = false;
        let mut clear = false;
        let found = self.titles.len();
        let mut set_count = None;
        if let Some(d) = &mut self.discogs {
            ui.add_space(space::XS);
            ui.add(Label::new(RichText::new(&d.summary).color(color::TEXT_STRONG)).wrap());
            if d.sides.len() > 1 || d.sides.first().is_some_and(|s| !s.0.is_empty()) {
                w::property(ui, "Side in file", Some("Which side of the release this file holds"), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = space::XS;
                        for (k, v) in &d.sides {
                            let name = if k.is_empty() { "–".to_string() } else { k.clone() };
                            if ui.add(Button::selectable(d.side == *k, format!("{name} ({})", v.len()))).clicked() && d.side != *k {
                                d.side = k.clone();
                                side_changed = true;
                            }
                        }
                        if d.sides.len() > 1 && ui.add(Button::selectable(d.side == discogs::ALL_SIDES, "all")).clicked() && d.side != discogs::ALL_SIDES {
                            d.side = discogs::ALL_SIDES.into();
                            side_changed = true;
                        }
                    });
                });
            }
            if w::button(ui, icons::CLOSE, "Remove release").on_hover_text("Forget the release; the titles stay as they are").clicked() {
                clear = true;
            }
        }
        if side_changed {
            self.apply_discogs_titles();
            self.record("Discogs side changed");
        }
        if clear {
            self.discogs = None;
            self.renumber_placeholders();
            self.record("Discogs release removed");
        }
        if let Some(n) = self.discogs_side_count() {
            if n != found {
                w::note(ui, Tone::Warning, &format!("Discogs lists {n} tracks, {found} were found."));
                if w::button(ui, icons::DETECT, &format!("Look for {n} tracks"))
                    .on_hover_text("Sets the track count to the Discogs tracklist and detects again: exactly that many cuts are placed at the clearest pauses.")
                    .clicked()
                {
                    set_count = Some(n);
                }
            }
            ui.checkbox(&mut self.discogs_tag, "Tag the track files and name them from Discogs");
            ui.checkbox(&mut self.album_folder, "Album folder: Artist \\ Artist - Year - Album");
            egui::CollapsingHeader::new("Your tags (not on Discogs)").default_open(false).show(ui, |ui| {
                w::property(ui, "Encoded by", None, |ui| {
                    ui.add(TextEdit::singleline(&mut self.tag_opts.encoded_by).desired_width(f32::INFINITY));
                });
                w::property(ui, "Rating", None, |ui| {
                    ui.add(TextEdit::singleline(&mut self.tag_opts.rating).desired_width(48.0));
                });
            });
        }
        if let Some(n) = set_count {
            self.settings.track_count = n as u32;
            self.redetect(&format!("Detected again for {n} tracks"));
        }
    }

    /// The Discogs API token: saved in the Windows user environment (DISCOGS_TOKEN), the
    /// same place vinylpipe reads it from. It is shown masked only.
    fn token_ui(&mut self, ui: &mut Ui) {
        match self.token.clone() {
            Some(tok) => {
                let mut remove = false;
                w::property(ui, "API token", Some("Read from the DISCOGS_TOKEN environment variable"), |ui| {
                    ui.label(RichText::new(icons::label(icons::KEY, &discogs::mask(&tok))).font(theme::mono()).color(color::SUCCESS));
                    if self.token_in_user_env {
                        remove = w::button(ui, icons::DELETE, "Remove")
                            .on_hover_text(format!("Deletes {} from your Windows user environment.", discogs::TOKEN_ENV))
                            .clicked();
                    }
                });
                if !self.token_in_user_env {
                    w::hint(ui, "The token is set outside this program.");
                }
                if remove {
                    self.token_msg = match discogs::remove_token() {
                        Ok(()) => "Token removed.".into(),
                        Err(e) => e,
                    };
                    self.refresh_token();
                }
            }
            None => {
                let mut save = false;
                w::property(ui, "API token", Some("Saved as DISCOGS_TOKEN in your Windows user environment, never in a project file"), |ui| {
                    let r = ui.add(
                        TextEdit::singleline(&mut self.token_input)
                            .password(true)
                            .hint_text("paste token")
                            .desired_width((ui.available_width() - 76.0).max(60.0)),
                    );
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let has = !self.token_input.trim().is_empty();
                    let clicked = ui.add_enabled(has, Button::new("Save").min_size(Vec2::new(64.0, metric::CONTROL_H))).clicked();
                    save = (clicked || enter) && has;
                });
                if save {
                    self.token_msg = match discogs::save_token(&self.token_input) {
                        Ok(()) => {
                            self.token_input.clear();
                            "Token saved in your Windows user environment.".into()
                        }
                        Err(e) => e,
                    };
                    self.refresh_token();
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Without a token Discogs answers more slowly.").size(size::SMALL).color(color::TEXT_SECONDARY));
                    ui.hyperlink_to(RichText::new("Get a token").size(size::SMALL), "https://www.discogs.com/settings/developers");
                });
            }
        }
        if !self.token_msg.is_empty() {
            w::hint(ui, &self.token_msg.clone());
        }
    }

    // ------------------------------------------------------------------ save & export

    fn save_section(&mut self, ui: &mut Ui) {
        let has_audio = self.audio.is_some();
        let src = self.audio.as_ref().and_then(|a| a.path.clone());
        let has_file = src.is_some();

        // Cut list: describes the cuts, the audio stays untouched.
        w::subheading(ui, "Cut list");
        w::hint(ui, "Saved next to the audio file. The audio itself stays untouched.");
        let mut album_edited = false;
        w::property(ui, "Artist - Album", Some("Written into the cut list as performer and album title."), |ui| {
            album_edited = ui.add(TextEdit::singleline(&mut self.album).desired_width(f32::INFINITY)).lost_focus();
        });
        if album_edited {
            self.record("Artist - Album changed");
        }
        ui.checkbox(&mut self.sidecar.cue, "CUE file (.cue)");
        ui.checkbox(&mut self.sidecar.llc, "LosslessCut project (-proj.llc)");
        ui.checkbox(&mut self.sidecar.markers, "RX marker list (.txt)")
            .on_hover_text("Same format as the marker export of iZotope RX – the vinylpipe step 'side' keeps working as before.");
        let any = self.sidecar.cue || self.sidecar.llc || self.sidecar.markers;
        let why = if !has_audio {
            "Open a side first."
        } else if !has_file {
            "The demo side has no file to save next to."
        } else {
            "Tick at least one cut list."
        };
        let r = ui
            .add_enabled_ui(has_file && any, |ui| w::button_wide(ui, icons::SAVE, "Save cut list"))
            .inner
            .on_hover_text("Writes the ticked cut lists and the track names next to the audio file (asks before replacing files)")
            .on_disabled_hover_text(why);
        if r.clicked() {
            self.save_cut_list();
        }
        if has_audio && !has_file {
            w::hint(ui, "The demo side has no file to save next to.");
        }
        match &self.cutlist_result {
            Some(Ok(m)) => {
                w::note(ui, Tone::Success, &m.clone());
            }
            Some(Err(e)) => {
                w::note(ui, Tone::Error, &format!("Cut list not saved: {e}"));
            }
            None => {}
        }

        ui.add_space(space::M);
        // Track files: one audio file per track.
        w::subheading(ui, "Track files");
        let src_ext = src.as_deref().and_then(|p| p.extension()).map(|e| e.to_string_lossy().to_ascii_uppercase());
        let orig = match &src_ext {
            Some(e) => format!("Original ({e})"),
            None => "Original".into(),
        };
        w::property(ui, "Format", Some("Original cuts the source file without re-encoding, like LosslessCut: same format, same quality, no conversion."), |ui| {
            w::segmented(ui, &mut self.format, &[(Format::Flac, "FLAC".into()), (Format::Wav, "WAV".into()), (Format::Copy, orig.clone())]);
        });
        match self.format {
            Format::Copy => {
                w::hint(ui, "No re-encoding: no quality loss and no fades. Cuts snap to the format's frame grid (a few milliseconds for MP3, AAC and Opus).");
                if self.ffmpeg.is_none() {
                    w::note(ui, Tone::Error, "Needs ffmpeg, which was not found.");
                    if w::button(ui, icons::FOLDER, "Choose ffmpeg.exe …").clicked() {
                        if let Some(p) = rfd::FileDialog::new().add_filter("ffmpeg", &["exe"]).pick_file() {
                            crate::ffmpeg::remember(&p);
                            self.ffmpeg = crate::ffmpeg::find();
                        }
                    }
                }
                if has_audio && !has_file {
                    w::note(ui, Tone::Warning, "The demo side has no file to cut.");
                }
            }
            _ => {
                if let Some(a) = &self.audio {
                    let bits = a.export_bits();
                    w::hint(ui, &format!("{bits} bit, like the source."));
                }
                if is_lossy(src.as_deref()) {
                    w::note(ui, Tone::Warning, "The source is lossy: FLAC/WAV keep its sound exactly but make much bigger files. \"Original\" cuts it without re-encoding.");
                }
                ui.checkbox(&mut self.fades, "Mini fade at the cuts (10 ms)").on_hover_text("Prevents audible clicks right at the cut.");
            }
        }
        w::property(ui, "Target folder", None, |ui| {
            if w::button(ui, icons::FOLDER, "Change …").clicked() {
                if let Some(d) = rfd::FileDialog::new().set_title("Target folder for the tracks").pick_folder() {
                    self.out_dir = Some(d);
                }
            }
        });
        let folder = self.out_dir.as_ref().map(|d| d.display().to_string()).unwrap_or_else(|| "Chosen when exporting".into());
        ui.add(Label::new(RichText::new(icons::label(icons::FOLDER_OUT, &folder)).size(size::SMALL).color(color::TEXT_SECONDARY)).truncate())
            .on_hover_text(folder.clone());

        ui.add_space(space::XS);
        let busy = self.export_job.is_some();
        let n = self.cuts.len() + 1;
        let ext = self.format.ext(src.as_deref()).to_ascii_uppercase();
        let can = has_audio && !busy && (self.format != Format::Copy || (self.ffmpeg.is_some() && has_file));
        let why = if !has_audio {
            "Open a side first."
        } else if busy {
            "An export is running."
        } else if self.ffmpeg.is_none() {
            "Original needs ffmpeg."
        } else {
            "The demo side has no file to cut."
        };
        let label = if has_audio { format!("Export {n} tracks as {ext}") } else { "Export tracks".into() };
        let r = ui
            .add_enabled_ui(can, |ui| w::primary_wide(ui, icons::EXPORT, &label))
            .inner
            .on_hover_text("Writes one audio file per track into the target folder (asks before replacing files)")
            .on_disabled_hover_text(why);
        if r.clicked() {
            self.start_export();
        }
        if let Some(job) = &self.export_job {
            let (done, total) = {
                let j: std::sync::MutexGuard<'_, ExportStatus> = job.lock().unwrap();
                (j.done, j.total)
            };
            ui.add(
                egui::ProgressBar::new(done as f32 / total.max(1) as f32)
                    .desired_height(20.0)
                    .fill(color::ACCENT)
                    .text(RichText::new(format!("Exporting {done} of {total}")).color(color::TEXT_STRONG)),
            );
        }
        match &self.export_result {
            Some(Ok(m)) => {
                w::note(ui, Tone::Success, &m.clone());
            }
            Some(Err(e)) => {
                w::note(ui, Tone::Error, &e.clone());
            }
            None => {}
        }
    }

    // ------------------------------------------------------------------ track table

    pub(super) fn track_table(&mut self, ui: &mut Ui) {
        let has_file = self.audio.as_ref().is_some_and(|a| a.path.is_some());
        let n = self.cuts.len() + 1;
        let (_, unsure, _) = self.track_counts();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Tracks").font(theme::section()).color(color::TEXT_STRONG));
            ui.label(RichText::new(format!("{n}")).color(color::TEXT_SECONDARY));
            if unsure > 0 {
                w::status(ui, Tone::Warning, &format!("{unsure} to check"));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(Button::new(icons::label(icons::INFO, "Shortcuts")).frame_when_inactive(false).min_size(Vec2::new(0.0, metric::CONTROL_H)))
                    .on_hover_text(SHORTCUTS);
                let r = ui
                    .add_enabled_ui(has_file, |ui| w::button(ui, icons::FILE_TEXT, "Names from file"))
                    .inner
                    .on_hover_text("Read track names from the text file beside the side (one line per track, e.g. copied from Discogs)")
                    .on_disabled_hover_text("Only for a side opened from a file");
                if r.clicked() {
                    self.load_names_from_side();
                }
            });
        });
        ui.add_space(space::XS);

        let width = ui.available_width();
        let cols = Columns::new(width);
        // Header.
        let (head, _) = ui.allocate_exact_size(Vec2::new(width, metric::HEADER_ROW_H), Sense::hover());
        let p = ui.painter();
        let headers = [
            (cols.num, "#", Align::Max),
            (cols.title, "Title", Align::Min),
            (cols.start, "Start", Align::Min),
            (cols.end, "End", Align::Min),
            (cols.length, "Length", Align::Min),
            (cols.status, "Start found", Align::Min),
        ];
        for ((a, b), text, align) in headers {
            if b - a < if text == "Start found" { 60.0 } else { 1.0 } {
                continue;
            }
            let (x, anchor) = if align == Align::Max { (head.left() + b - 6.0, Align2::RIGHT_CENTER) } else { (head.left() + a + 5.0, Align2::LEFT_CENTER) };
            p.text(egui::pos2(x, head.center().y), anchor, text, theme::small(), color::TEXT_SECONDARY);
        }
        p.line_segment([head.left_bottom(), head.right_bottom()], Stroke::new(1.0, color::DIVIDER));

        let slices = self.slices();
        let mut select: Option<usize> = None;
        let mut focus: Option<(f64, f64)> = None;
        let mut play: Option<(f64, Option<f64>)> = None;
        let mut join: Option<usize> = None;
        let mut typed_start: Option<(usize, String)> = None;
        let mut typed_end: Option<(usize, String)> = None;
        let mut title_edited: Option<usize> = None;
        let mut zoom: Option<(f64, f64)> = None;
        let scroll_to = self.scroll_table_to.take();
        let statuses: Vec<_> = slices.iter().enumerate().map(|(i, (s, _))| self.track_status(i, *s)).collect();

        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let width = ui.available_width();
            let cols = Columns::new(width);
            for (i, (s, e)) in slices.iter().copied().enumerate() {
                let (row, resp) = ui.allocate_exact_size(Vec2::new(width, metric::ROW_H), Sense::click());
                let selected = self.selected == Some(i);
                let hovered = ui.rect_contains_pointer(row);
                if scroll_to == Some(i) {
                    resp.scroll_to_me(None);
                }
                let p = ui.painter().clone();
                if selected {
                    p.rect_filled(row, CornerRadius::ZERO, color::SELECTED);
                    p.rect_filled(Rect::from_min_size(row.min, Vec2::new(3.0, row.height())), CornerRadius::ZERO, color::ACCENT);
                } else if hovered {
                    p.rect_filled(row, CornerRadius::ZERO, theme::alpha(color::RAISED, 0.6));
                }
                p.line_segment([row.left_bottom(), row.right_bottom()], Stroke::new(1.0, color::DIVIDER));
                if resp.clicked() {
                    select = Some(i);
                }
                if resp.double_clicked() {
                    zoom = Some((s, e));
                }
                let cell = |r: (f32, f32)| Rect::from_x_y_ranges(row.left() + r.0..=row.left() + r.1, row.top() + 2.0..=row.bottom() - 2.0);
                let num_col = if selected { color::TEXT_STRONG } else { color::TEXT_SECONDARY };
                let num_rect = cell(cols.num);
                p.text(egui::pos2(num_rect.right() - 6.0, row.center().y), Align2::RIGHT_CENTER, format!("{:02}", i + 1), theme::mono(), num_col);

                let framed = selected || hovered;
                let mut child = ui.new_child(UiBuilder::new().id_salt(("row", i)).max_rect(cell(cols.title)).layout(Layout::left_to_right(Align::Center)));
                let mut edit = TextEdit::singleline(&mut self.titles[i]).id(Id::unique(("title", i))).desired_width(f32::INFINITY).align(egui::Align2::LEFT_CENTER);
                if !framed {
                    edit = edit.frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(5, 4)));
                }
                let r = child.add_sized(child.available_size(), edit);
                if r.gained_focus() {
                    select = Some(i);
                }
                // A title typed here becomes one history step when the field is left.
                if r.lost_focus() {
                    title_edited = Some(i);
                }

                for (col, is_end) in [(cols.start, false), (cols.end, true)] {
                    let mut child = ui.new_child(UiBuilder::new().id_salt(("time", i, is_end)).max_rect(cell(col)).layout(Layout::left_to_right(Align::Center)));
                    let t = if is_end { e } else { s };
                    let id = Id::unique(("table_time", i, is_end));
                    let (r, v) = w::committed_field(&mut child, id, &fmt_time(t), col.1 - col.0, true, framed);
                    let r = r.on_hover_text(if is_end { "End: type m:ss.cc, Enter applies, Esc cancels" } else { "Start: type m:ss.cc, Enter applies, Esc cancels" });
                    if r.gained_focus() {
                        select = Some(i);
                    }
                    if let Some(v) = v {
                        if is_end {
                            typed_end = Some((i, v));
                        } else {
                            typed_start = Some((i, v));
                        }
                    }
                }
                if cols.length.1 > cols.length.0 {
                    let r = cell(cols.length);
                    p.text(egui::pos2(r.left() + 5.0, row.center().y), Align2::LEFT_CENTER, fmt_time(e - s), theme::mono(), color::TEXT_SECONDARY);
                }

                let (tone, text, tip) = &statuses[i];
                let mut child = ui.new_child(UiBuilder::new().id_salt(("status", i)).max_rect(cell(cols.status)).layout(Layout::left_to_right(Align::Center)));
                child.add_space(5.0);
                // In a narrow status column the text loses its bracketed detail (the
                // percentage); the tooltip and the inspector keep all of it.
                let shown = if cols.status_icon_only {
                    String::new()
                } else if cols.status.1 - cols.status.0 < 160.0 {
                    text.split(" (").next().unwrap_or(text).to_owned()
                } else {
                    text.clone()
                };
                let r = child
                    .add(Label::new(RichText::new(icons::label(tone.icon(), &shown)).color(tone.color())).truncate().sense(Sense::click()))
                    .on_hover_text(format!("{tip}\nClick: show the transition in the waveform."));
                if r.clicked() {
                    select = Some(i);
                    focus = Some((s - 6.0, s + 6.0));
                }

                let mut child = ui.new_child(UiBuilder::new().id_salt(("actions", i)).max_rect(cell(cols.actions)).layout(Layout::left_to_right(Align::Center)));
                child.spacing_mut().item_spacing.x = 2.0;
                if w::row_icon_button(&mut child, icons::PLAY, "Play from the track start").clicked() {
                    play = Some((s, None));
                }
                if i > 0 {
                    if w::row_icon_button(&mut child, icons::LISTEN, "Listen to the transition (4 s before to 4 s after the start)").clicked() {
                        play = Some((s - 4.0, Some(s + 4.0)));
                    }
                    if w::row_icon_button(&mut child, icons::JOIN, "Join with the previous track").clicked() {
                        join = Some(i);
                    }
                }
            }
        });

        if let Some((a, b)) = play {
            self.player.play_range(a, b);
        }
        if let Some((i, t)) = typed_start {
            self.type_start(i, &t);
        }
        if let Some((i, t)) = typed_end {
            self.type_end(i, &t);
        }
        if let Some(i) = title_edited {
            self.record(format!("Title of track {:02} changed", i + 1));
        }
        if let Some(i) = select {
            self.select_track(Some(i), true);
        }
        if let Some(i) = join {
            self.join_with_previous(i);
        }
        if let Some((a, b)) = focus {
            self.show_range(a, b);
        }
        if let Some((a, b)) = zoom {
            let pad = ((b - a) * 0.04).max(0.5);
            self.show_range(a - pad, b + pad);
        }
    }
}

/// Column ranges (x from, x to) of the track table for a given width. The length
/// column is dropped first when the table gets narrow; the title takes the rest.
struct Columns {
    num: (f32, f32),
    title: (f32, f32),
    start: (f32, f32),
    end: (f32, f32),
    length: (f32, f32),
    status: (f32, f32),
    actions: (f32, f32),
    /// The status column is too narrow for text: only the symbol is shown.
    status_icon_only: bool,
}

impl Columns {
    fn new(width: f32) -> Self {
        let gap = space::S;
        let narrow = width < 780.0;
        let num = 36.0;
        let time = 100.0;
        let length = if narrow { 0.0 } else { 84.0 };
        let actions = 96.0;
        let gaps = if narrow { 5.0 } else { 6.0 };
        let min_title = 90.0;
        let fixed = |status: f32| num + 2.0 * time + length + status + actions + gap * gaps;
        // The title keeps at least `min_title` (it is edited here). Only when the table is
        // too narrow for that, the status column gives way: first its text, then down to
        // the symbol alone, so the last column is never clipped.
        let full_status = if narrow { 156.0 } else { 184.0 };
        let icon_only = 28.0;
        let squeeze = ((fixed(full_status) + min_title) - width).max(0.0).min((full_status - icon_only).max(0.0));
        let status = full_status - squeeze;
        let status_icon_only = status < 60.0;
        let title = (width - fixed(status)).max(60.0);
        let mut x = 0.0;
        let mut take = |w: f32| {
            let r = (x, x + w);
            if w > 0.0 {
                x += w + gap;
            }
            r
        };
        let num = take(num);
        let title = take(title);
        let start = take(time);
        let end = take(time);
        let length = take(length);
        let status = take(status);
        let actions = take(actions);
        Self { num, title, start, end, length, status, actions, status_icon_only }
    }
}

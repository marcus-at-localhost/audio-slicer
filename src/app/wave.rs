//! The waveform workspace: overview, time ruler, boundary flags, the waveform /
//! spectrogram lane with the optional detection overlay, and the track labels.
//! Track starts are pennants pointing right, ends pennants pointing left, so they
//! differ by shape and direction as well as colour.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
};

use super::{Drag, Handle, PEAK_BLOCK, SPEC_HOP_S, SlicerApp, Spectro, fmt_time, fmt_time_short};
use crate::detect::HOP_S;
use crate::ui::theme::{self, alpha, color};
use crate::ui::widgets::Tone;

const OVERVIEW_H: f32 = 34.0;
const RULER_H: f32 = 18.0;
const FLAG_STRIP_H: f32 = 22.0;
const LABEL_STRIP_H: f32 = 26.0;
/// Grab width of a flag, independent of its drawn size.
const FLAG_W: f32 = 62.0;
/// Grab distance around a boundary line.
const LINE_GRAB: f32 = 6.0;

impl SlicerApp {
    pub(super) fn wave_area(&mut self, ui: &mut Ui) {
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let painter = ui.painter_at(full);
        painter.rect_filled(full, 0.0, color::CANVAS);

        let inner = full.shrink2(Vec2::new(12.0, 10.0));
        let overview = Rect::from_min_size(inner.min, Vec2::new(inner.width(), OVERVIEW_H));
        let ruler = Rect::from_min_size(Pos2::new(inner.left(), overview.bottom() + 8.0), Vec2::new(inner.width(), RULER_H));
        let flags = Rect::from_min_size(Pos2::new(inner.left(), ruler.bottom()), Vec2::new(inner.width(), FLAG_STRIP_H));
        let labels = Rect::from_min_max(Pos2::new(inner.left(), (inner.bottom() - LABEL_STRIP_H).max(flags.bottom() + 40.0)), inner.max);
        let lane = Rect::from_min_max(Pos2::new(inner.left(), flags.bottom()), Pos2::new(inner.right(), labels.top()));

        let dur = self.duration();
        self.overview_ui(ui, overview, dur);
        self.clamp_view();
        let (t0, t1) = (self.view_start, self.view_start + self.view_len);
        let x_of = |t: f64| lane.left() + ((t - t0) / (t1 - t0)) as f32 * lane.width();
        let t_of = |x: f32| t0 + ((x - lane.left()) / lane.width()) as f64 * (t1 - t0);

        // Ruler and faint grid.
        let px_per_s = lane.width() as f64 / (t1 - t0);
        let step = [0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0]
            .into_iter()
            .find(|s| s * px_per_s >= 90.0)
            .unwrap_or(1200.0);
        painter.rect_filled(lane, CornerRadius::same(4), color::LANE);
        let mut t = (t0 / step).ceil() * step;
        while t <= t1 {
            let x = x_of(t);
            painter.line_segment([Pos2::new(x, ruler.bottom() - 5.0), Pos2::new(x, ruler.bottom())], Stroke::new(1.0, color::BORDER_HOVER));
            painter.text(Pos2::new(x + 4.0, ruler.center().y - 2.0), Align2::LEFT_CENTER, fmt_time_short(t, step), theme::mono_small(), color::TEXT_SECONDARY);
            painter.line_segment([Pos2::new(x, lane.top()), Pos2::new(x, lane.bottom())], Stroke::new(1.0, alpha(color::TEXT, 0.035)));
            t += step;
        }

        let slices = self.slices();
        // The selected track is tinted; pauses and the parts outside the music are shaded.
        if let Some((s, e)) = self.selected.and_then(|i| slices.get(i)).copied() {
            let (a, b) = (x_of(s).max(lane.left()), x_of(e).min(lane.right()));
            if b > a {
                painter.rect_filled(Rect::from_x_y_ranges(a..=b, lane.y_range()), 0.0, alpha(color::ACCENT, 0.07));
                painter.rect_filled(Rect::from_x_y_ranges(a..=b, labels.y_range()), CornerRadius::same(3), alpha(color::ACCENT, 0.10));
            }
        }
        let mut outside = vec![(0.0, self.side_start), (self.side_end, dur)];
        outside.extend(slices.windows(2).map(|w| (w[0].1, w[1].0)));
        for (a, b) in outside {
            let (xa, xb) = (x_of(a).max(lane.left()), x_of(b).min(lane.right()));
            if xb > xa {
                painter.rect_filled(Rect::from_x_y_ranges(xa..=xb, lane.y_range()), 0.0, alpha(Color32::BLACK, 0.38));
            }
        }
        if self.show_level {
            // Detected pauses (from where the pause begins to the cut), by how sure they are.
            for (k, c) in self.cuts.iter().enumerate() {
                if c.manual {
                    continue;
                }
                let (xa, xb) = (x_of(c.gap_start).max(lane.left()), x_of(c.pos).min(lane.right()));
                if xb > xa {
                    let tone = self.track_status(k + 1, c.pos).0;
                    painter.rect_filled(Rect::from_x_y_ranges(xa..=xb, lane.y_range()), 0.0, alpha(tone.color(), 0.16));
                }
            }
        }

        // Waveform, spectrogram (blended by the View menu) and the detection overlay.
        if self.spectro_mix > 0.0 {
            self.draw_spectro(ui, lane, t0, t1);
        }
        if self.spectro_mix < 1.0 {
            self.draw_wave(&painter, lane, t0, t1, 1.0 - self.spectro_mix);
        }
        if self.show_level {
            self.draw_level(&painter, lane, t0, t1);
        }

        // Interaction over flags, lane and labels.
        let area = Rect::from_min_max(flags.min, labels.max);
        let resp = ui.interact(area, ui.scope_id().with("wave"), Sense::click_and_drag());
        let handles: Vec<(Handle, f64)> = slices.iter().enumerate().flat_map(|(i, r)| [(Handle::Start(i), r.0), (Handle::End(i), r.1)]).collect();
        // Start flags hang right of their line, end flags left, so close markers can
        // each be grabbed by their own flag.
        let flag_rect = |h: Handle, t: f64| -> Rect {
            let x = x_of(t);
            match h {
                Handle::Start(_) => Rect::from_min_size(Pos2::new(x, flags.top()), Vec2::new(FLAG_W, FLAG_STRIP_H)),
                Handle::End(_) => Rect::from_min_size(Pos2::new(x - FLAG_W, flags.top()), Vec2::new(FLAG_W, FLAG_STRIP_H)),
            }
        };
        let near = |p: Pos2| -> Option<Handle> {
            if let Some((h, _)) = handles.iter().rev().find(|(h, t)| flag_rect(*h, *t).expand(2.0).contains(p)) {
                return Some(*h);
            }
            if p.y > lane.bottom() {
                return None;
            }
            handles
                .iter()
                .map(|(h, t)| (*h, (x_of(*t) - p.x).abs()))
                .filter(|(_, d)| *d <= LINE_GRAB)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(h, _)| h)
        };
        let hover = resp.hover_pos().and_then(near);
        if let Some(h) = hover {
            let tip = match h {
                Handle::Start(0) => "Start of track 01 – drag to move".to_string(),
                Handle::Start(i) => format!("Start of track {:02} – drag to move, right-click to join it with track {:02}", i + 1, i),
                Handle::End(i) => format!("End of track {:02} – drag to move", i + 1),
            };
            resp.clone().on_hover_text_at_pointer(tip);
        }
        if hover.is_some() || matches!(self.drag, Some(Drag::Handle(_))) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if resp.drag_started() {
            if let Some(p) = resp.interact_pointer_pos() {
                self.drag = Some(match near(p) {
                    Some(h) => Drag::Handle(h),
                    None => Drag::Pan { view_start: self.view_start, x: p.x },
                });
            }
        }
        if resp.dragged() {
            if let (Some(p), Some(d)) = (resp.interact_pointer_pos(), self.drag) {
                let t = t_of(p.x).clamp(0.0, dur);
                match d {
                    Drag::Pan { view_start, x } => {
                        self.view_start = view_start - ((p.x - x) / lane.width()) as f64 * self.view_len;
                        self.clamp_view();
                    }
                    Drag::Handle(Handle::Start(i)) => {
                        // A start marker may not cross the previous end or its own end.
                        let slices = self.slices();
                        let my_end = slices.get(i).map(|r| r.1).unwrap_or(self.side_end);
                        let prev_end = if i == 0 { 0.0 } else { slices.get(i - 1).map(|r| r.1).unwrap_or(0.0) };
                        let t = t.max(prev_end).min(my_end - 0.2).max(0.0);
                        // Only a real move counts as an edit; the step is recorded when
                        // the drag ends (one Undo per drag).
                        if slices.get(i).map(|r| r.0) != Some(t) {
                            self.set_start(i, Some(t));
                            self.edited = true;
                        }
                        self.select_track(Some(i), false);
                    }
                    Drag::Handle(Handle::End(i)) => {
                        let slices = self.slices();
                        let my_start = slices.get(i).map(|r| r.0).unwrap_or(self.side_start);
                        let next_start = slices.get(i + 1).map(|r| r.0).unwrap_or(dur);
                        let t = t.min(next_start).max(my_start + 0.2);
                        if slices.get(i).map(|r| r.1) != Some(t) {
                            self.set_end(i, Some(t));
                            self.edited = true;
                        }
                        self.select_track(Some(i), false);
                    }
                }
            }
        }
        if resp.drag_stopped() {
            if let Some(Drag::Handle(h)) = self.drag {
                let label = match h {
                    Handle::Start(i) => format!("Start flag of track {:02} moved", i + 1),
                    Handle::End(i) => format!("End flag of track {:02} moved", i + 1),
                };
                self.record_drag(label);
            }
            self.drag = None;
        }
        if resp.double_clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                self.add_cut(t_of(p.x));
                if let Some(i) = self.selected {
                    self.scroll_table_to = Some(i);
                }
            }
        } else if resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                match near(p) {
                    Some(Handle::Start(i)) | Some(Handle::End(i)) => {
                        self.select_track(Some(i), false);
                        let slices = self.slices();
                        self.player.seek(slices[i.min(slices.len() - 1)].0);
                    }
                    None => {
                        let t = t_of(p.x).clamp(0.0, dur);
                        let track = self.track_at(t);
                        self.select_track(track, false);
                        if self.player.is_playing() {
                            self.player.play_range(t, None);
                        } else {
                            self.player.seek(t);
                        }
                    }
                }
            }
        }
        if resp.secondary_clicked() {
            // Right-click on a track start joins the track with the one before it.
            if let Some(Handle::Start(i)) = resp.interact_pointer_pos().and_then(near) {
                self.join_with_previous(i);
            }
        }
        if resp.hovered() {
            let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
            if let Some(p) = resp.hover_pos() {
                if scroll.y != 0.0 {
                    self.zoom_at(t_of(p.x), (-(scroll.y as f64) * 0.003).exp());
                }
                if zoom != 1.0 {
                    self.zoom_at(t_of(p.x), 1.0 / zoom as f64);
                }
            }
            if scroll.x != 0.0 {
                self.view_start -= scroll.x as f64 / px_per_s;
                self.clamp_view();
            }
        }

        // Boundaries, flags, labels and the playhead on top, with the view after input.
        let (t0, t1) = (self.view_start, self.view_start + self.view_len);
        let x_of = |t: f64| lane.left() + ((t - t0) / (t1 - t0)) as f32 * lane.width();
        let slices = self.slices();
        let sel = self.selected;
        let in_view = |x: f32| (lane.left() - 0.5..=lane.right() + 0.5).contains(&x);
        // Unselected flags first, so the selected track's flags with times stay on top.
        let mut order: Vec<(Handle, f64)> = slices.iter().enumerate().flat_map(|(i, r)| [(Handle::Start(i), r.0), (Handle::End(i), r.1)]).collect();
        order.sort_by_key(|(h, _)| {
            let i = match h {
                Handle::Start(i) | Handle::End(i) => *i,
            };
            (sel == Some(i)) as u8 * 2 + (hover == Some(*h)) as u8
        });
        for (h, t) in order {
            let x = x_of(t);
            if !in_view(x) {
                continue;
            }
            let (i, start) = match h {
                Handle::Start(i) => (i, true),
                Handle::End(i) => (i, false),
            };
            let col = if start { color::TRACK_START } else { color::TRACK_END };
            let selected = sel == Some(i);
            let hot = hover == Some(h) || matches!(self.drag, Some(Drag::Handle(d)) if d == h);
            let line_w = if selected || hot { 2.0 } else { 1.0 };
            let line_col = if selected || hot { col } else { alpha(col, 0.7) };
            painter.line_segment([Pos2::new(x, flags.top() + 3.0), Pos2::new(x, lane.bottom())], Stroke::new(line_w, line_col));
            let text = (selected || hot).then(|| fmt_time(t));
            pennant(&painter, x, flags, start, col, text, hot);
        }

        // Track number and title below the waveform; the symbol says how sure the start is.
        for (i, (s, e)) in slices.iter().enumerate() {
            let lx = x_of(*s).max(lane.left());
            let rx = x_of(*e).min(lane.right());
            if rx - lx < 12.0 || lx > lane.right() - 20.0 {
                continue;
            }
            let selected = sel == Some(i);
            let chip = Rect::from_min_size(Pos2::new(lx + 3.0, labels.center().y - 9.0), Vec2::new(26.0, 18.0));
            let (fill, text_col) = if selected { (color::ACCENT, color::ON_ACCENT) } else { (color::RAISED, color::TEXT) };
            painter.rect_filled(chip, CornerRadius::same(3), fill);
            painter.text(chip.center(), Align2::CENTER_CENTER, format!("{:02}", i + 1), theme::mono_small(), text_col);
            let (tone, _, _) = self.track_status(i, *s);
            let mut x = chip.right() + 6.0;
            if matches!(tone, Tone::Warning | Tone::Manual) && rx - x > 16.0 {
                painter.text(Pos2::new(x, labels.center().y), Align2::LEFT_CENTER, tone.icon(), theme::small(), tone.color());
                x += 16.0;
            }
            let room = rx - x - 6.0;
            if room > 24.0 {
                let title = self.titles.get(i).cloned().unwrap_or_default();
                let col = if selected { color::TEXT_STRONG } else { color::TEXT_SECONDARY };
                let mut job = egui::text::LayoutJob::simple_singleline(title, theme::small(), col);
                job.wrap = egui::text::TextWrapping::truncate_at_width(room);
                let g = ui.painter().layout_job(job);
                painter.galley(Pos2::new(x, labels.center().y - g.size().y / 2.0), g, col);
            }
        }

        // Playhead.
        let x = x_of(self.player.position());
        if in_view(x) {
            painter.line_segment([Pos2::new(x, flags.top()), Pos2::new(x, lane.bottom())], Stroke::new(1.5, color::PLAYHEAD));
            let y = ruler.bottom();
            painter.add(Shape::convex_polygon(
                vec![Pos2::new(x - 5.0, y - 7.0), Pos2::new(x + 5.0, y - 7.0), Pos2::new(x, y)],
                color::PLAYHEAD,
                Stroke::NONE,
            ));
        }
        // Time under the pointer.
        if let Some(p) = resp.hover_pos().filter(|p| lane.contains(*p)) {
            let text = fmt_time(t_of(p.x));
            let g = ui.painter().layout_no_wrap(text, theme::mono_small(), color::TEXT_STRONG);
            let r = Rect::from_min_size(Pos2::new(p.x + 8.0, lane.top() + 6.0), g.size() + Vec2::new(10.0, 4.0));
            painter.rect_filled(r, CornerRadius::same(3), alpha(color::CANVAS, 0.85));
            painter.galley(r.min + Vec2::new(5.0, 2.0), g, color::TEXT_STRONG);
        }
        if self.show_level {
            painter.text(Pos2::new(lane.right() - 8.0, lane.bottom() - 6.0), Align2::RIGHT_BOTTOM, "Level (click-proof)", theme::small(), color::TEXT_SECONDARY);
        }
    }

    /// The spectrogram in the lane as one image (not single cells, which would be far
    /// too many draw calls): one pixel column per visible time slice, logarithmic
    /// frequency scale (low at the bottom), colours like iZotope RX.
    fn draw_spectro(&self, ui: &mut Ui, rect: Rect, t0: f64, t1: f64) {
        let Some(sp) = &self.spectro else { return };
        if rect.width() < 1.0 || rect.height() < 1.0 {
            return;
        }
        let cols = rect.width().max(1.0) as usize;
        let rows = rect.height().max(1.0) as usize;
        let mut pixels = vec![Color32::TRANSPARENT; cols * rows];
        for px in 0..cols {
            let ta = t0 + (t1 - t0) * px as f64 / cols as f64;
            let tb = t0 + (t1 - t0) * (px + 1) as f64 / cols as f64;
            let ca = ((ta / SPEC_HOP_S) as usize).min(sp.cols.saturating_sub(1));
            let cb = ((tb / SPEC_HOP_S) as usize).clamp(ca + 1, sp.cols.max(ca + 1));
            for py in 0..rows {
                // Row 0 of the picture is the top = highest frequency.
                let b = ((rows - 1 - py) as f64 * (sp.rows - 1) as f64 / (rows - 1).max(1) as f64).round() as usize;
                let mut v = f32::MIN;
                for c in ca..cb.min(sp.cols) {
                    v = v.max(sp.db[c * sp.rows + b]);
                }
                if v <= -90.0 {
                    continue;
                }
                pixels[py * cols + px] = Spectro::color(v);
            }
        }
        let image = egui::ColorImage::new([cols, rows], pixels);
        let texture = ui.ctx().load_texture("spectrogram", image, egui::TextureOptions::NEAREST);
        let uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
        let painter = ui.painter_at(rect);
        painter.image(texture.id(), rect, uv, Color32::WHITE);
        painter.text(Pos2::new(rect.left() + 6.0, rect.bottom() - 4.0), Align2::LEFT_BOTTOM, "100 Hz", theme::small(), color::TEXT);
        painter.text(Pos2::new(rect.left() + 6.0, rect.top() + 4.0), Align2::LEFT_TOP, "10 kHz", theme::small(), color::TEXT);
    }

    fn overview_ui(&mut self, ui: &mut Ui, rect: Rect, dur: f64) {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(4), color::LANE);
        let Some(peaks) = &self.peaks else { return };
        let n = peaks.data.len();
        let cols = rect.width().max(1.0) as usize;
        let mid = rect.center().y;
        let h = rect.height() / 2.0 - 3.0;
        let x_of = |t: f64| rect.left() + (t / dur) as f32 * rect.width();
        if let Some((s, e)) = self.selected.and_then(|i| self.slices().get(i).copied()) {
            painter.rect_filled(Rect::from_x_y_ranges(x_of(s)..=x_of(e), rect.y_range()), 0.0, alpha(color::ACCENT, 0.14));
        }
        for px in 0..cols {
            let b0 = px * n / cols;
            let b1 = ((px + 1) * n / cols).max(b0 + 1).min(n);
            if b0 >= n {
                break;
            }
            let (mut lo, mut hi) = (0f32, 0f32);
            for p in &peaks.data[b0..b1] {
                lo = lo.min(p[0]);
                hi = hi.max(p[1]);
            }
            let x = rect.left() + px as f32 + 0.5;
            painter.line_segment([Pos2::new(x, mid - hi * h), Pos2::new(x, mid - lo * h)], Stroke::new(1.0, color::WAVE_DIM));
        }
        for (s, _) in self.slices() {
            let x = x_of(s);
            painter.line_segment([Pos2::new(x, rect.top() + 2.0), Pos2::new(x, rect.bottom() - 2.0)], Stroke::new(1.0, alpha(color::TRACK_START, 0.8)));
        }
        let view = Rect::from_x_y_ranges(x_of(self.view_start)..=x_of(self.view_start + self.view_len).max(x_of(self.view_start) + 3.0), rect.y_range());
        painter.rect_filled(view, CornerRadius::same(3), alpha(color::TEXT, 0.06));
        painter.rect_stroke(view, CornerRadius::same(3), Stroke::new(1.0, color::ACCENT), StrokeKind::Inside);
        let px = x_of(self.player.position());
        painter.line_segment([Pos2::new(px, rect.top()), Pos2::new(px, rect.bottom())], Stroke::new(1.0, color::PLAYHEAD));
        let resp = ui.interact(rect, ui.scope_id().with("overview"), Sense::click_and_drag()).on_hover_text("Click or drag to move the view");
        if resp.clicked() || resp.dragged() {
            if let Some(p) = resp.interact_pointer_pos() {
                let t = ((p.x - rect.left()) / rect.width()) as f64 * dur;
                self.view_start = t - self.view_len / 2.0;
                self.clamp_view();
            }
        }
    }

    fn draw_wave(&self, painter: &egui::Painter, rect: Rect, t0: f64, t1: f64, opacity: f32) {
        let (Some(a), Some(peaks)) = (&self.audio, &self.peaks) else { return };
        let wave_col = alpha(color::WAVE, opacity);
        let rate = a.rate as f64;
        let ch = a.channels;
        let frames = a.frames();
        let mid = rect.center().y;
        let h = rect.height() / 2.0 - 6.0;
        let cols = rect.width().max(1.0) as usize;
        painter.line_segment([Pos2::new(rect.left(), mid), Pos2::new(rect.right(), mid)], Stroke::new(1.0, color::DIVIDER));
        let mut prev: Option<Pos2> = None;
        let per_px = (t1 - t0) * rate / cols as f64;
        for px in 0..cols {
            let fa = ((t0 + (t1 - t0) * px as f64 / cols as f64) * rate).max(0.0) as usize;
            let fb = ((t0 + (t1 - t0) * (px + 1) as f64 / cols as f64) * rate) as usize;
            if fa >= frames {
                break;
            }
            let fb = fb.clamp(fa + 1, frames);
            let x = rect.left() + px as f32 + 0.5;
            if per_px < 2.0 {
                // Very close zoom: draw the sample curve.
                let v = a.samples[fa * ch..fa * ch + ch].iter().sum::<f32>() / ch as f32;
                let p = Pos2::new(x, mid - v * h);
                if let Some(q) = prev {
                    painter.line_segment([q, p], Stroke::new(1.5, wave_col));
                }
                prev = Some(p);
                continue;
            }
            let (mut lo, mut hi) = (0f32, 0f32);
            if fb - fa >= PEAK_BLOCK * 2 {
                for p in &peaks.data[fa / PEAK_BLOCK..(fb / PEAK_BLOCK).min(peaks.data.len())] {
                    lo = lo.min(p[0]);
                    hi = hi.max(p[1]);
                }
            } else {
                for v in &a.samples[fa * ch..fb * ch] {
                    lo = lo.min(*v);
                    hi = hi.max(*v);
                }
            }
            painter.line_segment([Pos2::new(x, mid - hi * h), Pos2::new(x, mid - lo * h - 0.5)], Stroke::new(1.0, wave_col));
        }
    }

    fn draw_level(&self, painter: &egui::Painter, rect: Rect, t0: f64, t1: f64) {
        let Some(an) = &self.analysis else { return };
        let lo = an.floor_db - 8.0;
        let hi = (an.music_db + 12.0).max(lo + 30.0);
        let y_of = |db: f32| rect.bottom() - ((db - lo) / (hi - lo)).clamp(0.0, 1.0) * rect.height();
        let cols = rect.width().max(1.0) as usize;
        let n = an.db.len();
        let mut pts = Vec::with_capacity(cols);
        for px in 0..cols {
            let ia = ((t0 + (t1 - t0) * px as f64 / cols as f64) / HOP_S) as usize;
            let ib = ((t0 + (t1 - t0) * (px + 1) as f64 / cols as f64) / HOP_S) as usize;
            if ia >= n {
                break;
            }
            let ib = ib.clamp(ia + 1, n);
            let v = an.db[ia..ib].iter().copied().fold(f32::MIN, f32::max);
            pts.push(Pos2::new(rect.left() + px as f32 + 0.5, y_of(v)));
        }
        painter.add(Shape::line(pts, Stroke::new(1.5, color::LEVEL_CURVE)));
        let yf = y_of(an.floor_db);
        painter.extend(Shape::dashed_line(&[Pos2::new(rect.left(), yf), Pos2::new(rect.right(), yf)], Stroke::new(1.0, color::TEXT_SECONDARY), 4.0, 4.0));
        painter.text(Pos2::new(rect.left() + 70.0, yf - 2.0), Align2::LEFT_BOTTOM, format!("Groove noise {:.0} dB", an.floor_db), theme::small(), color::TEXT_SECONDARY);
        let yt = y_of(self.threshold_db);
        painter.line_segment([Pos2::new(rect.left(), yt), Pos2::new(rect.right(), yt)], Stroke::new(1.5, color::THRESHOLD));
        painter.text(Pos2::new(rect.left() + 70.0, yt - 2.0), Align2::LEFT_BOTTOM, format!("Threshold {:.0} dB", self.threshold_db), theme::small(), color::THRESHOLD);
    }
}

/// A boundary flag in the flag strip: a pennant attached to the boundary line,
/// pointing right (into the track) for a start and left for an end. With `text`
/// (selected track or hovered flag) it widens to show the time.
fn pennant(painter: &egui::Painter, x: f32, strip: Rect, start: bool, col: Color32, text: Option<String>, hot: bool) {
    let (y0, y1) = (strip.top() + 3.0, strip.bottom() - 3.0);
    let ym = (y0 + y1) / 2.0;
    let galley = text.map(|t| painter.layout_no_wrap(t, theme::mono_small(), color::CANVAS));
    let body = galley.as_ref().map(|g| g.size().x + 12.0).unwrap_or(9.0);
    let tip = 5.0;
    let pts = if start {
        vec![Pos2::new(x, y0), Pos2::new(x + body, y0), Pos2::new(x + body + tip, ym), Pos2::new(x + body, y1), Pos2::new(x, y1)]
    } else {
        vec![Pos2::new(x - body - tip, ym), Pos2::new(x - body, y0), Pos2::new(x, y0), Pos2::new(x, y1), Pos2::new(x - body, y1)]
    };
    let stroke = if hot { Stroke::new(1.5, color::TEXT_STRONG) } else { Stroke::NONE };
    painter.add(Shape::convex_polygon(pts, col, stroke));
    if let Some(g) = galley {
        let left = if start { x + 6.0 } else { x - body + 6.0 };
        painter.galley(Pos2::new(left, ym - g.size().y / 2.0), g, color::CANVAS);
    }
}

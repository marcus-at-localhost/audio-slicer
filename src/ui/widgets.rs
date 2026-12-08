//! Reusable controls built on the theme: action buttons, segmented choices, section
//! headers, property rows, status labels and committed text fields. Feature panels
//! compose these instead of styling widgets one by one.

use eframe::egui::{
    self, Align, Align2, Button, Color32, CornerRadius, Frame, Id, Key, Label, Layout, Margin, Response, RichText, Sense,
    Stroke, TextEdit, Ui, Vec2, WidgetInfo,
};

use super::icons;
use super::theme::{self, color, metric, size, space};

/// Meaning of a status: decides colour and symbol together, so a status is never
/// shown by colour alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    Neutral,
    Success,
    Warning,
    Error,
    Manual,
    /// A newer version of the program is available (accent, download symbol).
    Update,
}

impl Tone {
    pub fn color(self) -> Color32 {
        match self {
            Tone::Neutral => color::TEXT_SECONDARY,
            Tone::Success => color::SUCCESS,
            Tone::Warning => color::WARNING,
            Tone::Error => color::ERROR,
            Tone::Manual => color::MANUAL,
            Tone::Update => color::ACCENT,
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Tone::Neutral => icons::INFO,
            Tone::Success => icons::OK,
            Tone::Warning => icons::WARNING,
            Tone::Error => icons::ERROR,
            Tone::Manual => icons::HAND,
            Tone::Update => icons::EXPORT,
        }
    }
}

fn name_it(r: &Response, enabled: bool, name: &str) {
    let name = name.to_owned();
    r.widget_info(move || WidgetInfo::labeled(egui::Role::Button, enabled, name.clone()));
}

/// The dominant action of a stage: accent fill, icon and label.
pub fn primary(ui: &mut Ui, icon: &str, text: &str) -> Response {
    let t = RichText::new(icons::label(icon, text)).color(color::ON_ACCENT);
    ui.add(Button::new(t).fill(color::ACCENT).stroke(Stroke::NONE).min_size(Vec2::new(0.0, metric::CONTROL_H)))
}

/// A primary action spanning the available width (end of a form).
pub fn primary_wide(ui: &mut Ui, icon: &str, text: &str) -> Response {
    let t = RichText::new(icons::label(icon, text)).color(color::ON_ACCENT);
    let w = ui.available_width();
    ui.add(Button::new(t).fill(color::ACCENT).stroke(Stroke::NONE).min_size(Vec2::new(w, metric::CONTROL_H + 4.0)))
}

/// A secondary action: raised button with icon and label.
pub fn button(ui: &mut Ui, icon: &str, text: &str) -> Response {
    ui.add(Button::new(icons::label(icon, text)).min_size(Vec2::new(0.0, metric::CONTROL_H)))
}

/// A secondary action spanning the available width.
pub fn button_wide(ui: &mut Ui, icon: &str, text: &str) -> Response {
    let w = ui.available_width();
    ui.add(Button::new(icons::label(icon, text)).min_size(Vec2::new(w, metric::CONTROL_H + 4.0)))
}

/// An icon-only button; `name` is its tooltip and accessible name.
pub fn icon_button(ui: &mut Ui, icon: &str, name: &str) -> Response {
    let enabled = ui.is_enabled();
    let r = ui.add(Button::new(RichText::new(icon).size(16.0)).min_size(Vec2::splat(metric::CONTROL_H)));
    name_it(&r, enabled, name);
    r.on_hover_text(name)
}

/// A quiet icon button for table rows: framed only when hovered or focused.
pub fn row_icon_button(ui: &mut Ui, icon: &str, name: &str) -> Response {
    let enabled = ui.is_enabled();
    let r = ui.add(Button::new(RichText::new(icon).size(15.0)).frame_when_inactive(false).min_size(Vec2::splat(26.0)));
    name_it(&r, enabled, name);
    r.on_hover_text(name)
}

/// An on/off button that keeps its state visible.
#[allow(dead_code)] // Shared control for the next on/off setting; the toolbar's view toggles use menus.
pub fn toggle(ui: &mut Ui, on: &mut bool, icon: &str, text: &str) -> Response {
    let mut r = ui.add(Button::selectable(*on, icons::label(icon, text)).min_size(Vec2::new(0.0, metric::CONTROL_H)));
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r
}

/// One choice out of a few, shown side by side. Returns true when the value changed.
pub fn segmented<T: PartialEq + Clone>(ui: &mut Ui, value: &mut T, options: &[(T, String)]) -> bool {
    let mut changed = false;
    Frame::new()
        .fill(color::FIELD)
        .stroke(Stroke::new(1.0, color::DIVIDER))
        .corner_radius(CornerRadius::same(metric::RADIUS + 1))
        .inner_margin(Margin::same(2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (v, text) in options {
                    let sel = *value == *v;
                    let t = if sel { RichText::new(text).color(color::TEXT_STRONG) } else { RichText::new(text).color(color::TEXT_SECONDARY) };
                    let r = ui.add(Button::selectable(sel, t).min_size(Vec2::new(0.0, metric::CONTROL_H - 6.0)));
                    if r.clicked() && !sel {
                        *value = v.clone();
                        changed = true;
                    }
                }
            });
        });
    changed
}

/// Header of a collapsible inspector group: chevron, icon, title and a short summary
/// on the right. Clicking (or Enter/Space when focused) toggles `open`.
pub fn section_header(ui: &mut Ui, open: &mut bool, icon: &str, title: &str, summary: Option<RichText>) -> Response {
    let w = ui.available_width();
    let (rect, r) = ui.allocate_exact_size(Vec2::new(w, 36.0), Sense::click());
    if r.clicked() {
        *open = !*open;
    }
    let title_owned = title.to_owned();
    let enabled = ui.is_enabled();
    let expanded = *open;
    r.widget_info(move || {
        let mut i = WidgetInfo::labeled(egui::Role::Button, enabled, title_owned.clone());
        i.selected = Some(expanded);
        i
    });
    let p = ui.painter();
    if r.hovered() {
        p.rect_filled(rect, CornerRadius::same(metric::RADIUS), color::RAISED);
    }
    if r.has_focus() {
        p.rect_stroke(rect.shrink(1.0), CornerRadius::same(metric::RADIUS), Stroke::new(1.5, color::ACCENT), egui::StrokeKind::Inside);
    }
    let y = rect.center().y;
    let chev = if *open { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT };
    p.text(egui::pos2(rect.left() + space::XS, y), Align2::LEFT_CENTER, chev, theme::body(), color::TEXT_SECONDARY);
    p.text(egui::pos2(rect.left() + 26.0, y), Align2::LEFT_CENTER, icon, theme::body(), color::TEXT_SECONDARY);
    let title_g = p.layout_no_wrap(title.to_owned(), theme::section(), color::TEXT_STRONG);
    let title_w = title_g.size().x;
    p.galley(egui::pos2(rect.left() + 48.0, y - title_g.size().y / 2.0), title_g, color::TEXT_STRONG);
    if let Some(s) = summary {
        let room = rect.right() - space::S - (rect.left() + 48.0 + title_w + space::M);
        if room > 24.0 {
            let job = egui::WidgetText::from(s).into_layout_job(ui.style(), egui::FontSelection::FontId(theme::small()), Align::Center);
            let mut job = (*job).clone();
            job.wrap = egui::text::TextWrapping::truncate_at_width(room);
            let g = ui.painter().layout_job(job);
            let pos = egui::pos2(rect.right() - space::S - g.size().x, y - g.size().y / 2.0);
            ui.painter().galley(pos, g, color::TEXT_SECONDARY);
        }
    }
    r
}

/// A non-collapsible group title (the selected-track section).
pub fn section_title(ui: &mut Ui, icon: &str, title: &str) {
    ui.label(RichText::new(icons::label(icon, title)).font(theme::section()).color(color::TEXT_STRONG));
}

/// A small uppercase label that groups controls inside a section.
pub fn subheading(ui: &mut Ui, text: &str) {
    ui.add_space(space::XS);
    ui.label(RichText::new(text.to_uppercase()).size(size::SMALL).color(color::TEXT_SECONDARY).extra_letter_spacing(0.6));
}

/// A labelled row: fixed-width label column, then the control(s).
pub fn property<R>(ui: &mut Ui, label: &str, tip: Option<&str>, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        let r = ui
            .allocate_ui_with_layout(Vec2::new(metric::LABEL_W, metric::CONTROL_H), Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_size(Vec2::new(metric::LABEL_W, metric::CONTROL_H));
                ui.add(Label::new(RichText::new(label).color(color::TEXT_SECONDARY)).truncate())
            })
            .inner;
        if let Some(t) = tip {
            r.on_hover_text(t);
        }
        add(ui)
    })
    .inner
}

/// A status: symbol and text in the tone's colour.
pub fn status(ui: &mut Ui, tone: Tone, text: &str) -> Response {
    ui.label(RichText::new(icons::label(tone.icon(), text)).color(tone.color()))
}

/// A wrapped message with the tone's symbol (warnings, errors, results).
pub fn note(ui: &mut Ui, tone: Tone, text: &str) -> Response {
    ui.add(Label::new(RichText::new(icons::label(tone.icon(), text)).color(tone.color())).wrap())
}

/// Secondary explanatory text.
pub fn hint(ui: &mut Ui, text: &str) -> Response {
    ui.add(Label::new(RichText::new(text).size(size::SMALL).color(color::TEXT_SECONDARY)).wrap())
}

/// A spinner with a label, shown next to the operation that is running.
pub fn busy(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.add(egui::Spinner::new().size(16.0).color(color::ACCENT));
        ui.label(RichText::new(text).color(color::TEXT_SECONDARY));
    });
}

/// A thin vertical divider between toolbar groups.
pub fn toolbar_divider(ui: &mut Ui) {
    ui.add(egui::Separator::default().vertical().spacing(space::M));
}

/// A single-line field whose text is only applied when editing ends (Enter or
/// leaving the field); Escape cancels. While it has focus, the typed text is kept
/// in memory, independent of `current`. Returns the field and the committed text.
pub fn committed_field(ui: &mut Ui, id: Id, current: &str, width: f32, monospace: bool, framed: bool) -> (Response, Option<String>) {
    let mut buf = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| current.to_owned());
    let mut edit = TextEdit::singleline(&mut buf).id(id).desired_width(width).align(egui::Align2::LEFT_CENTER);
    if !framed {
        edit = edit.frame(Frame::NONE.inner_margin(Margin::symmetric(5, 4)));
    }
    if monospace {
        edit = edit.font(theme::mono());
    }
    let r = ui.add_sized(Vec2::new(width, metric::CONTROL_H), edit);
    let mut out = None;
    if r.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, buf));
    } else {
        if r.lost_focus() && !ui.input(|i| i.key_pressed(Key::Escape)) && buf.trim() != current {
            out = Some(buf);
        }
        ui.data_mut(|d| d.remove::<String>(id));
    }
    (r, out)
}

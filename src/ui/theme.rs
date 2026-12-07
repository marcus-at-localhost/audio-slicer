//! The design system in one place: semantic colours, type scale, spacing and control
//! metrics. Feature code uses these names instead of raw colours or sizes; see
//! docs/ui-design.md before adding to them.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontFamily, FontId, Margin, Stroke, TextStyle, Vec2,
    epaint::text::{FontInsert, FontTweak, InsertFontFamily},
};

/// Semantic colour roles of the dark studio palette.
pub mod color {
    use eframe::egui::Color32;

    /// Behind the waveform and other visualisations.
    pub const CANVAS: Color32 = Color32::from_rgb(15, 17, 21);
    /// Panels: toolbar, inspector, track list, status bar.
    pub const SURFACE: Color32 = Color32::from_rgb(24, 27, 32);
    /// Buttons and other controls resting on a surface.
    pub const RAISED: Color32 = Color32::from_rgb(35, 39, 46);
    pub const RAISED_HOVER: Color32 = Color32::from_rgb(45, 50, 59);
    pub const RAISED_ACTIVE: Color32 = Color32::from_rgb(54, 60, 71);
    /// Text fields and the background of segmented controls.
    pub const FIELD: Color32 = Color32::from_rgb(17, 19, 23);
    /// The waveform lane inside the canvas.
    pub const LANE: Color32 = Color32::from_rgb(21, 24, 29);
    pub const DIVIDER: Color32 = Color32::from_rgb(43, 48, 57);
    pub const BORDER: Color32 = Color32::from_rgb(54, 60, 70);
    pub const BORDER_HOVER: Color32 = Color32::from_rgb(78, 86, 100);

    pub const TEXT: Color32 = Color32::from_rgb(222, 226, 232);
    pub const TEXT_STRONG: Color32 = Color32::from_rgb(246, 248, 250);
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(150, 158, 171);

    /// The one accent: primary action, current selection, keyboard focus.
    pub const ACCENT: Color32 = Color32::from_rgb(86, 152, 240);
    /// Text and icons on an accent fill.
    pub const ON_ACCENT: Color32 = Color32::from_rgb(9, 15, 25);
    /// Selected rows, selected segments and text selection.
    pub const SELECTED: Color32 = Color32::from_rgb(35, 56, 86);
    pub const SELECTED_STRONG: Color32 = Color32::from_rgb(44, 78, 126);

    pub const SUCCESS: Color32 = Color32::from_rgb(98, 196, 134);
    pub const WARNING: Color32 = Color32::from_rgb(229, 183, 74);
    pub const ERROR: Color32 = Color32::from_rgb(238, 110, 98);
    /// Boundaries set by hand.
    pub const MANUAL: Color32 = Color32::from_rgb(178, 146, 240);

    /// Start boundary of a track (pennant pointing right).
    pub const TRACK_START: Color32 = Color32::from_rgb(86, 202, 190);
    /// End boundary of a track (pennant pointing left).
    pub const TRACK_END: Color32 = Color32::from_rgb(236, 148, 94);

    pub const WAVE: Color32 = Color32::from_rgb(122, 170, 198);
    pub const WAVE_DIM: Color32 = Color32::from_rgb(68, 94, 112);
    pub const LEVEL_CURVE: Color32 = Color32::from_rgb(196, 210, 222);
    /// The detection threshold line of the level overlay.
    pub const THRESHOLD: Color32 = Color32::from_rgb(232, 200, 128);
    pub const PLAYHEAD: Color32 = Color32::from_rgb(244, 246, 248);
}

/// Type scale in logical pixels (scaled with the window's UI zoom).
pub mod size {
    pub const BODY: f32 = 14.0;
    pub const SMALL: f32 = 12.0;
    pub const SECTION: f32 = 16.0;
    pub const MONO: f32 = 13.0;
    pub const MONO_SMALL: f32 = 11.5;
    /// The large symbol of empty states.
    pub const HERO_ICON: f32 = 40.0;
}

/// Spacing scale.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const S: f32 = 8.0;
    pub const M: f32 = 12.0;
    pub const L: f32 = 16.0;
    pub const XL: f32 = 24.0;
    #[allow(dead_code)] // Part of the documented scale; the next layout that needs it uses it.
    pub const XXL: f32 = 32.0;
}

/// Control metrics.
pub mod metric {
    /// Height of buttons, fields and segmented controls.
    pub const CONTROL_H: f32 = 28.0;
    /// Rows of the track table.
    pub const ROW_H: f32 = 32.0;
    pub const HEADER_ROW_H: f32 = 26.0;
    /// Width of the label column in the inspector.
    pub const LABEL_W: f32 = 112.0;
    pub const RADIUS: u8 = 4;
    pub const INSPECTOR_W: f32 = 340.0;
    pub const INSPECTOR_MIN_W: f32 = 290.0;
    pub const INSPECTOR_MAX_W: f32 = 520.0;
}

pub fn body() -> FontId {
    FontId::proportional(size::BODY)
}
pub fn small() -> FontId {
    FontId::proportional(size::SMALL)
}
pub fn section() -> FontId {
    FontId::proportional(size::SECTION)
}
/// Times and numbers: the monospace face has tabular digits.
pub fn mono() -> FontId {
    FontId::monospace(size::MONO)
}
pub fn mono_small() -> FontId {
    FontId::monospace(size::MONO_SMALL)
}

/// The Lucide icon font (ISC licence, see assets/LUCIDE-LICENSE.txt), a subset with
/// only the icons in `icons.rs`.
const LUCIDE: &[u8] = include_bytes!("../../assets/lucide-subset.ttf");

/// Installs fonts and the style on the context; called once at start.
pub fn apply(ctx: &egui::Context) {
    // The icons live in the Private Use Area, so as a fallback face they render inside
    // ordinary text: one string can hold an icon and its label. The glyphs sit on the
    // baseline and fill the em box; the offset centres them on the text's cap height.
    let lucide = FontData::from_static(LUCIDE).tweak(FontTweak { scale: 1.0, y_offset_factor: 0.16, ..Default::default() });
    ctx.add_font(FontInsert::new(
        "lucide",
        lucide,
        vec![
            InsertFontFamily { family: FontFamily::Proportional, priority: egui::epaint::text::FontPriority::Lowest },
            InsertFontFamily { family: FontFamily::Monospace, priority: egui::epaint::text::FontPriority::Lowest },
        ],
    ));
    ctx.all_styles_mut(style);
}

fn style(s: &mut egui::Style) {
    use color::*;
    s.text_styles = [
        (TextStyle::Small, small()),
        (TextStyle::Body, body()),
        (TextStyle::Button, body()),
        (TextStyle::Heading, section()),
        (TextStyle::Monospace, mono()),
    ]
    .into();

    let sp = &mut s.spacing;
    sp.item_spacing = Vec2::new(space::S, space::S);
    sp.button_padding = Vec2::new(10.0, 4.0);
    sp.interact_size = Vec2::new(40.0, metric::CONTROL_H);
    sp.window_margin = Margin::same(12);
    sp.menu_margin = Margin::same(8);
    sp.slider_width = 150.0;
    sp.text_edit_width = 180.0;
    sp.icon_width = 16.0;
    sp.icon_width_inner = 9.0;
    sp.icon_spacing = 8.0;
    sp.combo_height = 240.0;

    let v = &mut s.visuals;
    *v = egui::Visuals::dark();
    v.panel_fill = SURFACE;
    v.window_fill = RAISED;
    v.window_stroke = Stroke::new(1.0, BORDER);
    v.window_corner_radius = CornerRadius::same(6);
    v.menu_corner_radius = CornerRadius::same(6);
    v.extreme_bg_color = FIELD;
    v.text_edit_bg_color = Some(FIELD);
    v.faint_bg_color = Color32::from_rgb(29, 32, 38);
    v.hyperlink_color = Color32::from_rgb(130, 180, 248);
    v.warn_fg_color = WARNING;
    v.error_fg_color = ERROR;
    v.weak_text_color = Some(TEXT_SECONDARY);
    v.selection.bg_fill = SELECTED_STRONG;
    // egui outlines a focused text field with this stroke: the focus must be clearly visible.
    v.selection.stroke = Stroke::new(1.5, ACCENT);
    v.text_cursor.stroke = Stroke::new(2.0, ACCENT);
    v.grid.striped = false;
    v.table.striped = false;
    v.slider_trailing_fill = true;
    v.collapsing_header_frame = false;
    v.indent_has_left_vline = false;

    let r = CornerRadius::same(metric::RADIUS);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = SURFACE;
    w.noninteractive.weak_bg_fill = SURFACE;
    w.noninteractive.bg_stroke = Stroke::new(1.0, DIVIDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    w.noninteractive.corner_radius = r;

    w.inactive.bg_fill = RAISED;
    w.inactive.weak_bg_fill = RAISED;
    w.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    w.inactive.corner_radius = r;
    w.inactive.expansion = 0.0;

    w.hovered.bg_fill = RAISED_HOVER;
    w.hovered.weak_bg_fill = RAISED_HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0, BORDER_HOVER);
    w.hovered.fg_stroke = Stroke::new(1.5, TEXT_STRONG);
    w.hovered.corner_radius = r;
    w.hovered.expansion = 0.0;

    // Pressed and keyboard-focused widgets: the accent outline keeps focus visible.
    w.active.bg_fill = RAISED_ACTIVE;
    w.active.weak_bg_fill = RAISED_ACTIVE;
    w.active.bg_stroke = Stroke::new(1.5, ACCENT);
    w.active.fg_stroke = Stroke::new(2.0, TEXT_STRONG);
    w.active.corner_radius = r;
    w.active.expansion = 0.0;

    w.open.bg_fill = RAISED_HOVER;
    w.open.weak_bg_fill = RAISED_HOVER;
    w.open.bg_stroke = Stroke::new(1.0, BORDER_HOVER);
    w.open.fg_stroke = Stroke::new(1.0, TEXT_STRONG);
    w.open.corner_radius = r;
}

/// A colour with reduced opacity, for tints over the canvas.
pub fn alpha(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

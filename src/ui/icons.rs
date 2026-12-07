//! The bundled Lucide icons (lucide-static 1.88.0, ISC licence; see
#![allow(dead_code)] // The full bundled subset is listed, also icons not used yet.
//! assets/LUCIDE-LICENSE.txt). Each constant is the icon's code point in the subset
//! font that `theme::apply` installs; icons are therefore plain text and take the
//! colour and size of the text around them.
//!
//! To add an icon: look up its code point in lucide-static's `lucide.ttf`, add it to
//! the subset (see docs/ui-design.md, "Icons") and give it a constant here.

pub const OPEN: &str = "\u{E247}"; // folder-open
pub const DEMO: &str = "\u{E55A}"; // audio-lines
pub const PLAY: &str = "\u{E13C}"; // play
pub const PAUSE: &str = "\u{E12E}"; // pause
pub const TO_START: &str = "\u{E15F}"; // skip-back
pub const ZOOM_IN: &str = "\u{E1B6}"; // zoom-in
pub const ZOOM_OUT: &str = "\u{E1B7}"; // zoom-out
pub const FIT: &str = "\u{E24A}"; // arrow-left-right
pub const DETECT: &str = "\u{E257}"; // scan
pub const WAVEFORM: &str = "\u{E55B}"; // audio-waveform
pub const VIEW: &str = "\u{E0BA}"; // eye
pub const LAYERS: &str = "\u{E529}"; // layers
pub const LEVEL: &str = "\u{E038}"; // activity
pub const SETTINGS: &str = "\u{E29A}"; // sliders-horizontal
pub const TAGS: &str = "\u{E35C}"; // tags
pub const EXPORT: &str = "\u{E0B2}"; // download
pub const FILE_TEXT: &str = "\u{E0CC}"; // file-text
pub const SAVE: &str = "\u{E14D}"; // save
pub const LIST: &str = "\u{E2E0}"; // list-music
pub const LISTEN: &str = "\u{E0F1}"; // headphones
pub const SPLIT: &str = "\u{E14E}"; // scissors
pub const JOIN: &str = "\u{E43F}"; // merge
pub const DELETE: &str = "\u{E18E}"; // trash-2
pub const CLOSE: &str = "\u{E1B2}"; // x
pub const CHECK: &str = "\u{E06C}"; // check
pub const OK: &str = "\u{E226}"; // circle-check
pub const WARNING: &str = "\u{E193}"; // triangle-alert
pub const ERROR: &str = "\u{E077}"; // circle-alert
pub const BUSY: &str = "\u{E10A}"; // loader-circle
pub const KEY: &str = "\u{E4A3}"; // key-round
pub const LINK: &str = "\u{E102}"; // link
pub const REDO: &str = "\u{E145}"; // refresh-cw
pub const RESET: &str = "\u{E148}"; // rotate-ccw
pub const FOLDER_OUT: &str = "\u{E337}"; // folder-output
pub const CHEVRON_DOWN: &str = "\u{E06D}"; // chevron-down
pub const CHEVRON_RIGHT: &str = "\u{E06F}"; // chevron-right
pub const HAND: &str = "\u{E1D7}"; // hand
pub const INFO: &str = "\u{E0F9}"; // info
pub const FOLDER: &str = "\u{E0D7}"; // folder
pub const INSPECTOR: &str = "\u{E431}"; // panel-right
pub const PLAY_CIRCLE: &str = "\u{E080}"; // circle-play
pub const PLUS: &str = "\u{E13D}"; // plus
pub const MINUS: &str = "\u{E11C}"; // minus
pub const CHART: &str = "\u{E4D3}"; // chart-area
pub const UNDO: &str = "\u{E2A1}"; // undo-2
pub const REDO_STEP: &str = "\u{E2A0}"; // redo-2

/// An icon followed by its visible label, as one text.
pub fn label(icon: &str, text: &str) -> String {
    if text.is_empty() { icon.to_owned() } else { format!("{icon}  {text}") }
}

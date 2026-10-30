//! Tooltips (SS §3.11).

use eframe::egui::Response;

/// The dark two-line tip (title + note) shown while the pointer is over `response`.
pub fn dark(response: &Response, title: &str, note: &str) {
    // stub → KIT: a standard tooltip with both lines.
    let text = format!("{title}\n{note}");
    let _ = response.clone().on_hover_text(text.as_str()).on_disabled_hover_text(text);
}

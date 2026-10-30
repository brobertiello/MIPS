//! The error popover (WA §3.3.6): when the editor has the focus, the caret
//! (no selection) sits inside an error's span and no key was pressed for
//! 400 ms, a card opens below the span with the assembler's message in
//! `error` 600 and two buttons: `Change to {x}` (the quick fix, applied as
//! one undo step) and `Show in Problems`. Esc (when no bar is open), typing
//! or moving the caret out of the span closes it.
//!
//! The editor finds the [`Target`] and the span's rectangle each frame; this
//! module keeps the idle timer and draws the card in a foreground area,
//! inside the editor pane.

use crate::build_report::QuickFix;
use crate::theme::palette_ctx;
use crate::wb::button::{ButtonKind, ButtonSize, WbButton};
use crate::wb::text::{self, Weight};
use crate::wb::{self, TypeRole, metrics};
use eframe::egui::text::LayoutJob;
use eframe::egui::{self, Area, Id, Margin, Order, Rect, pos2};
use mips_core::SourceLoc;
use std::ops::Range;

/// Seconds without a key press (or caret move) before the popover opens.
pub const IDLE_SECS: f64 = 0.4;
/// Board px of the card's width.
pub const WIDTH_PX: f32 = 360.0;
/// Board px of the gap between the span and the card.
pub const GAP_PX: f32 = 8.0;

/// The error the caret is in.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    /// The error's line (file 0).
    pub loc: SourceLoc,
    /// Its span on the line, in characters (`ops::diagnostic_span`).
    pub span: Range<usize>,
    /// The assembler's message, verbatim.
    pub message: String,
    /// The quick fix the message suggests.
    pub fix: Option<QuickFix>,
    /// The line where the suggested name is defined, when it is a label.
    pub defined_on: Option<u32>,
}

/// A button of the popover was clicked.
#[derive(Clone, Debug, PartialEq)]
pub enum PopoverAction {
    /// `Change to {x}`: apply this fix.
    Change(QuickFix),
    /// `Show in Problems`: focus the Problems tab on this line.
    ShowInProblems(SourceLoc),
}

/// The popover's state from frame to frame.
#[derive(Clone, Debug, Default)]
pub struct ErrorPopover {
    /// What the idle time counts for: (document revision, caret).
    key: Option<(u64, usize)>,
    /// When the caret last moved or a key was pressed (`InputState::time`).
    since: f64,
    /// A target closed with Esc: it stays closed until the caret leaves it.
    dismissed: Option<(SourceLoc, Range<usize>)>,
    /// The target shown this frame.
    open: Option<Target>,
    /// Whether the pointer was over the card last frame: it then stays open
    /// although a press on it takes the focus from the editor.
    hovered: bool,
}

impl ErrorPopover {
    /// The error the popover shows, if it is open.
    pub fn open(&self) -> Option<&Target> {
        self.open.as_ref()
    }

    /// Close it (Esc) until the caret leaves the span.
    pub fn dismiss(&mut self) {
        if let Some(t) = self.open.take() {
            self.dismissed = Some((t.loc, t.span));
        }
        self.hovered = false;
    }

    /// Decide whether the popover is open this frame. `caret` is the
    /// (revision, caret) the idle time counts for (`None` without focus or
    /// with a selection), `typed` whether a key was pressed this frame and
    /// `target` the error under the caret. Returns the seconds until it
    /// opens, when it is waiting for the 400 ms.
    pub fn update(
        &mut self,
        now: f64,
        caret: Option<(u64, usize)>,
        typed: bool,
        target: Option<Target>,
    ) -> Option<f64> {
        if self.hovered && self.open.is_some() && !typed {
            return None;
        }
        self.hovered = false;
        if typed || caret != self.key {
            self.since = now;
            self.key = caret;
        }
        let Some(target) = target.filter(|_| caret.is_some()) else {
            self.dismissed = None;
            self.open = None;
            return None;
        };
        if self.dismissed.as_ref().is_some_and(|(loc, span)| *loc == target.loc && *span == target.span) {
            self.open = None;
            return None;
        }
        self.dismissed = None;
        let wait = self.since + IDLE_SECS - now;
        if wait > 1e-9 {
            self.open = None;
            return Some(wait);
        }
        self.open = Some(target);
        None
    }

    /// Draw the open popover below `anchor` (the span's rectangle), kept
    /// inside `bounds` (the editor pane). Returns the clicked button's action.
    pub fn show(&mut self, ctx: &egui::Context, anchor: Rect, bounds: Rect) -> Option<PopoverAction> {
        let target = self.open.clone()?;
        let p = palette_ctx(ctx);
        let mut action = None;
        let response = Area::new(Id::new("mips_editor_error_popover"))
            .order(Order::Foreground)
            .fixed_pos(pos2(anchor.left(), anchor.bottom() + GAP_PX * metrics::metrics_ctx(ctx).s))
            .constrain_to(bounds)
            .show(ctx, |ui| {
                let s = metrics(ui).s;
                let width = wb::metrics::text_w(ui, WIDTH_PX, false).min(bounds.width() - 24.0 * s).max(120.0);
                let margin = Margin::symmetric((10.0 * s).round() as i8, (8.0 * s).round() as i8);
                wb::popover_frame(&p, p.error).inner_margin(margin).show(ui, |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing = egui::vec2(6.0 * s, 6.0 * s);
                    let mut job = LayoutJob::default();
                    job.wrap.max_width = width;
                    let strong = text::font_weighted(ui, TypeRole::Body, Weight::SemiBold);
                    job.append(&target.message, 0.0, text::format_with(strong, TypeRole::Body, p.error));
                    if let (Some(_), Some(line)) = (&target.fix, target.defined_on) {
                        job.append(&format!(" (line {line})"), 0.0, text::format(ui, TypeRole::Body, p.ink));
                    }
                    ui.label(job);
                    ui.horizontal(|ui| {
                        if let Some(fix) = &target.fix {
                            let label = format!("Change to {}", fix.replacement);
                            let change = WbButton::new(&label).kind(ButtonKind::Primary).size(ButtonSize::Mini);
                            if change.show(ui).clicked() {
                                action = Some(PopoverAction::Change(fix.clone()));
                            }
                        }
                        let show = WbButton::new("Show in Problems").kind(ButtonKind::Secondary).size(ButtonSize::Mini);
                        if show.show(ui).clicked() {
                            action = Some(PopoverAction::ShowInProblems(target.loc));
                        }
                    });
                });
            });
        self.hovered = response.response.contains_pointer() && action.is_none();
        if action.is_some() {
            self.open = None;
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(line: u32) -> Target {
        Target {
            loc: SourceLoc::new(0, line),
            span: 4..7,
            message: "label 'fac' is not defined - did you mean 'fact'?".into(),
            fix: None,
            defined_on: None,
        }
    }

    #[test]
    fn opens_after_400_ms_without_keys() {
        let mut pop = ErrorPopover::default();
        let caret = Some((1, 5));
        assert_eq!(pop.update(0.0, caret, false, Some(target(3))), Some(IDLE_SECS));
        assert!(pop.open().is_none());
        assert!(pop.update(0.2, caret, false, Some(target(3))).is_some_and(|w| (w - 0.2).abs() < 1e-9));
        assert_eq!(pop.update(0.4, caret, false, Some(target(3))), None);
        assert_eq!(pop.open(), Some(&target(3)));
        // Typing closes it and starts the wait again.
        assert!(pop.update(0.5, Some((2, 6)), true, Some(target(3))).is_some());
        assert!(pop.open().is_none());
        // Moving the caret also restarts the wait.
        pop.update(1.0, Some((2, 6)), false, Some(target(3)));
        assert!(pop.open().is_some());
        pop.update(1.1, Some((2, 5)), false, Some(target(3)));
        assert!(pop.open().is_none());
        // Without the focus (or with a selection) nothing opens.
        pop.update(5.0, None, false, Some(target(3)));
        assert!(pop.open().is_none());
    }

    #[test]
    fn esc_keeps_it_closed_until_the_caret_leaves_the_span() {
        let mut pop = ErrorPopover::default();
        let caret = Some((1, 5));
        pop.update(0.0, caret, false, Some(target(3)));
        pop.update(1.0, caret, false, Some(target(3)));
        assert!(pop.open().is_some());
        pop.dismiss();
        pop.update(2.0, caret, false, Some(target(3)));
        assert!(pop.open().is_none(), "dismissed");
        // The caret leaves the span, then comes back: it opens again after the wait.
        pop.update(2.1, Some((1, 20)), false, None);
        pop.update(2.2, caret, false, Some(target(3)));
        pop.update(2.7, caret, false, Some(target(3)));
        assert!(pop.open().is_some());
    }
}

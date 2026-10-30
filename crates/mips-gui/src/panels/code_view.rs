//! Run stage CODE view: the program as it runs, with the current line, hints and story.
//!
//! Transitional (HOOKS): the view wraps its own Listing ([`TextSegmentPanel`]),
//! so the Run stage shows the program, the PC and the breakpoints until R-CODE
//! builds the designed view (wave 5). Selection is kept as a source line:
//! clicking a row selects its line, and [`CodeViewPanel::select_loc`] selects
//! and reveals one.

pub mod hints;
pub mod lines;
pub mod paint;
pub mod story;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub mod ui_tests;

use super::text_segment::TextSegmentPanel;
use super::{PanelCtx, TabBadge};
use eframe::egui::{Ui, UiBuilder};
use mips_core::{Program, SourceLoc};
use std::sync::Arc;

/// The Code view of the Run stage.
#[derive(Default)]
pub struct CodeViewPanel {
    listing: TextSegmentPanel,
    /// The source line of the selected row.
    selected: Option<SourceLoc>,
    /// A line [`select_loc`](Self::select_loc) asked to reveal, the next time the
    /// view draws with a program.
    reveal: Option<SourceLoc>,
    /// The program last drawn (to map addresses to lines and back).
    program: Option<Arc<Program>>,
}

impl std::fmt::Debug for CodeViewPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodeViewPanel").field("selected", &self.selected).finish_non_exhaustive()
    }
}

impl CodeViewPanel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        self.follow_program(cx.machine.program.clone());
        // A reveal waits for a program to show it in.
        if self.program.is_some()
            && let Some(loc) = self.reveal.take()
            && let Some(addr) = self.address_of(loc)
        {
            // Scroll to the row and tint it (the Listing's reveal).
            cx.nav.text_addr = Some(addr);
        }
        // Leave the bottom inset free (the Compact console drawer covers it).
        let mut rect = ui.available_rect_before_wrap();
        rect.max.y = (rect.max.y - cx.chrome.bottom_inset.max(0.0)).max(rect.min.y);
        // Every selection the user makes in the Listing (click, arrow keys,
        // go-to box) is sent to the Inspector through `nav.inspect_addr`; that
        // is how a click is noticed, also on the row the Listing already has
        // selected (after `select_loc` chose another line).
        let pending = cx.nav.inspect_addr.take();
        ui.scope_builder(UiBuilder::new().max_rect(rect).id_salt("code_view"), |ui| self.listing.ui(ui, cx));
        match cx.nav.inspect_addr {
            Some(addr) => self.selected = self.line_of(addr),
            None => cx.nav.inspect_addr = pending,
        }
    }

    /// Note a newly loaded program: a selected line without code in it is dropped.
    fn follow_program(&mut self, program: Option<Arc<Program>>) {
        let same = match (&self.program, &program) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.program = program;
        if self.program.is_some() && self.selected.is_some_and(|loc| self.address_of(loc).is_none()) {
            self.selected = None;
        }
    }

    /// The first instruction a source line produced.
    fn address_of(&self, loc: SourceLoc) -> Option<u32> {
        self.program.as_deref()?.first_address_for_line(loc)
    }

    /// The source line of the instruction at `addr`.
    fn line_of(&self, addr: u32) -> Option<SourceLoc> {
        Some(self.program.as_deref()?.text_at(addr)?.loc)
    }

    /// The tab's badge (title suffix and mark).
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let _ = cx;
        None
    }

    /// Items drawn in the tab bar to the right of the tabs.
    pub fn tab_bar_accessory(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let _ = (ui, cx);
    }

    /// The source line of the selected row, if any.
    pub fn selected_loc(&self) -> Option<SourceLoc> {
        self.selected
    }

    /// Select (and reveal) the row of a source line; `None` clears the selection.
    pub fn select_loc(&mut self, loc: Option<SourceLoc>) {
        self.selected = loc;
        self.reveal = loc;
    }
}

#[cfg(test)]
mod hooks_tests {
    use super::*;
    use crate::panels::testing::paint::{Harness, loaded_machine, sample_program};

    fn draw(panel: &mut CodeViewPanel) -> impl FnMut(&mut Ui, &mut PanelCtx) + '_ {
        move |ui, cx| panel.ui(ui, cx)
    }

    #[test]
    fn select_loc_round_trips_and_reveals_the_row() {
        let program = sample_program();
        let entry = program.text[5].clone();
        let mut h = Harness::new(loaded_machine(program));
        let mut panel = CodeViewPanel::new();
        assert_eq!(panel.selected_loc(), None);
        h.frames(2, draw(&mut panel));
        panel.select_loc(Some(entry.loc));
        assert_eq!(panel.selected_loc(), Some(entry.loc));
        h.frames(1, draw(&mut panel));
        assert_eq!(panel.selected_loc(), Some(entry.loc), "still selected after drawing");
        assert_eq!(panel.reveal, None, "revealed once");
        assert_eq!(h.nav.text_addr, None, "the Listing consumed the reveal");
        panel.select_loc(None);
        assert_eq!(panel.selected_loc(), None);
    }

    #[test]
    fn clicking_a_row_selects_its_line() {
        let program = sample_program();
        let entry = program.text[3].clone();
        let mut h = Harness::new(loaded_machine(program));
        let mut panel = CodeViewPanel::new();
        h.frames(2, draw(&mut panel));
        h.click_text(&format!("{:#010x}", entry.addr), false, draw(&mut panel));
        h.frames(1, draw(&mut panel));
        assert_eq!(panel.selected_loc(), Some(entry.loc));
        assert_eq!(h.nav.inspect_addr, Some(entry.addr), "the click inspects the row, as in the Listing");
    }

    #[test]
    fn clicking_the_listings_row_again_after_select_loc_selects_it() {
        let program = sample_program();
        let (clicked, chosen) = (program.text[3].clone(), program.text[5].clone());
        let mut h = Harness::new(loaded_machine(program));
        let mut panel = CodeViewPanel::new();
        h.frames(2, draw(&mut panel));
        h.click_text(&format!("{:#010x}", clicked.addr), false, draw(&mut panel));
        h.frames(1, draw(&mut panel));
        assert_eq!(panel.selected_loc(), Some(clicked.loc));
        h.nav.inspect_addr = None;
        panel.select_loc(Some(chosen.loc));
        h.frames(1, draw(&mut panel));
        assert_eq!(panel.selected_loc(), Some(chosen.loc));
        assert_eq!(h.nav.inspect_addr, None, "a programmatic selection does not inspect");
        // The Listing still has the first row selected; clicking it again selects its line.
        h.click_text(&format!("{:#010x}", clicked.addr), false, draw(&mut panel));
        h.frames(1, draw(&mut panel));
        assert_eq!(panel.selected_loc(), Some(clicked.loc));
    }

    #[test]
    fn a_pending_inspection_passes_through_untouched() {
        let program = sample_program();
        let addr = program.text[2].addr;
        let mut h = Harness::new(loaded_machine(program));
        let mut panel = CodeViewPanel::new();
        h.nav.inspect_addr = Some(addr);
        h.frames(1, draw(&mut panel));
        assert_eq!(h.nav.inspect_addr, Some(addr), "left for the Inspector");
        assert_eq!(panel.selected_loc(), None, "not a selection made here");
    }

    #[test]
    fn a_reveal_waits_for_a_program() {
        let program = sample_program();
        let entry = program.text[5].clone();
        let mut h = Harness::new(mips_core::Machine::new(mips_core::MachineConfig::default()));
        let mut panel = CodeViewPanel::new();
        panel.select_loc(Some(entry.loc));
        h.frames(1, draw(&mut panel));
        assert_eq!(panel.reveal, Some(entry.loc), "nothing to reveal it in yet");
        h.machine = loaded_machine(program);
        h.frames(1, draw(&mut panel));
        assert_eq!((panel.reveal, panel.selected_loc()), (None, Some(entry.loc)));
    }

    #[test]
    fn a_new_program_drops_a_line_without_code() {
        let mut h = Harness::new(loaded_machine(sample_program()));
        let mut panel = CodeViewPanel::new();
        h.frames(1, draw(&mut panel));
        panel.select_loc(Some(SourceLoc::new(0, 9_999)));
        let program = sample_program();
        h.machine = loaded_machine(program);
        h.frames(1, draw(&mut panel));
        assert_eq!(panel.selected_loc(), None);
    }

    #[test]
    fn renders_without_a_program() {
        let mut h = Harness::new(mips_core::Machine::new(mips_core::MachineConfig::default()));
        let mut panel = CodeViewPanel::new();
        let text = h.frames(2, draw(&mut panel));
        assert!(text.contains("Assemble the program (F3)"), "{text}");
    }
}

//! Run Stack tab: call frames and the words of the stack.
//!
//! Transitional (HOOKS): the tab shows the Memory panel's stack view (one word
//! per row from `$sp` up, with `$fp`, the current frame and saved return
//! addresses marked) of its own [`MemoryPanel`], until B-STACK builds the
//! call frames (wave 5).

pub mod frames;
pub mod rows;

use super::memory::{self, MemoryPanel};
use super::registers::edit::EditEvent;
use super::{PanelCtx, TabBadge};
use eframe::egui::{RichText, Ui};

/// The Stack tab of the Run dock.
#[derive(Default)]
pub struct StackPanel {
    memory: MemoryPanel,
}

impl std::fmt::Debug for StackPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StackPanel").finish_non_exhaustive()
    }
}

impl StackPanel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        // "Show in Stack" lands here; the transitional list always starts at $sp.
        cx.nav.stack_addr = None;
        if !cx.can_edit_state() {
            // As the Memory tab does: no value editor stays open while the program runs.
            self.memory.handle_edit_event(ui, cx, EditEvent::Cancel);
        }
        if cx.machine.program.is_none() {
            ui.add_space(8.0);
            ui.label(RichText::new("Assemble the program (F3) to see its stack.").weak());
            return;
        }
        ui.push_id("stack", |ui| memory::stack::show(&mut self.memory, ui, cx));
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::testing::paint::{Harness, loaded_machine, sample_program};

    #[test]
    fn shows_the_stack_view_from_sp() {
        let mut h = Harness::new(loaded_machine(sample_program()));
        let mut panel = StackPanel::new();
        h.nav.stack_addr = Some(mips_core::layout::SP_INIT);
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("$sp = 0x7fffeffc") && text.contains("Offset") && text.contains("$sp+0"), "{text}");
        assert!(!text.contains("Words") && !text.contains("Bytes"), "no Memory view switch: {text}");
        assert_eq!(h.nav.stack_addr, None, "consumed");
    }

    #[test]
    fn says_what_to_do_without_a_program() {
        let mut h = Harness::new(mips_core::Machine::new(mips_core::MachineConfig::default()));
        let mut panel = StackPanel::new();
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("Assemble the program (F3) to see its stack."), "{text}");
    }
}

//! The Breakpoints button's tooltip, shared by the header and its More ▾
//! menu. (The old toolbar row is gone: the header draws every control, SS §6.)

use crate::menus::{BREAKPOINTS_LABEL, CLEAR_BREAKPOINTS_LABEL};

/// Glyphs the old toolbar typed (all present in egui's default fonts, which
/// lack most arrows and dingbats). Only the kit's glyph test still reads
/// them (`wb::tests::every_text_glyph_renders`).
#[cfg(test)]
pub mod icons {
    pub const ASSEMBLE: &str = "🛠";
    pub const RUN: &str = "⏵";
    pub const PAUSE: &str = "⏸";
    pub const STEP: &str = "⏭";
    /// Curved arrow over and down: past the call, to the next line.
    pub const STEP_OVER: &str = "⮩";
    /// Curved arrow up and back: out to the caller.
    pub const STEP_OUT: &str = "⮪";
    pub const STEP_BACK: &str = "⏮";
    pub const RESET: &str = "⟲";
    pub const SPEED: &str = "⏱";
    pub const SETTINGS: &str = "⛭";
    /// A breakpoint, in lists.
    pub const BREAKPOINT: &str = "⏺";
    /// Remove an item from a list.
    pub const REMOVE: &str = "🗙";
}

/// Hover text of the breakpoint counter.
pub fn breakpoints_tooltip() -> String {
    format!(
        "Breakpoints set. Click to list them (Run › {}); Run › {} removes them all.",
        BREAKPOINTS_LABEL.trim_end_matches('…'),
        CLEAR_BREAKPOINTS_LABEL
    )
}

#[cfg(test)]
mod tests {
    /// Tooltips name menu items exactly as the menus label them.
    #[test]
    fn the_breakpoint_counter_names_real_menu_items() {
        let tip = super::breakpoints_tooltip();
        assert!(tip.contains("Run › Clear all breakpoints removes them"), "{tip}");
        assert!(tip.contains("Run › Breakpoints"), "{tip}");
    }
}

//! The Welcome window shown on first run.

use crate::notify::{NoticeBuilder, NoticeKind};
use crate::theme::palette;
use eframe::egui::{self, Id, RichText};

/// What the user picked in the welcome window. `GettingStarted`,
/// `OpenExample` and `Reference` are today's choices; DIALOGS-B stops emitting
/// them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WelcomeChoice {
    /// Show the Examples tab.
    OpenExamples,
    /// Close and start writing.
    Start,
    GettingStarted,
    OpenExample(usize),
    Reference,
}

/// Quick-start tips shown on first run.
pub const WELCOME_TIPS: [(&str, &str); 6] = [
    ("Write or open a program.", "File › Examples has ready-made programs, each explaining what it teaches."),
    (
        "Assemble with F3.",
        "Your code becomes machine code in the Text Segment. Errors appear in Messages: click one to jump to the line.",
    ),
    (
        "Run with F5 or step with F7.",
        "Watch the Registers (changed values are highlighted), Memory and the Console as each instruction \
         executes. F10 steps over a function call, F11 steps out of the current function.",
    ),
    ("Step back with F8.", "Undo instructions one at a time, so you can experiment freely."),
    ("Set breakpoints.", "Click next to a line number in the editor, or press F9, to make execution stop there."),
    (
        "Look things up.",
        "The Reference tab explains every instruction, pseudo-instruction, directive and syscall; the \
         Instruction Inspector shows how an instruction is encoded in binary.",
    ),
];

/// Hover text of the welcome window's "show on startup" checkbox, naming the
/// Help menu item exactly.
pub fn reopen_hint() -> String {
    format!("You can reopen it any time from Help › {}.", crate::menus::WELCOME_TIPS_LABEL)
}

/// The welcome window (while `open`); returns the user's choice.
pub fn welcome_window(ctx: &egui::Context, open: &mut bool, wcx: &mut super::WindowCtx) -> Option<WelcomeChoice> {
    // The example offered as a first program.
    let examples = crate::examples::EXAMPLES;
    let example = examples
        .iter()
        .position(|e| e.file_name == "hello.asm")
        .or((!examples.is_empty()).then_some(0))
        .map(|i| (i, examples[i].title));
    let show_on_startup = &mut wcx.settings.show_welcome;
    let mut choice = None;
    let mut close = false;
    egui::Window::new("Welcome to the MIPS Assembly Simulator")
        .id(Id::new("mips-welcome"))
        .open(open)
        .collapsible(false)
        .resizable(false)
        .default_width(460.0)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            let p = palette(ui);
            ui.label("Write MIPS32 assembly, then watch it execute one instruction at a time.");
            ui.add_space(6.0);
            for (i, (title, text)) in WELCOME_TIPS.iter().enumerate() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("{}.", i + 1)).strong().color(p.info));
                    ui.label(RichText::new(*title).strong());
                    ui.label(*text);
                });
                ui.add_space(2.0);
            }
            ui.add_space(6.0);
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button("Getting started guide")
                    .on_hover_text("Open the beginner's guide in the Reference tab.")
                    .clicked()
                {
                    choice = Some(WelcomeChoice::GettingStarted);
                    close = true;
                }
                if let Some((index, title)) = example
                    && ui
                        .button(format!("Open \"{title}\""))
                        .on_hover_text("Load this example into the editor.")
                        .clicked()
                {
                    choice = Some(WelcomeChoice::OpenExample(index));
                    close = true;
                }
                if ui.button("Instruction reference").clicked() {
                    choice = Some(WelcomeChoice::Reference);
                    close = true;
                }
                if ui.button("Start coding").clicked() {
                    close = true;
                }
            });
            ui.add_space(4.0);
            ui.checkbox(show_on_startup, "Show this window when the simulator starts").on_hover_text(reopen_hint());
        });
    if close {
        *open = false;
    }
    choice
}

/// The session-restore toast for a restored draft.
pub fn restored_draft_notice(name: &str, time: Option<String>) -> NoticeBuilder {
    // stub → DIALOGS-B
    let title = format!("Restored your unsaved changes to {name}");
    match time {
        Some(time) => NoticeBuilder::new(NoticeKind::Info, title).detail(format!("from {time}")),
        None => NoticeBuilder::new(NoticeKind::Info, title),
    }
}

/// The session-restore toast for a file that could not be reopened.
pub fn reopen_failed_notice(path: &str, err: Option<&str>) -> NoticeBuilder {
    // stub → DIALOGS-B
    let title = format!("Could not reopen {path}");
    match err {
        Some(err) => NoticeBuilder::new(NoticeKind::Warning, title).detail(err.to_string()),
        None => NoticeBuilder::new(NoticeKind::Warning, title),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reopen_hint_names_the_help_menu_item() {
        assert_eq!(reopen_hint(), "You can reopen it any time from Help › Welcome tips.");
    }
}

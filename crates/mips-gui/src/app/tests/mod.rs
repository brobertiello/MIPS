//! Tests of the app shell, by topic (each file is owned by one package, PLAN §3). This file holds the
//! headless `Harness` and the helpers the topic files share.

use super::*;
use crate::breakpoint_list::SavedBreakpoint;
use crate::commands::{Command, EditorCommand, FontChange, SettingToggle};
use crate::dialogs::{PendingOp, PromptChoice, SyscallDialog};
use crate::document::Document;
use crate::examples::{EXAMPLES, default_program};
use crate::export::ExportKind;
use crate::files::LineEnding;
use crate::notify::Notifier;
use crate::panels::testing::TestCtx;
use crate::panels::{Action, LogEntry, LogKind, Panels, RefTarget, Tab, console, editor};
use crate::persist::{self, KEY_SESSION, Session};
use crate::status_bar::{self, Note};
use crate::workbench::Viewer;
use eframe::egui::{self, Pos2, Rect, Vec2};
use egui_dock::TabViewer;
use mips_core::IoRequest;
use mips_core::layout::SP_INIT;
use mips_core::{Halt, SourceLoc, Status};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

pub mod assemble;
pub mod breakpoints;
pub mod files;
pub mod finish;
pub mod integration;
pub mod layout;
pub mod run;
pub mod shell;
pub mod windows;

/// A headless app plus the context and frame to drive it.
struct Harness {
    ctx: egui::Context,
    frame: eframe::Frame,
    app: MipsApp,
    time: f64,
}

impl Harness {
    /// A fresh app with the Welcome window closed (it is modal and would block
    /// every shortcut, D61); [`Harness::with_welcome`] keeps it open.
    fn new() -> Self {
        let mut h = Self::with_welcome();
        h.app.shell.windows.show_welcome = false;
        h
    }

    /// A fresh app as it starts for a user: the Welcome window open.
    fn with_welcome() -> Self {
        let ctx = egui::Context::default();
        let app = MipsApp::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        Self { ctx, frame: eframe::Frame::_new_kittest(), app, time: 0.0 }
    }

    /// Run one frame with these input events; returns the viewport commands sent.
    fn frame_with(&mut self, events: Vec<egui::Event>, edit: impl FnOnce(&mut egui::RawInput)) -> FrameOut {
        self.time += 1.0 / 60.0;
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 900.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        edit(&mut input);
        let (app, frame) = (&mut self.app, &mut self.frame);
        eframe::App::raw_input_hook(app, &self.ctx, &mut input);
        let mut out = self.ctx.run_ui(input, |ui| eframe::App::ui(app, ui, frame));
        out.textures_delta.clear();
        let commands = out.viewport_output.values().flat_map(|v| v.commands.iter().cloned()).collect();
        FrameOut { commands }
    }

    fn frame(&mut self) -> FrameOut {
        self.frame_with(Vec::new(), |_| {})
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame();
        }
    }
}

struct FrameOut {
    commands: Vec<egui::ViewportCommand>,
}

/// Lines: 1 `.text`, 2 `main: li`, 3 `addi`, 4 comment, 5 `li $v0, 10`, 6 `syscall`.
const PROGRAM: &str = "        .text\nmain:   li $t0, 5\n        addi $t0, $t0, 1\n        # nothing to run here\n        \
                       li $v0, 10\n        syscall\n";

impl Harness {
    /// An app editing `src` (not assembled yet), with the welcome window closed.
    fn with_source(src: &str) -> Self {
        let mut h = Self::new();
        h.app.shell.windows.show_welcome = false;
        h.app.shell.example_name = None;
        h.app.doc = Document::new(src.to_string(), None);
        h.frame();
        h
    }

    /// Queue an action and run the frame that handles it.
    fn act(&mut self, action: Action) {
        self.app.actions.push(action);
        self.frame();
    }

    /// The status note shown now.
    fn status_note(&self) -> Option<Note> {
        self.app.shell.notifier.status_note(self.time)
    }

    /// Put the editor's text cursor on a line (as clicking a message does).
    fn put_cursor_on_line(&mut self, line: u32) {
        self.act(Action::GotoSource(SourceLoc::new(0, line)));
        self.frames(2);
        assert_eq!(self.app.editor_cursor().map(|(l, _)| l), Some(line), "editor cursor placed");
    }
}

fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

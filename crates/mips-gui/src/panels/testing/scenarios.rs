//! Busy-state scenarios for render and audit tests (PLAN §3 C19, INTEGRATION).
//!
//! Every scenario drives the real app headlessly ([`ScenarioApp`]: a
//! `MipsApp` in an egui context, frames like the app's own) through the
//! commands a user gives: open or type a program, assemble, step, run, pause,
//! rewind. Nothing is hand-faked: the machine, the document, the build report,
//! the log and the run view are what the app made of it. [`scenario`] hands
//! that state out as a [`TestCtx`] for panel tests; [`scenario_app`] keeps the
//! whole app for full-frame renders and audits (the POLISH packages).
//!
//! Each builder checks that it reached its state, so a scenario that drifts
//! fails loudly instead of rendering something else.

use super::TestCtx;
use crate::app::MipsApp;
use crate::document::Document;
use crate::panels::log::MAX_LOG_ENTRIES;
use crate::panels::{Action, LogKind, Tab};
use crate::run_state::{LastStop, Phase, STUCK_REPEATS, Stop};
use crate::workbench::{LayoutMode, Stage};
use eframe::egui::{self, Pos2, Rect, Vec2, vec2};
use mips_core::{Halt, SourceLoc, Status};
use std::path::PathBuf;

/// A busy state to render.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scenario {
    /// Write: the factorial example with unsaved edits and the caret in it.
    WriteEditing,
    /// Write: a new, empty document (the start chooser).
    WriteEmpty,
    /// Write: a 3,000-line program.
    WriteLarge,
    /// Write: a file stored as UTF-16 (the converted-encoding notice).
    WriteEncoding,
    /// Assemble: a clean build.
    AssembleOk,
    /// Assemble: a build with warnings (the Report in front): one from the
    /// assembler (`.ent`) and one unused-label lint, two in every count (R89).
    AssembleWarnings,
    /// Assemble: the source changed since the build.
    AssembleStale,
    /// Assemble: the failure view.
    AssembleFailed,
    /// Assemble: an `.include`d file that cannot be read.
    AssembleIncludeMissing,
    /// Run: paused after a few steps.
    RunPaused,
    /// Run: running at full speed (live views).
    RunLive,
    /// Run: waiting for console input.
    RunWaitingForInput,
    /// Run: paused at a breakpoint.
    RunBreakpoint,
    /// Run: exited with code 0.
    RunFinished,
    /// Run: ran past the last instruction.
    RunDroppedOff,
    /// Run: stopped by an unaligned load.
    RunMemFault,
    /// Run: stopped by an arithmetic overflow.
    RunOverflow,
    /// Run: stopped by a trap.
    RunTrap,
    /// Run: stopped by a `break`.
    RunBreak,
    /// Run: stopped by a jump into data.
    RunBadJump,
    /// Run: stopped by an unknown syscall.
    RunInvalidSyscall,
    /// Run: paused inside the exception handler.
    RunHandler,
    /// Run: a handler that returns to the same faulting instruction, paused.
    RunStuck,
    /// Run: rewound into the recorded history.
    RunRewound,
    /// Run: the Messages log at its cap (the oldest entries dropped).
    RunCappedLog,
    /// Run, Compact (1024 × 768): a read waits, so the console drawer is open.
    CompactDrawerOpen,
}

impl Scenario {
    /// Every scenario.
    pub const ALL: [Scenario; 26] = [
        Scenario::WriteEditing,
        Scenario::WriteEmpty,
        Scenario::WriteLarge,
        Scenario::WriteEncoding,
        Scenario::AssembleOk,
        Scenario::AssembleWarnings,
        Scenario::AssembleStale,
        Scenario::AssembleFailed,
        Scenario::AssembleIncludeMissing,
        Scenario::RunPaused,
        Scenario::RunLive,
        Scenario::RunWaitingForInput,
        Scenario::RunBreakpoint,
        Scenario::RunFinished,
        Scenario::RunDroppedOff,
        Scenario::RunMemFault,
        Scenario::RunOverflow,
        Scenario::RunTrap,
        Scenario::RunBreak,
        Scenario::RunBadJump,
        Scenario::RunInvalidSyscall,
        Scenario::RunHandler,
        Scenario::RunStuck,
        Scenario::RunRewound,
        Scenario::RunCappedLog,
        Scenario::CompactDrawerOpen,
    ];

    /// The stage the scenario shows.
    pub fn stage(self) -> Stage {
        use Scenario::*;
        match self {
            WriteEditing | WriteEmpty | WriteLarge | WriteEncoding => Stage::Write,
            AssembleOk | AssembleWarnings | AssembleStale | AssembleFailed | AssembleIncludeMissing => Stage::Assemble,
            _ => Stage::Run,
        }
    }

    /// The window size it is built at (the board sizes).
    pub fn size(self) -> Vec2 {
        match self {
            Scenario::CompactDrawerOpen => vec2(1024.0, 768.0),
            _ => vec2(1440.0, 900.0),
        }
    }

    /// The layout mode of that window.
    pub fn mode(self) -> LayoutMode {
        LayoutMode::of(self.size().x)
    }

    /// A short name for files and messages ("run_stuck").
    pub fn name(self) -> String {
        let debug = format!("{self:?}");
        let mut out = String::new();
        for (i, c) in debug.chars().enumerate() {
            if c.is_ascii_uppercase() && i > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        }
        out
    }
}

/// The real app in a scenario's state, with the context it runs in.
pub struct ScenarioApp {
    pub ctx: egui::Context,
    pub app: MipsApp,
    pub size: Vec2,
    frame: eframe::Frame,
    time: f64,
}

impl ScenarioApp {
    /// A fresh app (Welcome closed) in a `size` window, showing `src` as an
    /// untitled document.
    fn new(size: Vec2, src: &str) -> Self {
        let ctx = egui::Context::default();
        let mut app = MipsApp::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        app.shell.windows.show_welcome = false;
        app.shell.notifier = Default::default();
        app.shell.example_name = None;
        app.doc = Document::new(src.to_string(), None);
        let mut s = Self { ctx, app, size, frame: eframe::Frame::_new_kittest(), time: 0.0 };
        s.frame();
        s
    }

    /// Run one frame of the app; returns its output.
    pub fn frame(&mut self) -> egui::FullOutput {
        self.time += 1.0 / 60.0;
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.time),
            ..Default::default()
        };
        let (app, frame) = (&mut self.app, &mut self.frame);
        eframe::App::raw_input_hook(app, &self.ctx, &mut input);
        let mut out = self.ctx.run_ui(input, |ui| eframe::App::ui(app, ui, frame));
        out.textures_delta.clear();
        out
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame();
        }
    }

    /// Queue an action and run the frame that handles it.
    fn act(&mut self, action: Action) {
        self.app.actions.push(action);
        self.frame();
    }

    /// Assemble, show Run and run at full speed for a few frames.
    fn run_to_stop(&mut self) {
        self.app.settings.run_speed = 0;
        self.act(Action::Assemble);
        self.act(Action::SwitchStage(Stage::Run));
        self.act(Action::Run);
        self.frames(4);
    }

    fn phase(&self) -> &Phase {
        &self.app.run_view.situation.phase
    }

    /// Close every toast, as full-app shots do (R45).
    pub fn dismiss_toasts(&mut self) {
        let ids: Vec<u64> = self.app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            self.app.shell.notifier.dismiss(id);
        }
    }
}

/// Lines: 1 `.text`, 2 `main: li`, 3 `addi`, 4 comment, 5 `li $v0, 10`, 6 `syscall`.
const PROGRAM: &str = "        .text\nmain:   li $t0, 5\n        addi $t0, $t0, 1\n        # nothing to run here\n        li $v0, 10\n        syscall\n";

/// `main` calls the recursive `fact(4)`.
const FACT: &str = "        .text\nmain:   li   $a0, 4\n        jal  fact\n        move $s0, $v0\n        li   $v0, 10\n        \
                    syscall\nfact:   addi $sp, $sp, -8\n        sw   $ra, 4($sp)\n        sw   $a0, 0($sp)\n        \
                    li   $v0, 1\n        blez $a0, done\n        addi $a0, $a0, -1\n        jal  fact\n        \
                    lw   $a0, 0($sp)\n        mul  $v0, $v0, $a0\ndone:   lw   $ra, 4($sp)\n        \
                    addi $sp, $sp, 8\n        jr   $ra\n";

/// Reads an integer, then exits.
const READ: &str =
    "        .text\nmain:   li $v0, 5\n        syscall\n        move $t0, $v0\n        li $v0, 10\n        syscall\n";

/// An overflow whose handler skips the faulting instruction.
const HANDLED: &str = "        .text\nmain:   li $t0, 0x7fffffff\n        addi $t0, $t0, 1\n        li $v0, 10\n        \
                       syscall\n        .ktext 0x80000180\n        mfc0 $k0, $14\n        addi $k0, $k0, 4\n        \
                       mtc0 $k0, $14\n        eret\n";

/// A handler that returns to the same overflowing `addi` every time.
const STUCK: &str = "        .text\nmain:   li $t0, 0x7fffffff\nloop:   addi $t1, $t0, 1\n        j loop\n        \
                     .ktext 0x80000180\n        eret\n";

/// An endless loop (the live views).
const SPIN: &str =
    "        .text\nmain:   li $t0, 0\nspin:   addi $t0, $t0, 1\n        sw $t0, 0($gp)\n        j spin\n";

/// A folder of this process for the scenario's files.
fn scratch_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mips-gui-scenario-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch folder");
    dir
}

/// The app in scenario `s`.
pub fn scenario_app(s: Scenario) -> ScenarioApp {
    use Scenario::*;
    let size = s.size();
    let mut a = match s {
        WriteEditing => {
            let source = crate::examples::EXAMPLES.iter().find(|e| e.file_name == "factorial.asm").expect("example");
            let mut a = ScenarioApp::new(size, source.source);
            a.app.doc.text.push_str("\n# a note typed just now\n");
            a.app.doc.mark_edited();
            a.act(Action::GotoSource(SourceLoc::new(0, 12)));
            a.frames(2);
            assert!(a.app.doc.dirty);
            a
        }
        WriteEmpty => {
            let mut a = ScenarioApp::new(size, PROGRAM);
            a.act(Action::NewFile);
            assert!(a.app.doc.text.is_empty());
            a
        }
        WriteLarge => {
            let mut src = String::from("        .text\nmain:   li $t0, 0\n");
            for i in 0..3_000 {
                src.push_str(&format!("        addi $t0, $t0, {}  # line {}\n", i % 7, i + 3));
            }
            src.push_str("        li $v0, 10\n        syscall\n");
            let a = ScenarioApp::new(size, &src);
            assert!(a.app.doc.text.lines().count() > 3_000);
            a
        }
        WriteEncoding => {
            let path = scratch_dir("encoding").join("utf16.asm");
            let mut bytes = vec![0xFF, 0xFE];
            bytes.extend(PROGRAM.encode_utf16().flat_map(u16::to_le_bytes));
            std::fs::write(&path, bytes).expect("utf-16 file");
            let mut a = ScenarioApp::new(size, "");
            a.act(Action::OpenPath(path));
            assert_ne!(a.app.doc.encoding, mips_core::syscalls::TextEncoding::Utf8);
            a
        }
        AssembleOk => {
            let mut a = ScenarioApp::new(size, FACT);
            a.act(Action::Assemble);
            assert!(a.app.machine.program.is_some() && a.app.doc.diagnostics.is_empty());
            a
        }
        AssembleWarnings => {
            let src = format!("        .ent main\n{PROGRAM}        .data\nunused: .word 7\n");
            let mut a = ScenarioApp::new(size, &src);
            a.act(Action::Assemble);
            assert!(a.app.machine.program.is_some() && !a.app.doc.diagnostics.is_empty(), "a warning");
            assert!(!a.app.doc.live.lints.is_empty(), "an unused label");
            a
        }
        AssembleStale => {
            let mut a = ScenarioApp::new(size, FACT);
            a.act(Action::Assemble);
            a.app.doc.text.push_str("        nop\n");
            a.app.doc.mark_edited();
            a.frame();
            assert!(a.app.doc.needs_assemble());
            a
        }
        AssembleFailed => {
            let mut a = ScenarioApp::new(size, "main:   addi $t0, $t0\n        li $v0, 10\n        sycall\n");
            a.act(Action::Assemble);
            assert!(a.app.machine.program.is_none() && a.app.doc.diagnostics.iter().any(|d| d.is_error()));
            a
        }
        AssembleIncludeMissing => {
            let dir = scratch_dir("include");
            let src = format!("        .include \"missing_macros.asm\"\n{PROGRAM}");
            let mut a = ScenarioApp::new(size, &src);
            a.app.doc = Document::new(src, Some(dir.join("main.asm")));
            a.act(Action::Assemble);
            let failed = a.app.doc.last_build.as_ref().is_some_and(|b| !b.include_failures.is_empty());
            assert!(failed, "the include is missing");
            a
        }
        RunPaused => {
            let mut a = ScenarioApp::new(size, FACT);
            a.act(Action::Assemble);
            a.act(Action::SwitchStage(Stage::Run));
            for _ in 0..6 {
                a.act(Action::Step);
            }
            assert_eq!(a.phase(), &Phase::Paused);
            a
        }
        RunLive => {
            let mut a = ScenarioApp::new(size, SPIN);
            a.run_to_stop();
            assert!(a.app.run.running && a.app.run_view.live, "running live");
            a
        }
        RunWaitingForInput => {
            let mut a = ScenarioApp::new(size, READ);
            a.run_to_stop();
            assert!(matches!(a.phase(), Phase::Waiting(_)));
            a
        }
        RunBreakpoint => {
            let mut a = ScenarioApp::new(size, FACT);
            a.app.settings.run_speed = 0;
            a.act(Action::Assemble);
            a.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, 10)));
            a.act(Action::SwitchStage(Stage::Run));
            a.act(Action::Run);
            a.frames(4);
            assert!(matches!(a.app.run_view.last, LastStop::Breakpoint { .. }), "{:?}", a.app.run_view.last);
            a
        }
        RunFinished => {
            let mut a = ScenarioApp::new(size, FACT);
            a.run_to_stop();
            assert_eq!(a.app.machine.status, Status::Halted(Halt::Exited { code: 0 }));
            a
        }
        RunDroppedOff => {
            let mut a = ScenarioApp::new(size, "main:   li $t0, 1\n        addi $t0, $t0, 2\n");
            a.run_to_stop();
            assert_eq!(a.phase(), &Phase::DroppedOff);
            a
        }
        RunMemFault => {
            stopped(size, "main:   li $t0, 1\n        lw $t1, 0($t0)\n", |s| matches!(s, Stop::MemFault { .. }))
        }
        RunOverflow => stopped(size, "main:   li $t0, 0x7fffffff\n        addi $t0, $t0, 1\n", |s| {
            matches!(s, Stop::Overflow { .. })
        }),
        RunTrap => stopped(size, "main:   li $t0, 3\n        teq $t0, $t0\n", |s| matches!(s, Stop::Trap { .. })),
        RunBreak => stopped(size, "main:   li $t0, 3\n        break 1\n", |s| matches!(s, Stop::Break { .. })),
        RunBadJump => stopped(size, "main:   la $t0, buf\n        jr $t0\n        .data\nbuf:    .word 0\n", |s| {
            matches!(s, Stop::BadJump { .. })
        }),
        RunInvalidSyscall => {
            stopped(size, "main:   li $v0, 99\n        syscall\n", |s| matches!(s, Stop::InvalidSyscall { .. }))
        }
        RunHandler => {
            let mut a = ScenarioApp::new(size, HANDLED);
            a.act(Action::Assemble);
            a.act(Action::SwitchStage(Stage::Run));
            for _ in 0..10 {
                if a.app.machine.cpu.pc >= 0x8000_0000 {
                    break;
                }
                a.act(Action::Step);
            }
            a.frame();
            assert!(a.app.run_view.situation.overlays.in_handler.is_some(), "in the handler");
            a
        }
        RunStuck => {
            let mut a = ScenarioApp::new(size, STUCK);
            a.run_to_stop();
            a.act(Action::Pause);
            a.frame();
            let e = a.app.run_view.last_exception.expect("exceptions");
            assert!(e.handled && e.repeats >= STUCK_REPEATS, "stuck: {e:?}");
            a
        }
        RunRewound => {
            let mut a = ScenarioApp::new(size, FACT);
            a.act(Action::Assemble);
            a.act(Action::SwitchStage(Stage::Run));
            for _ in 0..20 {
                a.act(Action::Step);
            }
            a.act(Action::RewindTo(8));
            a.frame();
            assert!(a.app.run_view.situation.overlays.rewound.is_some(), "rewound");
            a
        }
        RunCappedLog => {
            let mut a = ScenarioApp::new(size, FACT);
            a.act(Action::Assemble);
            a.act(Action::SwitchStage(Stage::Run));
            a.act(Action::Step);
            for i in 0..MAX_LOG_ENTRIES + 1_500 {
                let kind = if i % 5 == 0 { LogKind::Warning } else { LogKind::Info };
                a.app.log.push(kind, format!("Message {i}: stepping through fact"));
            }
            a.act(Action::Focus(Tab::Messages));
            assert!(a.app.log.dropped > 0, "capped");
            a
        }
        CompactDrawerOpen => {
            let mut a = ScenarioApp::new(size, READ);
            a.run_to_stop();
            a.frame();
            assert_eq!(a.app.workbench.mode, LayoutMode::Compact);
            assert!(a.app.workbench.drawer_open, "the drawer opened for the read");
            a
        }
    };
    a.frame();
    assert_eq!(a.app.workbench.stage, s.stage(), "{s:?}");
    a
}

/// Assemble and run `src` until it stops with an error that `is` accepts.
fn stopped(size: Vec2, src: &str, is: impl Fn(&Stop) -> bool) -> ScenarioApp {
    let mut a = ScenarioApp::new(size, src);
    a.run_to_stop();
    match a.phase() {
        Phase::Stopped(stop) if is(stop) => {}
        other => panic!("{src:?} did not stop as expected: {other:?}"),
    }
    a
}

/// The panel state of a scenario.
pub fn scenario(s: Scenario) -> TestCtx {
    let MipsApp { machine, doc, settings, log, run, run_view, nav, actions, shell, .. } = scenario_app(s).app;
    TestCtx {
        machine,
        doc,
        settings,
        log,
        run,
        nav,
        actions,
        ui: shell.frame_ui,
        run_view,
        breakpoints: shell.breakpoints,
        chrome: shell.chrome,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::{PanelCtx, Panels};

    /// Every scenario builds (each builder checks its state), renders as the
    /// whole app, and its panel state renders every tab of its stage.
    #[test]
    fn every_scenario_renders() {
        for s in Scenario::ALL {
            let mut a = scenario_app(s);
            let out = a.frame();
            assert!(!out.shapes.is_empty(), "{s:?} painted");
            assert_eq!(a.app.workbench.mode, s.mode(), "{s:?}");

            let mut t = scenario(s);
            let ctx = egui::Context::default();
            super::super::install(&ctx);
            let mut panels = Panels::new();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                for tab in Tab::ALL.into_iter().filter(|t| t.stage() == s.stage()) {
                    let rect = Rect::from_min_size(Pos2::ZERO, vec2(900.0, 560.0));
                    let mut cx = PanelCtx {
                        machine: &mut t.machine,
                        doc: &mut t.doc,
                        settings: &mut t.settings,
                        log: &mut t.log,
                        run: &t.run,
                        nav: &mut t.nav,
                        actions: &mut t.actions,
                        stage: s.stage(),
                        mode: s.mode(),
                        ui: &t.ui,
                        run_view: &t.run_view,
                        breakpoints: &t.breakpoints,
                        chrome: &mut t.chrome,
                    };
                    ui.scope_builder(egui::UiBuilder::new().max_rect(rect).id_salt(tab), |ui| {
                        panels.tab_ui(tab, ui, &mut cx);
                    });
                }
            });
            out.textures_delta.clear();
        }
    }

    #[test]
    fn scenario_names_are_snake_case() {
        assert_eq!(Scenario::RunStuck.name(), "run_stuck");
        assert_eq!(Scenario::CompactDrawerOpen.name(), "compact_drawer_open");
        assert_eq!(Scenario::ALL.iter().filter(|s| s.stage() == Stage::Write).count(), 4);
        assert_eq!(Scenario::CompactDrawerOpen.mode(), LayoutMode::Compact);
    }
}

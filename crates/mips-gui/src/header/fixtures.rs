//! Hand-built inputs for the header and stage-model tests and shots (PLAN
//! SHELL-HEADER: every `StageInputs`, `RunControls` and build is made by
//! hand; nothing calls `Document` methods or `run_controls()`).

use super::{HeaderCtx, HeaderLayout, StageInputs, show_layout, stage_greying};
use crate::appearance::{self, StyleKey};
use crate::breakpoint_list::BreakpointBook;
use crate::build_report::{BuildReport, BuildStats, IncludeFailure, MixKind, Outcome};
use crate::commands::{Command, UiState};
use crate::document::Document;
use crate::menus::MenuCtx;
use crate::panels::Action;
use crate::run_controls::{
    BACK_HISTORY_OFF_NOTE, BACK_NOTHING_NOTE, Ctl, Primary, PrimaryKind, PrimaryStyle, RunControls,
};
use crate::run_state::RunView;
use crate::settings::{Settings, ThemeChoice};
use crate::status_bar::Note;
use crate::workbench::{LayoutMode, Stage, Workbench};
use crate::{assemble_stage, write_stage};
use eframe::egui::{self, Frame, Panel, RawInput, Rect, pos2, vec2};
use mips_core::program::SourceFile;
use mips_core::{AsmOptions, Diagnostic, Machine, MachineConfig, Program, SourceLoc};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A small program with `main` at the start of `.text` (fact.asm on the boards).
pub const FACT: &str = "\
.data
prompt: .asciiz \"n = \"
.text
main:
    li   $a0, 5
    jal  fact
    move $a0, $v0
    li   $v0, 1
    syscall
    li   $v0, 10
    syscall
fact:
    addi $sp, $sp, -8
    sw   $ra, 4($sp)
    sw   $a0, 0($sp)
    li   $v0, 1
    blez $a0, done
    addi $a0, $a0, -1
    jal  fact
    lw   $a0, 0($sp)
    mul  $v0, $a0, $v0
done:
    lw   $ra, 4($sp)
    addi $sp, $sp, 8
    jr   $ra
";

/// The fixed "now" of the fixtures.
pub fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_760_000_000)
}

/// The time of the fixtures' last build (two minutes before [`now`]).
pub fn built_at() -> SystemTime {
    now() - Duration::from_secs(120)
}

/// `FACT` assembled.
pub fn fact_program() -> Arc<Program> {
    Arc::new(mips_core::assemble(FACT, &AsmOptions::default()).expect("the fixture program assembles"))
}

/// A build report made by hand.
pub fn report(
    outcome: Outcome,
    revision: u64,
    files: &[&str],
    diagnostics: Vec<Diagnostic>,
    program: Option<Arc<Program>>,
) -> BuildReport {
    BuildReport {
        when: built_at(),
        took: Duration::from_millis(3),
        revision,
        file_name: files[0].to_string(),
        files: files.iter().map(|n| SourceFile { name: (*n).to_string(), path: None }).collect(),
        outcome,
        diagnostics,
        program,
        symbols: Vec::new(),
        data_items: Vec::new(),
        stats: BuildStats::default(),
        mix: [
            (MixKind::ArithLogic, 0),
            (MixKind::LoadStore, 0),
            (MixKind::BranchJump, 0),
            (MixKind::Syscall, 0),
            (MixKind::Float, 0),
        ],
        errors: Vec::new(),
        include_failures: Vec::new(),
    }
}

/// `n` warnings on lines 1, 2, …
pub fn warnings(n: usize) -> Vec<Diagnostic> {
    (0..n).map(|i| Diagnostic::warning(SourceLoc::new(0, i as u32 + 1), "a warning")).collect()
}

/// `n` errors on lines 10, 11, …
pub fn errors(n: usize) -> Vec<Diagnostic> {
    (0..n).map(|i| Diagnostic::error(SourceLoc::new(0, i as u32 + 10), "an error")).collect()
}

/// Every value `StageInputs` borrows or holds, owned.
pub struct Fixture {
    pub doc: Document,
    pub settings: Settings,
    pub machine: Machine,
    pub ui: UiState,
    pub run_view: RunView,
    pub breakpoints: BreakpointBook,
    pub workbench: Workbench,
    pub note: Option<Note>,
    pub editor_hint: Option<String>,
    pub pending_prompt: Option<String>,
    pub file_label: String,
    pub now: SystemTime,
    pub unsaved_edits: Option<u64>,
    pub dirty_since: Option<SystemTime>,
    pub stale_edits: Option<usize>,
    pub problem_counts: (usize, usize),
    pub kept_build_at: Option<SystemTime>,
}

impl Fixture {
    /// `fact.asm` with `text`, saved, never assembled.
    pub fn new(text: &str) -> Self {
        let mut doc = Document::new(text.to_string(), Some(PathBuf::from("fact.asm")));
        doc.revision = 1;
        let blank = text.trim().is_empty();
        let ui =
            UiState { has_source: !blank, doc_empty: blank, history_limit: 50_000, speed: 30, ..UiState::default() };
        Self {
            doc,
            settings: Settings { run_speed: 30, ..Settings::default() },
            machine: Machine::new(MachineConfig::default()),
            ui,
            run_view: RunView::default(),
            breakpoints: BreakpointBook::default(),
            workbench: Workbench::new(),
            note: None,
            editor_hint: None,
            pending_prompt: None,
            file_label: "fact.asm".to_string(),
            now: now(),
            unsaved_edits: None,
            dirty_since: None,
            stale_edits: None,
            problem_counts: (0, 0),
            kept_build_at: None,
        }
    }

    /// A blank, untitled document (File ▸ New).
    pub fn empty() -> Self {
        let mut fx = Self::new("");
        fx.doc.path = None;
        fx.file_label = "untitled.asm".to_string();
        fx
    }

    /// The source was edited (unsaved) since it was opened.
    pub fn edited(mut self) -> Self {
        self.doc.dirty = true;
        self.unsaved_edits = Some(1);
        self.dirty_since = Some(now() - Duration::from_secs(60));
        self
    }

    /// The last assembly of this revision succeeded with `warnings` assembler warnings.
    pub fn assembled(mut self, files: &[&str], warnings: usize) -> Self {
        let program = fact_program();
        self.doc.last_build = Some(Arc::new(report(
            Outcome::Ok,
            self.doc.revision,
            files,
            self::warnings(warnings),
            Some(program.clone()),
        )));
        self.doc.assembled_revision = Some(self.doc.revision);
        self.machine.load(program);
        self.ui.loaded = true;
        self.ui.asm = crate::commands::AsmState::Ok { warnings };
        self
    }

    /// The source changed by `edits` hunks since the (successful) last assembly.
    pub fn stale(mut self, edits: usize) -> Self {
        self.doc.revision += 3;
        self.doc.dirty = true;
        self.stale_edits = Some(edits);
        self.dirty_since = Some(now() - Duration::from_secs(30));
        self
    }

    /// The last assembly failed with `errors` errors and `warnings` warnings;
    /// `missing` names includes it could not read.
    pub fn failed(mut self, files: &[&str], errors: usize, warnings: usize, missing: &[&str]) -> Self {
        let mut diags = self::errors(errors);
        diags.extend(self::warnings(warnings));
        let mut build = report(Outcome::Failed, self.doc.revision, files, diags, None);
        build.include_failures = missing
            .iter()
            .map(|path| IncludeFailure {
                loc: SourceLoc::new(0, 2),
                path: (*path).to_string(),
                looked_in: None,
                message: format!("cannot read included file '{path}'"),
            })
            .collect();
        self.doc.last_build = Some(Arc::new(build));
        self.doc.assembled_revision = None;
        self.problem_counts = (errors, warnings);
        self
    }

    /// The header and status inputs.
    pub fn inputs(&self) -> StageInputs<'_> {
        StageInputs {
            doc: &self.doc,
            settings: &self.settings,
            machine: &self.machine,
            ui: &self.ui,
            run_view: &self.run_view,
            breakpoints: &self.breakpoints,
            note: self.note.as_ref(),
            editor_hint: self.editor_hint.clone(),
            pending_prompt: self.pending_prompt.clone(),
            file_label: self.file_label.clone(),
            now: self.now,
            unsaved_edits: self.unsaved_edits,
            dirty_since: self.dirty_since,
            stale_edits: self.stale_edits,
            problem_counts: self.problem_counts,
            kept_build_at: self.kept_build_at,
        }
    }

    /// Draw the header in `ui` as the shell will: a top panel of 56·s with no
    /// frame. Pushes the commands to `out`.
    pub fn header(&self, ui: &mut egui::Ui, stage: Stage, run: &RunControls, out: &mut Vec<Command>) -> HeaderLayout {
        let inputs = self.inputs();
        let write = write_stage::header(&inputs);
        let assemble = assemble_stage::header(&inputs);
        let menu = MenuCtx {
            state: &self.ui,
            settings: &self.settings,
            workbench: &self.workbench,
            breakpoints: self.breakpoints.total(),
        };
        let width = ui.ctx().content_rect().width();
        let cx = HeaderCtx {
            inputs: &inputs,
            stage,
            mode: LayoutMode::of(width),
            greyed: stage_greying(&self.doc),
            write: &write,
            assemble: &assemble,
            run,
            menu: &menu,
        };
        let height = crate::wb::metrics(ui).header_h;
        Panel::top("wb-header").exact_size(height).frame(Frame::NONE).show(ui, |ui| show_layout(ui, &cx, out)).inner
    }
}

/// A Run control made by hand: a tooltip, and when off a plain reason.
pub fn ctl(label: &'static str, key: &'static str, enabled: bool, action: Action) -> Ctl {
    Ctl {
        label,
        key,
        enabled,
        tip: format!("{label} ({key})."),
        disabled_tip: (!enabled).then(|| (format!("{label} is not available now."), String::new())),
        action,
    }
}

/// The Run primary of a kind.
pub fn primary(kind: PrimaryKind) -> Primary {
    let (style, label, key, action) = match kind {
        PrimaryKind::Run => (PrimaryStyle::Primary, "▶ Run", "F5", Action::Run),
        PrimaryKind::Continue => (PrimaryStyle::Primary, "Continue", "F5", Action::Run),
        PrimaryKind::Pause => (PrimaryStyle::Pause, "❚❚ Pause", "F6", Action::Pause),
        PrimaryKind::RunAgain => (PrimaryStyle::Ok, "↻ Run again", "F5", Action::RunAgain),
    };
    Primary { kind, style, label, key, action }
}

/// Run controls: Back, Step / Over / Out, Reset enabled as given.
pub fn run_controls(
    back: bool,
    steps: bool,
    reset: bool,
    primary: Primary,
    speed: &str,
    breakpoints: usize,
) -> RunControls {
    RunControls {
        back: ctl("◀ Back", "F8", back, Action::StepBack),
        step: ctl("Step", "F7", steps, Action::Step),
        over: ctl("Over", "F10", steps, Action::StepOver),
        out: ctl("Out", "F11", steps, Action::StepOut),
        reset: ctl("Reset", "F12", reset, Action::Reset),
        primary,
        speed: format!("Speed {speed} ▾"),
        breakpoints: format!("Breakpoints {breakpoints}"),
    }
}

/// Board `WbRun` (paused at step 52, one breakpoint).
pub fn paused() -> RunControls {
    run_controls(true, true, true, primary(PrimaryKind::Continue), "30/s", 1)
}

/// Board `WbRunHistStart`: just loaded, Back off with the dark tip.
pub fn ready_histstart() -> RunControls {
    let mut rc = run_controls(false, true, true, primary(PrimaryKind::Run), "30/s", 1);
    rc.back.disabled_tip =
        Some(("Nothing to undo yet: no instruction has been executed.".to_string(), BACK_NOTHING_NOTE.to_string()));
    rc
}

/// Board `WbRunHistOff`: paused with step-back history off.
pub fn paused_histoff() -> RunControls {
    let mut rc = run_controls(false, true, true, primary(PrimaryKind::Continue), "30/s", 1);
    rc.back.disabled_tip = Some((
        "Step back is off: set a history limit above 0 in Settings.".to_string(),
        BACK_HISTORY_OFF_NOTE.to_string(),
    ));
    rc
}

/// Running at Max: only Reset and Pause.
pub fn running() -> RunControls {
    run_controls(false, false, true, primary(PrimaryKind::Pause), "Max", 0)
}

/// Run one pass of `ctx` and return its output with the texture deltas
/// handled (egui panics when unapplied deltas are dropped).
pub fn run(ctx: &egui::Context, input: RawInput, f: impl FnMut(&mut egui::Ui)) -> egui::FullOutput {
    let mut out = ctx.run_ui(input, f);
    out.textures_delta.clear();
    out
}

/// A context with the app's fonts and appearance in `theme` at text size
/// `body` (and code size `body`) that has run one pass.
pub fn context(theme: ThemeChoice, body: f32) -> egui::Context {
    let ctx = egui::Context::default();
    crate::fonts::install(&ctx);
    appearance::apply(&ctx, StyleKey { theme, body, mono: body });
    ctx.all_styles_mut(|s| s.animation_time = 0.0);
    let _ = run(&ctx, screen(1440.0, 900.0, Vec::new()), |_| {});
    ctx
}

/// Input for a `width` × `height` screen with `events`.
pub fn screen(width: f32, height: f32, events: Vec<egui::Event>) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, height))),
        events,
        ..Default::default()
    }
}

/// One frame of the header at `width`: its layout, the commands and the output.
pub fn frame(
    ctx: &egui::Context,
    fx: &Fixture,
    stage: Stage,
    run: &RunControls,
    width: f32,
    events: Vec<egui::Event>,
) -> (HeaderLayout, Vec<Command>, egui::FullOutput) {
    let mut out = Vec::new();
    let mut layout = None;
    let output = self::run(ctx, screen(width, 300.0, events), |ui| {
        layout = Some(fx.header(ui, stage, run, &mut out));
    });
    (layout.expect("the header was drawn"), out, output)
}

/// A primary-button click at `pos` (press and release).
pub fn click_at(pos: egui::Pos2) -> Vec<egui::Event> {
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    vec![egui::Event::PointerMoved(pos), button(true), button(false)]
}

//! The Run stage's status line (SS §8.2), one case per board state, built
//! from hand-made run situations (no dependency on the classifier).

use super::run::{self, RunRow};
use super::*;
use crate::breakpoint_list::{BreakpointBook, SavedBreakpoint};
use crate::commands::UiState;
use crate::document::Document;
use crate::run_state::{
    BackRefusal, GoalInfo, GoalKind, HandlerInfo, IrqSource, LastStop, Overlays, Phase, RunSituation, RunView, Stop,
};
use crate::settings::Settings;
use mips_core::machine::ControlTransfer;
use mips_core::{ExceptionCause, IoRequest, MachineConfig, RuntimeError};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// Everything [`StageInputs`] borrows, owned.
pub(super) struct Fx {
    pub doc: Document,
    pub settings: Settings,
    pub machine: Machine,
    pub ui: UiState,
    pub run_view: RunView,
    pub book: BreakpointBook,
    pub note: Option<Note>,
}

impl Fx {
    /// A paused machine at `pc` after `step` instructions (no program loaded).
    pub fn new(phase: Phase, last: LastStop, step: u64, pc: u32) -> Self {
        let mut machine = Machine::new(MachineConfig::default());
        machine.cpu.pc = pc;
        machine.stats.instructions = step;
        let ui = UiState { history_len: 0, history_limit: 50_000, ..UiState::default() };
        let mut fx = Self {
            doc: Document::default(),
            settings: Settings::default(),
            machine,
            ui,
            run_view: RunView::default(),
            book: BreakpointBook::default(),
            note: None,
        };
        fx.run_view.situation = RunSituation { phase, last, overlays: Overlays::default(), step };
        fx
    }

    pub fn overlays(mut self, f: impl FnOnce(&mut Overlays)) -> Self {
        f(&mut self.run_view.situation.overlays);
        self
    }

    pub fn note(mut self, text: &str) -> Self {
        self.note = Some(Note { text: text.to_string(), kind: NoteKind::Info, until: 1.0 });
        self
    }

    pub fn inputs(&self) -> StageInputs<'_> {
        StageInputs {
            doc: &self.doc,
            settings: &self.settings,
            machine: &self.machine,
            ui: &self.ui,
            run_view: &self.run_view,
            breakpoints: &self.book,
            note: self.note.as_ref(),
            editor_hint: None,
            pending_prompt: None,
            file_label: "fact.asm".to_string(),
            now: SystemTime::UNIX_EPOCH,
            unsaved_edits: None,
            dirty_since: None,
            stale_edits: None,
            problem_counts: (0, 0),
            kept_build_at: None,
        }
    }

    pub fn line(&self) -> StatusLine {
        line_for(Stage::Run, &self.inputs())
    }
}

/// One board state: the fixture and the strings the board shows.
pub(super) struct Case {
    pub board: &'static str,
    pub fx: Fx,
    pub icon: Icon,
    pub lead: &'static str,
    pub role: StatusRole,
    pub items: Vec<&'static str>,
    pub right: &'static str,
}

fn case(
    board: &'static str,
    fx: Fx,
    (icon, lead, role): (Icon, &'static str, StatusRole),
    items: &[&'static str],
    right: &'static str,
) -> Case {
    Case { board, fx, icon, lead, role, items: items.to_vec(), right }
}

const PC_68: u32 = 0x0040_0068;

fn paused(step: u64, pc: u32, last: LastStop) -> Fx {
    Fx::new(Phase::Paused, last, step, pc)
}

fn running(goal: Option<GoalKind>, sleeping: Option<Duration>, step: u64, pc: u32) -> Fx {
    Fx::new(Phase::Running { goal, sleeping }, LastStop::Step, step, pc)
}

fn stopped(stop: Stop, step: u64, pc: u32) -> Fx {
    Fx::new(Phase::Stopped(stop), LastStop::Step, step, pc)
}

/// The machine halted with an exception `cause` at `pc`.
fn halted_with(mut fx: Fx, cause: ExceptionCause, pc: u32) -> Fx {
    let error = RuntimeError { pc, cause: Some(cause), bad_addr: Some(pc), message: "x".to_string() };
    fx.machine.status = Status::Halted(Halt::Error(error));
    fx
}

/// `eret` (COP0, funct 0x18).
const ERET: u32 = 0x4200_0018;
/// `jr $ra`.
const JR_RA: u32 = 0x03e0_0008;

/// Every row of SS §8.2 with the board's verbatim strings (states without a
/// board use the spec's wording).
pub(super) fn board_cases() -> Vec<Case> {
    use StatusRole::{Error, Fg, Info, Ok, Warn};
    let over = LastStop::GoalDone { kind: GoalKind::Over, from: 0x0040_0064, count: 9, callee: Some(0x0040_0078) };
    let out = LastStop::GoalDone { kind: GoalKind::Out, from: 0x0040_0090, count: 8, callee: None };
    let user = LastStop::UserPause { during: None };
    let hex = ExceptionCause::AddressStore;
    let mut cases = Vec::new();

    let mut fx = paused(52, PC_68, over.clone()).note("Stepped over the call (9 instructions)");
    fx.settings.machine.delay_slots = false;
    cases.push(case(
        "WbRun",
        fx,
        (Icon::Dot, "PAUSED", Fg),
        &["PC 0x00400068", "STEP 52", "DELAY SLOTS OFF"],
        "STEPPED OVER THE CALL (9 INSTRUCTIONS)",
    ));
    let mut fx = running(None, None, 812, 0x0040_0040);
    fx.run_view.speed = 0;
    cases.push(case(
        "WbRunRunning",
        fx,
        (Icon::Play, "RUNNING", Ok),
        &["MAX SPEED", "STEP 812"],
        "F6 PAUSES · BREAKPOINTS STILL STOP IT",
    ));
    let mut fx = paused(48, 0x0040_0050, LastStop::Breakpoint { addr: 0x0040_0050, hit: 3 });
    fx.book.addrs.insert(0x0040_0050);
    fx.book.hits.insert(0x0040_0050, 3);
    fx.book.disabled.push(SavedBreakpoint { file: None, line: 42, word: 0 });
    fx.book.disabled_addrs.insert(0x0040_0058);
    cases.push(case(
        "WbRunBreakpoint",
        fx,
        (Icon::Dot, "BREAKPOINT", Error),
        &["PC 0x00400050", "STEP 48", "1 DISABLED (LINE 42)"],
        "HIT 3 TIMES · F5 CONTINUES TO THE NEXT HIT",
    ));
    let fault = Stop::MemFault { cause: hex, pc: 0x0040_0044, addr: 0x1001_0002, align: 4, text_store: false };
    cases.push(case(
        "WbRunException",
        stopped(fault, 12, 0x0040_0044),
        (Icon::Cross, "STOPPED · AdES (5)", Error),
        &["PC 0x00400044", "STEP 12", "NO HANDLER"],
        "RUNTIME ERROR - SEE MESSAGES",
    ));
    let mut fx = Fx::new(Phase::Finished { code: 0, exit2: false }, LastStop::Step, 1_204, 0x0040_00a0);
    fx.run_view.run_wall = Duration::from_millis(41);
    cases.push(case(
        "WbRunExited",
        fx,
        (Icon::Stop, "FINISHED · EXIT CODE 0", Ok),
        &["STEPS 1,204", "0.04 S", "NO EXCEPTIONS"],
        "RESET (F12) STARTS OVER · BACK (F8) REVIEWS",
    ));
    cases.push(case(
        "WbRunRewound",
        paused(40, 0x0040_004c, LastStop::Seek).overlays(|o| o.rewound = Some((40, 52))),
        (Icon::Back, "REWOUND", Warn),
        &["STEP 40 / 52", "PC 0x0040004c"],
        "12 LATER STEPS ARE KEPT UNTIL YOU CHANGE SOMETHING",
    ));
    cases.push(case(
        "WbRunInput",
        Fx::new(Phase::Waiting(IoRequest::ReadInt), LastStop::Step, 31, 0x0040_0014),
        (Icon::Dot, "WAITING FOR INPUT", Warn),
        &["PC 0x00400014", "STEP 31", "SYSCALL 5"],
        "TYPE A NUMBER IN THE CONSOLE",
    ));
    let mut fx = paused(1_048_576, 0x0040_1314, LastStop::Step).overlays(|o| o.history_full = true);
    fx.machine.config.delay_slots = true;
    cases.push(case(
        "WbRunStress",
        fx,
        (Icon::Dot, "PAUSED", Fg),
        &["PC 0x00401314", "STEP 1,048,576", "DELAY SLOTS ON", "HISTORY FULL"],
        // The board shows a long file summary here to exercise truncation; the spec's text is this.
        "F5 CONTINUES · F7 STEPS ONE INSTRUCTION",
    ));
    let mut fx = paused(507, PC_68, user.clone());
    fx.settings.run_speed = 0;
    cases.push(case(
        "WbRunPaused6",
        fx,
        (Icon::Pause, "PAUSED (F6)", Fg),
        &["PC 0x00400068", "STEP 507", "SPEED MAX"],
        "F5 CONTINUES · F7 STEPS ONE INSTRUCTION",
    ));
    cases.push(case(
        "WbRunSleeping",
        running(None, Some(Duration::from_millis(312)), 351, 0x0040_0030),
        (Icon::QuarterDot, "SLEEPING", Info),
        &["PC 0x00400030", "STEP 351", "312 MS LEFT"],
        "F6 PAUSES · SLEEP TIME ISN’T COUNTED AS STEPS",
    ));
    let mut fx = paused(214, 0x8000_01ac, LastStop::Step).overlays(|o| {
        o.in_handler = Some(HandlerInfo { cause: ExceptionCause::Overflow, epc: 0x0040_0038, interrupt: None });
    });
    fx.machine.mem.poke_u32(0x8000_01ac, ERET);
    cases.push(case(
        "WbRunHandler",
        fx,
        (Icon::Bolt, "IN HANDLER · Ov", Info),
        &["PC 0x800001ac", "EXL = 1", "STEP 214"],
        "STEP (F7) RUNS ERET AND RETURNS TO YOUR CODE",
    ));
    cases.push(case(
        "WbRunInterrupt",
        paused(902, 0x8000_01b0, LastStop::Step).overlays(|o| {
            let irq = Some(IrqSource::Keyboard { key: b'a' });
            o.in_handler = Some(HandlerInfo { cause: ExceptionCause::Interrupt, epc: 0x0040_0040, interrupt: irq });
        }),
        (Icon::Bolt, "INTERRUPT · KEYBOARD", Info),
        &["PC 0x800001b0", "EXL = 1", "STEP 902"],
        "MAIN RESUMES AT 0x00400040 AFTER ERET",
    ));
    cases.push(case(
        "WbRunStuck",
        paused(12_004, 0x8000_01a8, user.clone()).overlays(|o| {
            o.handler_loop = Some(1_000);
            o.in_handler = Some(HandlerInfo { cause: ExceptionCause::AddressLoad, epc: 0x0040_0010, interrupt: None });
        }),
        (Icon::Pause, "PAUSED (F6) · REPEATING EXCEPTION", Error),
        &["PC 0x800001a8", "PASS 1,000", "STEP 12,004"],
        "FIX: ADD 4 TO EPC BEFORE ERET",
    ));
    cases.push(case(
        "WbRunExit2",
        Fx::new(Phase::Finished { code: 3, exit2: true }, LastStop::Step, 418, 0x0040_0030),
        (Icon::Stop, "FINISHED · EXIT CODE 3", Warn),
        &["STEPS 418", "SYSCALL 17"],
        "RESET (F12) STARTS OVER · BACK (F8) REVIEWS",
    ));
    let jr = Some(ControlTransfer { from: 0x0040_0090, word: JR_RA, target: 0 });
    cases.push(case(
        "WbRunBadJump",
        halted_with(stopped(Stop::BadJump { from: jr, target: 0 }, 1_187, 0), ExceptionCause::AddressLoad, 0),
        (Icon::Cross, "STOPPED · AdEL (PC = 0)", Error),
        &["PC 0x00000000", "STEP 1,187"],
        "BACK (F8) RETURNS TO THE JR $RA",
    ));
    cases.push(syscall_error_case());
    cases.push(case(
        "WbRunFallOff",
        Fx::new(Phase::DroppedOff, LastStop::Step, 97, 0x0040_0184),
        (Icon::CheckRound, "FINISHED (END OF PROGRAM)", Ok),
        &["STEPS 97"],
        "TIP: END WITH li $v0, 10 / syscall",
    ));
    cases.push(case(
        "WbRunOverflow",
        stopped(Stop::Overflow { pc: 0x0040_0038 }, 803, 0x0040_0038),
        (Icon::Cross, "STOPPED · Ov (12)", Error),
        &["PC 0x00400038", "STEP 803", "NO HANDLER"],
        "RUNTIME ERROR - SEE MESSAGES",
    ));
    cases.push(case(
        "WbRunTrap",
        stopped(Stop::Trap { pc: 0x0040_0020 }, 9, 0x0040_0020),
        (Icon::Cross, "STOPPED · Tr (13)", Error),
        &["PC 0x00400020", "STEP 9", "NO HANDLER"],
        "RUNTIME ERROR - SEE MESSAGES",
    ));
    cases.push(case(
        "WbRunBreak",
        stopped(Stop::Break { pc: 0x0040_007c, code: 0, in_div: false }, 10, 0x0040_007c),
        (Icon::Cross, "STOPPED · Bp (9)", Error),
        &["PC 0x0040007c", "STEP 10", "NO HANDLER"],
        "RUNTIME ERROR - SEE MESSAGES",
    ));
    cases.push(case(
        "WbRunDivZero",
        stopped(Stop::Break { pc: 0x0040_003c, code: 7, in_div: true }, 24, 0x0040_003c),
        (Icon::Cross, "STOPPED · Bp (9) · DIVISION BY ZERO", Error),
        &["PC 0x0040003c", "STEP 24", "NO HANDLER"],
        "RUNTIME ERROR - SEE MESSAGES",
    ));
    cases.push(case(
        "WbRunDivSilent",
        paused(87, 0x0040_0040, LastStop::Step).overlays(|o| o.silent_div_zero = Some(0x0040_003c)),
        (Icon::Dot, "PAUSED", Fg),
        &["PC 0x00400040", "STEP 87", "NO EXCEPTION"],
        // The board's right text is a "PROPOSED" annotation (never rendered); D49 built the warning.
        "DIV BY ZERO AT 0x0040003c: HI AND LO UNCHANGED",
    ));
    let store = Stop::MemFault { cause: hex, pc: 0x0040_0010, addr: 0x0040_0000, align: 4, text_store: true };
    cases.push(case(
        "WbRunTextStore",
        stopped(store, 5, 0x0040_0010),
        (Icon::Cross, "STOPPED · AdES (5)", Error),
        &["PC 0x00400010", "STEP 5", "SELF-MODIFYING CODE OFF"],
        "RUNTIME ERROR - SEE MESSAGES",
    ));
    cases.push(case(
        "WbRunHistStart",
        Fx::new(Phase::Ready, LastStop::Loaded, 0, 0x0040_0000)
            .overlays(|o| o.back_refused = Some(BackRefusal::NothingToUndo)),
        (Icon::Dot, "READY", Fg),
        &["PC 0x00400000", "STEP 0", "HISTORY 0 / 50,000"],
        "NOTHING TO UNDO: NO INSTRUCTION HAS BEEN EXECUTED SINCE THE PROGRAM WAS LOADED OR RESET.",
    ));
    cases.push(case(
        "WbRunHistOff",
        paused(52, PC_68, LastStop::Step).overlays(|o| {
            o.history_off = true;
            o.back_refused = Some(BackRefusal::HistoryOff);
        }),
        (Icon::Dot, "PAUSED", Fg),
        &["PC 0x00400068", "STEP 52", "HISTORY OFF"],
        "STEP BACK IS OFF: SET A STEP-BACK HISTORY LIMIT ABOVE 0 IN SETTINGS.",
    ));
    cases.push(case(
        "WbRunStepOver",
        running(Some(GoalKind::Over), None, 1_204_323, 0x0040_0078),
        (Icon::StepOver, "STEPPING OVER", Info),
        &["MAX SPEED (STEP OVER)", "STEP 1,204,323"],
        "STOPS EARLY AT A BREAKPOINT · RESULT GOES TO MESSAGES",
    ));
    cases.push(case(
        "WbRunStepOut",
        paused(52, PC_68, out).note("Returned to the caller (8 instructions)"),
        (Icon::Dot, "PAUSED", Fg),
        &["PC 0x00400068", "STEP 52", "DELAY SLOTS OFF"],
        "RETURNED TO THE CALLER (8 INSTRUCTIONS)",
    ));
    let mut fx = running(Some(GoalKind::Out), None, 1_912, 0x0040_0020);
    fx.run_view.goal = Some(GoalInfo {
        kind: GoalKind::Out,
        from: 0x0040_0010,
        from_text: "jal main".to_string(),
        func: Some("main".to_string()),
        start_count: 1_000,
        from_main: true,
        call_depth: 0,
    });
    cases.push(case(
        "WbRunStepOutMain",
        fx,
        (Icon::Play, "RUNNING (STEP OUT)", Ok),
        &["MAX SPEED (STEP OUT)", "STEP 1,912"],
        "NO JR $RA AT THIS LEVEL, SO IT NEVER “RETURNS”",
    ));
    cases.push(case(
        "idle (spec)",
        Fx::new(Phase::Idle, LastStop::Loaded, 0, 0x0040_0000),
        (Icon::Dot, "NO PROGRAM", Fg),
        &[],
        "PRESS F3 TO ASSEMBLE, THEN F5 TO RUN",
    ));
    cases
}

/// Lines 1–20 are comments, `li $v0, 99` is line 21 and the bad `syscall`
/// sits at 0x0040002c (board `syscallerr`), run with history on.
const SYSCALL_ERR_SRC: &str = "# 1\n# 2\n# 3\n# 4\n# 5\n# 6\n# 7\n# 8\n# 9\n# 10\n# 11\n# 12\n# 13\n# 14\n# 15\n\
                               # 16\n# 17\n# 18\n# 19\n# 20\nmain: li $v0, 99\nnop\nnop\nnop\nnop\nnop\nnop\nnop\nnop\n\
                               nop\nnop\nsyscall\n";

/// A program stopped by `syscall` with `$v0` = 99.
fn syscall_error_machine(config: MachineConfig) -> Machine {
    let program = mips_core::assemble(SYSCALL_ERR_SRC, &mips_core::AsmOptions::default()).expect("assembles");
    let mut machine = Machine::new(config);
    machine.load(Arc::new(program));
    machine.run(100);
    assert!(matches!(machine.status, Status::Halted(Halt::Error(_))), "{:?}", machine.status);
    machine
}

fn syscall_error_case() -> Case {
    let machine = syscall_error_machine(MachineConfig::default());
    assert_eq!(machine.stats.instructions, 12, "li, ten nops and the syscall");
    // The board's run took 22 steps to get there; the line shows the situation's count.
    let mut fx = stopped(Stop::InvalidSyscall { pc: 0x0040_002c, service: 99 }, 22, machine.cpu.pc);
    fx.machine = machine;
    case(
        "WbRunSyscallErr",
        fx,
        (Icon::Cross, "STOPPED · INVALID SYSCALL", StatusRole::Error),
        &["PC 0x0040002c", "STEP 22", "$V0 = 99"],
        "BACK (F8) · FIX LINE 21 IN WRITE",
    )
}

fn texts(line: &StatusLine) -> (Icon, String, StatusRole, Vec<String>, String) {
    let lead = line.lead.as_ref().expect("Run lines have a lead");
    let items = line.items.iter().map(|i| i.text.clone()).collect();
    (lead.icon, lead.text.clone(), lead.role, items, line.right.clone())
}

#[test]
fn run_status_lines_match_the_boards() {
    let cases = board_cases();
    assert_eq!(cases.len(), 29, "the 28 run states of RC §2.2 (no `dialog`) and Idle");
    for c in &cases {
        let line = c.fx.line();
        let want =
            (c.icon, c.lead.to_string(), c.role, c.items.iter().map(|s| s.to_string()).collect(), c.right.to_string());
        assert_eq!(texts(&line), want, "{}", c.board);
        assert_eq!(line.right_is_note, c.fx.note.is_some(), "{}", c.board);
        // The lead always explains itself on hover.
        assert!(run::lead_explanation(line.lead.as_ref().unwrap()).is_some(), "{}: no lead tooltip", c.board);
        // STEP / STEPS opens Statistics, PC focuses Machine; nothing else is clickable.
        for item in &line.items {
            let click = if item.text.starts_with("STEP") {
                Some(StatusClick::Statistics)
            } else if item.text.starts_with("PC ") {
                Some(StatusClick::Machine)
            } else {
                None
            };
            assert_eq!(item.click, click, "{}: {}", c.board, item.text);
            if click.is_some() {
                assert!(item.tooltip.is_some(), "{}: {} has no tooltip", c.board, item.text);
            }
        }
    }
}

/// The status-legend colours of the design-system boards (SS §8.1).
#[test]
fn lead_roles_follow_the_status_legend() {
    let role_of = |board: &str| {
        let c = board_cases().into_iter().find(|c| c.board == board).unwrap_or_else(|| panic!("{board}"));
        c.fx.line().lead.unwrap().role
    };
    use StatusRole::*;
    for (boards, role) in [
        (&["WbRun", "WbRunPaused6", "WbRunHistStart"][..], Fg),
        (&["WbRunRunning", "WbRunExited", "WbRunFallOff", "WbRunStepOutMain"][..], Ok),
        (&["WbRunInput", "WbRunRewound", "WbRunExit2"][..], Warn),
        (&["WbRunBreakpoint", "WbRunException", "WbRunTrap", "WbRunStuck"][..], Error),
        (&["WbRunSleeping", "WbRunHandler", "WbRunInterrupt", "WbRunStepOver"][..], Info),
    ] {
        for board in boards {
            assert_eq!(role_of(board), role, "{board}");
        }
    }
    let p = crate::theme::LIGHT;
    assert_eq!(role_color(&p, Fg), p.status_fg);
    assert_eq!(role_color(&p, Ok), p.status_ok);
    assert_eq!(role_color(&p, Warn), p.status_warn);
    assert_eq!(role_color(&p, Error), p.status_error);
    assert_eq!(role_color(&p, Info), p.status_info);
    // The lead is semibold where the boards set it so (Dark, Phosphor).
    assert_eq!(lead_weight(&crate::theme::LIGHT), Weight::Regular);
    assert_eq!(lead_weight(&crate::theme::DARK), Weight::SemiBold);
    assert_eq!(lead_weight(&crate::theme::PHOSPHOR), Weight::SemiBold);
}

fn row_of(phase: Phase, last: LastStop, f: impl FnOnce(&mut Overlays)) -> RunRow {
    let mut overlays = Overlays::default();
    f(&mut overlays);
    run::row(&RunSituation { phase, last, overlays, step: 5 })
}

#[test]
fn rows_follow_the_spec_precedence() {
    let bp = LastStop::Breakpoint { addr: 8, hit: 1 };
    let user = LastStop::UserPause { during: None };
    let handler = HandlerInfo { cause: ExceptionCause::Overflow, epc: 4, interrupt: None };
    let everything = |o: &mut Overlays| {
        o.rewound = Some((5, 9));
        o.handler_loop = Some(100);
        o.in_handler = Some(handler);
        o.history_off = true;
    };
    let sleep = Some(Duration::from_millis(5));
    // The phase decides first, whatever the overlays say.
    assert_eq!(row_of(Phase::Idle, bp.clone(), everything), RunRow::Idle);
    let finished = Phase::Finished { code: 1, exit2: false };
    assert_eq!(row_of(finished, bp.clone(), everything), RunRow::Finished { code: 1, exit2: false });
    assert_eq!(row_of(Phase::DroppedOff, bp.clone(), everything), RunRow::DroppedOff);
    let trap = Stop::Trap { pc: 4 };
    assert_eq!(row_of(Phase::Stopped(trap.clone()), bp.clone(), everything), RunRow::Stopped(trap));
    let wait = Phase::Waiting(IoRequest::ReadChar);
    assert_eq!(row_of(wait, bp.clone(), everything), RunRow::Waiting(IoRequest::ReadChar));
    let run = |goal, sleeping| Phase::Running { goal, sleeping };
    assert_eq!(row_of(run(Some(GoalKind::Over), sleep), bp.clone(), everything), RunRow::SteppingOver);
    assert_eq!(row_of(run(Some(GoalKind::Out), sleep), bp.clone(), everything), RunRow::SteppingOut);
    assert_eq!(row_of(run(None, sleep), bp.clone(), everything), RunRow::Sleeping(Duration::from_millis(5)));
    assert_eq!(row_of(run(Some(GoalKind::RunTo), None), bp.clone(), everything), RunRow::Running);
    // Then the overlays and the last stop, in order.
    assert_eq!(row_of(Phase::Paused, bp.clone(), everything), RunRow::Rewound { step: 5, newest: 9 });
    let no_rewind = |o: &mut Overlays| {
        everything(o);
        o.rewound = None;
    };
    assert_eq!(row_of(Phase::Paused, bp.clone(), no_rewind), RunRow::Breakpoint { addr: 8 });
    assert_eq!(row_of(Phase::Paused, user.clone(), no_rewind), RunRow::HandlerLoop { passes: 100 });
    let in_handler = |o: &mut Overlays| o.in_handler = Some(handler);
    assert_eq!(row_of(Phase::Paused, user.clone(), in_handler), RunRow::InHandler(handler));
    assert_eq!(row_of(Phase::Paused, user.clone(), |_| {}), RunRow::UserPause);
    assert_eq!(row_of(Phase::Ready, user, |_| {}), RunRow::UserPause);
    assert_eq!(row_of(Phase::Paused, LastStop::Step, |_| {}), RunRow::Paused);
    assert_eq!(row_of(Phase::Ready, LastStop::Loaded, |_| {}), RunRow::Ready);
    // A breakpoint on the first instruction stops at step 0.
    assert_eq!(row_of(Phase::Ready, bp, |_| {}), RunRow::Breakpoint { addr: 8 });
}

#[test]
fn a_live_note_replaces_the_right_text() {
    let fx = paused(52, PC_68, LastStop::Step)
        .overlays(|o| o.back_refused = Some(BackRefusal::NothingToUndo))
        .note("Breakpoint set at line 34 (0x004000ac), AdEL");
    let line = fx.line();
    assert_eq!(line.right, "BREAKPOINT SET AT LINE 34 (0x004000ac), AdEL");
    assert!(line.right_is_note);
    assert_eq!(line.right_tooltip.as_deref(), Some("Breakpoint set at line 34 (0x004000ac), AdEL"));
    // Without the note, the refused Back explains itself; without either, the row's text.
    let fx = paused(52, PC_68, LastStop::Step).overlays(|o| o.back_refused = Some(BackRefusal::HistoryOff));
    assert_eq!((fx.line().right.as_str(), fx.line().right_is_note), (run::HISTORY_IS_OFF, false));
    let mut fx = paused(52, PC_68, LastStop::Step);
    fx.run_view.back_refused = Some(BackRefusal::NothingToUndo);
    assert_eq!(fx.line().right, run::NOTHING_TO_UNDO, "RunView.back_refused counts too");
    let fx = paused(52, PC_68, LastStop::Step);
    assert_eq!((fx.line().right.as_str(), fx.line().right_tooltip), (run::PAUSED_RIGHT, None));
}

fn items(fx: &Fx) -> Vec<String> {
    fx.line().items.into_iter().map(|i| i.text).collect()
}

fn lead_text(fx: &Fx) -> String {
    fx.line().lead.expect("a lead").text
}

#[test]
fn counts_and_variants_are_worded_per_case() {
    // Running at a set speed.
    let mut fx = running(None, None, 1_000, 0);
    fx.run_view.speed = 1_000;
    assert_eq!(items(&fx), ["1,000 INSTR/S", "STEP 1,000"]);
    // Paused with F6 at a set speed (the setting Continue resumes at), with a history extra.
    let mut fx = paused(7, 0, LastStop::UserPause { during: Some(GoalKind::Over) }).overlays(|o| o.history_full = true);
    fx.settings.run_speed = 30;
    assert_eq!(items(&fx), ["PC 0x00000000", "STEP 7", "SPEED 30 INSTR/S", "HISTORY FULL"]);
    // Ready with history off, and a grouped history.
    let fx = Fx::new(Phase::Ready, LastStop::Loaded, 0, 0).overlays(|o| o.history_off = true);
    assert_eq!(items(&fx)[2], "HISTORY OFF");
    let mut fx = Fx::new(Phase::Ready, LastStop::StepBack, 0, 0);
    fx.ui.history_len = 1_234;
    fx.ui.history_limit = 1_000_000;
    assert_eq!(items(&fx)[2], "HISTORY 1,234 / 1,000,000");
    // One later step.
    let fx = paused(4, 0, LastStop::Seek).overlays(|o| o.rewound = Some((4, 5)));
    assert_eq!(fx.line().right, "1 LATER STEP IS KEPT UNTIL YOU CHANGE SOMETHING");
    // One hit; several disabled breakpoints; no data at all.
    let bp = LastStop::Breakpoint { addr: 8, hit: 1 };
    let mut fx = paused(4, 8, bp.clone());
    fx.book.hits.insert(8, 1);
    for line in [7, 3] {
        fx.book.disabled.push(SavedBreakpoint { file: None, line, word: 0 });
    }
    assert_eq!(fx.line().right, "HIT 1 TIME · F5 CONTINUES TO THE NEXT HIT");
    assert_eq!(items(&fx)[2], "2 DISABLED");
    let fx = paused(4, 8, bp);
    assert_eq!((fx.line().right.as_str(), items(&fx).len()), (run::BREAKPOINT_RIGHT, 2));
    // Step Out inside a function.
    assert_eq!(running(Some(GoalKind::Out), None, 3, 0).line().right, run::STEP_OUT_RIGHT);
    // A handler that is not at its eret yet; a display interrupt.
    let handler = HandlerInfo { cause: ExceptionCause::Trap, epc: 0x0040_0010, interrupt: None };
    let fx = paused(3, 0x8000_0180, LastStop::Step).overlays(|o| o.in_handler = Some(handler));
    assert_eq!((lead_text(&fx).as_str(), fx.line().right.as_str()), ("IN HANDLER · Tr", run::HANDLER_RIGHT));
    let display = HandlerInfo { interrupt: Some(IrqSource::Display), ..handler };
    let fx = paused(3, 0x8000_0180, LastStop::Step).overlays(|o| o.in_handler = Some(display));
    assert_eq!(lead_text(&fx), "INTERRUPT · DISPLAY");
    // A repeating exception not paused by F6.
    let fx = paused(3, 0x8000_0180, LastStop::Step).overlays(|o| o.handler_loop = Some(250));
    let lead = fx.line().lead.expect("a lead");
    assert_eq!((lead.icon, lead.text.as_str()), (Icon::Dot, "PAUSED · REPEATING EXCEPTION"));
    // Finished: a negative code, handled exceptions, a long run; exit2 with code 0.
    let fx = Fx::new(Phase::Finished { code: -1_000, exit2: false }, LastStop::Step, 9, 0);
    assert_eq!(
        (lead_text(&fx).as_str(), fx.line().lead.unwrap().role),
        ("FINISHED · EXIT CODE -1,000", StatusRole::Warn)
    );
    let mut fx = Fx::new(Phase::Finished { code: 0, exit2: false }, LastStop::Step, 9, 0);
    fx.machine.stats.exceptions = 2;
    fx.run_view.run_wall = Duration::from_secs_f64(1_234.567);
    assert_eq!(items(&fx), ["STEPS 9", "1,234.57 S", "2 EXCEPTIONS"]);
    fx.machine.stats.exceptions = 1;
    fx.run_view.run_wall = Duration::ZERO;
    assert_eq!(items(&fx), ["STEPS 9", "1 EXCEPTION"], "no wall time before anything ran");
    let fx = Fx::new(Phase::Finished { code: 0, exit2: true }, LastStop::Step, 9, 0);
    assert_eq!(
        (fx.line().lead.unwrap().role, items(&fx)),
        (StatusRole::Ok, vec!["STEPS 9".into(), "SYSCALL 17".into()])
    );
    // A reserved instruction; an error with and without an exception cause.
    assert_eq!(lead_text(&stopped(Stop::ReservedInstruction { pc: 4 }, 1, 4)), "STOPPED · RI (10)");
    let other = Stop::Other { pc: 4, message: "x".into() };
    let fx = halted_with(stopped(other.clone(), 1, 4), ExceptionCause::Syscall, 4);
    assert_eq!((lead_text(&fx).as_str(), items(&fx)[2].as_str()), ("STOPPED · Sys (8)", "NO HANDLER"));
    let fx = stopped(other, 1, 4);
    assert_eq!((lead_text(&fx).as_str(), items(&fx).len()), ("STOPPED", 2));
    // Jumps: into data (no exception), and from a plain `j`.
    let fx = stopped(Stop::BadJump { from: None, target: 0x1001_0000 }, 1, 0x1001_0000);
    assert_eq!(
        (lead_text(&fx).as_str(), fx.line().right.as_str()),
        ("STOPPED · NO INSTRUCTION (PC = 0x10010000)", run::RUNTIME_ERROR_RIGHT)
    );
    let j = Some(ControlTransfer { from: 0x0040_0000, word: 0x0810_0000, target: 2 });
    let fx = halted_with(stopped(Stop::BadJump { from: j, target: 2 }, 1, 2), ExceptionCause::AddressLoad, 2);
    assert_eq!(
        (lead_text(&fx).as_str(), fx.line().right.as_str()),
        ("STOPPED · AdEL (PC = 0x00000002)", "BACK (F8) RETURNS TO THE J")
    );
    // Every console read and the dialogs.
    for (req, service, head, text) in [
        (IoRequest::ReadFloat, 6, "WAITING FOR INPUT", run::TYPE_A_NUMBER),
        (IoRequest::ReadDouble, 7, "WAITING FOR INPUT", run::TYPE_A_NUMBER),
        (IoRequest::ReadString { max_len: 8 }, 8, "WAITING FOR INPUT", run::TYPE_A_LINE),
        (IoRequest::ReadChar, 12, "WAITING FOR INPUT", run::PRESS_ONE_KEY),
        (IoRequest::ReadFile, 14, "WAITING FOR INPUT", run::TYPE_A_LINE),
        (IoRequest::Confirm { message: "?".into() }, 50, "DIALOG OPEN", run::ANSWER_THE_DIALOG),
        (IoRequest::InputString { message: "?".into(), max_len: 8 }, 54, "DIALOG OPEN", run::ANSWER_THE_DIALOG),
        (IoRequest::MessageValue { message: "?".into(), value: "1".into() }, 57, "DIALOG OPEN", run::ANSWER_THE_DIALOG),
    ] {
        let mut fx = Fx::new(Phase::Waiting(req.clone()), LastStop::Step, 3, 0);
        fx.machine.cpu.set_reg(2, 57);
        let line = fx.line();
        assert_eq!(line.lead.unwrap().text, head, "{req:?}");
        assert_eq!(line.items[2].text, format!("SYSCALL {service}"), "{req:?}");
        assert_eq!(line.right, text, "{req:?}");
    }
}

/// `HISTORY OFF` (limit 0) and `HISTORY FULL` (len == limit) follow the
/// history counts themselves too, not only the classifier's overlays.
#[test]
fn history_items_follow_the_limit_and_length() {
    let mut fx = Fx::new(Phase::Ready, LastStop::Loaded, 0, 0x0040_0000);
    fx.ui.history_limit = 0;
    assert_eq!(items(&fx), ["PC 0x00400000", "STEP 0", "HISTORY OFF"]);
    let mut fx = paused(52, PC_68, LastStop::Step);
    fx.ui.history_limit = 0;
    assert_eq!(items(&fx), ["PC 0x00400068", "STEP 52", "HISTORY OFF"]);
    let mut fx = paused(52, PC_68, LastStop::Step);
    fx.ui.history_len = 50_000;
    assert_eq!(items(&fx), ["PC 0x00400068", "STEP 52", "DELAY SLOTS OFF", "HISTORY FULL"]);
    fx.ui.history_len = 49_999;
    assert_eq!(items(&fx), ["PC 0x00400068", "STEP 52", "DELAY SLOTS OFF"], "one short of full");
    let mut fx = paused(507, PC_68, LastStop::UserPause { during: None });
    fx.ui.history_len = 50_000;
    assert_eq!(items(&fx).last().map(String::as_str), Some("HISTORY FULL"));
}

#[test]
fn invalid_syscall_points_at_the_line_that_set_v0() {
    let stop = |service| Stop::InvalidSyscall { pc: 0x0040_002c, service };
    // With history off, only the syscall's own line is known.
    let mut fx = stopped(stop(99), 12, 0x0040_002c);
    fx.machine = syscall_error_machine(MachineConfig { history_limit: 0, ..MachineConfig::default() });
    assert_eq!(fx.line().right, "BACK (F8) · FIX LINE 32 IN WRITE");
    // A debugger edit of $v0 has no source line: the syscall's line again.
    let mut fx = stopped(stop(u32::MAX), 12, 0x0040_002c);
    fx.machine = syscall_error_machine(MachineConfig::default());
    fx.machine.edit_registers(&[(mips_core::RegTarget::Gpr(2), u32::MAX)]);
    assert_eq!(fx.line().right, "BACK (F8) · FIX LINE 32 IN WRITE");
    assert_eq!(items(&fx)[2], "$V0 = -1");
    // No program: nothing to point at.
    assert_eq!(stopped(stop(99), 1, 4).line().right, run::RUNTIME_ERROR_RIGHT);
}

#[test]
fn line_for_dispatches_by_stage() {
    let fx = paused(52, PC_68, LastStop::Step);
    let inputs = fx.inputs();
    assert_eq!(line_for(Stage::Write, &inputs), crate::write_stage::status(&inputs));
    assert_eq!(line_for(Stage::Assemble, &inputs), crate::assemble_stage::status(&inputs));
    assert_eq!(line_for(Stage::Run, &inputs), run::line(&inputs));
}

#[test]
fn status_kind_from_the_run_situation() {
    let kind = |phase: Phase, last: LastStop| {
        StatusKind::from(&RunSituation { phase, last, overlays: Overlays::default(), step: 1 })
    };
    let bp = LastStop::Breakpoint { addr: 0, hit: 1 };
    assert_eq!(kind(Phase::Idle, LastStop::Loaded), StatusKind::Idle);
    assert_eq!(kind(Phase::Ready, LastStop::Loaded), StatusKind::Ready);
    assert_eq!(kind(Phase::Ready, bp.clone()), StatusKind::PausedAtBreakpoint);
    assert_eq!(kind(Phase::Paused, bp), StatusKind::PausedAtBreakpoint);
    assert_eq!(kind(Phase::Paused, LastStop::Step), StatusKind::Paused);
    let run = |sleeping| Phase::Running { goal: None, sleeping };
    assert_eq!(kind(run(None), LastStop::Step), StatusKind::Running);
    assert_eq!(kind(run(Some(Duration::from_millis(1))), LastStop::Step), StatusKind::Sleeping);
    assert_eq!(kind(Phase::Waiting(IoRequest::ReadInt), LastStop::Step), StatusKind::WaitingForInput);
    assert_eq!(kind(Phase::Finished { code: 4, exit2: true }, LastStop::Step), StatusKind::Finished(4));
    assert_eq!(kind(Phase::DroppedOff, LastStop::Step), StatusKind::FinishedDroppedOff);
    assert_eq!(kind(Phase::Stopped(Stop::Trap { pc: 0 }), LastStop::Step), StatusKind::Error);
    // The explanation the lead shows is the kind's.
    let lead = |text: &str| StatusLead { icon: Icon::Dot, text: text.into(), role: StatusRole::Fg };
    assert_eq!(run::lead_explanation(&lead("READY")), Some(StatusKind::Ready.explanation()));
    assert_eq!(run::lead_explanation(&lead("STOPPED · AdES (5)")), Some(StatusKind::Error.explanation()));
    assert_eq!(run::lead_explanation(&lead("ASSEMBLED")), None, "other stages' leads have none");
}

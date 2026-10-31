//! The Run stage's status line (SS §8.2): one row per run situation, chosen
//! with the SS precedence, with the items and right text of that row.
//!
//! Everything here is a pure function of [`StageInputs`]: the situation the
//! shell classified this frame (`run_view.situation`), the machine, the
//! settings, the breakpoint book and the live note. State texts are authored
//! in caps; identifiers (`main`, `li $v0, 10 / syscall`, `AdES`) and hex
//! numbers keep their case (SS §8.4).

use super::{
    EXECUTED_TOOLTIP, StatusClick, StatusItem, StatusKind, StatusLead, StatusLine, StatusRole, pc_instruction,
    status_caps,
};
use crate::header::StageInputs;
use crate::run_loop::{group_thousands, speed_label};
use crate::run_state::{BackRefusal, GoalKind, HandlerInfo, IrqSource, LastStop, Phase, RunSituation, Stop};
use crate::wb::Icon;
use mips_core::isa::{Op, decode, registers};
use mips_core::{ExceptionCause, Halt, IoRequest, Machine, Status};
use std::time::Duration;

// ---- Right texts (verbatim, SS §8.2).

/// Idle in Run.
pub const IDLE_RIGHT: &str = "PRESS F3 TO ASSEMBLE, THEN F5 TO RUN";
/// Ready (step 0).
pub const READY_RIGHT: &str = "F5 RUNS · F7 STEPS ONE INSTRUCTION";
/// Paused, Paused (F6).
pub const PAUSED_RIGHT: &str = "F5 CONTINUES · F7 STEPS ONE INSTRUCTION";
/// Running.
pub const RUNNING_RIGHT: &str = "F6 PAUSES · BREAKPOINTS STILL STOP IT";
/// Sleeping.
pub const SLEEPING_RIGHT: &str = "F6 PAUSES · SLEEP TIME ISN’T COUNTED AS STEPS";
/// Step Over running.
pub const STEP_OVER_RIGHT: &str = "STOPS EARLY AT A BREAKPOINT · RESULT GOES TO MESSAGES";
/// Step Out running from main (`$ra` = 0).
pub const STEP_OUT_MAIN_RIGHT: &str = "NO JR $RA AT THIS LEVEL, SO IT NEVER “RETURNS”";
/// Step Out running inside a function.
pub const STEP_OUT_RIGHT: &str = "STOPS WHEN THE FUNCTION RETURNS · F6 PAUSES";
/// Breakpoint (after the optional `HIT {n} TIMES · `).
pub const BREAKPOINT_RIGHT: &str = "F5 CONTINUES TO THE NEXT HIT";
/// Finished with an exit code.
pub const FINISHED_RIGHT: &str = "RESET (F12) STARTS OVER · BACK (F8) REVIEWS";
/// Dropped off the end (mixed case kept).
pub const FALL_OFF_RIGHT: &str = "TIP: END WITH li $v0, 10 / syscall";
/// Stopped by a runtime error.
pub const RUNTIME_ERROR_RIGHT: &str = "RUNTIME ERROR - SEE MESSAGES";
/// Repeating exception.
pub const STUCK_RIGHT: &str = "FIX: ADD 4 TO EPC BEFORE ERET";
/// In the handler, the next instruction is `eret`.
pub const HANDLER_ERET_RIGHT: &str = "STEP (F7) RUNS ERET AND RETURNS TO YOUR CODE";
/// In the handler, anywhere else.
pub const HANDLER_RIGHT: &str = "STEP (F7) CONTINUES IN THE HANDLER";
/// Waiting for read_int / read_float / read_double.
pub const TYPE_A_NUMBER: &str = "TYPE A NUMBER IN THE CONSOLE";
/// Waiting for read_string (or stdin through read_file).
pub const TYPE_A_LINE: &str = "TYPE A LINE IN THE CONSOLE";
/// Waiting for read_char.
pub const PRESS_ONE_KEY: &str = "PRESS ONE KEY IN THE CONSOLE";
/// A dialog syscall (50–59) waits for its window (board `WbRun state=dialog`).
pub const ANSWER_THE_DIALOG: &str = "ANSWER THE DIALOG TO CONTINUE";
/// Back (F8) refused: nothing executed yet (the shell's note says the same).
pub const NOTHING_TO_UNDO: &str =
    "NOTHING TO UNDO: NO INSTRUCTION HAS BEEN EXECUTED SINCE THE PROGRAM WAS LOADED OR RESET.";
/// Back (F8) refused: the history limit is 0.
pub const HISTORY_IS_OFF: &str = "STEP BACK IS OFF: SET A STEP-BACK HISTORY LIMIT ABOVE 0 IN SETTINGS.";

// ---- Leads.

pub const LEAD_IDLE: &str = "NO PROGRAM";
pub const LEAD_READY: &str = "READY";
pub const LEAD_PAUSED: &str = "PAUSED";
pub const LEAD_PAUSED_F6: &str = "PAUSED (F6)";
pub const LEAD_RUNNING: &str = "RUNNING";
pub const LEAD_STEP_OUT: &str = "RUNNING (STEP OUT)";
pub const LEAD_SLEEPING: &str = "SLEEPING";
pub const LEAD_STEP_OVER: &str = "STEPPING OVER";
pub const LEAD_BREAKPOINT: &str = "BREAKPOINT";
pub const LEAD_WAITING: &str = "WAITING FOR INPUT";
pub const LEAD_DIALOG: &str = "DIALOG OPEN";
pub const LEAD_REWOUND: &str = "REWOUND";
pub const LEAD_IN_HANDLER: &str = "IN HANDLER";
pub const LEAD_INTERRUPT: &str = "INTERRUPT";
pub const REPEATING_EXCEPTION: &str = "REPEATING EXCEPTION";
pub const LEAD_FINISHED: &str = "FINISHED";
pub const LEAD_FELL_OFF: &str = "FINISHED (END OF PROGRAM)";
pub const LEAD_STOPPED: &str = "STOPPED";

/// Hover text of the PC item when there is no instruction to name.
pub const PC_TOOLTIP: &str = "Program counter: the address of the next instruction to execute.";

/// Which row of the SS §8.2 table a run situation shows.
#[derive(Clone, Debug, PartialEq)]
pub enum RunRow {
    Idle,
    Finished { code: i32, exit2: bool },
    DroppedOff,
    Stopped(Stop),
    Waiting(IoRequest),
    SteppingOver,
    SteppingOut,
    Sleeping(Duration),
    Running,
    Rewound { step: u64, newest: u64 },
    Breakpoint { addr: u32 },
    HandlerLoop { passes: u64 },
    InHandler(HandlerInfo),
    UserPause,
    Paused,
    Ready,
}

/// The row of a situation, first match wins (SS §8.2): `Idle` →
/// `Finished`/`DroppedOff`/`Stopped` → `Waiting` → `Running{goal: Over}` →
/// `Running{goal: Out}` → `Running{sleeping}` → `Running` → rewound →
/// `last == Breakpoint` → handler loop → in handler → `last == UserPause` →
/// `Paused` → `Ready`.
pub fn row(sit: &RunSituation) -> RunRow {
    match &sit.phase {
        Phase::Idle => return RunRow::Idle,
        Phase::Finished { code, exit2 } => return RunRow::Finished { code: *code, exit2: *exit2 },
        Phase::DroppedOff => return RunRow::DroppedOff,
        Phase::Stopped(stop) => return RunRow::Stopped(stop.clone()),
        Phase::Waiting(req) => return RunRow::Waiting(req.clone()),
        Phase::Running { goal: Some(GoalKind::Over), .. } => return RunRow::SteppingOver,
        Phase::Running { goal: Some(GoalKind::Out), .. } => return RunRow::SteppingOut,
        Phase::Running { sleeping: Some(left), .. } => return RunRow::Sleeping(*left),
        Phase::Running { .. } => return RunRow::Running,
        Phase::Paused | Phase::Ready => {}
    }
    let o = &sit.overlays;
    if let Some((step, newest)) = o.rewound {
        RunRow::Rewound { step, newest }
    } else if let LastStop::Breakpoint { addr, .. } = sit.last {
        RunRow::Breakpoint { addr }
    } else if let Some(passes) = o.handler_loop {
        RunRow::HandlerLoop { passes }
    } else if let Some(info) = o.in_handler {
        RunRow::InHandler(info)
    } else if matches!(sit.last, LastStop::UserPause { .. }) {
        RunRow::UserPause
    } else if sit.phase == Phase::Paused {
        RunRow::Paused
    } else {
        RunRow::Ready
    }
}

/// The Run stage's status line (SS §8.2). A live note replaces the right text
/// (shown with [`status_caps`]); a refused Back (F8) explains itself there
/// while no note is up.
pub fn line(inputs: &StageInputs) -> StatusLine {
    let sit = &inputs.run_view.situation;
    let b = Builder { inputs, sit };
    let (lead, items, right) = b.row(&row(sit));
    let (right, right_tooltip, right_is_note) = match inputs.note {
        Some(note) => (status_caps(&note.text), Some(note.text.clone()), true),
        None => {
            let refused = sit.overlays.back_refused.or(inputs.run_view.back_refused).map(|r| match r {
                BackRefusal::NothingToUndo => NOTHING_TO_UNDO,
                BackRefusal::HistoryOff => HISTORY_IS_OFF,
            });
            (refused.map_or(right, str::to_owned), None, false)
        }
    };
    StatusLine { lead: Some(lead), items, right, right_tooltip, right_is_note }
}

/// Builds the parts of one row.
struct Builder<'a> {
    inputs: &'a StageInputs<'a>,
    sit: &'a RunSituation,
}

fn lead(icon: Icon, text: impl Into<String>, role: StatusRole) -> StatusLead {
    StatusLead { icon, text: text.into(), role }
}

fn plain(text: impl Into<String>) -> StatusItem {
    StatusItem { text: text.into(), tooltip: None, click: None }
}

impl Builder<'_> {
    fn machine(&self) -> &Machine {
        self.inputs.machine
    }

    /// `PC 0x{pc:08x}`: hover names the next instruction, click shows the Machine tab.
    fn pc_at(&self, pc: u32) -> StatusItem {
        let tooltip = match pc_instruction(self.machine(), self.inputs.settings.reg_names) {
            Some(next) => format!("Next: {}", next.text()),
            None => PC_TOOLTIP.to_string(),
        };
        StatusItem { text: format!("PC 0x{pc:08x}"), tooltip: Some(tooltip), click: Some(StatusClick::Machine) }
    }

    fn pc(&self) -> StatusItem {
        self.pc_at(self.machine().cpu.pc)
    }

    /// `STEP n` (`STEPS n` once finished): click opens Statistics.
    fn counted(&self, word: &str, text: String) -> StatusItem {
        let text = format!("{word} {text}");
        StatusItem { text, tooltip: Some(EXECUTED_TOOLTIP.to_string()), click: Some(StatusClick::Statistics) }
    }

    fn step(&self) -> StatusItem {
        self.counted("STEP", group_thousands(self.sit.step))
    }

    fn steps(&self) -> StatusItem {
        self.counted("STEPS", group_thousands(self.sit.step))
    }

    fn history_tooltip(&self) -> String {
        format!(
            "How many steps Step Back (F8) can undo (history limit: {}). Change the limit in Settings.",
            group_thousands(self.inputs.ui.history_limit as u64)
        )
    }

    fn history_item(&self, text: impl Into<String>) -> StatusItem {
        StatusItem { text: text.into(), tooltip: Some(self.history_tooltip()), click: None }
    }

    /// Step-back history is off: the overlay says so, or the limit is 0 (SS §8.2
    /// "`HISTORY OFF` if limit 0"), so the rows hold before the classifier
    /// fills the overlay.
    fn history_off(&self) -> bool {
        self.sit.overlays.history_off || self.inputs.ui.history_limit == 0
    }

    /// The history is full (SS §8.2 "when len == limit"): the overlay, or the
    /// counts themselves.
    fn history_full(&self) -> bool {
        let ui = self.inputs.ui;
        self.sit.overlays.history_full || (ui.history_limit > 0 && ui.history_len >= ui.history_limit)
    }

    /// `HISTORY FULL` / `HISTORY OFF`, added to the paused rows when they hold.
    fn history_extra(&self) -> Option<StatusItem> {
        if self.history_off() {
            Some(self.history_item("HISTORY OFF"))
        } else if self.history_full() {
            Some(self.history_item("HISTORY FULL"))
        } else {
            None
        }
    }

    fn row(&self, row: &RunRow) -> (StatusLead, Vec<StatusItem>, String) {
        use StatusRole::{Error, Fg, Info, Ok, Warn};
        match row {
            RunRow::Idle => (lead(Icon::Dot, LEAD_IDLE, Fg), Vec::new(), IDLE_RIGHT.into()),
            RunRow::Ready => {
                let ui = self.inputs.ui;
                let history = if self.history_off() {
                    "HISTORY OFF".to_string()
                } else {
                    format!(
                        "HISTORY {} / {}",
                        group_thousands(ui.history_len as u64),
                        group_thousands(ui.history_limit as u64)
                    )
                };
                let items = vec![self.pc(), self.step(), self.history_item(history)];
                (lead(Icon::Dot, LEAD_READY, Fg), items, READY_RIGHT.into())
            }
            RunRow::Paused => {
                let mut items = vec![self.pc(), self.step()];
                let mut right = PAUSED_RIGHT.to_string();
                if let Some(addr) = self.sit.overlays.silent_div_zero {
                    items.push(plain("NO EXCEPTION"));
                    right = format!("DIV BY ZERO AT 0x{addr:08x}: HI AND LO UNCHANGED");
                } else if self.history_off() {
                    items.push(self.history_item("HISTORY OFF"));
                } else {
                    let on = self.machine().config.delay_slots;
                    items.push(plain(if on { "DELAY SLOTS ON" } else { "DELAY SLOTS OFF" }));
                    items.extend(self.history_extra());
                }
                (lead(Icon::Dot, LEAD_PAUSED, Fg), items, right)
            }
            RunRow::UserPause => {
                let speed = status_caps(&speed_label(self.inputs.settings.run_speed));
                let mut items = vec![self.pc(), self.step(), plain(format!("SPEED {speed}"))];
                items.extend(self.history_extra());
                (lead(Icon::Pause, LEAD_PAUSED_F6, Fg), items, PAUSED_RIGHT.into())
            }
            RunRow::Running => {
                let speed = match self.inputs.run_view.speed {
                    0 => "MAX SPEED".to_string(),
                    n => format!("{} INSTR/S", group_thousands(u64::from(n))),
                };
                (lead(Icon::Play, LEAD_RUNNING, Ok), vec![plain(speed), self.step()], RUNNING_RIGHT.into())
            }
            RunRow::Sleeping(left) => {
                let ms = group_thousands(left.as_millis().try_into().unwrap_or(u64::MAX));
                let items = vec![self.pc(), self.step(), plain(format!("{ms} MS LEFT"))];
                (lead(Icon::QuarterDot, LEAD_SLEEPING, Info), items, SLEEPING_RIGHT.into())
            }
            RunRow::SteppingOver => {
                let items = vec![plain("MAX SPEED (STEP OVER)"), self.step()];
                (lead(Icon::StepOver, LEAD_STEP_OVER, Info), items, STEP_OVER_RIGHT.into())
            }
            RunRow::SteppingOut => {
                let from_main = self.inputs.run_view.goal.as_ref().is_some_and(|g| g.from_main);
                let right = if from_main { STEP_OUT_MAIN_RIGHT } else { STEP_OUT_RIGHT };
                let items = vec![plain("MAX SPEED (STEP OUT)"), self.step()];
                (lead(Icon::Play, LEAD_STEP_OUT, Ok), items, right.into())
            }
            RunRow::Rewound { step, newest } => {
                let items = vec![
                    self.counted("STEP", format!("{} / {}", group_thousands(*step), group_thousands(*newest))),
                    self.pc(),
                ];
                let later = newest.saturating_sub(*step);
                let right = if later == 1 {
                    "1 LATER STEP IS KEPT UNTIL YOU CHANGE SOMETHING".to_string()
                } else {
                    format!("{} LATER STEPS ARE KEPT UNTIL YOU CHANGE SOMETHING", group_thousands(later))
                };
                (lead(Icon::Back, LEAD_REWOUND, Warn), items, right)
            }
            RunRow::Breakpoint { addr } => {
                let book = self.inputs.breakpoints;
                let mut items = vec![self.pc(), self.step()];
                let disabled = book.disabled_count();
                if disabled > 0 {
                    let count = group_thousands(disabled as u64);
                    items.push(plain(match book.first_disabled_line() {
                        Some(loc) if disabled == 1 => {
                            format!("{count} DISABLED (LINE {})", group_thousands(loc.line.into()))
                        }
                        _ => format!("{count} DISABLED"),
                    }));
                }
                items.extend(self.history_extra());
                let right = match book.hits(*addr) {
                    0 => BREAKPOINT_RIGHT.to_string(),
                    1 => format!("HIT 1 TIME · {BREAKPOINT_RIGHT}"),
                    n => format!("HIT {} TIMES · {BREAKPOINT_RIGHT}", group_thousands(n.into())),
                };
                (lead(Icon::Dot, LEAD_BREAKPOINT, Error), items, right)
            }
            RunRow::HandlerLoop { passes } => {
                let (icon, head) = if matches!(self.sit.last, LastStop::UserPause { .. }) {
                    (Icon::Pause, LEAD_PAUSED_F6)
                } else {
                    (Icon::Dot, LEAD_PAUSED)
                };
                let items = vec![self.pc(), plain(format!("PASS {}", group_thousands(*passes))), self.step()];
                (lead(icon, format!("{head} · {REPEATING_EXCEPTION}"), Error), items, STUCK_RIGHT.into())
            }
            RunRow::InHandler(info) => {
                let items = vec![self.pc(), plain("EXL = 1"), self.step()];
                match info.interrupt {
                    Some(source) => {
                        let name = match source {
                            IrqSource::Keyboard { .. } => "KEYBOARD",
                            IrqSource::Display => "DISPLAY",
                        };
                        let right = format!("MAIN RESUMES AT 0x{:08x} AFTER ERET", info.epc);
                        (lead(Icon::Bolt, format!("{LEAD_INTERRUPT} · {name}"), Info), items, right)
                    }
                    None => {
                        let eret = self.machine().current_instruction().is_some_and(|i| i.op == Op::Eret);
                        let right = if eret { HANDLER_ERET_RIGHT } else { HANDLER_RIGHT };
                        let text = format!("{LEAD_IN_HANDLER} · {}", info.cause.mnemonic());
                        (lead(Icon::Bolt, text, Info), items, right.into())
                    }
                }
            }
            RunRow::Waiting(req) => {
                let items = vec![self.pc(), self.step(), plain(format!("SYSCALL {}", self.service_of(req)))];
                let right = match req {
                    IoRequest::ReadInt | IoRequest::ReadFloat | IoRequest::ReadDouble => TYPE_A_NUMBER,
                    IoRequest::ReadString { .. } | IoRequest::ReadFile => TYPE_A_LINE,
                    IoRequest::ReadChar => PRESS_ONE_KEY,
                    _ => ANSWER_THE_DIALOG,
                };
                let head = if req.is_console() { LEAD_WAITING } else { LEAD_DIALOG };
                (lead(Icon::Dot, head, Warn), items, right.into())
            }
            RunRow::Finished { code, exit2 } => {
                let role = if *code == 0 { Ok } else { Warn };
                let mut items = vec![self.steps()];
                if *exit2 {
                    items.push(plain("SYSCALL 17"));
                } else {
                    let wall = self.inputs.run_view.run_wall;
                    if !wall.is_zero() {
                        items.push(plain(seconds(wall)));
                    }
                    items.push(plain(match self.machine().stats.exceptions {
                        0 => "NO EXCEPTIONS".to_string(),
                        1 => "1 EXCEPTION".to_string(),
                        n => format!("{} EXCEPTIONS", group_thousands(n)),
                    }));
                }
                let text = format!("{LEAD_FINISHED} · EXIT CODE {}", group_signed(i64::from(*code)));
                (lead(Icon::Stop, text, role), items, FINISHED_RIGHT.into())
            }
            RunRow::DroppedOff => {
                (lead(Icon::CheckRound, LEAD_FELL_OFF, Ok), vec![self.steps()], FALL_OFF_RIGHT.into())
            }
            RunRow::Stopped(stop) => self.stopped(stop),
        }
    }

    /// The syscall service a wait is for.
    fn service_of(&self, req: &IoRequest) -> u32 {
        match req {
            IoRequest::ReadInt => 5,
            IoRequest::ReadFloat => 6,
            IoRequest::ReadDouble => 7,
            IoRequest::ReadString { .. } => 8,
            IoRequest::ReadChar => 12,
            IoRequest::ReadFile => 14,
            IoRequest::Confirm { .. } => 50,
            IoRequest::InputInt { .. } => 51,
            IoRequest::InputFloat { .. } => 52,
            IoRequest::InputDouble { .. } => 53,
            IoRequest::InputString { .. } => 54,
            IoRequest::Message { .. } => 55,
            // 56–59 share one request; `$v0` still holds the service while it waits.
            IoRequest::MessageValue { .. } => match self.machine().cpu.reg(registers::V0) {
                v @ 56..=59 => v,
                _ => 56,
            },
        }
    }

    /// The cause the machine halted with, if any.
    fn halt_cause(&self) -> Option<ExceptionCause> {
        match &self.machine().status {
            Status::Halted(Halt::Error(e)) => e.cause,
            _ => None,
        }
    }

    fn stopped(&self, stop: &Stop) -> (StatusLead, Vec<StatusItem>, String) {
        let cause = |c: ExceptionCause| Some(format!("{} ({})", c.mnemonic(), c.code()));
        let error = RUNTIME_ERROR_RIGHT.to_string();
        let no_handler = || plain("NO HANDLER");
        // The lead's text after `STOPPED · ` (none for an error without an exception).
        let (head, items, right) = match stop {
            Stop::MemFault { cause: c, pc, text_store, .. } => {
                let third = if *text_store { plain("SELF-MODIFYING CODE OFF") } else { no_handler() };
                (cause(*c), vec![self.pc_at(*pc), self.step(), third], error)
            }
            Stop::Overflow { pc } => {
                (cause(ExceptionCause::Overflow), vec![self.pc_at(*pc), self.step(), no_handler()], error)
            }
            Stop::Trap { pc } => (cause(ExceptionCause::Trap), vec![self.pc_at(*pc), self.step(), no_handler()], error),
            Stop::Break { pc, in_div, .. } => {
                let mut head = cause(ExceptionCause::Breakpoint);
                if *in_div && let Some(head) = &mut head {
                    head.push_str(" · DIVISION BY ZERO");
                }
                (head, vec![self.pc_at(*pc), self.step(), no_handler()], error)
            }
            Stop::ReservedInstruction { pc } => {
                (cause(ExceptionCause::ReservedInstruction), vec![self.pc_at(*pc), self.step(), no_handler()], error)
            }
            Stop::BadJump { from, target } => {
                let at = if *target == 0 { "0".to_string() } else { format!("0x{target:08x}") };
                let head = match self.halt_cause() {
                    Some(c) => format!("{} (PC = {at})", c.mnemonic()),
                    None => format!("NO INSTRUCTION (PC = {at})"),
                };
                let right = match from.and_then(|t| decode(t.word)) {
                    Some(i) if matches!(i.op, Op::Jr | Op::Jalr) => {
                        let rs = registers::gpr_display(i.rs(), self.inputs.settings.reg_names);
                        format!("BACK (F8) RETURNS TO THE {} {}", i.op.mnemonic(), rs).to_uppercase()
                    }
                    Some(i) => format!("BACK (F8) RETURNS TO THE {}", i.op.mnemonic().to_uppercase()),
                    None => error,
                };
                (Some(head), vec![self.pc_at(*target), self.step()], right)
            }
            Stop::InvalidSyscall { pc, service } => {
                // `$v0` as the program sees it: a signed word.
                let v0 = group_signed(i64::from(i32::from_ne_bytes(service.to_ne_bytes())));
                let items = vec![self.pc_at(*pc), self.step(), plain(format!("$V0 = {v0}"))];
                let right = match self.fix_line(*pc) {
                    Some(place) => format!("BACK (F8) · FIX {place}"),
                    None => error,
                };
                (Some("INVALID SYSCALL".to_string()), items, right)
            }
            Stop::Other { pc, .. } => match self.halt_cause() {
                Some(c) => (cause(c), vec![self.pc_at(*pc), self.step(), no_handler()], error),
                None => (None, vec![self.pc_at(*pc), self.step()], error),
            },
        };
        let text = match head {
            Some(head) => format!("{LEAD_STOPPED} · {head}"),
            None => LEAD_STOPPED.to_string(),
        };
        (lead(Icon::Cross, text, StatusRole::Error), items, right)
    }

    /// Where to fix an invalid syscall: the line of the instruction that last
    /// wrote `$v0` when the history knows it, else the syscall's own line.
    fn fix_line(&self, syscall_pc: u32) -> Option<String> {
        let machine = self.machine();
        let program = machine.program.as_deref()?;
        let pc = last_writer_of_v0(machine).unwrap_or(syscall_pc);
        let loc = program.text_at(pc).or_else(|| program.text_at(syscall_pc))?.loc;
        let line = group_thousands(loc.line.into());
        Some(match loc.file {
            0 => format!("LINE {line} IN WRITE"),
            n => match program.files.get(usize::from(n)) {
                Some(file) => format!("LINE {line} OF {}", file.name.to_uppercase()),
                None => format!("LINE {line}"),
            },
        })
    }
}

/// How far back [`last_writer_of_v0`] looks.
const WRITER_SCAN: usize = 10_000;

/// The address of the newest recorded instruction that changed `$v0`.
fn last_writer_of_v0(machine: &Machine) -> Option<u32> {
    let mut after = machine.cpu.reg(registers::V0);
    for rec in machine.history.iter().rev().take(WRITER_SCAN) {
        let before = rec.cpu.reg(registers::V0);
        if before != after {
            // A debugger edit changed it: no source line to point at.
            return (!rec.edit).then_some(rec.cpu.pc);
        }
        after = before;
    }
    None
}

/// `0.04 S`: a run's wall time with two decimals.
fn seconds(wall: Duration) -> String {
    let hundredths = (wall.as_secs_f64() * 100.0).round() as u64;
    format!("{}.{:02} S", group_thousands(hundredths / 100), hundredths % 100)
}

/// [`group_thousands`] for a signed number.
fn group_signed(n: i64) -> String {
    let digits = group_thousands(n.unsigned_abs());
    if n < 0 { format!("-{digits}") } else { digits }
}

/// The lead's hover text (SS §8.5): the `StatusKind` explanation of the row,
/// extended for the rows `StatusKind` has no kind for. Leads of other stages
/// have none.
pub fn lead_explanation(lead: &StatusLead) -> Option<&'static str> {
    let text = lead.text.as_str();
    if text.contains(REPEATING_EXCEPTION) {
        return Some(
            "The same exception keeps being taken at the same address: the handler returns to the instruction \
             that faults again. Add 4 to EPC before eret to skip it.",
        );
    }
    let head = text.split(" · ").next().unwrap_or(text);
    let kind = match head {
        LEAD_IDLE => StatusKind::Idle,
        LEAD_READY => StatusKind::Ready,
        LEAD_PAUSED | LEAD_PAUSED_F6 => StatusKind::Paused,
        LEAD_RUNNING => StatusKind::Running,
        LEAD_SLEEPING => StatusKind::Sleeping,
        LEAD_BREAKPOINT => StatusKind::PausedAtBreakpoint,
        LEAD_WAITING | LEAD_DIALOG => StatusKind::WaitingForInput,
        LEAD_FINISHED => StatusKind::Finished(0),
        LEAD_FELL_OFF => StatusKind::FinishedDroppedOff,
        LEAD_STOPPED => StatusKind::Error,
        LEAD_STEP_OVER => {
            return Some(
                "Step over (F10) runs the call at full speed and stops when it returns, or earlier at a \
                 breakpoint. Press Pause (F6) to stop it.",
            );
        }
        LEAD_STEP_OUT => {
            return Some(
                "Step out (F11) runs at full speed until the current function returns. Press Pause (F6) to \
                 stop it.",
            );
        }
        LEAD_REWOUND => {
            return Some(
                "You went back in the recorded history. Step (F7) or Continue (F5) runs from here; the later \
                 steps are kept until you change something.",
            );
        }
        LEAD_IN_HANDLER => {
            return Some("Your exception handler in .ktext is running (EXL = 1). eret returns to the address in EPC.");
        }
        LEAD_INTERRUPT => {
            return Some(
                "A device interrupt is being handled in .ktext (EXL = 1). eret resumes the interrupted code \
                 at EPC.",
            );
        }
        _ => return None,
    };
    Some(kind.explanation())
}

impl From<&RunSituation> for StatusKind {
    /// The status kind of a run situation, so `explanation()` keeps working
    /// on the new model (SS §8.2).
    fn from(sit: &RunSituation) -> Self {
        let at_breakpoint = matches!(sit.last, LastStop::Breakpoint { .. });
        match &sit.phase {
            Phase::Idle => StatusKind::Idle,
            Phase::Ready if at_breakpoint => StatusKind::PausedAtBreakpoint,
            Phase::Ready => StatusKind::Ready,
            Phase::Running { sleeping: Some(_), .. } => StatusKind::Sleeping,
            Phase::Running { .. } => StatusKind::Running,
            Phase::Waiting(_) => StatusKind::WaitingForInput,
            Phase::Paused if at_breakpoint => StatusKind::PausedAtBreakpoint,
            Phase::Paused => StatusKind::Paused,
            Phase::Finished { code, .. } => StatusKind::Finished(*code),
            Phase::DroppedOff => StatusKind::FinishedDroppedOff,
            Phase::Stopped(_) => StatusKind::Error,
        }
    }
}

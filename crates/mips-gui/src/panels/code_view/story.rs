//! The run story (RC §3.3–§3.6, §5, §6): the texts the Run stage tells about
//! where the run is — the CODE view's header crumb, its one banner, the rows
//! whose look the situation sets, the history bar's label and the top dock's
//! strip.
//!
//! Everything here is a pure function of a [`StoryCtx`]: the machine, the
//! situation the shell classified this frame, the shell's [`RunView`], the
//! breakpoint book and the settings. Board texts that only illustrate a
//! program (`n = 13`, `5th round`, `— base case next`) are left out (D37);
//! register names and values stand in for source parameter names.
//!
//! The value hints of the rows come from [`super::hints::HintEngine`], which
//! also folds in [`row_overrides`].

use super::hints::{self, HINT_SCAN_LIMIT};
use crate::breakpoint_list::BreakpointBook;
use crate::panels::inspector::analysis;
use crate::panels::{Action, RefTarget};
use crate::run_loop::{group_thousands, speed_short};
use crate::run_state::{BackRefusal, GoalKind, HandlerInfo, IrqSource, LastStop, Phase, RunSituation, RunView, Stop};
use crate::settings::{Settings, SettingsFocus};
use crate::wb;
use mips_core::history::CallDelta;
use mips_core::isa::registers::{self, gpr_display};
use mips_core::isa::{Instr, Op, decode};
use mips_core::layout::{EXCEPTION_HANDLER, Segment, TEXT_BASE};
use mips_core::{CallFrame, ExceptionCause, FrameKind, Halt, IoRequest, Machine, Program, SourceLoc, Status, syscalls};

/// What the story texts read.
pub struct StoryCtx<'a> {
    pub machine: &'a Machine,
    pub situation: &'a RunSituation,
    pub run_view: &'a RunView,
    pub breakpoints: &'a BreakpointBook,
    pub settings: &'a Settings,
}

// ---- Verbatim texts (RC §3.3–§3.4, §5, §6).

/// The crumb tail of a live run (`{file} · running — …`).
pub const RUNNING_CRUMB: &str = "running — values appear when paused";
/// The crumb of a finished run (exit code 0), after the file name.
pub const FINISHED_CRUMB: &str = "finished · numbers show how many times each line ran";
/// The label of B25's action, shown when a code line is selected.
pub const RUN_TO_CURSOR: &str = "Run to cursor";
/// Between crumb parts.
pub const SEP: &str = " · ";
/// Between call frames.
pub const FRAME_SEP: &str = " ▸ ";
/// The top strip of a live run at Max (and of goal runs).
pub const SNAPSHOT_STRIP_MAX: &str =
    "Running at max speed — this is a snapshot, refreshed 4× a second (below 60 steps/s it animates every step)";
/// The top strip of a stop by a memory fault.
pub const MEM_FAULT_STRIP: &str = "Stopped by an exception · details in CP0 · Back undoes the faulting step";
/// The history bar's legend for the hatched recorded future (the bar paints `▓` as a swatch).
pub const RECORDED_FUTURE: &str = "▓ = recorded future";

/// Frames with `$a0` at entry this far from zero show it (`fact(2)`); others show the name only (D30).
pub const ARG_SHOWN_BELOW: i64 = 100_000;
/// A run of this many calls of the same function collapses to `name ×count`.
pub const COLLAPSE_RUN: usize = 3;

// ---- Small lookups.

fn program<'a>(cx: &StoryCtx<'a>) -> Option<&'a Program> {
    cx.machine.program.as_deref()
}

/// The source line of the instruction at `addr`.
pub fn line_at(machine: &Machine, addr: u32) -> Option<SourceLoc> {
    Some(machine.program.as_deref()?.text_at(addr)?.loc)
}

/// The display name of source file `file` (`fact.asm`).
pub fn file_name(machine: &Machine, file: u16) -> String {
    let files = machine.program.as_deref().map(|p| p.files.as_slice()).unwrap_or_default();
    match files.get(usize::from(file)).or_else(|| files.first()) {
        Some(f) if !f.name.is_empty() => f.name.clone(),
        _ => "untitled".to_string(),
    }
}

/// The source statement of the instruction at `addr` (`jal fact`), else its disassembly.
pub fn statement(machine: &Machine, addr: u32) -> String {
    if let Some(entry) = machine.program.as_deref().and_then(|p| p.text_at(addr)) {
        return entry.source.clone();
    }
    match decode(machine.mem.peek_u32(addr)) {
        Some(ins) => {
            let program = machine.program.as_deref();
            let names = |a: u32| program.and_then(|p| p.label_at(a)).map(str::to_string);
            let opts = mips_core::isa::DisasmOptions { symbols: Some(&names), ..Default::default() };
            mips_core::isa::disassemble(&ins, addr, &opts)
        }
        None => format!("{addr:#010x}"),
    }
}

/// The mnemonic of the statement at `addr` as written (`beqz`, `sw`, `div`).
pub fn mnemonic(machine: &Machine, addr: u32) -> String {
    let text = statement(machine, addr);
    text.split_whitespace().next().unwrap_or("").to_ascii_lowercase()
}

/// The instruction in memory at `addr`, if it decodes.
fn instr_at(machine: &Machine, addr: u32) -> Option<Instr> {
    decode(machine.mem.peek_u32(addr))
}

/// The address the program executed last (the newest recorded step, else the
/// newest trace entry).
pub fn last_executed(machine: &Machine) -> Option<u32> {
    machine.history.iter().rev().find(|r| !r.edit).map(|r| r.cpu.pc).or_else(|| machine.trace.last().map(|t| t.pc))
}

/// The entries of the program's functions, ascending: the entry point, every
/// call target (`jal`, `bal`, …) and the exception handler. Loop labels are
/// not functions.
pub fn function_entries(program: &Program, start_at_main: bool) -> Vec<u32> {
    let mut entries = vec![program.entry_point(start_at_main)];
    for e in &program.text {
        if let Some(ins) = decode(e.word).filter(|i| i.op.links())
            && let Some(target) = ins.static_target(e.addr)
            && program.text_at(target).is_some()
        {
            entries.push(target);
        }
    }
    if program.has_exception_handler() {
        entries.push(EXCEPTION_HANDLER);
    }
    entries.sort_unstable();
    entries.dedup();
    entries
}

/// The entry of the function holding `addr` (the nearest function entry at or
/// before it, in the same segment).
pub fn function_start(entries: &[u32], addr: u32) -> Option<u32> {
    let before = entries.partition_point(|&e| e <= addr);
    entries[..before].last().copied().filter(|&e| Segment::of(e) == Segment::of(addr))
}

/// The label of an address: the label defined there, else the nearest label
/// before it in the same segment, else its address.
pub fn label_name(program: &Program, addr: u32) -> String {
    if let Some(name) = program.label_at(addr) {
        return name.to_string();
    }
    nearest_label(program, addr).unwrap_or_else(|| format!("{addr:#010x}"))
}

/// The nearest label at or before `addr` in the same segment.
pub fn nearest_label(program: &Program, addr: u32) -> Option<String> {
    let before = program.symbols.partition_point(|s| s.addr <= addr);
    let label = program.symbols[..before].last().filter(|s| Segment::of(s.addr) == Segment::of(addr))?;
    Some(label.name.clone())
}

/// The name of the function holding `addr` (`main`, `fact`).
pub fn function_name(machine: &Machine, addr: u32) -> Option<String> {
    let program = machine.program.as_deref()?;
    let entries = function_entries(program, machine.config.start_at_main);
    match function_start(&entries, addr) {
        Some(entry) => Some(label_name(program, entry)),
        None => nearest_label(program, addr),
    }
}

/// `name(a0)` for a call frame, with `$a0` at entry shown when it is small (D30).
pub fn frame_text(name: &str, a0: Option<u32>) -> String {
    match a0 {
        Some(v) if i64::from(v as i32).abs() < ARG_SHOWN_BELOW => format!("{name}({})", v as i32),
        _ => name.to_string(),
    }
}

/// `1st`, `2nd`, `3rd`, `4th`, `11th`, `21st`, `1,001st`.
pub fn ordinal(n: u64) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{}{suffix}", group_thousands(n))
}

/// `{n} instruction(s)`.
fn instructions(n: u64) -> String {
    if n == 1 { "1 instruction".to_string() } else { format!("{} instructions", group_thousands(n)) }
}

fn reg(cx: &StoryCtx, i: usize) -> String {
    gpr_display(i, cx.settings.reg_names)
}

fn line_text(loc: SourceLoc) -> String {
    format!("line {}", group_thousands(u64::from(loc.line)))
}

/// The service name of syscall `n` (`read_int`), else `syscall {n}`.
fn service(n: u32) -> String {
    syscalls::service_name(n).map_or_else(|| format!("syscall {n}"), str::to_string)
}

// ---- Call frames.

/// One part of the crumb's call chain: a function entry and `$a0` at entry
/// (none for the outermost function).
#[derive(Clone, Copy)]
struct FramePart {
    entry: u32,
    a0: Option<u32>,
}

/// The call chain, outermost first: the labelled entry point, then every call
/// frame (exception frames are skipped). `upto` keeps only the frames before
/// the first one `upto` called (the call being stepped over).
fn call_parts(cx: &StoryCtx, depth: Option<usize>) -> Vec<FramePart> {
    let Some(program) = program(cx) else { return Vec::new() };
    let mut parts = Vec::new();
    let entry = program.entry_point(cx.machine.config.start_at_main);
    if program.text_at(entry).is_some() && nearest_label(program, entry).is_some() {
        parts.push(FramePart { entry, a0: None });
    }
    // `depth`: only the frames that were on the stack when a Step Over began
    // (R41; a recursive call can push frames with the same call site).
    let frames = cx.machine.call_stack().iter().filter(|f| f.kind == FrameKind::Call);
    for frame in frames.take(depth.unwrap_or(usize::MAX)) {
        parts.push(FramePart { entry: frame.entry, a0: Some(frame.args[0]) });
    }
    parts
}

/// The call chain as text: runs of [`COLLAPSE_RUN`] or more calls of the same
/// function collapse to `name ×count` (`msort ×31,201`). Names are looked up
/// once per run, so a deep recursion costs one label lookup.
fn chain(program: &Program, parts: &[FramePart]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < parts.len() {
        let run = parts[i..].iter().take_while(|p| p.entry == parts[i].entry).count();
        let name = label_name(program, parts[i].entry);
        if run >= COLLAPSE_RUN {
            out.push(format!("{name} ×{}", group_thousands(run as u64)));
        } else {
            out.extend(parts[i..i + run].iter().map(|p| frame_text(&name, p.a0)));
        }
        i += run;
    }
    out
}

/// `{file} · {frames} ▸ line {n}`.
fn base(file: &str, frames: &[String], loc: Option<SourceLoc>) -> String {
    let mut parts: Vec<String> = frames.to_vec();
    if let Some(loc) = loc {
        parts.push(line_text(loc));
    }
    if parts.is_empty() { file.to_string() } else { format!("{file}{SEP}{}", parts.join(FRAME_SEP)) }
}

/// Where the program was when the exception handler was entered: the EPC the
/// handler started with (kept by the call stack's exception frame, so a
/// handler that already moved EPC past the faulting instruction still names
/// it), else EPC now.
pub fn handler_origin(m: &Machine, info: &HandlerInfo) -> u32 {
    m.call_stack()
        .iter()
        .rev()
        .find(|f| matches!(f.kind, FrameKind::Exception { .. }))
        .map_or(info.epc, |f| f.return_addr)
}

/// The frames shown in the exception handler.
fn handler_frames(cx: &StoryCtx, info: &HandlerInfo) -> Vec<String> {
    match info.cause {
        ExceptionCause::Interrupt => {
            let label = program(cx).and_then(|p| nearest_label(p, cx.machine.cpu.pc));
            let mut parts = vec!["⚡ interrupt".to_string()];
            parts.extend(label);
            parts
        }
        _ => vec!["⚡ exception handler (.ktext)".to_string()],
    }
}

// ---- Focus line.

/// The PC of the instruction a stop is about.
fn stop_pc(stop: &Stop) -> Option<u32> {
    match stop {
        Stop::MemFault { pc, .. }
        | Stop::Overflow { pc }
        | Stop::Trap { pc }
        | Stop::Break { pc, .. }
        | Stop::ReservedInstruction { pc }
        | Stop::InvalidSyscall { pc, .. }
        | Stop::Other { pc, .. } => Some(*pc),
        Stop::BadJump { .. } => None,
    }
}

/// The line the CODE view keeps in sight (RC §3.2): the PC's line while
/// paused, waiting or running; the call being stepped over; the sleeping
/// syscall; the exit syscall or the last line run once finished; the faulting
/// instruction (for a bad jump, the jump) once stopped. A PC outside the source
/// falls back to the last jump, then the last instruction run.
pub fn focus_line(cx: &StoryCtx) -> Option<SourceLoc> {
    let m = cx.machine;
    let at = |addr: u32| line_at(m, addr);
    let fallback = || m.last_transfer().and_then(|t| at(t.from)).or_else(|| last_executed(m).and_then(at));
    match &cx.situation.phase {
        Phase::Idle => None,
        Phase::Finished { .. } | Phase::DroppedOff => last_executed(m).and_then(at).or_else(|| at(m.cpu.pc)),
        Phase::Stopped(Stop::BadJump { from, .. }) => from.and_then(|t| at(t.from)).or_else(fallback),
        Phase::Stopped(stop) => stop_pc(stop).and_then(at).or_else(fallback),
        Phase::Running { goal: Some(GoalKind::Over), .. } if cx.run_view.goal.is_some() => {
            cx.run_view.goal.as_ref().and_then(|g| at(g.from)).or_else(|| at(m.cpu.pc))
        }
        Phase::Running { sleeping: Some(_), .. } => last_executed(m).and_then(at).or_else(|| at(m.cpu.pc)),
        _ => at(m.cpu.pc).or_else(fallback),
    }
}

// ---- Crumb.

/// The CODE view's header crumb (RC §3.3): `{file} · {frames} ▸ line {n}{ · tail}`.
pub fn crumb(cx: &StoryCtx) -> String {
    let m = cx.machine;
    let Some(program) = program(cx) else { return String::new() };
    if cx.situation.phase == Phase::Idle {
        return String::new();
    }
    let focus = focus_line(cx);
    let file = file_name(m, focus.map_or(0, |l| l.file));
    let o = &cx.situation.overlays;
    let chain_now = || chain(program, &call_parts(cx, None));
    let with_tail = |text: String, tail: &str| format!("{text}{SEP}{tail}");
    match &cx.situation.phase {
        Phase::Running { goal, sleeping } => {
            let goal_info = cx.run_view.goal.as_ref();
            if *goal == Some(GoalKind::Over)
                && let Some(g) = goal_info
            {
                let frames = chain(program, &call_parts(cx, Some(g.call_depth)));
                return with_tail(base(&file, &frames, line_at(m, g.from)), &format!("stepping over {}", g.from_text));
            }
            if *goal == Some(GoalKind::Out)
                && let Some(g) = goal_info.filter(|g| g.from_main)
            {
                let func = g.func.clone().unwrap_or_else(|| "main".to_string());
                let line = line_at(m, g.from).map_or_else(|| format!("{:#010x}", g.from), line_text);
                return format!("{file}{SEP}F11 pressed in {func} ({line}, $ra = 0) — running like Continue");
            }
            if cx.run_view.live {
                return format!("{file}{SEP}{RUNNING_CRUMB}");
            }
            if sleeping.is_some() {
                // A paced sleep: the innermost frame plus the label of the loop it sleeps in.
                let mut frames = chain_now();
                if let Some(at) = last_executed(m)
                    && let Some(label) = nearest_label(program, at)
                    && frames.last().is_none_or(|f| !f.starts_with(label.as_str()))
                {
                    frames.push(label);
                }
                let n = m.cpu.reg(registers::V0);
                return with_tail(base(&file, &frames, focus), &format!("syscall {n} ({})", service(n)));
            }
            return base(&file, &chain_now(), focus);
        }
        Phase::Finished { code: 0, .. } => return format!("{file}{SEP}{FINISHED_CRUMB}"),
        Phase::Finished { .. } => {
            let at = last_executed(m).unwrap_or(m.cpu.pc);
            let label = nearest_label(program, at).unwrap_or_else(|| "the end".to_string());
            let line = focus.map_or_else(String::new, |l| format!("{FRAME_SEP}{}", line_text(l)));
            return format!("{file}{SEP}finished at {label}{line}");
        }
        Phase::DroppedOff => {
            let line = focus.map_or_else(|| "the last line".to_string(), line_text);
            return format!("{file}{SEP}finished after {line}");
        }
        Phase::Stopped(Stop::BadJump { target, .. }) => {
            let line = focus.map_or_else(|| "the last line".to_string(), line_text);
            return format!("{file}{SEP}stopped after {line}{SEP}PC = {target:#010x}");
        }
        _ => {}
    }
    let handler_loop = o.handler_loop.filter(|_| o.rewound.is_none());
    if let (Some(count), Some(_)) = (handler_loop, o.in_handler) {
        return format!("{file}{SEP}⚡ exception handler{SEP}pass {}", group_thousands(count));
    }
    let frames = match &o.in_handler {
        Some(info) => handler_frames(cx, info),
        None => chain_now(),
    };
    let text = base(&file, &frames, focus);
    match crumb_tail(cx, focus) {
        Some(tail) => with_tail(text, &tail),
        None => text,
    }
}

/// The tail of a paused, waiting or stopped crumb.
fn crumb_tail(cx: &StoryCtx, focus: Option<SourceLoc>) -> Option<String> {
    let m = cx.machine;
    let o = &cx.situation.overlays;
    match &cx.situation.phase {
        Phase::Stopped(stop) => return Some(stop_tail(cx, stop, focus)),
        Phase::Waiting(req) => {
            let n = m.cpu.reg(registers::V0);
            let name = syscalls::service_name(n).map_or_else(|| request_name(req).to_string(), str::to_string);
            return Some(format!("syscall {n} ({name})"));
        }
        _ => {}
    }
    if o.rewound.is_some() {
        return Some("viewing the past".to_string());
    }
    if let Some(info) = &o.in_handler {
        let epc = handler_origin(m, info);
        let at = line_at(m, epc).map_or_else(|| format!("{epc:#010x}"), line_text);
        return Some(match info.cause {
            ExceptionCause::Interrupt => {
                let func = function_name(m, epc).unwrap_or_else(|| "the program".to_string());
                format!("{func} was at {at}")
            }
            _ => format!("from {} on {at}", mnemonic(m, epc)),
        });
    }
    if let LastStop::GoalDone { kind: GoalKind::Out, callee, count, .. } = &cx.situation.last
        && cx.situation.phase == Phase::Paused
    {
        let left = returned_frame(m, *callee, *count);
        return Some(format!("back from {}", callee_text(m, *callee, left.as_ref())));
    }
    if o.silent_div_zero.is_some() {
        return Some("no exception happened".to_string());
    }
    if o.back_refused == Some(BackRefusal::HistoryOff) {
        return Some("step-back history is off".to_string());
    }
    if cx.situation.phase == Phase::Ready {
        return Some("just reset — nothing has run yet".to_string());
    }
    None
}

/// The name of a request, when `$v0` names no service.
fn request_name(req: &IoRequest) -> &'static str {
    match req {
        IoRequest::ReadInt => "read_int",
        IoRequest::ReadFloat => "read_float",
        IoRequest::ReadDouble => "read_double",
        IoRequest::ReadString { .. } => "read_string",
        IoRequest::ReadChar => "read_char",
        IoRequest::ReadFile => "read",
        _ => "dialog",
    }
}

/// The crumb tail of a stop.
fn stop_tail(cx: &StoryCtx, stop: &Stop, focus: Option<SourceLoc>) -> String {
    let m = cx.machine;
    match stop {
        Stop::MemFault { text_store: true, .. } => "Self-modifying code is off".to_string(),
        Stop::MemFault { .. } | Stop::Overflow { .. } | Stop::ReservedInstruction { .. } => {
            "stopped by an exception".to_string()
        }
        Stop::Trap { .. } => "stopped by a trap".to_string(),
        Stop::Break { pc, in_div: true, .. } => format!("stopped inside {}", mnemonic(m, *pc)),
        Stop::Break { .. } => match jumped_here(m, focus) {
            Some(from) => {
                let line = line_at(m, from).map_or_else(|| format!("{from:#010x}"), line_text);
                format!("{} on {line} jumped here", mnemonic(m, from))
            }
            None => "stopped by a break instruction".to_string(),
        },
        Stop::InvalidSyscall { .. } => "syscall".to_string(),
        Stop::BadJump { .. } | Stop::Other { .. } => "stopped by an error".to_string(),
    }
}

/// The last jump or branch landed on the focus line: where it came from.
fn jumped_here(m: &Machine, focus: Option<SourceLoc>) -> Option<u32> {
    let t = m.last_transfer()?;
    (focus.is_some() && line_at(m, t.target) == focus && line_at(m, t.from) != focus).then_some(t.from)
}

/// The call frame a Step Out (or a return) just left: the newest frame the
/// recorded steps popped, of function `callee` when known, among the last
/// `count` steps (plus the delay slot).
pub fn returned_frame(m: &Machine, callee: Option<u32>, count: u64) -> Option<CallFrame> {
    let look = usize::try_from(count).unwrap_or(usize::MAX).saturating_add(2).min(HINT_SCAN_LIMIT);
    let matches = |f: &CallFrame| f.kind == FrameKind::Call && callee.is_none_or(|c| f.entry == c);
    for rec in m.history.iter().rev().take(look) {
        match &rec.calls {
            CallDelta::Popped(f) if matches(f) => return Some(*f),
            CallDelta::PoppedMany(frames) => {
                if let Some(f) = frames.iter().rev().find(|f| matches(f)) {
                    return Some(*f);
                }
            }
            _ => {}
        }
    }
    None
}

/// `fact(1)`: the function a frame (or an entry address) is, with `$a0` at entry.
fn callee_text(m: &Machine, callee: Option<u32>, frame: Option<&CallFrame>) -> String {
    let entry = frame.map(|f| f.entry).or(callee);
    let name = match (m.program.as_deref(), entry) {
        (Some(p), Some(e)) => label_name(p, e),
        _ => "the function".to_string(),
    };
    frame_text(&name, frame.map(|f| f.args[0]))
}

// ---- Banner (RC §3.4).

/// A banner over the code: role, title, text and its actions.
pub struct BannerSpec {
    pub role: wb::Role,
    pub title: String,
    pub text: String,
    pub actions: Vec<(String, Action)>,
}

fn spec(
    role: wb::Role,
    title: impl Into<String>,
    text: impl Into<String>,
    actions: Vec<(String, Action)>,
) -> BannerSpec {
    BannerSpec { role, title: title.into(), text: text.into(), actions }
}

fn back() -> (String, Action) {
    ("◀ Back".to_string(), Action::StepBack)
}

fn explain() -> (String, Action) {
    ("Explain".to_string(), Action::ShowReference(RefTarget::Topic("exceptions-and-interrupts".to_string())))
}

fn pause() -> (String, Action) {
    ("❚❚ Pause (F6)".to_string(), Action::Pause)
}

fn back_to_review() -> (String, Action) {
    ("Back to review".to_string(), Action::StepBack)
}

/// The banner of the situation, if any (RC §3.4: at most one, the first row
/// of the B1–B27 table that applies).
#[cfg(test)]
pub fn banner(cx: &StoryCtx) -> Option<BannerSpec> {
    banner_with_selection(cx, None)
}

/// [`banner`], with the first address of the selected code line: B25 (paused
/// with F6) then offers `Run to cursor` (`Action::RunTo`).
pub fn banner_with_selection(cx: &StoryCtx, selected: Option<u32>) -> Option<BannerSpec> {
    use wb::Role;
    let m = cx.machine;
    program(cx)?;
    let sit = cx.situation;
    let o = &sit.overlays;
    match &sit.phase {
        Phase::Idle => return None,
        Phase::Stopped(stop) => return Some(stop_banner(cx, stop)),
        Phase::Finished { code: 0, .. } => {
            let steps = group_thousands(m.stats.instructions);
            let busiest = busiest_function(m)
                .map_or_else(String::new, |(name, n)| format!("{SEP}{name} ran {}×", group_thousands(n)));
            let actions = vec![back_to_review(), ("Statistics".to_string(), Action::ShowStatistics)];
            return Some(spec(
                Role::Ok,
                "Program finished",
                format!("exit code 0{SEP}{steps} steps{busiest}"),
                actions,
            ));
        }
        Phase::Finished { code, .. } => {
            let text = "syscall 17 (exit2) · a non-zero code usually means “something went wrong”";
            return Some(spec(Role::Warn, format!("Finished with exit code {code}"), text, vec![back_to_review()]));
        }
        Phase::DroppedOff => {
            let text = "it dropped off the bottom — no syscall 10, so the simulator stopped after the last line";
            return Some(spec(Role::Ok, "Program finished", text, vec![back_to_review()]));
        }
        _ => {}
    }
    let running = matches!(sit.phase, Phase::Running { .. });
    // B14: a handler loop (not while rewound: the exception record is not rewound, R30).
    if let Some(count) = o.handler_loop.filter(|_| o.rewound.is_none()) {
        let at = cx.run_view.last_exception.map_or(m.cpu.cp0[registers::CP0_EPC], |e| e.pc);
        let text = format!("same exception ×{} — EPC never moves past the {}", group_thousands(count), mnemonic(m, at));
        return Some(spec(Role::Error, "Handler loop", text, vec![back(), explain()]));
    }
    // B15: rewound.
    if let Some((cur, newest)) = o.rewound
        && !running
    {
        let title = format!("Rewound to step {} of {}", group_thousands(cur), group_thousands(newest));
        let text =
            format!("Step/Continue replay · editing anything drops the {} later steps", group_thousands(newest - cur));
        return Some(spec(Role::Hi, title, text, vec![("Jump to latest".to_string(), Action::JumpToLatest)]));
    }
    // B16 / B17: goal runs.
    if let Phase::Running { goal: Some(kind), .. } = &sit.phase
        && let Some(g) = &cx.run_view.goal
    {
        match kind {
            GoalKind::Over => {
                let line = line_at(m, g.from).map_or_else(|| format!("{:#010x}", g.from), line_text);
                let text =
                    format!("{line}: {} runs at max speed until it returns · F6, F8 or F12 stops it", g.from_text);
                return Some(spec(Role::Info, "Stepping over the call…", text, vec![pause()]));
            }
            GoalKind::Out if g.from_main => {
                let text = "$ra was 0 at F11: nothing called main · stops at exit, a breakpoint or F6";
                return Some(spec(Role::Info, "Step Out from main runs like Continue", text, vec![pause()]));
            }
            _ => {}
        }
    }
    if running {
        return None;
    }
    // B18 / B19: waiting.
    if let Phase::Waiting(req) = &sit.phase {
        if req.is_console() {
            let action = ("Focus console".to_string(), Action::FocusConsoleInput);
            return Some(spec(Role::Hi, "Waiting for input", waiting_text(req), vec![action]));
        }
        let n = m.cpu.reg(registers::V0);
        let text = format!("the program opened a dialog ({}) — answer it to continue", service(n));
        return Some(spec(Role::Hi, "Waiting for your answer", text, Vec::new()));
    }
    // B20: paused at a breakpoint, while the PC is still there.
    if let LastStop::Breakpoint { addr, hit } = sit.last
        && sit.phase == Phase::Paused
        && m.cpu.pc == addr
    {
        return Some(breakpoint_banner(cx, addr, hit));
    }
    // B21: a Step Out returned.
    if let LastStop::GoalDone { kind: GoalKind::Out, callee, count, .. } = sit.last
        && sit.phase == Phase::Paused
    {
        let frame = returned_frame(m, callee, count);
        let who = callee_text(m, callee, frame.as_ref());
        let site = frame.map(|f| f.call_site).unwrap_or_else(|| m.cpu.pc.wrapping_sub(call_size(m)));
        let line = line_at(m, site).map_or_else(|| format!("{site:#010x}"), line_text);
        let title = format!("Returned to the caller ({})", instructions(count));
        let text = format!("{who} ran to its jr $ra · stopped after the jal on {line} · logged in Messages");
        return Some(spec(Role::Ok, title, text, vec![(format!("◀ Back to {who}"), Action::StepBack)]));
    }
    // B22 / B23: in the exception handler.
    if let Some(info) = &o.in_handler {
        return Some(handler_banner(cx, info));
    }
    // B24: a silent division by zero.
    if let Some(div) = o.silent_div_zero {
        let mn = mnemonic(m, div);
        let op = instr_at(m, div).map_or(Op::Div, |i| i.op);
        let read = hints::stale_read(m, div)
            .map_or_else(String::new, |(op, value)| format!("{SEP}{} read an old {}", op.mnemonic(), value as i32));
        let text = format!("{mn} by 0 raised nothing, HI/LO kept (as in MARS){read}");
        let action = ("Explain".to_string(), Action::ShowReference(RefTarget::Instruction(op)));
        return Some(spec(Role::Warn, "Division by zero", text, vec![action]));
    }
    // B25: paused with F6.
    if let LastStop::UserPause { .. } = sit.last
        && sit.phase == Phase::Paused
    {
        let actions = selected.map(|a| vec![(RUN_TO_CURSOR.to_string(), Action::RunTo(a))]).unwrap_or_default();
        let text = "you pressed F6 · Continue (F5) resumes at the same speed";
        return Some(spec(Role::Neutral, "Paused", text, actions));
    }
    // B26 / B27: Back refused.
    match o.back_refused {
        Some(BackRefusal::NothingToUndo) => {
            let text =
                "no instruction has been executed since the program was loaded or reset — step (F7) or run (F5) first";
            Some(spec(Role::Warn, "Nothing to undo", text, vec![("Step (F7)".to_string(), Action::Step)]))
        }
        Some(BackRefusal::HistoryOff) => {
            let text =
                "Settings ▸ Machine ▸ Step-back history is 0 steps, so nothing is recorded · 50,000 is the default";
            let action = ("Open Settings".to_string(), Action::OpenSettingsAt(SettingsFocus::StepBackHistory));
            Some(spec(Role::Warn, "Step back is off", text, vec![action]))
        }
        None => None,
    }
}

/// The bytes from a call to its return address (`jal` + delay slot).
fn call_size(m: &Machine) -> u32 {
    if m.delay_slots_active() { 8 } else { 4 }
}

/// B18's text per console request.
fn waiting_text(req: &IoRequest) -> String {
    match req {
        IoRequest::ReadInt => "type a whole number in the console and press Enter".to_string(),
        IoRequest::ReadFloat | IoRequest::ReadDouble => {
            "type a number (with a point, e.g. 2.5) in the console and press Enter".to_string()
        }
        IoRequest::ReadString { max_len } => format!(
            "type a line of text in the console and press Enter (at most {} characters are kept)",
            max_len.saturating_sub(1)
        ),
        IoRequest::ReadChar => "press one key in the console (no Enter needed)".to_string(),
        _ => "type a line in the console and press Enter".to_string(),
    }
}

/// B20: `line {n} · {ordinal} hit{ · {mn} won’t be taken ({reg} = {v}) / will be taken}`.
fn breakpoint_banner(cx: &StoryCtx, addr: u32, hit: u32) -> BannerSpec {
    let m = cx.machine;
    let hit = if hit > 0 { hit } else { cx.breakpoints.hits(addr) };
    let line = line_at(m, addr).map_or_else(|| format!("{addr:#010x}"), line_text);
    let mut text = format!("{line}{SEP}{} hit", ordinal(u64::from(hit.max(1))));
    if let Some(ins) = instr_at(m, addr).filter(|i| i.op.is_branch())
        && let Some(cond) = analysis::condition(&ins, &m.cpu, cx.settings.reg_names)
    {
        let mn = mnemonic(m, addr);
        if cond.holds {
            text.push_str(&format!("{SEP}{mn} will be taken"));
        } else if matches!(ins.op, Op::Bc1t | Op::Bc1f) {
            text.push_str(&format!("{SEP}{mn} won’t be taken"));
        } else {
            // The register the branch tests (`bne $zero, $t0` tests $t0).
            let r = if ins.rs() == 0 { ins.rt() } else { ins.rs() };
            let v = hints::fmt_value(Some(mips_core::RegSlot::Gpr(r as u8)), m.cpu.reg(r), None);
            text.push_str(&format!("{SEP}{mn} won’t be taken ({} = {v})", reg(cx, r)));
        }
    }
    let actions = vec![
        ("Disable".to_string(), Action::SetBreakpointEnabled(addr, false)),
        ("Remove".to_string(), Action::ToggleBreakpoint(addr)),
    ];
    spec(wb::Role::Error, "Paused at breakpoint", text, actions)
}

/// B22 / B23.
fn handler_banner(cx: &StoryCtx, info: &HandlerInfo) -> BannerSpec {
    let m = cx.machine;
    let epc = handler_origin(m, info);
    let epc_line = line_at(m, epc);
    if info.cause == ExceptionCause::Interrupt {
        let func = function_name(m, epc).unwrap_or_else(|| "the program".to_string());
        let rest = format!("your handler runs, then eret resumes {func}");
        let (title, text) = match info.interrupt {
            Some(IrqSource::Keyboard { key }) => {
                ("Keyboard interrupt", format!("key {} arrived — {rest}", key_text(key)))
            }
            Some(IrqSource::Display) => ("Display interrupt", format!("the display is ready — {rest}")),
            None => ("Interrupt", format!("an interrupt arrived — {rest}")),
        };
        let actions = epc_line.map(|_| vec![(format!("Show {func}"), Action::ShowInText(epc))]).unwrap_or_default();
        return spec(wb::Role::Info, title, text, actions);
    }
    let from = epc_line.map_or_else(|| format!("{epc:#010x}"), line_text);
    let text = format!("your .ktext code is handling {} from {from}", cause_phrase(info.cause));
    let actions = epc_line.map(|l| vec![(format!("Show {}", line_text(l)), Action::ShowInText(epc))]);
    spec(wb::Role::Info, "Exception handler", text, actions.unwrap_or_default())
}

/// `“a”` for a printable key, else its code.
fn key_text(key: u8) -> String {
    if key.is_ascii_graphic() || key == b' ' { format!("“{}”", key as char) } else { format!("0x{key:02x}") }
}

/// `an overflow`, `an address error on store`, … (B22).
pub fn cause_phrase(cause: ExceptionCause) -> &'static str {
    match cause {
        ExceptionCause::Interrupt => "an interrupt",
        ExceptionCause::AddressLoad => "an address error on load",
        ExceptionCause::AddressStore => "an address error on store",
        ExceptionCause::BusInstruction => "a bus error on instruction fetch",
        ExceptionCause::BusData => "a bus error on data reference",
        ExceptionCause::Syscall => "a syscall",
        ExceptionCause::Breakpoint => "a break",
        ExceptionCause::ReservedInstruction => "a reserved instruction",
        ExceptionCause::CoprocessorUnusable => "a coprocessor-unusable exception",
        ExceptionCause::Overflow => "an overflow",
        ExceptionCause::Trap => "a trap",
        ExceptionCause::FloatingPoint => "a floating-point exception",
    }
}

/// The function entered most often, other than the entry function (B11), with its count.
fn busiest_function(m: &Machine) -> Option<(String, u64)> {
    let program = m.program.as_deref()?;
    let entry = program.entry_point(m.config.start_at_main);
    function_entries(program, m.config.start_at_main)
        .into_iter()
        .filter(|&e| e != entry && e != EXCEPTION_HANDLER)
        .map(|e| (e, m.exec_count(e)))
        .filter(|&(_, n)| n > 0)
        .max_by_key(|&(e, n)| (n, std::cmp::Reverse(e)))
        .map(|(e, n)| (label_name(program, e), n))
}

/// B1–B10: the banner of a stop.
fn stop_banner(cx: &StoryCtx, stop: &Stop) -> BannerSpec {
    use wb::Role::Error;
    let m = cx.machine;
    match stop {
        Stop::MemFault { addr, text_store: true, .. } => {
            let setting = (
                "Settings ▸ Self-modifying code".to_string(),
                Action::OpenSettingsAt(SettingsFocus::SelfModifyingCode),
            );
            spec(
                Error,
                "Store into .text blocked (AdES)",
                format!("{addr:#010x} is in .text, which is read-only"),
                vec![back(), setting],
            )
        }
        Stop::MemFault { cause, pc, addr, align, .. } => {
            let title = format!("{} ({})", fault_description(*cause), cause.mnemonic());
            spec(Error, title, mem_fault_text(cx, *pc, *addr, *align), vec![back(), explain()])
        }
        Stop::Overflow { pc } => {
            let text = match overflow_parts(m, *pc) {
                Some(o) => format!(
                    "{} needs 33 bits as a signed value · {} was not changed · {} would wrap",
                    o.result,
                    reg(cx, o.dest),
                    o.twin
                ),
                None => runtime_message(m),
            };
            spec(Error, "Arithmetic overflow (Ov)", text, vec![back(), explain()])
        }
        Stop::Trap { pc } => {
            let text = match trap_parts(m, *pc) {
                Some((a, op, b)) => {
                    format!("{} fired: {a} {op} {b} · a trap is an assertion that stops the program", statement(m, *pc))
                }
                None => runtime_message(m),
            };
            spec(Error, "Trap (Tr)", text, vec![back(), explain()])
        }
        Stop::Break { pc, in_div: true, .. } => {
            let text = format!(
                "{} runs break when the divisor is 0 — so Cause says Bp (9), not a divide error",
                statement(m, *pc)
            );
            let action = ("Explain".to_string(), Action::ShowReference(RefTarget::Pseudo(mnemonic(m, *pc))));
            spec(Error, "Division by zero", text, vec![back(), action])
        }
        Stop::Break { pc, code, .. } => {
            let text = format!("break instruction executed (code {code}) · break stops the program on purpose");
            let second = match jumped_here(m, line_at(m, *pc)) {
                Some(from) => match line_at(m, from) {
                    Some(l) => (format!("Show {}", line_text(l)), Action::ShowInText(from)),
                    None => explain_op(Op::Break),
                },
                None => explain_op(Op::Break),
            };
            spec(Error, "Break instruction (Bp)", text, vec![back(), second])
        }
        Stop::ReservedInstruction { pc } => {
            let word = m.mem.peek_u32(*pc);
            spec(
                Error,
                "Reserved instruction (RI)",
                format!("{word:#010x} is not a MIPS32 instruction"),
                vec![back(), explain()],
            )
        }
        Stop::InvalidSyscall { pc, service } => {
            let blame = hints::last_writer(m, registers::V0, Some(*pc)).and_then(|(at, _)| line_at(m, at));
            let text = match blame {
                Some(l) => format!("$v0 must hold a service number — {} sets {service}", line_text(l)),
                None => "$v0 must hold a service number".to_string(),
            };
            let list =
                ("Syscall list".to_string(), Action::ShowReference(RefTarget::Topic("syscalls-and-io".to_string())));
            spec(Error, format!("Unknown syscall {service}"), text, vec![back(), list])
        }
        Stop::BadJump { from, target } => {
            let title = format!("Address error (AdEL) at {target:#010x}");
            let text = match from {
                Some(t)
                    if *target == 0
                        && instr_at(m, t.from).is_some_and(|i| i.op == Op::Jr && i.rs() == registers::RA) =>
                {
                    let func = function_name(m, t.from).unwrap_or_else(|| "main".to_string());
                    format!("{func} ended with jr $ra but $ra was 0 — end with li $v0, 10 / syscall")
                }
                Some(t) => format!("{} jumped to {target:#010x}, which is not code", statement(m, t.from)),
                None => format!("the PC reached {target:#010x}, which is not code"),
            };
            spec(Error, title, text, vec![back(), explain()])
        }
        Stop::Other { message, .. } => spec(Error, "Runtime error", message.clone(), vec![back(), explain()]),
    }
}

fn explain_op(op: Op) -> (String, Action) {
    ("Explain".to_string(), Action::ShowReference(RefTarget::Instruction(op)))
}

/// The runtime error's message.
fn runtime_message(m: &Machine) -> String {
    match &m.status {
        Status::Halted(Halt::Error(e)) => e.message.clone(),
        _ => "the program stopped".to_string(),
    }
}

/// `Address error on store`, … (B2's title).
fn fault_description(cause: ExceptionCause) -> &'static str {
    match cause {
        ExceptionCause::AddressLoad => "Address error on load",
        ExceptionCause::AddressStore => "Address error on store",
        ExceptionCause::BusData => "Bus error on data reference",
        ExceptionCause::BusInstruction => "Bus error on instruction fetch",
        _ => "Memory error",
    }
}

/// B2's text: the alignment sum, or the reserved area below `.text`.
fn mem_fault_text(cx: &StoryCtx, pc: u32, addr: u32, align: u32) -> String {
    let m = cx.machine;
    if align > 1
        && !addr.is_multiple_of(align)
        && let Some(ins) = instr_at(m, pc).filter(|i| i.op.is_load() || i.op.is_store())
    {
        let off = ins.simm();
        let sum = if off < 0 {
            format!("{} - {}", reg(cx, ins.rs()), -i64::from(off))
        } else {
            format!("{} + {off}", reg(cx, ins.rs()))
        };
        return format!("{} needs a multiple of {align} — {sum} = {addr:#010x}", ins.op.mnemonic());
    }
    if addr < TEXT_BASE {
        return format!("{addr:#010x} is below .text (reserved)");
    }
    runtime_message(m)
}

/// The parts of an overflowing `add`/`addi`/`sub`.
pub struct OverflowParts {
    pub a: i64,
    pub b: i64,
    /// `+` or `−`.
    pub op: char,
    /// The exact result.
    pub result: i64,
    /// The register that was not written.
    pub dest: usize,
    /// The instruction that would have wrapped (`addu`).
    pub twin: &'static str,
}

/// What overflowed at `pc`, from the registers the instruction read.
pub fn overflow_parts(m: &Machine, pc: u32) -> Option<OverflowParts> {
    let ins = instr_at(m, pc)?;
    let val = |r: usize| i64::from(m.cpu.reg(r) as i32);
    let (a, b, op, dest, twin) = match ins.op {
        Op::Add => (val(ins.rs()), val(ins.rt()), '+', ins.rd(), "addu"),
        Op::Addi => (val(ins.rs()), i64::from(ins.simm()), '+', ins.rt(), "addiu"),
        Op::Sub => (val(ins.rs()), val(ins.rt()), '−', ins.rd(), "subu"),
        _ => return None,
    };
    let result = if op == '+' { a + b } else { a - b };
    Some(OverflowParts { a, b, op, result, dest, twin })
}

/// The operands and comparison of the trap at `pc` (`0`, `==`, `0`).
pub fn trap_parts(m: &Machine, pc: u32) -> Option<(String, &'static str, String)> {
    let ins = instr_at(m, pc)?;
    let (s, t) = (m.cpu.reg(ins.rs()), m.cpu.reg(ins.rt()));
    let signed = |v: u32| (v as i32).to_string();
    let imm = ins.simm();
    Some(match ins.op {
        Op::Teq => (signed(s), "==", signed(t)),
        Op::Tne => (signed(s), "!=", signed(t)),
        Op::Tge => (signed(s), ">=", signed(t)),
        Op::Tgeu => (s.to_string(), ">=", t.to_string()),
        Op::Tlt => (signed(s), "<", signed(t)),
        Op::Tltu => (s.to_string(), "<", t.to_string()),
        Op::Teqi => (signed(s), "==", imm.to_string()),
        Op::Tnei => (signed(s), "!=", imm.to_string()),
        Op::Tgei => (signed(s), ">=", imm.to_string()),
        Op::Tgeiu => (s.to_string(), ">=", (imm as u32).to_string()),
        Op::Tlti => (signed(s), "<", imm.to_string()),
        Op::Tltiu => (s.to_string(), "<", (imm as u32).to_string()),
        _ => return None,
    })
}

/// The divisor register a `div`/`rem` pseudo-instruction checks before its `break`.
fn divisor_reg(cx: &StoryCtx, pc: u32) -> Option<String> {
    let program = program(cx)?;
    let loc = program.text_at(pc)?.loc;
    let check = program
        .text
        .iter()
        .filter(|e| e.loc == loc)
        .filter_map(|e| decode(e.word))
        .find(|i| matches!(i.op, Op::Bne | Op::Beq | Op::Teq) && (i.rt() == 0) != (i.rs() == 0));
    if let Some(i) = check {
        return Some(reg(cx, if i.rt() == 0 { i.rs() } else { i.rt() }));
    }
    let source = statement(cx.machine, pc);
    source.split(|c: char| c == ',' || c.is_whitespace()).rev().find(|t| t.starts_with('$')).map(str::to_string)
}

// ---- Row overrides (RC §3.6).

/// How a code row is highlighted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Normal,
    Cur,
    Run,
    Bad,
    Warn,
}

/// A row whose look or hint the story overrides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowOverride {
    pub loc: SourceLoc,
    pub kind: RowKind,
    pub hint: Option<String>,
}

/// Collects overrides; a later one for the same line replaces the earlier.
#[derive(Default)]
struct Rows(Vec<RowOverride>);

impl Rows {
    fn set(&mut self, loc: Option<SourceLoc>, kind: RowKind, hint: Option<String>) {
        let Some(loc) = loc else { return };
        self.0.retain(|r| r.loc != loc);
        self.0.push(RowOverride { loc, kind, hint });
    }
}

/// The rows the situation overrides (RC §3.6): the current, running, faulting
/// and warning rows with the hints the situation alone determines. Value
/// hints (`$t0 = 1`, `next → …`, blame lines) come from the hint engine.
pub fn row_overrides(cx: &StoryCtx) -> Vec<RowOverride> {
    let m = cx.machine;
    let mut rows = Rows::default();
    if program(cx).is_none() {
        return rows.0;
    }
    let sit = cx.situation;
    let o = &sit.overlays;
    let pc_line = line_at(m, m.cpu.pc);
    match &sit.phase {
        Phase::Idle | Phase::Finished { code: 0, .. } | Phase::DroppedOff => {}
        Phase::Ready | Phase::Paused => rows.set(pc_line, RowKind::Cur, None),
        Phase::Waiting(req) => {
            let hint = if req.is_console() {
                let n = m.cpu.reg(registers::V0);
                let name = syscalls::service_name(n).map_or_else(|| request_name(req).to_string(), str::to_string);
                format!("⏳ waiting for {name}")
            } else {
                "⏳ dialog open — answer it".to_string()
            };
            rows.set(pc_line, RowKind::Cur, Some(hint));
        }
        Phase::Running { goal, sleeping } => match (goal, cx.run_view.goal.as_ref()) {
            (Some(GoalKind::Over), Some(g)) => {
                let callee = g.func.clone().unwrap_or_else(|| "the call".to_string());
                let count = group_thousands(sit.step.saturating_sub(g.start_count));
                rows.set(
                    line_at(m, g.from),
                    RowKind::Run,
                    Some(format!("⮩ in {callee} · {count} instructions so far")),
                );
                let ret = line_at(m, g.from.wrapping_add(call_size(m)));
                if ret != line_at(m, g.from) {
                    rows.set(ret, RowKind::Normal, Some(format!("stops here when {callee} returns")));
                }
            }
            _ => match sleeping {
                Some(left) => {
                    let at = last_executed(m).and_then(|a| line_at(m, a)).or(pc_line);
                    let ms = group_thousands(left.as_millis().try_into().unwrap_or(u64::MAX));
                    rows.set(at, RowKind::Run, Some(format!("◔ sleeping · {ms} ms left")));
                }
                None => rows.set(pc_line, RowKind::Run, Some("▶ running".to_string())),
            },
        },
        Phase::Finished { code, .. } => {
            let at = last_executed(m).and_then(|a| line_at(m, a));
            rows.set(at, RowKind::Warn, Some(format!("■ exit({code})")));
        }
        Phase::Stopped(stop) => stop_rows(cx, stop, &mut rows),
    }
    if let Some(count) = o.handler_loop.filter(|_| o.rewound.is_none())
        && !matches!(sit.phase, Phase::Stopped(_))
        && let Some(eret) = loop_eret(m)
    {
        let epc = m.cpu.cp0[registers::CP0_EPC];
        rows.set(
            line_at(m, eret),
            RowKind::Bad,
            Some(format!("→ {epc:#010x} again · pass {}", group_thousands(count))),
        );
    }
    if let Some(div) = o.silent_div_zero
        && !matches!(sit.phase, Phase::Stopped(_))
    {
        let line = line_at(m, div);
        if line != pc_line || !matches!(sit.phase, Phase::Paused | Phase::Ready) {
            rows.set(line, RowKind::Warn, Some("⚠ ÷ 0 · HI, LO unchanged".to_string()));
        }
    }
    rows.0
}

/// The `eret` a handler loop goes through: the last `eret` taken, else the
/// first `eret` at or after the PC in the handler.
fn loop_eret(m: &Machine) -> Option<u32> {
    if let Some(t) = m.last_transfer()
        && instr_at(m, t.from).is_some_and(|i| i.op == Op::Eret)
    {
        return Some(t.from);
    }
    let program = m.program.as_deref()?;
    let erets = || program.text.iter().filter(|e| decode(e.word).is_some_and(|i| i.op == Op::Eret));
    erets()
        .find(|e| e.addr >= m.cpu.pc && Segment::of(e.addr) == Segment::KText)
        .or_else(|| erets().next())
        .map(|e| e.addr)
}

/// The faulting row of a stop (and the store target of a blocked `.text` store).
fn stop_rows(cx: &StoryCtx, stop: &Stop, rows: &mut Rows) {
    let m = cx.machine;
    let bad = |rows: &mut Rows, pc: u32, hint: String| rows.set(line_at(m, pc), RowKind::Bad, Some(hint));
    match stop {
        Stop::MemFault { pc, addr, text_store: true, .. } => {
            bad(rows, *pc, format!("✕ {addr:#010x} is in .text (read-only)"));
            if line_at(m, *addr) != line_at(m, *pc) {
                rows.set(line_at(m, *addr), RowKind::Normal, Some("unchanged".to_string()));
            }
        }
        Stop::MemFault { cause, pc, addr, align, .. } => {
            let hint = if *align > 1 && !addr.is_multiple_of(*align) {
                format!("✕ {addr:08x} not a multiple of {align}")
            } else if *addr < TEXT_BASE {
                format!("✕ {addr:#010x} is below .text")
            } else {
                format!("✕ {} at {addr:#010x}", cause.mnemonic())
            };
            bad(rows, *pc, hint);
        }
        Stop::Overflow { pc } => {
            let hint = match overflow_parts(m, *pc) {
                Some(o) if o.result > i64::from(i32::MAX) => format!("✕ {} {} {} > 2³¹−1", o.a, o.op, o.b),
                Some(o) => format!("✕ {} {} {} < −2³¹", o.a, o.op, o.b),
                None => "✕ overflow".to_string(),
            };
            bad(rows, *pc, hint);
        }
        Stop::Trap { pc } => {
            let hint =
                trap_parts(m, *pc).map_or_else(|| "✕ trap".to_string(), |(a, op, b)| format!("✕ trap: {a} {op} {b}"));
            bad(rows, *pc, hint);
        }
        Stop::Break { pc, in_div: true, .. } => {
            let hint = divisor_reg(cx, *pc)
                .map_or_else(|| "✕ divisor is 0 → break".to_string(), |r| format!("✕ divisor {r} is 0 → break"));
            bad(rows, *pc, hint);
        }
        Stop::Break { pc, code, .. } => bad(rows, *pc, format!("✕ break {code} · stopped")),
        Stop::ReservedInstruction { pc } => {
            bad(rows, *pc, format!("✕ {:#010x} is not an instruction", m.mem.peek_u32(*pc)));
        }
        Stop::InvalidSyscall { pc, service } => bad(rows, *pc, format!("✕ no syscall service {service}")),
        Stop::BadJump { from: Some(t), target } => {
            let hint = match instr_at(m, t.from) {
                Some(i) if matches!(i.op, Op::Jr | Op::Jalr) => {
                    let v = if *target == 0 {
                        "0".to_string()
                    } else {
                        hints::fmt_value(Some(mips_core::RegSlot::Gpr(i.rs() as u8)), *target, None)
                    };
                    format!("{} = {v} → jumped to {target:#010x}", reg(cx, i.rs()))
                }
                _ => format!("→ jumped to {target:#010x}"),
            };
            bad(rows, t.from, hint);
        }
        Stop::BadJump { from: None, .. } => {}
        Stop::Other { pc, .. } => bad(rows, *pc, "✕ stopped here".to_string()),
    }
}

// ---- History label (RC §5) and top strip (RC §6).

/// The history bar's label (RC §5 table).
pub fn history_label(cx: &StoryCtx) -> String {
    let m = cx.machine;
    let sit = cx.situation;
    let o = &sit.overlays;
    let steps = m.stats.instructions;
    let n = group_thousands(steps);
    let limit = m.history.limit();
    if limit == 0 {
        return "not recording · limit 0 steps".to_string();
    }
    match &sit.phase {
        Phase::Idle => return "nothing recorded yet".to_string(),
        Phase::Running { sleeping, .. } => {
            let mut label = format!("recording · {n} steps");
            if sleeping.is_some() {
                label.push_str(" (sleep adds none)");
            }
            if steps > limit as u64 {
                label.push_str(&format!(" (Back keeps the newest {})", group_thousands(limit as u64)));
            }
            return label;
        }
        _ => {}
    }
    if let Some((cur, newest)) = o.rewound {
        return format!("step {} / {}{SEP}{RECORDED_FUTURE}", group_thousands(cur), group_thousands(newest));
    }
    match &sit.phase {
        Phase::Ready => format!("step 0 · nothing recorded yet · keeps up to {}", group_thousands(limit as u64)),
        Phase::Finished { code: 0, .. } => format!("{n} steps recorded · drag to review any of them"),
        Phase::Finished { .. } => format!("{n} steps recorded · drag to review"),
        Phase::DroppedOff | Phase::Stopped(Stop::InvalidSyscall { .. }) => format!("{n} steps recorded"),
        Phase::Stopped(Stop::MemFault { text_store: true, .. }) => {
            format!("{n} steps recorded · Back (F8), turn the setting on, then Continue")
        }
        Phase::Stopped(Stop::BadJump { from, .. }) => match from {
            Some(t) => format!("{n} steps recorded · Back returns to the {}", mnemonic(m, t.from)),
            None => format!("{n} steps recorded"),
        },
        Phase::Stopped(Stop::Break { in_div: true, .. }) => {
            format!("{n} steps recorded · Back (F8) returns to the check")
        }
        Phase::Stopped(stop) => match stop_pc(stop) {
            Some(pc) => format!("{n} steps recorded · Back (F8) returns to the {}", mnemonic(m, pc)),
            None => format!("{n} steps recorded"),
        },
        _ => {
            // Paused (or waiting): where the run is in its recorded history.
            // Waiting, an interrupt and a handler loop read as a plain pause
            // (boards WbRunInput, WbRunInterrupt, WbRunStuck).
            let exception_handler =
                o.in_handler.is_some_and(|h| h.cause != ExceptionCause::Interrupt) && o.handler_loop.is_none();
            if o.history_full {
                format!("step {n} · history full, oldest dropped")
            } else if matches!(sit.phase, Phase::Waiting(_)) {
                format!("step {n} · drag to rewind")
            } else if exception_handler {
                format!("step {n} · Back steps out of the handler too")
            } else if let LastStop::GoalDone { kind: GoalKind::Out, count, .. } = sit.last {
                format!("step {n} · Back undoes the {} steps one at a time", group_thousands(count))
            } else if o.silent_div_zero.is_some() {
                format!("step {n} · nothing went wrong as far as the CPU knows")
            } else if matches!(sit.last, LastStop::Breakpoint { .. }) && !cx.run_view.hit_steps.is_empty() {
                format!("step {n} · ticks = breakpoint hits")
            } else if has_ticks(cx) {
                format!("step {n} · ticks = breakpoint hits · drag to rewind")
            } else {
                format!("step {n} · drag to rewind")
            }
        }
    }
}

/// A breakpoint tick lies inside the bar's range.
fn has_ticks(cx: &StoryCtx) -> bool {
    let (first, end) = history_range(cx.machine, cx.run_view);
    cx.run_view.hit_steps.iter().any(|&(s, _)| s >= first && s <= end)
}

/// The steps the history bar spans: `[first, end]`, `first` = the oldest
/// recorded step, `end` = the newest step (at least `first + 1`).
pub fn history_range(machine: &Machine, run_view: &RunView) -> (u64, u64) {
    let now = machine.stats.instructions;
    let first = machine.history.iter().next().map_or(now, |r| r.stats.instructions.min(now));
    let end = run_view.newest_step.max(now).max(first + 1);
    (first, end)
}

/// The strip over the top dock (RC §6), if any.
pub fn top_strip(cx: &StoryCtx) -> Option<(wb::Role, String)> {
    let m = cx.machine;
    match &cx.situation.phase {
        Phase::Running { .. } if cx.run_view.live => {
            let text = match cx.run_view.speed {
                0 => SNAPSHOT_STRIP_MAX.to_string(),
                n => format!(
                    "Running at {} — this is a snapshot, refreshed 4× a second (below 60 steps/s it animates every step)",
                    speed_short(n)
                ),
            };
            Some((wb::Role::Neutral, text))
        }
        Phase::Stopped(Stop::MemFault { .. }) => Some((wb::Role::Error, MEM_FAULT_STRIP.to_string())),
        Phase::Stopped(Stop::BadJump { from, .. }) => {
            let jump = from.map_or_else(|| "jump".to_string(), |t| statement(m, t.from));
            Some((wb::Role::Error, format!("Stopped · Back (F8) returns to the {jump}")))
        }
        _ => None,
    }
}

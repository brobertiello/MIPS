//! The hint engine (RC §3.7): the value hint at the end of every visible code
//! line — what the line did the last time it ran (`$t0 = 0`, `mem ← 2`,
//! `taken`, `returned $v0 = 1`), what the current line will do (`next → $a0 =
//! 2`), how often each line ran once the program finished (`×78`), and the
//! warning rows that blame a value (`$sp = 7fffeff6  ⚠ not a multiple of 4`).
//!
//! The last execution of a line is looked up in the step-back history, newest
//! record first, up to [`HINT_SCAN_LIMIT`] records: record *k* holds the CPU
//! before step *k* (its `cpu.pc` is the address it executed), and the CPU
//! after it is record *k + 1*'s (or the machine's for the newest). A
//! pseudo-instruction line shows the effect of its last word. With the history
//! off only the execution trace is left, so only branches, stores and counts
//! get hints. [`HintEngine::hints`] caches its work per snapshot (D65) and
//! folds in the story's [`story::row_overrides`].

use super::story::{self, RowKind, StoryCtx, line_at};
use crate::panels::inspector::analysis;
use crate::run_loop::group_thousands;
use crate::run_state::{GoalKind, Phase, Stop};
use mips_core::cpu::{CpuState, status as status_bits};
use mips_core::history::StepRecord;
use mips_core::isa::registers::{AT, CP0_EPC, CP0_STATUS, RA, SP, V0, cp0_name, gpr_display};
use mips_core::isa::usage::{Reg, reg_usage};
use mips_core::isa::{Instr, Op, decode};
use mips_core::layout::RECEIVER_DATA;
use mips_core::{Machine, Preview, Program, RegSlot, SourceLoc, syscalls};
use std::collections::{HashMap, HashSet};
use std::mem::Discriminant;
use std::ops::Range;
use std::sync::Arc;

/// Most history records a hint lookup visits.
pub const HINT_SCAN_LIMIT: usize = 50_000;
/// A printed or read string this long or shorter is quoted in a hint.
pub const QUOTE_MAX: usize = 12;
/// A string the next instruction prints this long or shorter is quoted in its preview.
pub const PREVIEW_QUOTE_MAX: usize = 20;
/// Values this far from zero (or further) are shown in hex.
pub const HEX_FROM: u32 = 65_536;

/// The listing entries of one visible source line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineSpan {
    pub loc: SourceLoc,
    /// Indices into `Program::text` of the line's words (empty for a line without code).
    pub entries: Range<usize>,
}

/// The hint shown at the end of a code line. `kind` forces the row's look
/// (blame lines, the story's rows); `strong` draws the hint in the row kind's
/// bold weight. A hint with empty text only carries a row kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    pub text: String,
    pub kind: Option<RowKind>,
    pub strong: bool,
}

impl Hint {
    fn plain(text: String) -> Self {
        Self { text, kind: None, strong: false }
    }

    fn warn(text: String) -> Self {
        Self { text, kind: Some(RowKind::Warn), strong: true }
    }
}

/// What the engine shows in a situation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// No program.
    Off,
    /// Running fast: no value hints ("values appear when paused").
    Live,
    /// Stepping over a call: the hints from when the command started.
    Frozen,
    /// Finished with exit code 0: how often each line ran.
    Counts,
    /// Paused, waiting, stopped, running slowly: the last values.
    Values,
}

/// What the cached value hints were computed from.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    snapshot_gen: u64,
    step: u64,
    history_len: usize,
    pc: u32,
    phase: Discriminant<Phase>,
    mode: Mode,
    spans: Vec<LineSpan>,
    preview: Option<Preview>,
}

/// Computes the hints of the visible lines, cached per snapshot.
#[derive(Default)]
pub struct HintEngine {
    /// The hints handed out (values for the visible lines plus the story's rows).
    hints: HashMap<SourceLoc, Hint>,
    /// The value hints, recomputed when [`Key`] changes.
    values: HashMap<SourceLoc, Hint>,
    key: Option<Key>,
    /// The function entries of the program last seen.
    functions: Option<(Arc<Program>, Vec<u32>)>,
}

impl std::fmt::Debug for HintEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HintEngine").field("hints", &self.hints.len()).finish_non_exhaustive()
    }
}

impl HintEngine {
    #[cfg(test)]
    pub fn new() -> Self {
        Self::default()
    }

    /// The hints of the visible lines: value hints merged with the story's
    /// row overrides (an override's kind always wins, its text when it has
    /// one). `preview` is `machine.preview_next()`, used for the current row
    /// while paused. Work is redone only when the snapshot, the step, the
    /// history, the visible lines or the phase change.
    pub fn hints(
        &mut self,
        machine: &Machine,
        cx: &StoryCtx,
        preview: Option<&Preview>,
        visible: &[LineSpan],
    ) -> &HashMap<SourceLoc, Hint> {
        self.hints.clear();
        let Some(program) = machine.program.clone() else {
            self.values.clear();
            self.key = None;
            return &self.hints;
        };
        let mode = mode_of(cx);
        if mode != Mode::Frozen {
            let key = Key {
                snapshot_gen: cx.run_view.snapshot_gen,
                step: machine.stats.instructions,
                history_len: machine.history.len(),
                pc: machine.cpu.pc,
                phase: std::mem::discriminant(&cx.situation.phase),
                mode,
                spans: visible.to_vec(),
                preview: preview.cloned(),
            };
            if self.key.as_ref() != Some(&key) {
                let functions = self.functions(&program, machine.config.start_at_main);
                self.values = match mode {
                    Mode::Off | Mode::Live | Mode::Frozen => HashMap::new(),
                    Mode::Counts => counts(machine, &program, visible),
                    Mode::Values => values(machine, cx, &program, &functions, preview, visible),
                };
                self.key = Some(key);
            }
        }
        let shown: HashSet<SourceLoc> = visible.iter().map(|s| s.loc).collect();
        for (loc, hint) in &self.values {
            if shown.contains(loc) {
                self.hints.insert(*loc, hint.clone());
            }
        }
        for row in story::row_overrides(cx) {
            if !shown.contains(&row.loc) {
                continue;
            }
            let strong = row.kind != RowKind::Normal;
            let hint = self.hints.entry(row.loc).or_insert_with(|| Hint::plain(String::new()));
            hint.kind = Some(row.kind);
            if let Some(text) = row.hint {
                hint.text = text;
                hint.strong = strong;
            } else {
                hint.strong |= strong;
            }
        }
        &self.hints
    }

    /// The program's function entries, cached per program.
    fn functions(&mut self, program: &Arc<Program>, start_at_main: bool) -> Vec<u32> {
        match &self.functions {
            Some((p, entries)) if Arc::ptr_eq(p, program) => entries.clone(),
            _ => {
                let entries = story::function_entries(program, start_at_main);
                self.functions = Some((program.clone(), entries.clone()));
                entries
            }
        }
    }
}

fn mode_of(cx: &StoryCtx) -> Mode {
    match &cx.situation.phase {
        Phase::Idle => Mode::Off,
        Phase::Finished { code: 0, .. } => Mode::Counts,
        Phase::Running { goal, .. } if cx.run_view.live => {
            if *goal == Some(GoalKind::Over) {
                Mode::Frozen
            } else {
                Mode::Live
            }
        }
        _ => Mode::Values,
    }
}

/// A value as a hint shows it (RC §3.7): 8-digit lowercase hex without `0x`
/// for `$sp $fp $gp $ra`, CP0 values, values made by `lui`/`mfc0` (pass
/// `Op::Lui` for a `la` expansion) and values at least 65,536 away from zero;
/// otherwise signed decimal.
pub fn fmt_value(reg: Option<RegSlot>, value: u32, producer: Option<Op>) -> String {
    let pointer = match reg {
        Some(RegSlot::Gpr(r)) => matches!(usize::from(r), 28..=31),
        Some(RegSlot::Cp0(_)) => true,
        _ => false,
    };
    let made = matches!(producer, Some(Op::Lui | Op::Mfc0));
    if pointer || made || (value as i32).unsigned_abs() >= HEX_FROM {
        format!("{value:08x}")
    } else {
        (value as i32).to_string()
    }
}

/// `×{n}`: how often each visible line's first word ran.
fn counts(m: &Machine, program: &Program, visible: &[LineSpan]) -> HashMap<SourceLoc, Hint> {
    let mut out = HashMap::new();
    for span in visible {
        if let Some(entry) = program.text.get(span.entries.start).filter(|_| !span.entries.is_empty()) {
            let n = m.exec_count(entry.addr);
            if n > 0 {
                out.insert(span.loc, Hint::plain(format!("×{}", group_thousands(n))));
            }
        }
    }
    out
}

/// A visible line with code.
struct Target {
    loc: SourceLoc,
    /// The line's first and last word.
    first: u32,
    last: u32,
    word: u32,
    /// The statement's mnemonic as written (`la`).
    mnemonic: String,
}

fn targets(program: &Program, visible: &[LineSpan]) -> Vec<Target> {
    visible
        .iter()
        .filter(|s| !s.entries.is_empty() && s.entries.end <= program.text.len())
        .map(|s| {
            let (first, last) = (&program.text[s.entries.start], &program.text[s.entries.end - 1]);
            let mnemonic = last.source.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
            Target { loc: s.loc, first: first.addr, last: last.addr, word: last.word, mnemonic }
        })
        .collect()
}

/// The bytes from a call to its return address.
fn call_size(m: &Machine) -> u32 {
    if m.delay_slots_active() { 8 } else { 4 }
}

/// The step took an exception or an interrupt instead of finishing its instruction.
fn vectored(before: &CpuState, after: &CpuState) -> bool {
    before.cp0[CP0_STATUS] & status_bits::EXL == 0 && after.cp0[CP0_STATUS] & status_bits::EXL != 0
}

/// Decides where the current pass through the PC's function began, for the
/// `(last time)` suffix: the newest arrival, at or above the PC line, that was
/// not the fall-through or a forward branch inside the function (a call, a
/// return from a call, a loop's backward jump).
struct PassFinder<'a> {
    m: &'a Machine,
    active: bool,
    /// The PC's function entry.
    start: u32,
    /// The last word of the PC's line.
    pc_end: u32,
}

impl PassFinder<'_> {
    /// Execution went from `a` to `b`: did a new pass start at `b`?
    fn starts(&self, a: u32, b: u32) -> bool {
        if !self.active || b < self.start || b > self.pc_end {
            return false;
        }
        let returned =
            |at: u32| decode(self.m.mem.peek_u32(at)).is_some_and(|i| matches!(i.op, Op::Jr | Op::Jalr | Op::Eret));
        let from_return = returned(a) || (self.m.delay_slots_active() && returned(a.wrapping_sub(4)));
        !(a >= self.start && a < b && !from_return)
    }
}

/// The last word of the source line holding `addr`.
fn line_end(program: &Program, addr: u32) -> u32 {
    let Some(i) = program.text_index(addr) else { return addr };
    let loc = program.text[i].loc;
    program.text[i..].iter().take_while(|e| e.loc == loc).last().map_or(addr, |e| e.addr)
}

/// The value hints of the visible lines (Values mode).
fn values(
    m: &Machine,
    cx: &StoryCtx,
    program: &Program,
    functions: &[u32],
    preview: Option<&Preview>,
    visible: &[LineSpan],
) -> HashMap<SourceLoc, Hint> {
    let targets = targets(program, visible);
    let mut out = if m.history.limit() == 0 {
        trace_hints(m, &targets)
    } else {
        history_hints(m, cx, program, functions, &targets)
    };
    let shown: HashSet<SourceLoc> = visible.iter().map(|s| s.loc).collect();
    blame(m, cx, &shown, &mut out);
    if let Some(div) = cx.situation.overlays.silent_div_zero {
        stale_rows(m, cx, div, &shown, &mut out);
    }
    // The current row tells what comes next, not what it did last time.
    let pc_line = line_at(m, m.cpu.pc);
    match &cx.situation.phase {
        Phase::Paused | Phase::Ready => {
            if let Some(loc) = pc_line {
                out.remove(&loc);
                if let Some(text) = preview.and_then(|p| preview_text(m, cx, p)) {
                    out.insert(loc, Hint { text, kind: None, strong: true });
                }
            }
        }
        Phase::Waiting(_) => {
            if let Some(loc) = pc_line {
                out.remove(&loc);
            }
        }
        _ => {}
    }
    out
}

/// One record found for a target: its index, the CPU before and after it.
type Found<'a> = (usize, &'a StepRecord, &'a CpuState);

/// Value hints from the step-back history (RC §3.7 table).
fn history_hints(
    m: &Machine,
    cx: &StoryCtx,
    program: &Program,
    functions: &[u32],
    targets: &[Target],
) -> HashMap<SourceLoc, Hint> {
    let len = m.history.len();
    let want: HashMap<u32, usize> = targets.iter().enumerate().map(|(i, t)| (t.last, i)).collect();
    let mut found: Vec<Option<Found>> = vec![None; targets.len()];
    // Arrivals at the return address of every visible call: (index, $sp, $v0), newest first.
    let mut arrivals: HashMap<u32, Vec<(usize, u32, u32)>> = targets
        .iter()
        .filter(|t| decode(t.word).is_some_and(|i| i.op.links()))
        .map(|t| (t.last.wrapping_add(call_size(m)), Vec::new()))
        .collect();
    if let Some(list) = arrivals.get_mut(&m.cpu.pc) {
        list.push((len, m.cpu.reg(SP), m.cpu.reg(V0)));
    }
    let pc = m.cpu.pc;
    let active = matches!(cx.situation.phase, Phase::Paused | Phase::Ready | Phase::Waiting(_));
    let start = story::function_start(functions, pc);
    let pass =
        PassFinder { m, active: active && start.is_some(), start: start.unwrap_or(0), pc_end: line_end(program, pc) };
    let mut pass_start: Option<usize> = None;
    let mut after = &m.cpu;
    let mut next_pc = pc;
    let mut remaining = targets.len();
    for (k, rec) in m.history.iter().rev().enumerate() {
        if k >= HINT_SCAN_LIMIT || remaining == 0 {
            break;
        }
        let i = len - 1 - k;
        if !rec.edit {
            let at = rec.cpu.pc;
            if pass_start.is_none() && pass.starts(at, next_pc) {
                pass_start = Some(i);
            }
            if let Some(list) = arrivals.get_mut(&at) {
                list.push((i, rec.cpu.reg(SP), rec.cpu.reg(V0)));
            }
            if !vectored(&rec.cpu, after)
                && let Some(&t) = want.get(&at)
                && found[t].is_none()
            {
                found[t] = Some((i, rec, after));
                remaining -= 1;
            }
            next_pc = at;
        }
        after = &rec.cpu;
    }
    let pc_function = story::function_start(functions, pc);
    let mut out = HashMap::new();
    for (t, target) in targets.iter().enumerate() {
        let Some((i, rec, after)) = found[t] else { continue };
        let Some(ins) = decode(target.word) else { continue };
        let returned = arrivals.get(&target.last.wrapping_add(call_size(m))).and_then(|list| {
            let sp = rec.cpu.reg(SP);
            list.iter().rev().find(|&&(j, s, _)| j > i && s >= sp).map(|&(_, _, v0)| v0)
        });
        let Some(mut text) = value_hint(m, cx, target, &ins, &rec.cpu, after, returned) else { continue };
        let later_line = target.first > pass.pc_end && story::function_start(functions, target.first) == pc_function;
        if later_line && pass_start.is_some_and(|p| i <= p) {
            text.push_str(" (last time)");
        }
        out.insert(target.loc, Hint::plain(text));
    }
    out
}

/// The hint of one executed line from the CPU before and after it.
fn value_hint(
    m: &Machine,
    cx: &StoryCtx,
    target: &Target,
    ins: &Instr,
    before: &CpuState,
    after: &CpuState,
    returned: Option<u32>,
) -> Option<String> {
    let names = cx.settings.reg_names;
    let op = ins.op;
    match op {
        Op::Syscall => return syscall_hint(m, names, before, after),
        Op::Jr => return Some(jr_hint(m, target.loc, ins.rs(), before.reg(ins.rs()))),
        Op::Eret => return Some(format!("→ back to {:#010x}", before.cp0[CP0_EPC])),
        Op::Mtc0 => {
            let (value, n) = (before.reg(ins.rt()), ins.rd());
            let same = if before.cp0[n] == value { " (unchanged)" } else { "" };
            return Some(format!("{} ← {value:08x}{same}", cp0_text(n)));
        }
        _ => {}
    }
    let holds = || analysis::condition(ins, before, names).map(|c| c.holds);
    if op.links() {
        if matches!(op, Op::Bltzal | Op::Bgezal) && holds() == Some(false) {
            return Some("not taken".to_string());
        }
        return Some(match returned {
            Some(v0) => {
                format!("returned {} = {}", gpr_display(V0, names), fmt_value(Some(RegSlot::Gpr(V0 as u8)), v0, None))
            }
            None => format!("⮩ in {}", callee_name(m, ins, target.last, before)),
        });
    }
    if op.is_branch() {
        if op == Op::Beq && ins.rs() == 0 && ins.rt() == 0 {
            return None; // `b`: always taken
        }
        return Some(if holds()? { "taken" } else { "not taken" }.to_string());
    }
    if op.is_store() {
        return Some(format!("mem ← {}", stored_text(ins, before)));
    }
    if op.is_jump() {
        return None;
    }
    let producer = if target.mnemonic == "la" { Some(Op::Lui) } else { Some(op) };
    writes_text(&reg_usage(ins).writes, after, names, producer)
}

/// `$t0 = 5`, `$f2 = 2.5`, `LO = 6, HI = 0`, `fcc0 = true`.
fn writes_text(writes: &[Reg], cpu: &CpuState, names: bool, producer: Option<Op>) -> Option<String> {
    if let Some(n) = writes.iter().find_map(|w| match *w {
        Reg::Gpr(n) if n != 0 => Some(usize::from(n)),
        _ => None,
    }) {
        let v = fmt_value(Some(RegSlot::Gpr(n as u8)), cpu.reg(n), producer);
        return Some(format!("{} = {v}", gpr_display(n, names)));
    }
    let fprs: Vec<usize> =
        writes.iter().filter_map(|w| if let Reg::Fpr(n) = *w { Some(usize::from(n)) } else { None }).collect();
    if let Some(&low) = fprs.iter().min() {
        return Some(if fprs.len() >= 2 {
            format!("$f{low} = {:?}", cpu.f64(low))
        } else {
            format!("$f{low} = {:?}", cpu.f32(low))
        });
    }
    let (lo, hi) = (writes.contains(&Reg::Lo), writes.contains(&Reg::Hi));
    let lo_text = || format!("LO = {}", fmt_value(None, cpu.lo, None));
    let hi_text = || format!("HI = {}", fmt_value(None, cpu.hi, None));
    match (lo, hi) {
        (true, true) => return Some(format!("{}, {}", lo_text(), hi_text())),
        (true, false) => return Some(lo_text()),
        (false, true) => return Some(hi_text()),
        _ => {}
    }
    writes
        .iter()
        .find_map(|w| if let Reg::Fcc(n) = *w { Some(format!("fcc{n} = {}", cpu.fcc(usize::from(n)))) } else { None })
}

/// The value a store writes, masked to its size.
fn stored_text(ins: &Instr, before: &CpuState) -> String {
    let rt = ins.rt();
    let slot = Some(RegSlot::Gpr(rt as u8));
    let v = before.reg(rt);
    match ins.op {
        Op::Sb => fmt_value(slot, v & 0xff, None),
        Op::Sh => fmt_value(slot, v & 0xffff, None),
        Op::Swc1 => format!("{:?}", before.f32(ins.ft())),
        Op::Sdc1 => format!("{:?}", before.f64(ins.ft())),
        _ => fmt_value(slot, v, None),
    }
}

/// `jr $ra`: `→ returned to line {n}` inside this file, else the target address.
fn jr_hint(m: &Machine, loc: SourceLoc, rs: usize, target: u32) -> String {
    if rs == RA
        && let Some(line) = line_at(m, target).filter(|l| l.file == loc.file)
    {
        return format!("→ returned to line {}", group_thousands(u64::from(line.line)));
    }
    format!("→ {target:#010x}")
}

/// The function a call enters.
fn callee_name(m: &Machine, ins: &Instr, pc: u32, before: &CpuState) -> String {
    let target = match ins.op {
        Op::Jalr => Some(before.reg(ins.rs())),
        _ => ins.static_target(pc),
    };
    match (m.program.as_deref(), target) {
        (Some(p), Some(t)) => story::label_name(p, t),
        _ => "the call".to_string(),
    }
}

/// A CP0 register's name (`EPC`).
fn cp0_text(n: usize) -> String {
    match cp0_name(n) {
        "" => format!("CP0 ${n}"),
        name => name.to_string(),
    }
}

/// The text of the NUL-terminated string at `addr`, when it has at most `max`
/// characters (control characters escaped).
fn c_string(m: &Machine, addr: u32, max: usize) -> Option<String> {
    let mut bytes = Vec::new();
    for i in 0..=max as u32 {
        match m.mem.peek_u8(addr.wrapping_add(i)) {
            0 => return Some(bytes.iter().map(|&b| escape(b)).collect()),
            b => bytes.push(b),
        }
    }
    None
}

/// A byte as shown inside quotes.
fn escape(b: u8) -> String {
    match b {
        b'\n' => "\\n".to_string(),
        b'\t' => "\\t".to_string(),
        b'\r' => "\\r".to_string(),
        b if b.is_ascii_graphic() || b == b' ' => (b as char).to_string(),
        b if b >= 0xa0 => char::from(b).to_string(),
        b => format!("\\x{b:02x}"),
    }
}

/// What a syscall did, by its service (RC §3.7).
fn syscall_hint(m: &Machine, names: bool, before: &CpuState, after: &CpuState) -> Option<String> {
    let a0 = before.reg(4);
    let quoted = |s: Option<String>, verb: &str| match s {
        Some(s) => format!("{verb} \"{s}\""),
        None => verb.to_string(),
    };
    Some(match before.reg(V0) {
        1 => format!("printed {}", a0 as i32),
        2 => format!("printed {:?}", before.f32(12)),
        3 => format!("printed {:?}", before.f64(12)),
        4 => quoted(c_string(m, a0, QUOTE_MAX), "printed"),
        11 => format!("printed '{}'", escape(a0 as u8)),
        5 => format!("read {}", after.reg(V0) as i32),
        6 => format!("read {:?}", after.f32(0)),
        7 => format!("read {:?}", after.f64(0)),
        8 => {
            let text = c_string(m, a0, QUOTE_MAX + 2).map(|s| s.strip_suffix("\\n").map_or(s.clone(), str::to_string));
            quoted(text.filter(|s| s.chars().count() <= QUOTE_MAX), "read")
        }
        12 => format!("read '{}'", escape(after.reg(V0) as u8)),
        9 => format!("{} = {:08x}", gpr_display(V0, names), after.reg(V0)),
        10 => "■ exit".to_string(),
        17 => format!("■ exit({})", a0 as i32),
        32 => format!("slept {} ms", group_thousands(u64::from(a0))),
        _ => {
            for r in [V0, 4] {
                if after.reg(r) != before.reg(r) {
                    let v = fmt_value(Some(RegSlot::Gpr(r as u8)), after.reg(r), None);
                    return Some(format!("{} = {v}", gpr_display(r, names)));
                }
            }
            return None;
        }
    })
}

/// With the history off: branches and stores from the trace, else how often
/// the line ran (RC §3.7).
fn trace_hints(m: &Machine, targets: &[Target]) -> HashMap<SourceLoc, Hint> {
    let want: HashMap<u32, usize> = targets.iter().enumerate().map(|(i, t)| (t.last, i)).collect();
    let mut found = vec![None; targets.len()];
    for rec in m.trace.iter().rev() {
        if let Some(&t) = want.get(&rec.pc)
            && found[t].is_none()
        {
            found[t] = Some(*rec);
        }
    }
    let mut out = HashMap::new();
    for (t, target) in targets.iter().enumerate() {
        let op = decode(target.word).map(|i| i.op);
        let text = match (found[t], op) {
            (Some(rec), Some(op)) if op.is_branch() => Some(if rec.taken { "taken" } else { "not taken" }.to_string()),
            (Some(rec), Some(op)) if op.is_store() => rec.mem.map(|a| format!("stored at {:08x}", a.addr)),
            _ => None,
        };
        let text = text.or_else(|| {
            let n = m.exec_count(target.first);
            (n > 0).then(|| format!("×{}", group_thousands(n)))
        });
        if let Some(text) = text {
            out.insert(target.loc, Hint::plain(text));
        }
    }
    out
}

/// The newest step before the stop (skipping steps at `skip`) that wrote
/// general-purpose register `reg`: its address and the value written.
pub fn last_writer(m: &Machine, reg: usize, skip: Option<u32>) -> Option<(u32, u32)> {
    let mut after = &m.cpu;
    for rec in m.history.iter().rev().take(HINT_SCAN_LIMIT) {
        let at = rec.cpu.pc;
        if !rec.edit && Some(at) != skip && !vectored(&rec.cpu, after) {
            let word = m.program.as_deref().and_then(|p| p.text_at(at)).map_or_else(|| m.mem.peek_u32(at), |e| e.word);
            let wrote = match decode(word) {
                Some(i) if i.op == Op::Syscall => after.reg(reg) != rec.cpu.reg(reg),
                Some(i) => reg_usage(&i).writes_reg(Reg::Gpr(reg as u8)),
                None => false,
            };
            if wrote {
                return Some((at, after.reg(reg)));
            }
        }
        after = &rec.cpu;
    }
    None
}

/// Every `mflo`/`mfhi` that ran after the newest execution of the `div` at
/// `div`, newest first: (address, op, register written, value read). Empty
/// when that division is older than the history scanned.
fn stale_reads(m: &Machine, div: u32) -> Vec<(u32, Op, usize, u32)> {
    let mut reads = Vec::new();
    let mut after = &m.cpu;
    for rec in m.history.iter().rev().take(HINT_SCAN_LIMIT) {
        let at = rec.cpu.pc;
        if !rec.edit {
            if at == div {
                return reads;
            }
            if let Some(i) = decode(m.mem.peek_u32(at)).filter(|i| matches!(i.op, Op::Mflo | Op::Mfhi)) {
                reads.push((at, i.op, i.rd(), after.reg(i.rd())));
            }
        }
        after = &rec.cpu;
    }
    Vec::new()
}

/// The newest `mflo`/`mfhi` that read the stale LO/HI of the division by
/// zero at `div` (B24): its op and the value it read.
pub fn stale_read(m: &Machine, div: u32) -> Option<(Op, u32)> {
    stale_reads(m, div).first().map(|&(_, op, _, v)| (op, v))
}

/// Warn rows for the `mflo`/`mfhi` lines that read stale values.
fn stale_rows(m: &Machine, cx: &StoryCtx, div: u32, shown: &HashSet<SourceLoc>, out: &mut HashMap<SourceLoc, Hint>) {
    let mut done = HashSet::new();
    for (at, op, rd, v) in stale_reads(m, div) {
        let Some(loc) = line_at(m, at).filter(|l| shown.contains(l)) else { continue };
        if done.insert(loc) {
            let which = if op == Op::Mflo { "LO" } else { "HI" };
            let value = fmt_value(Some(RegSlot::Gpr(rd as u8)), v, None);
            out.insert(
                loc,
                Hint::warn(format!("{} = {value} ← stale {which}", gpr_display(rd, cx.settings.reg_names))),
            );
        }
    }
}

/// The blame row of a stop (RC §3.7): the last writer of the faulting
/// access's base register, or of `$v0` for an unknown syscall.
fn blame(m: &Machine, cx: &StoryCtx, shown: &HashSet<SourceLoc>, out: &mut HashMap<SourceLoc, Hint>) {
    let names = cx.settings.reg_names;
    let (pc, reg, note) = match &cx.situation.phase {
        Phase::Stopped(Stop::MemFault { pc, addr, align, text_store: false, .. }) => {
            let Some(ins) = decode(m.mem.peek_u32(*pc)).filter(|i| i.op.is_load() || i.op.is_store()) else { return };
            let note = (*align > 1 && !addr.is_multiple_of(*align)).then(|| format!("  ⚠ not a multiple of {align}"));
            (*pc, ins.rs(), note)
        }
        Phase::Stopped(Stop::InvalidSyscall { pc, .. }) => (*pc, V0, None),
        _ => return,
    };
    let Some((at, value)) = last_writer(m, reg, Some(pc)) else { return };
    let Some(loc) = line_at(m, at).filter(|l| shown.contains(l) && Some(*l) != line_at(m, pc)) else { return };
    let v = fmt_value(Some(RegSlot::Gpr(reg as u8)), value, None);
    out.insert(loc, Hint::warn(format!("{} = {v}{}", gpr_display(reg, names), note.unwrap_or_default())));
}

/// The register a preview writes, as shown (`$a0`, `$f2`, `HI`, `EPC`).
fn slot_text(slot: RegSlot, names: bool) -> String {
    match slot {
        RegSlot::Gpr(n) => gpr_display(usize::from(n), names),
        RegSlot::Fpr(n) => format!("$f{n}"),
        RegSlot::Hi => "HI".to_string(),
        RegSlot::Lo => "LO".to_string(),
        RegSlot::Cp0(n) => cp0_text(usize::from(n)),
        RegSlot::Fcc(n) => format!("fcc{n}"),
    }
}

/// The current row's `next → …` hint from the preview of the next instruction (RC §3.7).
pub fn preview_text(m: &Machine, cx: &StoryCtx, p: &Preview) -> Option<String> {
    let names = cx.settings.reg_names;
    let pc = m.cpu.pc;
    if let Some(n) = p.syscall {
        return Some(syscall_preview(m, n));
    }
    if let Some(cause) = p.exception {
        return Some(format!("next → raises {} ({})", cause.mnemonic(), story::cause_phrase(cause)));
    }
    let ins = decode(m.mem.peek_u32(pc))?;
    let op = ins.op;
    if op == Op::Eret {
        return Some(format!("next → back to {:#010x}", p.next_pc));
    }
    if op.links() && p.taken != Some(false) {
        return Some(format!("next → calls {}", callee_name(m, &ins, pc, &m.cpu)));
    }
    if let Some(taken) = p.taken {
        if op == Op::Beq && ins.rs() == 0 && ins.rt() == 0 {
            return None;
        }
        return Some(if taken { "next → taken" } else { "next → not taken" }.to_string());
    }
    if op == Op::Jr {
        let target = m.cpu.reg(ins.rs());
        return Some(match line_at(m, target).filter(|_| ins.rs() == RA) {
            Some(l) => format!("next → returns to line {}", group_thousands(u64::from(l.line))),
            None => format!("next → jumps to {target:#010x}"),
        });
    }
    if op.is_jump() {
        return None;
    }
    if let Some(mem) = p.mem.filter(|a| a.store) {
        let value = match op {
            Op::Sdc1 => format!("{:?}", f64::from_bits(mem.value)),
            Op::Swc1 => format!("{:?}", f32::from_bits(mem.value as u32)),
            _ => fmt_value(Some(RegSlot::Gpr(ins.rt() as u8)), mem.value as u32, None),
        };
        return Some(format!("next → mem ← {value}"));
    }
    if let Some(text) = la_preview(m, &ins, p, names) {
        return Some(text);
    }
    let writes: Vec<(RegSlot, u32)> = p.writes.iter().copied().filter(|&(s, _)| s != RegSlot::Gpr(0)).collect();
    let &(slot, value) = writes.first()?;
    match slot {
        RegSlot::Gpr(_) => {
            let byte_load =
                matches!(op, Op::Lb | Op::Lbu) || p.mem.is_some_and(|a| !a.store && a.addr == RECEIVER_DATA);
            let shown = if byte_load && (value as u8).is_ascii_graphic() && value < 0x80 {
                format!("0x{value:02x} '{}'", value as u8 as char)
            } else {
                fmt_value(Some(slot), value, Some(op))
            };
            Some(format!("next → {} = {shown}", slot_text(slot, names)))
        }
        RegSlot::Fpr(n) => {
            let pair = writes.iter().filter(|(s, _)| matches!(s, RegSlot::Fpr(_))).count() >= 2;
            let low = writes.iter().filter_map(|(s, v)| if let RegSlot::Fpr(k) = s { Some((*k, *v)) } else { None });
            let text = if pair {
                let mut halves: Vec<(u8, u32)> = low.collect();
                halves.sort_unstable();
                let bits = u64::from(halves[0].1) | (u64::from(halves[1].1) << 32);
                format!("$f{} = {:?}", halves[0].0, f64::from_bits(bits))
            } else {
                format!("$f{n} = {:?}", f32::from_bits(value))
            };
            Some(format!("next → {text}"))
        }
        RegSlot::Hi | RegSlot::Lo => {
            let get = |want: RegSlot| writes.iter().find(|(s, _)| *s == want).map(|&(_, v)| fmt_value(None, v, None));
            let text = match (get(RegSlot::Lo), get(RegSlot::Hi)) {
                (Some(lo), Some(hi)) => format!("LO = {lo}, HI = {hi}"),
                (Some(lo), None) => format!("LO = {lo}"),
                (None, Some(hi)) => format!("HI = {hi}"),
                (None, None) => return None,
            };
            Some(format!("next → {text}"))
        }
        RegSlot::Cp0(n) => Some(format!("next → {} ← {value:08x}", cp0_text(usize::from(n)))),
        RegSlot::Fcc(n) => Some(format!("next → fcc{n} = {}", value != 0)),
    }
}

/// A `la` / `li` expansion (`lui $at` then `ori`/`addiu` from `$at` on the
/// same line): the value the line's destination gets.
fn la_preview(m: &Machine, ins: &Instr, p: &Preview, names: bool) -> Option<String> {
    if ins.op != Op::Lui || ins.rt() != AT {
        return None;
    }
    let pc = m.cpu.pc;
    let program = m.program.as_deref()?;
    let next = program.text_at(pc.wrapping_add(4)).filter(|e| Some(e.loc) == line_at(m, pc))?;
    let second = decode(next.word).filter(|i| i.rs() == AT)?;
    let high =
        p.writes.iter().find(|(s, _)| *s == RegSlot::Gpr(AT as u8)).map_or(u32::from(ins.imm()) << 16, |&(_, v)| v);
    let value = match second.op {
        Op::Ori => high | second.zimm(),
        Op::Addiu => high.wrapping_add(second.simm() as u32),
        _ => return None,
    };
    let rd = second.rt();
    Some(format!(
        "next → {} = {}",
        gpr_display(rd, names),
        fmt_value(Some(RegSlot::Gpr(rd as u8)), value, Some(Op::Lui))
    ))
}

/// The preview of a syscall (`next → prints “bye”`, `next → read_int (waits for input)`).
fn syscall_preview(m: &Machine, n: u32) -> String {
    let a0 = m.cpu.reg(4);
    match n {
        1 => format!("next → prints {}", a0 as i32),
        4 => match c_string(m, a0, PREVIEW_QUOTE_MAX) {
            Some(s) => format!("next → prints “{s}”"),
            None => "next → print_string".to_string(),
        },
        11 => format!("next → prints '{}'", escape(a0 as u8)),
        5 | 6 | 7 | 8 | 12 => format!("next → {} (waits for input)", syscalls::service_name(n).unwrap_or("read")),
        10 => "next → exit".to_string(),
        17 => format!("next → exit({})", a0 as i32),
        _ => match syscalls::service_name(n) {
            Some(name) => format!("next → {name}"),
            None => format!("next → syscall {n} (no such service)"),
        },
    }
}

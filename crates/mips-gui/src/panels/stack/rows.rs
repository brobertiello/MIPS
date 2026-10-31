//! The Stack tab's row model (RB §7.2, §7.4–7.6), pure and unit-tested.
//!
//! Rows run from `$sp` up to the initial stack pointer (or `$fp` when that
//! is higher), optionally after [`BELOW_WORDS`] free words. Every word gets
//! an **owner**: the call frame whose words it is (frame *k* owns
//! `[sp_at_call(k+1), sp_at_call(k))`, the newest frame `[$sp,
//! sp_at_call(newest))`, `main` everything from `sp_at_call(0)` up), from
//! `Machine::call_stack()`. Each owner group starts with a rule and its rows
//! are prefixed with the frame's label ("fact(2) · …"). Slots the callee's
//! prologue saved are named ("saved $ra → main+56 (after jal fact)",
//! "saved $a0 = 2"), the word the instruction at PC loads or stores is
//! marked ("← lw reads this"), and three or more identical frames in a row
//! fold into one row ("▸ 31,199 more msort frames, all (a0=0, a1=0) —
//! 499,184 bytes"). A misaligned `$sp` gets rows at its exact address
//! (RB §7.5).
//!
//! Text is made only for the rows painted ([`StackModel::meaning`]), so a
//! model of 31 k frames builds in a few milliseconds.

use super::frames::{
    Prologue, Save, SavedReg, arg_regs, args_list, base_case, callee_name, code_place, frame_label, linking_call,
    loc_of, main_name, reads_args, scan_prologue,
};
use crate::panels::memory::binary::size_text;
use crate::panels::memory::model::{BadAccess, STACK_MAX_WORDS, STACK_MIN_WORDS, describe_pointer};
use crate::run_loop::group_thousands;
use mips_core::cpu::CpuState;
use mips_core::isa::registers::{FP, SP, gpr_name};
use mips_core::isa::{Instr, Op, decode};
use mips_core::layout::SP_INIT;
use mips_core::memory::Memory;
use mips_core::program::{Program, SourceLoc};
use mips_core::{CallFrame, FrameKind, Halt, Machine, Status};
use std::collections::HashMap;
use std::sync::Arc;

/// Free words listed below `$sp` when "free space below $sp" is on.
pub const BELOW_WORDS: u32 = 8;
/// Identical frames in a row that fold into one row.
pub const FOLD_MIN: usize = 3;
/// Call depth from which the runaway banner may show.
pub const RUNAWAY_DEPTH: usize = 1000;
/// Share of the newest [`RUNAWAY_DEPTH`] frames that must be identical.
pub const RUNAWAY_SHARE: f64 = 0.95;
/// A stack using more than this gets the "… used · heap ends at …" footer.
pub const DEEP_BYTES: u32 = 64 * 1024;
/// The heap is "near" when `$sp` is less than this above its end.
pub const NEAR_HEAP: u32 = 64 << 20;
/// Most names the footer's frame chain lists.
pub const CHAIN_NAMES: usize = 4;
/// Consecutive calls of one function that the chain shows as "msort ×31,201".
pub const CHAIN_REPEAT: usize = 4;
/// Offsets above this show as "$sp+…" (the exact one is in the tooltip).
pub const MAX_OFFSET_SHOWN: i64 = 9_999;
/// Largest `[$sp, $fp)` taken for a frame when there are no call frames.
pub const MAX_FRAME_BYTES: u32 = 64 * 1024;

/// The `$fp` frame `[$sp, $fp)` (word-aligned), if `$fp` looks like it marks
/// one: above `$sp` and at most [`MAX_FRAME_BYTES`] away.
pub fn fp_frame(sp: u32, fp: u32) -> Option<(u32, u32)> {
    let (sp, fp) = (sp & !3, fp & !3);
    (fp > sp && fp - sp <= MAX_FRAME_BYTES).then_some((sp, fp))
}

/// Whose words a row holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// Below `$sp`: not part of any frame yet.
    Free,
    /// The entry function (`main`), which has no call frame.
    Main,
    /// Without any call frames: main's words from `$sp` up to (not
    /// including) `$fp`, when `$fp` marks a frame (the fallback of RB §7.2).
    FpFrame,
    /// `Machine::call_stack()[k]`.
    Frame(usize),
}

/// What a word holds, as far as the code tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Free,
    /// A register the owner's prologue stored here.
    Saved(Save),
    /// The word at the initial stack pointer.
    InitialSp,
    /// Nothing known: pointer notes only.
    Plain,
    /// A row at a misaligned `$sp` (the first one explains it).
    Misaligned {
        first: bool,
    },
}

/// The instruction at PC loads or stores this word, or it is BadVAddr.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marker {
    Reads(Op),
    Writes(Op),
    /// The access that stopped the program with an address error.
    BadVAddr {
        op: Option<Op>,
        reg: Option<SavedReg>,
        store: bool,
    },
}

/// Folded frames `first..last` (call-stack indices; `last` is the newest of
/// the run, which stays expanded).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fold {
    pub first: usize,
    pub last: usize,
    pub expanded: bool,
    /// Bytes of stack the folded frames use.
    pub bytes: u32,
}

impl Fold {
    /// Number of folded frames.
    pub fn count(&self) -> usize {
        self.last - self.first
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    /// A word: its value (`None` = unreadable, at a misaligned `$sp`).
    Word {
        value: Option<u32>,
        slot: Slot,
    },
    Fold(Fold),
}

/// One row of the Stack table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// The word's address (a fold row: the lowest folded address).
    pub addr: u32,
    pub kind: RowKind,
    pub owner: Owner,
    /// The first row of its owner group (a 2 px rule above it).
    pub frame_top: bool,
    /// Filled `hi_bg`: the access at PC, BadVAddr or a misaligned `$sp`.
    pub hot: bool,
    pub marker: Option<Marker>,
    /// Main's words that are not saved slots (meaning in `faint`).
    pub dim: bool,
}

impl Row {
    pub fn is_fold(&self) -> bool {
        matches!(self.kind, RowKind::Fold(_))
    }

    #[cfg(test)]
    pub(crate) fn value(&self) -> Option<u32> {
        match self.kind {
            RowKind::Word { value, .. } => value,
            RowKind::Fold(_) => None,
        }
    }
}

/// What the Stack tab needs from the machine.
pub struct StackInput<'a> {
    pub mem: &'a Memory,
    pub cpu: &'a CpuState,
    pub program: Option<&'a Arc<Program>>,
    pub frames: &'a [CallFrame],
    /// List [`BELOW_WORDS`] free words below `$sp` first.
    pub below: bool,
    pub delay_slots: bool,
    pub heap_ptr: u32,
    /// The address error that halted the program, with the faulting instruction.
    pub fault: Option<(BadAccess, Option<Instr>)>,
    /// Folds the user opened: (first folded frame, its entry).
    pub expanded: &'a [(usize, u32)],
}

impl<'a> StackInput<'a> {
    /// The input for `machine`'s current state.
    pub fn of(machine: &'a Machine, below: bool, expanded: &'a [(usize, u32)]) -> Self {
        let fault = BadAccess::from_machine(machine).map(|bad| {
            let pc = match &machine.status {
                Status::Halted(Halt::Error(e)) => e.pc,
                _ => machine.cpu.pc,
            };
            (bad, decode(machine.mem.peek_u32(pc)))
        });
        Self {
            mem: &machine.mem,
            cpu: &machine.cpu,
            program: machine.program.as_ref(),
            frames: machine.call_stack(),
            below,
            delay_slots: machine.config.delay_slots,
            heap_ptr: machine.sys.heap_ptr,
            fault,
            expanded,
        }
    }
}

/// What the Stack tab knows about one function.
#[derive(Clone, Debug)]
pub struct EntryInfo {
    pub name: String,
    pub reads: [bool; 4],
    pub prologue: Prologue,
}

impl EntryInfo {
    fn of(program: Option<&Program>, entry: u32) -> Self {
        Self {
            name: callee_name(program, entry),
            reads: reads_args(program, entry),
            prologue: scan_prologue(program, entry),
        }
    }
}

/// "Possible runaway recursion": a deep stack of one frame repeated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Runaway {
    /// Frames of the function on the stack.
    pub depth: usize,
    pub entry: u32,
    pub name: String,
    pub reads: [bool; 4],
    /// Stack in use (initial `$sp` − `$sp`).
    pub bytes: u32,
    /// The first conditional branch of the function (its base case).
    pub base_case: Option<SourceLoc>,
    /// The function's first line.
    pub entry_loc: Option<SourceLoc>,
}

impl Runaway {
    /// The banner's bold lead-in.
    pub const TITLE: &'static str = "Possible runaway recursion";

    /// The banner's text after the title: "— 31,201 frames of msort, 0.5 MB
    /// deep, and $a0/$a1 never change."
    pub fn text(&self) -> String {
        let args = arg_regs(self.reads).unwrap_or_else(|| "its arguments".to_string());
        format!(
            "— {} frames of {}, {} deep, and {args} never change.",
            group_thousands(self.depth as u64),
            self.name,
            size_text(u64::from(self.bytes))
        )
    }

    /// The link: "Show the base case", or "Show {name} in the code" when no
    /// conditional branch was found.
    pub fn link(&self) -> String {
        if self.base_case.is_some() {
            "Show the base case".to_string()
        } else {
            format!("Show {} in the code", self.name)
        }
    }

    /// Where the link goes.
    pub fn target(&self) -> Option<SourceLoc> {
        self.base_case.or(self.entry_loc)
    }
}

/// The arguments of `frame` that its callee reads (the others zeroed), so
/// frames compare by what matters.
fn read_args(frame: &CallFrame, reads: [bool; 4]) -> [u32; 4] {
    let mut a = frame.args;
    for k in 0..4 {
        if !reads[k] {
            a[k] = 0;
        }
    }
    a
}

/// The runaway check (RB §7.4): at least [`RUNAWAY_DEPTH`] frames, and at
/// least [`RUNAWAY_SHARE`] of the newest [`RUNAWAY_DEPTH`] have the same
/// entry and read arguments.
pub fn runaway(frames: &[CallFrame], program: Option<&Program>, sp: u32) -> Option<Runaway> {
    if frames.len() < RUNAWAY_DEPTH {
        return None;
    }
    let mut reads: HashMap<u32, [bool; 4]> = HashMap::new();
    let mut counts: HashMap<(u32, [u32; 4]), usize> = HashMap::new();
    for f in &frames[frames.len() - RUNAWAY_DEPTH..] {
        if f.kind != FrameKind::Call {
            continue;
        }
        let r = *reads.entry(f.entry).or_insert_with(|| reads_args(program, f.entry));
        *counts.entry((f.entry, read_args(f, r))).or_default() += 1;
    }
    let (&(entry, _), &top) = counts.iter().max_by_key(|(_, n)| **n)?;
    if (top as f64) < RUNAWAY_SHARE * RUNAWAY_DEPTH as f64 {
        return None;
    }
    let depth = frames.iter().filter(|f| f.entry == entry && f.kind == FrameKind::Call).count();
    let base = base_case(program, entry);
    Some(Runaway {
        depth,
        entry,
        name: callee_name(program, entry),
        reads: reads[&entry],
        bytes: SP_INIT.saturating_sub(sp),
        base_case: base.and_then(|a| loc_of(program, a)),
        entry_loc: loc_of(program, entry),
    })
}

/// Runs of [`FOLD_MIN`] or more identical calls (same entry, same read
/// arguments): `(first, newest)` frame indices, the newest staying expanded.
fn fold_runs(frames: &[CallFrame], info: &HashMap<u32, EntryInfo>) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let key = |f: &CallFrame| (f.kind == FrameKind::Call).then(|| (f.entry, read_args(f, info[&f.entry].reads)));
    let mut i = 0;
    while i < frames.len() {
        let Some(k) = key(&frames[i]) else {
            i += 1;
            continue;
        };
        let mut j = i + 1;
        while j < frames.len() && key(&frames[j]) == Some(k) {
            j += 1;
        }
        if j - i >= FOLD_MIN {
            out.push((i, j - 1));
        }
        i = j;
    }
    out
}

/// The load or store the instruction at PC makes: address, width, op.
fn access_at_pc(mem: &Memory, cpu: &CpuState) -> Option<(u32, u32, Op)> {
    let instr = decode(mem.peek_u32(cpu.pc))?;
    let op = instr.op;
    if !(op.is_load() || op.is_store()) {
        return None;
    }
    let addr = cpu.reg(instr.rs()).wrapping_add(instr.simm() as u32);
    let width = match op {
        Op::Lb | Op::Lbu | Op::Sb => 1,
        Op::Lh | Op::Lhu | Op::Sh => 2,
        Op::Ldc1 | Op::Sdc1 => 8,
        _ => 4,
    };
    Some((addr, width, op))
}

fn overlaps(a: u32, len: u32, b: u32, blen: u32) -> bool {
    let (a, b) = (u64::from(a), u64::from(b));
    a < b + u64::from(blen) && b < a + u64::from(len)
}

/// The register an access instruction moves (`rt`, or `$f{ft}`).
fn moved_reg(instr: &Instr) -> SavedReg {
    match instr.op {
        Op::Lwc1 | Op::Ldc1 | Op::Swc1 | Op::Sdc1 => SavedReg::Fpr(instr.rt() as u8),
        _ => SavedReg::Gpr(instr.rt() as u8),
    }
}

/// The Stack tab's rows and what it says about them.
#[derive(Clone, Debug)]
pub struct StackModel {
    pub rows: Vec<Row>,
    pub sp: u32,
    pub fp: u32,
    /// `$sp` is not a multiple of 4.
    pub misaligned: bool,
    /// Some frames fold (the note says "Newest frames first · repeated frames fold").
    pub folds: bool,
    pub runaway: Option<Runaway>,
    pub main: String,
    /// Main's group is just the initial `$sp` word.
    main_only_initial: bool,
    frames: Vec<CallFrame>,
    info: HashMap<u32, EntryInfo>,
    program: Option<Arc<Program>>,
    delay_slots: bool,
    heap_ptr: u32,
}

impl StackModel {
    /// Build the rows.
    pub fn build(inp: &StackInput) -> Self {
        let program = inp.program.map(|p| p.as_ref());
        let (sp, fp) = (inp.cpu.reg(SP), inp.cpu.reg(FP));
        let frames = inp.frames;
        let n = frames.len();
        let mut info: HashMap<u32, EntryInfo> = HashMap::new();
        for f in frames {
            info.entry(f.entry).or_insert_with(|| EntryInfo::of(program, f.entry));
        }
        let main_entry = program.map(|p| p.entry_point(true));
        let main_prologue = main_entry.map(|e| (e, scan_prologue(program, e)));

        // Folds, oldest first, as address spans [lo, hi).
        let folds: Vec<Fold> = fold_runs(frames, &info)
            .into_iter()
            .map(|(first, last)| {
                let expanded = inp.expanded.contains(&(first, frames[first].entry));
                let bytes = frames[first].sp_at_call.wrapping_sub(frames[last].sp_at_call);
                Fold { first, last, expanded, bytes }
            })
            .collect();

        // The words listed.
        let sp_w = sp & !3;
        let misaligned = sp % 4 != 0;
        let mut top = if sp_w <= SP_INIT { SP_INIT } else { sp_w.saturating_add(4 * (STACK_MIN_WORDS - 1)) & !3 };
        let fp_w = fp & !3;
        if fp_w > top && (fp_w - sp_w) / 4 < STACK_MAX_WORDS {
            top = fp_w;
        }
        let words = ((u64::from(top - sp_w) / 4) + 1).min(u64::from(STACK_MAX_WORDS));
        let top = sp_w.wrapping_add(4 * (words as u32 - 1));

        // No call frames: today's `$fp` frame stands in (RB §7.2).
        let fp_range = if n == 0 { fp_frame(sp, fp) } else { None };

        let access = if inp.fault.is_none() { access_at_pc(inp.mem, inp.cpu) } else { None };
        let fault = inp.fault;
        let marker_at = |a: u32| -> Option<Marker> {
            if let Some((bad, instr)) = fault
                && bad.addr.wrapping_sub(a) < 4
            {
                let op = instr.map(|i| i.op);
                return Some(Marker::BadVAddr { op, reg: instr.as_ref().map(moved_reg), store: bad.store });
            }
            let (addr, width, op) = access?;
            overlaps(a, 4, addr, width).then(|| if op.is_store() { Marker::Writes(op) } else { Marker::Reads(op) })
        };
        let executed = |k: Option<usize>, entry: u32, pro: &Prologue, save: &Save| {
            let newest = k.map_or(n == 0, |k| k + 1 == n);
            !(newest && (entry..=pro.end).contains(&inp.cpu.pc) && inp.cpu.pc <= save.at)
        };

        let mut rows: Vec<Row> = Vec::new();
        if inp.below {
            let below = BELOW_WORDS.min(sp_w / 4);
            for i in (1..=below).rev() {
                let a = sp_w - 4 * i;
                rows.push(Row {
                    addr: a,
                    kind: RowKind::Word { value: Some(inp.mem.peek_u32(a)), slot: Slot::Free },
                    owner: Owner::Free,
                    frame_top: false,
                    hot: false,
                    marker: marker_at(a),
                    dim: false,
                });
            }
        }

        let mut a = u64::from(sp_w);
        if misaligned {
            // Rows at the exact $sp until the next would pass the first
            // aligned word of the owner's top (RB §7.5).
            let anchor = frames.last().map_or(top, |f| (f.sp_at_call.wrapping_add(3) & !3).max(sp)).min(top);
            let mut m = sp;
            let mut first = true;
            while m < anchor {
                rows.push(Row {
                    addr: m,
                    kind: RowKind::Word { value: None, slot: Slot::Misaligned { first } },
                    owner: if n > 0 { Owner::Frame(n - 1) } else { Owner::Main },
                    frame_top: first,
                    hot: true,
                    marker: marker_at(m),
                    dim: false,
                });
                first = false;
                match m.checked_add(4) {
                    Some(next) => m = next,
                    None => break,
                }
            }
            a = u64::from(anchor);
        }

        let mut k = n as isize - 1;
        let mut fold_next = folds.len() as isize - 1; // newest fold first (lowest addresses)
        let mut prev_owner = rows.last().map(|r| r.owner);
        while a <= u64::from(top) {
            let addr = a as u32;
            while k >= 0 && frames[k as usize].sp_at_call <= addr {
                k -= 1;
            }
            let owner = match k {
                0.. => Owner::Frame(k as usize),
                _ if fp_range.is_some_and(|(lo, hi)| (lo..hi).contains(&addr)) => Owner::FpFrame,
                _ => Owner::Main,
            };
            // A fold: frames first..last own [sp_at_call(last), sp_at_call(first)).
            while fold_next >= 0 && folds[fold_next as usize].first as isize > k {
                fold_next -= 1;
            }
            if fold_next >= 0 && k >= 0 {
                let f = folds[fold_next as usize];
                if (f.first..f.last).contains(&(k as usize)) {
                    rows.push(Row {
                        addr,
                        kind: RowKind::Fold(f),
                        owner: Owner::Frame(f.first),
                        frame_top: false,
                        hot: false,
                        marker: None,
                        dim: false,
                    });
                    prev_owner = Some(Owner::Frame(f.first));
                    fold_next -= 1;
                    if !f.expanded {
                        let hi = frames[f.first].sp_at_call;
                        a = u64::from(hi.wrapping_add(3) & !3).max(a + 4);
                        continue;
                    }
                }
            }
            let (slot, dim) = match owner {
                Owner::Main if addr == SP_INIT => (Slot::InitialSp, true),
                Owner::Main | Owner::FpFrame => {
                    let dim = owner == Owner::Main;
                    match &main_prologue {
                        Some((entry, pro)) => match pro.saved_at(SP_INIT, addr) {
                            Some(s) if executed(None, *entry, pro, s) => (Slot::Saved(*s), false),
                            _ => (Slot::Plain, dim),
                        },
                        None => (Slot::Plain, dim),
                    }
                }
                Owner::Frame(i) => {
                    let f = &frames[i];
                    let pro = &info[&f.entry].prologue;
                    match pro.saved_at(f.sp_at_call, addr) {
                        Some(s) if f.kind == FrameKind::Call && executed(Some(i), f.entry, pro, s) => {
                            (Slot::Saved(*s), false)
                        }
                        _ => (Slot::Plain, false),
                    }
                }
                Owner::Free => (Slot::Free, false),
            };
            let marker = marker_at(addr);
            rows.push(Row {
                addr,
                kind: RowKind::Word { value: Some(inp.mem.peek_u32(addr)), slot },
                owner,
                frame_top: prev_owner != Some(owner),
                hot: marker.is_some(),
                marker,
                dim,
            });
            prev_owner = Some(owner);
            a += 4;
        }

        let main_rows = rows.iter().filter(|r| matches!(r.owner, Owner::Main | Owner::FpFrame)).count();
        Self {
            folds: rows.iter().any(Row::is_fold),
            rows,
            sp,
            fp,
            misaligned,
            runaway: runaway(frames, program, sp),
            main: main_name(program),
            main_only_initial: main_rows <= 1,
            frames: frames.to_vec(),
            info,
            program: inp.program.cloned(),
            delay_slots: inp.delay_slots,
            heap_ptr: inp.heap_ptr,
        }
    }

    /// The frames the model was built from (oldest first).
    pub fn frames(&self) -> &[CallFrame] {
        &self.frames
    }

    fn program(&self) -> Option<&Program> {
        self.program.as_deref()
    }

    /// Frame `k`'s label: "fact(2)", "msort(a0=0, a1=4095)", the handler's name.
    pub fn frame_label(&self, k: usize) -> String {
        let f = &self.frames[k];
        let info = &self.info[&f.entry];
        match f.kind {
            FrameKind::Call => frame_label(&info.name, info.reads, f.args),
            FrameKind::Exception { .. } => info.name.clone(),
        }
    }

    /// The name of frame `k`'s function.
    pub fn frame_name(&self, k: usize) -> &str {
        &self.info[&self.frames[k].entry].name
    }

    /// The arguments frame `k`'s callee reads.
    fn frame_reads(&self, k: usize) -> [bool; 4] {
        self.info[&self.frames[k].entry].reads
    }

    /// The offset column: "$sp+0", "$sp-4", "$sp+…" past [`MAX_OFFSET_SHOWN`];
    /// none for fold rows.
    pub fn offset_text(&self, row: &Row) -> Option<String> {
        if row.is_fold() {
            return None;
        }
        let off = i64::from(row.addr) - i64::from(self.sp);
        Some(if off > MAX_OFFSET_SHOWN {
            "$sp+…".to_string()
        } else if off < 0 {
            format!("$sp-{}", -off)
        } else {
            format!("$sp+{off}")
        })
    }

    /// The exact offset of a row from `$sp` ("$sp+31,204").
    pub fn exact_offset(&self, row: &Row) -> String {
        let off = i64::from(row.addr) - i64::from(self.sp);
        if off < 0 {
            format!("$sp-{}", group_thousands(off.unsigned_abs()))
        } else {
            format!("$sp+{}", group_thousands(off as u64))
        }
    }

    /// What a saved register holds: "saved $ra → main+56 (after jal fact)"
    /// for code addresses, "saved $a0 = 2" for the rest.
    fn saved_text(&self, reg: SavedReg, value: u32) -> String {
        let program = self.program();
        if let (SavedReg::Gpr(_), Some(p)) = (reg, program)
            && p.text_at(value).is_some()
        {
            let place = code_place(p, value);
            return match linking_call(p, value, self.delay_slots) {
                Some(call) => format!("saved {} → {place} (after {call})", reg.name()),
                None => format!("saved {} → {place}", reg.name()),
            };
        }
        match reg {
            SavedReg::Gpr(_) => format!("saved {} = {}", reg.name(), value as i32),
            SavedReg::Fpr(_) => format!("saved {} = 0x{value:08x}", reg.name()),
        }
    }

    /// The notes of a word nothing is known about ("→ code: main+8",
    /// "→ stack (saved $fp?)", "→ data: msg").
    fn pointer_note(&self, value: u32) -> String {
        match describe_pointer(self.program(), value, self.heap_ptr) {
            Some(desc) if desc == "stack" => "→ stack (saved $fp?)".to_string(),
            Some(desc) => format!("→ {desc}"),
            None => String::new(),
        }
    }

    fn marker_text(&self, marker: &Marker) -> String {
        match *marker {
            Marker::Reads(op) => format!("← {} reads this", op.mnemonic()),
            Marker::Writes(op) => format!("← {} writes here", op.mnemonic()),
            Marker::BadVAddr { op, reg, store } => {
                let verb = if store { "write" } else { "read" };
                let what = match (op, reg) {
                    (Some(op), Some(reg)) => format!("{} {}", op.mnemonic(), reg.name()),
                    (Some(op), None) => op.mnemonic().to_string(),
                    _ => "the access".to_string(),
                };
                format!("← {what} tried to {verb} here (BadVAddr)")
            }
        }
    }

    /// The meaning column of `row`.
    pub fn meaning(&self, row: &Row) -> String {
        let (value, slot) = match row.kind {
            RowKind::Fold(f) => {
                let k = f.first;
                let glyph = if f.expanded { '▾' } else { '▸' };
                let args = args_list(self.frame_reads(k), self.frames[k].args);
                let all = if args.is_empty() { String::new() } else { format!(", all {args}") };
                return format!(
                    "{glyph} {} more {} frames{all} — {} bytes",
                    group_thousands(f.count() as u64),
                    self.frame_name(k),
                    group_thousands(u64::from(f.bytes))
                );
            }
            RowKind::Word { value, slot } => (value, slot),
        };
        let prefix = match (row.owner, slot) {
            (_, Slot::Misaligned { .. } | Slot::InitialSp | Slot::Free) => None,
            (Owner::Frame(k), _) => Some(self.frame_label(k)),
            (Owner::Main, _) => Some(self.main.clone()),
            // The `$fp` frame: plain notes (its rows are shaded instead).
            (Owner::Free | Owner::FpFrame, _) => None,
        };
        let desc = match slot {
            Slot::Free => "free".to_string(),
            Slot::Saved(s) => self.saved_text(s.reg, value.unwrap_or(0)),
            Slot::InitialSp if self.main_only_initial => format!("initial $sp ({} has no frame)", self.main),
            Slot::InitialSp => format!("initial $sp · {}", self.main),
            Slot::Plain => value.map(|v| self.pointer_note(v)).unwrap_or_default(),
            Slot::Misaligned { first: true } => {
                format!("$sp is misaligned (ends in {:x}) — every word access here faults", self.sp & 0xf)
            }
            Slot::Misaligned { first: false } => String::new(),
        };
        let mut text = match prefix {
            Some(p) if desc.is_empty() => p,
            Some(p) => format!("{p} · {desc}"),
            None => desc,
        };
        if let Some(m) = &row.marker {
            if !text.is_empty() {
                text.push_str("  ");
            }
            text.push_str(&self.marker_text(m));
        }
        text
    }

    /// The tooltip lines of a frame's rows: the arguments at the call and the call site.
    pub fn frame_details(&self, k: usize) -> Vec<String> {
        let f = &self.frames[k];
        let mut lines = vec![self.frame_label(k)];
        if f.kind == FrameKind::Call {
            let args: Vec<String> = (0..4).map(|i| format!("${} = {}", gpr_name(4 + i), f.args[i] as i32)).collect();
            lines.push(format!("At the call: {}.", args.join(", ")));
            if let Some(site) = super::frames::call_site_text(self.program(), f.call_site) {
                lines.push(format!("Called from {site}."));
            }
        } else {
            lines.push("An exception handler (eret returns to EPC).".to_string());
        }
        lines.push(format!("$sp at the call: 0x{:08x}.", f.sp_at_call));
        lines
    }

    /// Where a frame's first row goes when clicked: its call site.
    pub fn call_site(&self, k: usize) -> Option<SourceLoc> {
        loc_of(self.program(), self.frames[k].call_site)
    }

    /// The chain of frames for the footer: "main → fact(2)", at most
    /// [`CHAIN_NAMES`] names, the middle elided, repeats as "msort ×31,201".
    pub fn chain(&self) -> String {
        let mut items = vec![self.main.clone()];
        let mut i = 0;
        while i < self.frames.len() {
            let entry = self.frames[i].entry;
            let mut j = i + 1;
            while j < self.frames.len() && self.frames[j].entry == entry {
                j += 1;
            }
            if j - i >= CHAIN_REPEAT {
                items.push(format!("{} ×{}", self.frame_name(i), group_thousands((j - i) as u64)));
            } else {
                items.extend((i..j).map(|k| self.frame_label(k)));
            }
            i = j;
        }
        if items.len() > CHAIN_NAMES {
            let n = items.len();
            items =
                vec![items[0].clone(), items[1].clone(), "…".to_string(), items[n - 2].clone(), items[n - 1].clone()];
        }
        items.join(" → ")
    }

    /// The footer (RB §7.6). `sp_adjust` = the line and immediate of the
    /// last instruction that moved `$sp` (the misaligned case).
    pub fn footer(&self, live: bool, sp_adjust: Option<(u32, i32)>) -> String {
        let sp = self.sp;
        let mut text = if self.misaligned {
            match sp_adjust {
                Some((line, k)) => {
                    let (verb, m) = if k < 0 { ("subtracted", -k) } else { ("added", k) };
                    let fixed = (m + 3) / 4 * 4;
                    format!("$sp = {sp:08x} · line {line} {verb} {m} instead of {fixed}")
                }
                None => format!("$sp = {sp:08x} · not a multiple of 4"),
            }
        } else {
            let used = SP_INIT.saturating_sub(sp);
            if used > DEEP_BYTES {
                let gap = sp.saturating_sub(self.heap_ptr);
                let room = if gap < NEAR_HEAP {
                    format!("({} left)", size_text(u64::from(gap)))
                } else {
                    "(still far away)".to_string()
                };
                format!(
                    "$sp = {sp:08x} · {} used · heap ends at {:08x} {room}",
                    size_text(u64::from(used)),
                    self.heap_ptr
                )
            } else {
                let fp = if self.fp == 0 {
                    "$fp = 0 (not used by this program)".to_string()
                } else {
                    format!("$fp = {:08x}", self.fp)
                };
                format!("$sp = {sp:08x} · {fp} · frames: {}", self.chain())
            }
        };
        if live {
            text.push_str(" · Pause (F6) to inspect");
        }
        text
    }

    /// The row listing `addr` (its fold row when folded).
    pub fn row_of(&self, addr: u32) -> Option<usize> {
        let mut best = None;
        for (i, r) in self.rows.iter().enumerate() {
            if r.addr <= addr {
                best = Some(i);
            } else {
                break;
            }
        }
        best.filter(|&i| {
            let r = &self.rows[i];
            match r.kind {
                RowKind::Fold(f) => addr < self.frames[f.first].sp_at_call,
                RowKind::Word { .. } => addr.wrapping_sub(r.addr) < 4,
            }
        })
    }

    /// The fold whose frames hold `addr`, when it is folded.
    pub fn folded_at(&self, addr: u32) -> Option<Fold> {
        let i = self.row_of(addr)?;
        match self.rows[i].kind {
            RowKind::Fold(f) if !f.expanded => Some(f),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;

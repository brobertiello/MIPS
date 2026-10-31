//! CP0 state notes (RB §5.3): which state CP0 is in, its banner, the chips
//! of the Status and Cause cards and the note under each card.
//!
//! Everything here is pure (no egui painting): [`classify`] reads the
//! machine and the run view and says which state holds — no exception yet,
//! stopped by an exception without a handler, a bad instruction fetch, the
//! handler running, an interrupt being handled, the handler stuck on the
//! same exception, an interrupt pending but masked, or a silent division by
//! zero — and [`notes`] turns that into the texts the CP0 tab shows. The
//! texts are the verbatim board texts of RB §5.3 with the values filled in.

use super::fault::{self, FaultContext};
use super::model;
use crate::panels::BadgeMark;
use crate::panels::code_view::story;
use crate::run_loop::group_thousands;
use crate::run_state::{ExceptionInfo, HandlerInfo, IrqSource, RunView, STUCK_REPEATS};
use crate::wb::Role;
use mips_core::cpu::{CpuState, cause, status};
use mips_core::isa::registers::{CP0_BADVADDR, CP0_CAUSE, CP0_EPC, CP0_STATUS, gpr_display};
use mips_core::isa::{Op, decode};
use mips_core::layout::{EXCEPTION_HANDLER, Segment, TEXT_BASE};
use mips_core::{ExceptionCause, Halt, Machine, RuntimeError, Status};

/// The cards of the CP0 tab, in board order: Status, Cause, EPC, BadVAddr.
#[cfg(test)]
pub const CARD_ORDER: [usize; 4] = [CP0_STATUS, CP0_CAUSE, CP0_EPC, CP0_BADVADDR];

/// Banner: stopped by an exception the program has no handler for.
pub const NO_HANDLER_BANNER: &str = "No exception handler (.ktext) in this program, so the exception stopped it. \
                                     CP0 still records why, as MARS does.";
/// Banner: the program's exception handler is running.
pub const HANDLER_BANNER: &str = "Your .ktext handler is running. EXL stays 1 until eret jumps back to EPC.";
/// Banner: a `div` divided by zero without an exception (D49).
pub const DIV_ZERO_BANNER: &str = "Nothing here changed: dividing by zero with the div instruction raises no \
                                   exception (as in MARS). Only HI and LO tell the story.";
/// Footer with an exception handler (RB §5.1).
pub const FOOTER_HANDLER: &str =
    "Exception handler at 0x80000180 (.ktext): exceptions jump there; eret returns to EPC.";
/// Footer without one.
pub const FOOTER_NO_HANDLER: &str =
    "No .ktext handler: an exception stops the program with an error message; interrupts are ignored.";

/// Status note: interrupts on, no exception.
pub const STATUS_DEFAULT: &str = "Interrupts enabled; not handling an exception.";
/// Status note: IE = 0.
pub const STATUS_IE_OFF: &str = "IE = 0: interrupts are off.";
/// Status note: EXL = 1 outside the handler.
pub const STATUS_EXL: &str = "EXL = 1: exception mode, so interrupts wait.";
/// Cause note before any exception.
pub const CAUSE_DEFAULT: &str = "Set when an exception happens — also after a crash, so you can see why.";
/// EPC note before any exception.
pub const EPC_DEFAULT: &str = "Address of the instruction that caused the last exception.";
/// BadVAddr note before any address error.
pub const BADVADDR_DEFAULT: &str = "The bad address of the last address error (read-only).";

/// Which situation CP0 describes (RB §5.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cp0State {
    /// Nothing special: no exception being handled or stopped on.
    Default,
    /// Halted by an exception the program has no handler for.
    Unhandled(ExceptionCause),
    /// Halted fetching an instruction from a bad PC (a bad jump).
    BadFetch(ExceptionCause),
    /// The `.ktext` handler runs for an exception.
    Handler(ExceptionCause),
    /// The `.ktext` handler runs for an interrupt.
    Interrupt,
    /// The same exception at the same EPC, again and again.
    Stuck { cause: ExceptionCause, repeats: u64 },
    /// An unmasked interrupt line is pending but IE = 0 or EXL = 1.
    Masked,
    /// A `div` divided by zero (no exception; HI and LO unchanged).
    SilentDiv,
}

impl Cp0State {
    /// The mark after the CP0 tab title (RB §2.2): ● error when stopped by
    /// an exception or stuck, ● info in a handler or interrupt, ◐ when an
    /// interrupt is pending but masked.
    pub fn badge_mark(self) -> Option<BadgeMark> {
        match self {
            Cp0State::Unhandled(_) | Cp0State::BadFetch(_) | Cp0State::Stuck { .. } => Some(BadgeMark::Error),
            Cp0State::Handler(_) | Cp0State::Interrupt => Some(BadgeMark::Info),
            Cp0State::Masked => Some(BadgeMark::Partial),
            Cp0State::Default | Cp0State::SilentDiv => None,
        }
    }
}

/// What the notes are made from.
#[derive(Clone, Copy)]
pub struct Inputs<'a> {
    pub machine: &'a Machine,
    /// The registers shown (a live snapshot while running at speed).
    pub cpu: &'a CpuState,
    /// The last exception taken and how often it repeated (`RunView::last_exception`).
    pub last_exception: Option<ExceptionInfo>,
    /// The run is rewound (`last_exception` is not rewound, R30).
    pub rewound: bool,
    /// Register names (`$sp`) or numbers (`$29`).
    pub names: bool,
}

impl<'a> Inputs<'a> {
    /// The machine as it is now, with the run view's exception record.
    pub fn of(machine: &'a Machine, run_view: &RunView, names: bool) -> Self {
        Self {
            machine,
            cpu: &machine.cpu,
            last_exception: run_view.last_exception,
            rewound: machine.stats.instructions < run_view.newest_step,
            names,
        }
    }
}

/// The tone of a chip: On (2 px accent), Off (1 px cell border), Alert (2 px error).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipTone {
    On,
    Off,
    Alert,
}

/// Which chip it is (what a click does).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipKey {
    Ie,
    Exl,
    Um,
    /// IM7..0: opens the eight toggles.
    Im,
    Bd,
    /// IP7..0: read-only (mirrors the interrupt lines).
    Ip,
    ExcCode,
    /// "was 0x…": the EPC the handler started with.
    EpcWas,
    /// "unchanged ✕": the stuck handler never moved EPC.
    EpcUnchanged,
}

/// One chip of a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub key: ChipKey,
    pub label: String,
    pub tone: ChipTone,
}

/// What one card shows besides its value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardNotes {
    /// The CP0 register number.
    pub reg: usize,
    /// 2 px `error` border, `bad_bg` fill, bold value.
    pub hot: bool,
    pub chips: Vec<Chip>,
    pub note: String,
}

/// The tinted strip above the cards.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Banner {
    pub role: Role,
    pub text: String,
}

/// Everything the CP0 tab says about the state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cp0Notes {
    pub state: Cp0State,
    pub banner: Option<Banner>,
    /// Status, Cause, EPC, BadVAddr.
    pub cards: [CardNotes; 4],
    /// The handler sentence, unless the banner already says it.
    pub footer: Option<&'static str>,
}

// ---- Classification.

fn exl(cpu: &CpuState) -> bool {
    cpu.cp0[CP0_STATUS] & status::EXL != 0
}

fn ie(cpu: &CpuState) -> bool {
    cpu.cp0[CP0_STATUS] & status::IE != 0
}

fn exc_code(cpu: &CpuState) -> u32 {
    (cpu.cp0[CP0_CAUSE] & cause::EXC_CODE_MASK) >> cause::EXC_CODE_SHIFT
}

/// Pending lines (Cause.IP) that Status.IM lets through.
fn unmasked_pending(cpu: &CpuState) -> u32 {
    cpu.cp0[CP0_CAUSE] & cpu.cp0[CP0_STATUS] & cause::IP_MASK
}

/// The runtime error the machine stopped with, if it has a cause.
fn stopped_error(machine: &Machine) -> Option<&RuntimeError> {
    match &machine.status {
        Status::Halted(Halt::Error(e)) if e.cause.is_some() => Some(e),
        _ => None,
    }
}

/// Which state CP0 is in (cheap: the tab badge asks every frame).
pub fn classify(i: &Inputs) -> Cp0State {
    let cpu = i.cpu;
    if let Some(e) = stopped_error(i.machine) {
        let cause = e.cause.unwrap_or(ExceptionCause::AddressLoad);
        return if fault::is_fetch_fault(e) { Cp0State::BadFetch(cause) } else { Cp0State::Unhandled(cause) };
    }
    if !i.rewound
        && let Some(e) = i.last_exception.filter(|e| e.handled && e.repeats >= STUCK_REPEATS)
    {
        return Cp0State::Stuck { cause: e.cause, repeats: e.repeats };
    }
    if exl(cpu) && Segment::of(cpu.pc) == Segment::KText {
        return match ExceptionCause::from_code(exc_code(cpu)) {
            Some(ExceptionCause::Interrupt) => Cp0State::Interrupt,
            Some(c) => Cp0State::Handler(c),
            None => Cp0State::Default,
        };
    }
    if unmasked_pending(cpu) != 0 && (!ie(cpu) || exl(cpu)) {
        return Cp0State::Masked;
    }
    if i.machine.last_div_by_zero().is_some() {
        return Cp0State::SilentDiv;
    }
    Cp0State::Default
}

// ---- Small texts.

/// `Arithmetic overflow` from `arithmetic overflow`.
fn capitalized(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// `line 1,210`.
fn line_text(line: u32) -> String {
    format!("line {}", group_thousands(u64::from(line)))
}

/// The source line and statement at `addr`, if it is in the program.
fn source_at(machine: &Machine, addr: u32) -> Option<(u32, String)> {
    let entry = machine.program.as_deref()?.text_at(addr)?;
    Some((entry.loc.line, entry.source.clone()))
}

/// `line 31 · sw $ra, 4($sp) — {tail}.`, or `0x… — {tail}.` outside the program.
fn epc_line(machine: &Machine, epc: u32, tail: &str) -> String {
    match source_at(machine, epc) {
        Some((line, source)) => format!("{} · {source} — {tail}.", line_text(line)),
        None => format!("0x{epc:08x} — {tail}."),
    }
}

/// The short name of interrupt line `n` in chip and banner texts.
pub fn line_short(n: u8) -> &'static str {
    match n {
        0 => "keyboard",
        1 => "display",
        _ => "hardware",
    }
}

/// The lowest interrupt line set in bits 15..8 of `v`.
fn lowest_line(v: u32) -> Option<u8> {
    (0..8u8).find(|n| v & (1 << (8 + n)) != 0)
}

/// What the program's handling of `cause` is called in "Not used by …".
fn cause_word(cause: ExceptionCause) -> String {
    match cause {
        ExceptionCause::Overflow => "overflow".into(),
        ExceptionCause::Trap => "traps".into(),
        ExceptionCause::Breakpoint => "break".into(),
        ExceptionCause::Interrupt => "interrupts".into(),
        ExceptionCause::Syscall => "syscalls".into(),
        ExceptionCause::ReservedInstruction => "reserved instructions".into(),
        c => c.description().into(),
    }
}

/// The capitalized cause in "{Word} — again.".
fn cause_title(cause: ExceptionCause) -> String {
    match cause {
        ExceptionCause::Overflow => "Overflow".into(),
        ExceptionCause::Trap => "Trap".into(),
        ExceptionCause::Breakpoint => "Break".into(),
        ExceptionCause::AddressLoad | ExceptionCause::AddressStore => "Address error".into(),
        c => capitalized(c.description()),
    }
}

/// What the instruction that keeps firing does ("the add that overflows").
fn cause_verb(cause: ExceptionCause) -> &'static str {
    match cause {
        ExceptionCause::Overflow => "overflows",
        ExceptionCause::Trap => "traps",
        ExceptionCause::Breakpoint => "breaks",
        _ => "faults",
    }
}

/// The BadVAddr note of a handled exception: an address error used it.
fn badvaddr_used_by(cause: ExceptionCause, dot: &str) -> String {
    match cause {
        ExceptionCause::AddressLoad => "The address the load tried to read.".into(),
        ExceptionCause::AddressStore => "The address the store tried to write.".into(),
        c => format!("Not used by {}{dot}", cause_word(c)),
    }
}

/// The last `mtc0 …, $12` in the execution trace: (line, statement).
fn last_status_write(machine: &Machine) -> Option<(u32, String)> {
    let rec = machine.trace.iter().rev().find(|r| {
        r.op == Some(Op::Mtc0) && decode(r.word).is_some_and(|i| i.rd() == CP0_STATUS) && r.exception.is_none()
    })?;
    source_at(machine, rec.pc)
}

// ---- Chips.

fn tone(on: bool) -> ChipTone {
    if on { ChipTone::On } else { ChipTone::Off }
}

fn chip(key: ChipKey, label: impl Into<String>, tone: ChipTone) -> Chip {
    Chip { key, label: label.into(), tone }
}

/// The IP chip's label: "IP0 (bit 8) = 1 · keyboard" for one pending line,
/// else "IP7..0 = {hex2}".
pub fn ip_label(cause_value: u32) -> String {
    let ip = (cause_value & cause::IP_MASK) >> 8;
    if ip.count_ones() == 1 {
        let n = ip.trailing_zeros() as u8;
        format!("IP{n} (bit {}) = 1 · {}", 8 + n, line_short(n))
    } else {
        format!("IP7..0 = {ip:02x}")
    }
}

/// The ExcCode chip's label: "ExcCode 5 · AdES".
pub fn exc_code_label(cause_value: u32) -> String {
    let code = (cause_value & cause::EXC_CODE_MASK) >> cause::EXC_CODE_SHIFT;
    format!("ExcCode {code} · {}", model::exc_code_text(code).0)
}

fn status_chips(cpu: &CpuState, state: Cp0State) -> Vec<Chip> {
    let v = cpu.cp0[CP0_STATUS];
    let bit = |m: u32| u32::from(v & m != 0);
    let ie_alert = state == Cp0State::Masked && !ie(cpu);
    let exl_alert = matches!(state, Cp0State::Unhandled(_) | Cp0State::BadFetch(_));
    let im = (v & status::IM_MASK) >> 8;
    vec![
        chip(ChipKey::Ie, format!("IE {}", bit(status::IE)), if ie_alert { ChipTone::Alert } else { tone(ie(cpu)) }),
        chip(
            ChipKey::Exl,
            format!("EXL {}", bit(status::EXL)),
            if exl_alert { ChipTone::Alert } else { tone(exl(cpu)) },
        ),
        chip(ChipKey::Um, format!("UM {}", bit(status::UM)), tone(v & status::UM != 0)),
        chip(ChipKey::Im, format!("IM7..0 = {im:02x}"), tone(im != 0)),
    ]
}

fn cause_chips(cpu: &CpuState, state: Cp0State) -> Vec<Chip> {
    let v = cpu.cp0[CP0_CAUSE];
    let alert = matches!(state, Cp0State::Unhandled(_) | Cp0State::BadFetch(_) | Cp0State::Stuck { .. });
    let exc = if alert { ChipTone::Alert } else { tone(exl(cpu)) };
    vec![
        chip(ChipKey::Bd, format!("BD {}", u32::from(v & cause::BD != 0)), tone(v & cause::BD != 0)),
        chip(ChipKey::Ip, ip_label(v), tone(v & cause::IP_MASK != 0)),
        chip(ChipKey::ExcCode, exc_code_label(v), exc),
    ]
}

// ---- Notes.

/// The four cards' notes and the banner of the current state.
pub fn notes(i: &Inputs) -> Cp0Notes {
    let state = classify(i);
    let cpu = i.cpu;
    let mut out = Cp0Notes {
        state,
        banner: None,
        cards: [
            card(CP0_STATUS, status_chips(cpu, state), default_status(cpu)),
            card(CP0_CAUSE, cause_chips(cpu, state), CAUSE_DEFAULT.into()),
            card(CP0_EPC, Vec::new(), default_epc(i)),
            card(CP0_BADVADDR, Vec::new(), BADVADDR_DEFAULT.into()),
        ],
        footer: None,
    };
    match state {
        Cp0State::Default => {}
        Cp0State::Unhandled(c) => unhandled(i, c, &mut out),
        Cp0State::BadFetch(c) => bad_fetch(i, c, &mut out),
        Cp0State::Handler(c) => handler(i, c, &mut out),
        Cp0State::Interrupt => interrupt(i, &mut out),
        Cp0State::Stuck { cause, repeats } => stuck(i, cause, repeats, &mut out),
        Cp0State::Masked => masked(i, &mut out),
        Cp0State::SilentDiv => out.banner = Some(Banner { role: Role::Warn, text: DIV_ZERO_BANNER.into() }),
    }
    // The handler sentence, unless the banner already talks about the handler
    // or the stop (a bad fetch only stops a program without a handler; board
    // WbRunBadJump has no footer).
    let said = matches!(
        state,
        Cp0State::Unhandled(_)
            | Cp0State::BadFetch(_)
            | Cp0State::Handler(_)
            | Cp0State::Interrupt
            | Cp0State::Stuck { .. }
    );
    if !said {
        let present = i.machine.exception_handler_present();
        out.footer = Some(if present { FOOTER_HANDLER } else { FOOTER_NO_HANDLER });
    }
    out
}

fn card(reg: usize, chips: Vec<Chip>, note: String) -> CardNotes {
    CardNotes { reg, hot: false, chips, note }
}

fn default_status(cpu: &CpuState) -> String {
    if exl(cpu) {
        STATUS_EXL.into()
    } else if ie(cpu) {
        STATUS_DEFAULT.into()
    } else {
        STATUS_IE_OFF.into()
    }
}

/// EPC before any exception, or "From the previous exception (syscall at line 1,301)."
fn default_epc(i: &Inputs) -> String {
    let epc = i.cpu.cp0[CP0_EPC];
    if epc == 0 {
        return EPC_DEFAULT.into();
    }
    match source_at(i.machine, epc) {
        Some((line, _)) => {
            format!("From the previous exception ({} at {}).", story::mnemonic(i.machine, epc), line_text(line))
        }
        None => format!("From the previous exception (0x{epc:08x})."),
    }
}

fn error_banner(text: impl Into<String>) -> Option<Banner> {
    Some(Banner { role: Role::Error, text: text.into() })
}

/// Stopped by an exception without a handler: the cause table of RB §5.3.
fn unhandled(i: &Inputs, c: ExceptionCause, out: &mut Cp0Notes) {
    let m = i.machine;
    out.banner = error_banner(NO_HANDLER_BANNER);
    let [status_card, cause_card, epc_card, bad_card] = &mut out.cards;
    status_card.hot = true;
    status_card.note = "EXL = 1: set as if entering a handler, then the program stopped.".into();
    cause_card.hot = true;
    epc_card.hot = true;
    let Some(e) = stopped_error(m) else { return };
    let f = FaultContext::from_machine(m);
    let epc = i.cpu.cp0[CP0_EPC];
    let faulted = |tail: &str| epc_line(m, epc, tail);
    let unchanged = |what: &str| format!("Not used by {what} (unchanged).");
    match c {
        ExceptionCause::AddressLoad | ExceptionCause::AddressStore => {
            bad_card.hot = true;
            let (kind, verb) = if c == ExceptionCause::AddressStore { ("store", "write") } else { ("load", "read") };
            let bad = e.bad_addr.unwrap_or(i.cpu.cp0[CP0_BADVADDR]);
            let width = f.as_ref().and_then(|f| f.width).unwrap_or(4);
            if width > 1 && !bad.is_multiple_of(u32::from(width)) {
                cause_card.note = format!("Address error on {kind} — the address wasn’t a multiple of {width}.");
                epc_card.note = faulted("the instruction that faulted");
                bad_card.note = match f.as_ref().and_then(|f| f.base_offset) {
                    Some((base, off)) => {
                        let name = gpr_display(usize::from(base), i.names);
                        let value = i.cpu.reg(usize::from(base));
                        let (sign, abs) = if off < 0 { ('-', -i64::from(off)) } else { ('+', i64::from(off)) };
                        format!(
                            "{name} {sign} {abs} = 0x{value:08x} {sign} {abs} → ends in …{:x}, not a multiple of {width}.",
                            bad & 0xf
                        )
                    }
                    None => format!("0x{bad:08x} ends in …{:x}, not a multiple of {width}.", bad & 0xf),
                };
            } else if c == ExceptionCause::AddressStore && bad >= TEXT_BASE && Segment::of(bad).is_code() {
                cause_card.note = "Address error on store: .text is read-only while Self-modifying code is off.".into();
                epc_card.note = faulted("nothing was written");
                bad_card.note = text_target(m, bad);
            } else {
                cause_card.note =
                    format!("Address error on {kind} — 0x{bad:08x} is not memory the program can {verb}.");
                epc_card.note = faulted("the instruction that faulted");
                bad_card.note = format!("The address the {kind} tried to {verb}.");
            }
        }
        ExceptionCause::Overflow => {
            cause_card.note = match story::overflow_parts(m, e.pc) {
                Some(o) => format!("Arithmetic overflow: {} {} {} = {} needs 33 bits.", o.a, o.op, o.b, o.result),
                None => "Arithmetic overflow.".into(),
            };
            epc_card.note = faulted("the instruction that overflowed");
            bad_card.note = unchanged("overflow");
        }
        ExceptionCause::Trap => {
            let mn = story::mnemonic(m, e.pc);
            cause_card.note = match story::trap_parts(m, e.pc) {
                Some((a, op, b)) => format!("Trap: the condition of {mn} was true ({a} {op} {b})."),
                None => format!("Trap: the condition of {mn} was true."),
            };
            epc_card.note = faulted("the trap that fired");
            bad_card.note = unchanged("traps");
        }
        ExceptionCause::Breakpoint if f.as_ref().is_some_and(|f| f.div_pseudo) => {
            let entry = m.program.as_deref().and_then(|p| p.text_at(e.pc));
            let mn = entry.map_or_else(|| "div".to_string(), |t| story::mnemonic(m, t.addr));
            cause_card.note =
                format!("Bp, not a divide error: the {mn} pseudo-instruction checks the divisor and runs break.");
            epc_card.note = match entry {
                Some(t) => format!(
                    "{} · the break inside {} ({} of its {} words).",
                    line_text(t.loc.line),
                    t.source,
                    story::ordinal(u64::from(t.expansion_index) + 1),
                    t.expansion_len
                ),
                None => faulted("the break that fired"),
            };
            bad_card.note = unchanged("break");
        }
        ExceptionCause::Breakpoint => {
            let code = (m.mem.peek_u32(e.pc) >> 6) & 0xF_FFFF;
            cause_card.note = format!("Breakpoint exception from a break instruction (code {code}).");
            let label = m.program.as_deref().and_then(|p| story::nearest_label(p, e.pc));
            epc_card.note = match (source_at(m, epc), label) {
                (Some((line, _)), Some(label)) => format!("{} · break {code} — at {label}.", line_text(line)),
                (Some((line, _)), None) => format!("{} · break {code}.", line_text(line)),
                (None, _) => faulted("the break that fired"),
            };
            bad_card.note = unchanged("break");
        }
        c => {
            let desc = capitalized(c.description());
            cause_card.note = if c == ExceptionCause::Syscall && !e.message.is_empty() {
                format!("{desc}: {}.", e.message.trim_end_matches('.'))
            } else {
                format!("{desc}.")
            };
            epc_card.note = faulted("the instruction that faulted");
            bad_card.note = unchanged(c.mnemonic());
        }
    }
}

/// BadVAddr of a store into `.text`: "fact’s first instruction — …" or "inside fact+8 — …".
fn text_target(machine: &Machine, addr: u32) -> String {
    const TAIL: &str = "the address the store tried to write.";
    let Some(program) = machine.program.as_deref() else { return format!("0x{addr:08x} — {TAIL}") };
    if let Some(label) = program.label_at(addr) {
        return format!("{label}’s first instruction — {TAIL}");
    }
    let before = program.symbols.partition_point(|s| s.addr <= addr);
    match program.symbols[..before].last().filter(|s| Segment::of(s.addr) == Segment::of(addr)) {
        Some(s) => format!("inside {}+{} — {TAIL}", s.name, addr - s.addr),
        None => format!("0x{addr:08x} in .text — {TAIL}"),
    }
}

/// Stopped fetching from a bad PC (board WbRunBadJump).
fn bad_fetch(i: &Inputs, c: ExceptionCause, out: &mut Cp0Notes) {
    let pc = stopped_error(i.machine).map_or(i.cpu.pc, |e| e.pc);
    let why = if pc < TEXT_BASE {
        "that address is below .text"
    } else if !pc.is_multiple_of(4) {
        "that address is not a multiple of 4"
    } else {
        "there is no instruction there"
    };
    out.banner = error_banner(format!("Fetching an instruction from 0x{pc:08x} raised {} — {why}.", c.mnemonic()));
    for card in &mut out.cards {
        card.hot = true;
    }
    let [status_card, cause_card, epc_card, bad_card] = &mut out.cards;
    status_card.note = "EXL = 1: stopped in exception mode.".into();
    cause_card.note = match c {
        ExceptionCause::AddressLoad => "Address error on load — instruction fetches count as loads.".into(),
        c => format!("{}.", capitalized(c.description())),
    };
    epc_card.note = "The bad PC itself — there is nothing to return to.".into();
    bad_card.note = "The address the fetch tried to read.".into();
}

/// The EPC the handler started with (the call stack's exception frame keeps
/// it), else EPC now.
fn handler_origin(i: &Inputs, cause: ExceptionCause) -> u32 {
    let info = HandlerInfo { cause, epc: i.cpu.cp0[CP0_EPC], interrupt: None };
    story::handler_origin(i.machine, &info)
}

/// The handler runs for an exception.
fn handler(i: &Inputs, c: ExceptionCause, out: &mut Cp0Notes) {
    let m = i.machine;
    out.banner = Some(Banner { role: Role::Info, text: HANDLER_BANNER.into() });
    let origin = handler_origin(i, c);
    let epc = i.cpu.cp0[CP0_EPC];
    let mn = story::mnemonic(m, origin);
    let [status_card, cause_card, epc_card, bad_card] = &mut out.cards;
    status_card.note = "EXL = 1 while handling — interrupts wait.".into();
    let desc = capitalized(c.description());
    cause_card.note = match source_at(m, origin) {
        Some((line, _)) => format!("{desc} from {mn} on {}.", line_text(line)),
        None => format!("{desc} from {mn}."),
    };
    if epc != origin {
        epc_card.chips.push(chip(ChipKey::EpcWas, format!("was 0x{origin:08x}"), ChipTone::On));
    }
    epc_card.note = if epc == origin.wrapping_add(4) {
        format!("Your handler added 4, so eret resumes after the {mn}.")
    } else {
        match source_at(m, epc) {
            Some((line, source)) => format!("eret will return to {} · {source}.", line_text(line)),
            None => format!("eret will return to 0x{epc:08x}."),
        }
    };
    bad_card.note = badvaddr_used_by(c, ".");
}

/// The interrupt line being handled: the pending IP line, else the device.
fn interrupt_line(i: &Inputs) -> Option<u8> {
    lowest_line(i.cpu.cp0[CP0_CAUSE]).or_else(|| match crate::run_state::irq_source(i.machine)? {
        IrqSource::Keyboard { .. } => Some(0),
        IrqSource::Display => Some(1),
    })
}

/// "Keyboard interrupt (IP0, Cause bit 8)".
fn line_phrase(n: u8) -> String {
    format!("{} interrupt (IP{n}, Cause bit {})", capitalized(line_short(n)), 8 + n)
}

/// "Keyboard interrupt is pending (IP0, Cause bit 8)".
fn pending_phrase(n: u8) -> String {
    format!("{} interrupt is pending (IP{n}, Cause bit {})", capitalized(line_short(n)), 8 + n)
}

/// The handler runs for an interrupt.
fn interrupt(i: &Inputs, out: &mut Cp0Notes) {
    let m = i.machine;
    let line = interrupt_line(i);
    let keyboard = line == Some(0);
    let to = format!("jumped to 0x{EXCEPTION_HANDLER:08x} between two instructions");
    let text = match line {
        Some(0) => format!("A key arrived: keyboard interrupt (IP0, Cause bit 8) → {to}."),
        Some(n) => format!("{} → {to}.", line_phrase(n)),
        None => format!("An interrupt (ExcCode 0) → {to}."),
    };
    out.banner = Some(Banner { role: Role::Info, text });
    let epc = i.cpu.cp0[CP0_EPC];
    let [status_card, cause_card, epc_card, bad_card] = &mut out.cards;
    status_card.note = if keyboard {
        "EXL = 1, so a second key waits until eret.".into()
    } else {
        "EXL = 1, so a second interrupt waits until eret.".into()
    };
    cause_card.note = if keyboard {
        "ExcCode 0 means interrupt, not an error. Reading 0xffff0004 clears it.".into()
    } else {
        "ExcCode 0 means interrupt, not an error.".into()
    };
    let tail = "the instruction that runs next. Interrupts don’t need +4.";
    epc_card.note = match source_at(m, epc) {
        Some((n, _)) => format!("{} — {tail}", line_text(n)),
        None => format!("0x{epc:08x} — {tail}"),
    };
    bad_card.note = "Not used by interrupts.".into();
}

/// The handler keeps returning to the instruction that fires again.
fn stuck(i: &Inputs, c: ExceptionCause, repeats: u64, out: &mut Cp0Notes) {
    let m = i.machine;
    let at = i.last_exception.map_or(i.cpu.cp0[CP0_EPC], |e| e.pc);
    let mn = story::mnemonic(m, at);
    let r = group_thousands(repeats);
    out.banner = error_banner(format!(
        "Same exception {r} times: eret returns to the {mn} that {}, so it fires again.",
        cause_verb(c)
    ));
    let [status_card, cause_card, epc_card, bad_card] = &mut out.cards;
    status_card.note = format!("In the handler again (pass {r}).");
    cause_card.hot = true;
    cause_card.note = format!("{} — again.", cause_title(c));
    epc_card.hot = true;
    epc_card.chips.push(chip(ChipKey::EpcUnchanged, "unchanged ✕", ChipTone::Alert));
    let place = source_at(m, at).map_or_else(|| format!("0x{at:08x}"), |(line, _)| line_text(line));
    epc_card.note = format!("Still the {mn} on {place}. Add 4 to EPC before eret to skip it.");
    bad_card.note = badvaddr_used_by(c, ".");
}

/// An unmasked interrupt waits for IE = 1 or EXL = 0 (board EdgeRunBottomCp0).
fn masked(i: &Inputs, out: &mut Cp0Notes) {
    let cpu = i.cpu;
    let line = lowest_line(unmasked_pending(cpu)).unwrap_or(0);
    let ie_off = !ie(cpu);
    let text = if ie_off {
        format!("{} but your code turned interrupts off (IE = 0), so it will wait.", pending_phrase(line))
    } else {
        format!("{} but EXL = 1, so it waits until eret.", pending_phrase(line))
    };
    out.banner = Some(Banner { role: Role::Hi, text });
    let [status_card, cause_card, _, bad_card] = &mut out.cards;
    status_card.note = if ie_off {
        match last_status_write(i.machine) {
            Some((n, source)) => format!("IE = 0 — set by “{source}” on {}.", line_text(n)),
            None => STATUS_IE_OFF.into(),
        }
    } else {
        "EXL = 1: an exception is being handled, so interrupts wait.".into()
    };
    cause_card.note = if ie_off {
        "An interrupt is waiting; it is taken as soon as IE = 1.".into()
    } else {
        "An interrupt is waiting; it is taken once eret clears EXL.".into()
    };
    if cpu.cp0[CP0_BADVADDR] == 0 {
        bad_card.note = "No address error yet.".into();
    }
}

#[cfg(test)]
pub mod tests;

//! The CP0 notes of every state (RB §5.3), and the machines the CP0 tab
//! tests draw.

use super::*;
use crate::run_state::RunView;
use mips_core::layout::{EXCEPTION_HANDLER, TEXT_BASE};
use mips_core::{AsmOptions, MachineConfig};
use std::sync::Arc;

/// Assemble `src` and load it (step 0).
pub fn machine_of(src: &str) -> Machine {
    let program = mips_core::assemble(src, &AsmOptions::default()).expect("assembles");
    let mut machine = Machine::new(MachineConfig::default());
    machine.load(Arc::new(program));
    machine
}

/// Assemble, load and run `src` until it stops.
pub fn ran(src: &str) -> Machine {
    let mut machine = machine_of(src);
    machine.run(10_000);
    machine
}

/// Board WbRunException: `sw $ra, 4($sp)` with `$sp` = 0x7fffeff6.
pub const MISALIGNED: &str = "main: addi $sp, $sp, -6\n sw $ra, 4($sp)\n";
/// Board WbRunTextStore: a store into `fact`.
pub const TEXT_STORE: &str = "main: la $t0, fact\n li $t1, 0x24020001\n sw $t1, 0($t0)\nfact: li $v0, 1\n jr $ra\n";
/// Board WbRunBadJump: `jr $ra` with `$ra` = 0.
pub const BAD_JUMP: &str = "main: li $v0, 4\n li $ra, 0\n jr $ra\n";
/// Board WbRunOverflow.
pub const OVERFLOW: &str = "main: li $s2, 0x7233f000\n li $v0, 0x1c8cfc00\n add $s2, $s2, $v0\n";
/// Board WbRunTrap.
pub const TRAP: &str = "main: li $s0, 13\n slti $t1, $s0, 13\n teq $t1, $zero\n";
/// Board WbRunBreak.
pub const BREAK: &str = "main: li $s0, 13\ntoo_big: break 1\n";
/// Board WbRunDivZero: the `div` pseudo-instruction's zero check.
pub const DIV_ZERO: &str = "main: li $s0, 0\n li $v0, 1\n div $s1, $v0, $s0\n";
/// An overflow whose handler adds 4 to EPC (board WbRunHandler).
pub const HANDLER: &str = "main: li $s2, 0x7fffffff\n add $s2, $s2, $s2\n li $v0, 10\n syscall\n\
                           .ktext 0x80000180\n mfc0 $k0, $14\n addiu $k0, $k0, 4\n mtc0 $k0, $14\n eret\n";
/// The handler forgot the + 4 (board WbRunStuck).
pub const STUCK: &str = "main: li $s2, 0x7fffffff\n add $s2, $s2, $s2\n li $v0, 10\n syscall\n\
                         .ktext 0x80000180\n mfc0 $k0, $14\n mtc0 $k0, $14\n eret\n";
/// Interrupts off by `mtc0` (board EdgeRunBottomCp0).
pub const MASKED: &str = "main: li $t0, 0xff10\n mtc0 $t0, $12\n nop\n nop\n";

/// The `add` of [`HANDLER`] and [`STUCK`] (`li 0x7fffffff` takes two words).
pub const ADD_PC: u32 = TEXT_BASE + 8;

/// [`HANDLER`] stepped into its handler, then `inside` more steps.
pub fn in_handler(inside: usize) -> Machine {
    let mut m = machine_of(HANDLER);
    while Segment::of(m.cpu.pc) != Segment::KText {
        m.step();
    }
    for _ in 0..inside {
        m.step();
    }
    m
}

/// [`STUCK`] in its handler with the overflow repeated `repeats` times.
pub fn stuck(repeats: u64) -> (Machine, RunView) {
    let mut m = machine_of(STUCK);
    while Segment::of(m.cpu.pc) != Segment::KText {
        m.step();
    }
    let last = ExceptionInfo { cause: ExceptionCause::Overflow, pc: ADD_PC, repeats, handled: true };
    (m, RunView { last_exception: Some(last), ..RunView::default() })
}

/// A keyboard interrupt being handled (IP0 pending, EXL = 1, PC at the handler).
pub fn interrupt() -> Machine {
    let mut m = machine_of(HANDLER);
    m.cpu.set_pc(EXCEPTION_HANDLER);
    m.cpu.cp0[CP0_STATUS] |= status::EXL;
    m.cpu.cp0[CP0_CAUSE] = cause::IP_KEYBOARD;
    m.cpu.cp0[CP0_EPC] = ADD_PC;
    m
}

/// [`MASKED`] after its `mtc0`, with the keyboard line raised.
pub fn masked() -> Machine {
    let mut m = machine_of(MASKED);
    for _ in 0..2 {
        m.step();
    }
    m.cpu.cp0[CP0_CAUSE] |= cause::IP_KEYBOARD;
    m
}

/// `div $t1, $s0` divided by zero (no exception).
pub fn silent_div() -> Machine {
    let mut m = machine_of("main: li $s0, 0\n div $t1, $s0\n nop\n");
    for _ in 0..2 {
        m.step();
    }
    m
}

fn notes_of(m: &Machine) -> Cp0Notes {
    notes(&Inputs::of(m, &RunView::default(), true))
}

fn labels(card: &CardNotes) -> Vec<(&str, ChipTone)> {
    card.chips.iter().map(|c| (c.label.as_str(), c.tone)).collect()
}

fn texts(n: &Cp0Notes) -> [&str; 4] {
    [&n.cards[0].note, &n.cards[1].note, &n.cards[2].note, &n.cards[3].note].map(String::as_str)
}

fn hot(n: &Cp0Notes) -> [bool; 4] {
    [n.cards[0].hot, n.cards[1].hot, n.cards[2].hot, n.cards[3].hot]
}

use ChipTone::{Alert, Off, On};

#[test]
fn the_default_state_has_no_banner_and_the_board_texts() {
    let m = machine_of("main: nop\n");
    let n = notes_of(&m);
    assert_eq!((n.state, n.banner.clone()), (Cp0State::Default, None));
    assert_eq!(n.cards.clone().map(|c| c.reg), CARD_ORDER);
    assert_eq!(texts(&n), [STATUS_DEFAULT, CAUSE_DEFAULT, EPC_DEFAULT, BADVADDR_DEFAULT]);
    assert_eq!(hot(&n), [false; 4]);
    assert_eq!(labels(&n.cards[0]), [("IE 1", On), ("EXL 0", Off), ("UM 1", On), ("IM7..0 = ff", On)]);
    assert_eq!(labels(&n.cards[1]), [("BD 0", Off), ("IP7..0 = 00", Off), ("ExcCode 0 · Int", Off)]);
    assert!(n.cards[2].chips.is_empty() && n.cards[3].chips.is_empty());
    assert_eq!(n.footer, Some(FOOTER_NO_HANDLER));
    assert_eq!(n.state.badge_mark(), None);
    // IE = 0, and a handler in the program.
    let mut m = machine_of(HANDLER);
    m.cpu.cp0[CP0_STATUS] &= !status::IE;
    let n = notes_of(&m);
    assert_eq!((n.cards[0].note.as_str(), n.footer), (STATUS_IE_OFF, Some(FOOTER_HANDLER)));
    // EPC left by an earlier exception.
    let mut m = machine_of("main: li $v0, 1\n li $a0, 2\n syscall\n");
    m.cpu.cp0[CP0_EPC] = TEXT_BASE + 8;
    assert_eq!(notes_of(&m).cards[2].note, "From the previous exception (syscall at line 3).");
}

#[test]
fn a_misaligned_store_without_a_handler() {
    let m = ran(MISALIGNED);
    let n = notes_of(&m);
    assert_eq!(n.state, Cp0State::Unhandled(ExceptionCause::AddressStore));
    assert_eq!(n.banner, Some(Banner { role: Role::Error, text: NO_HANDLER_BANNER.into() }));
    assert_eq!(
        texts(&n),
        [
            "EXL = 1: set as if entering a handler, then the program stopped.",
            "Address error on store — the address wasn’t a multiple of 4.",
            "line 2 · sw $ra, 4($sp) — the instruction that faulted.",
            "$sp + 4 = 0x7fffeff6 + 4 → ends in …a, not a multiple of 4.",
        ]
    );
    assert_eq!(hot(&n), [true; 4]);
    assert_eq!(labels(&n.cards[0]), [("IE 1", On), ("EXL 1", Alert), ("UM 1", On), ("IM7..0 = ff", On)]);
    assert_eq!(labels(&n.cards[1]), [("BD 0", Off), ("IP7..0 = 00", Off), ("ExcCode 5 · AdES", Alert)]);
    assert_eq!((n.footer, n.state.badge_mark()), (None, Some(BadgeMark::Error)));
    // Register numbers instead of names; a halfword load below its base.
    let n = notes(&Inputs::of(&m, &RunView::default(), false));
    assert_eq!(n.cards[3].note, "$29 + 4 = 0x7fffeff6 + 4 → ends in …a, not a multiple of 4.");
    let n = notes_of(&ran("main: li $t0, 0x10010001\n lh $t1, -2($t0)\n"));
    assert_eq!(n.cards[1].note, "Address error on load — the address wasn’t a multiple of 2.");
    assert_eq!(n.cards[3].note, "$t0 - 2 = 0x10010001 - 2 → ends in …f, not a multiple of 2.");
}

#[test]
fn a_store_into_text() {
    let n = notes_of(&ran(TEXT_STORE));
    assert_eq!(n.state, Cp0State::Unhandled(ExceptionCause::AddressStore));
    assert_eq!(
        texts(&n)[1..],
        [
            "Address error on store: .text is read-only while Self-modifying code is off.",
            "line 3 · sw $t1, 0($t0) — nothing was written.",
            "fact’s first instruction — the address the store tried to write.",
        ]
    );
    assert_eq!(hot(&n), [true; 4]);
    let n = notes_of(&ran("main: la $t0, fact\n sw $zero, 4($t0)\nfact: li $v0, 1\n li $v0, 2\n"));
    assert_eq!(n.cards[3].note, "inside fact+4 — the address the store tried to write.");
}

#[test]
fn a_bad_jump_is_a_fetch_error() {
    let m = ran(BAD_JUMP);
    let n = notes_of(&m);
    assert_eq!(n.state, Cp0State::BadFetch(ExceptionCause::AddressLoad));
    let banner = "Fetching an instruction from 0x00000000 raised AdEL — that address is below .text.";
    assert_eq!(n.banner, Some(Banner { role: Role::Error, text: banner.into() }));
    assert_eq!(
        texts(&n),
        [
            "EXL = 1: stopped in exception mode.",
            "Address error on load — instruction fetches count as loads.",
            "The bad PC itself — there is nothing to return to.",
            "The address the fetch tried to read.",
        ]
    );
    assert_eq!(hot(&n), [true; 4]);
    assert_eq!(n.cards[0].chips[1].tone, Alert);
    assert_eq!((n.footer, n.state.badge_mark()), (None, Some(BadgeMark::Error)), "no footer, as on the board");
}

#[test]
fn overflow_trap_and_breaks() {
    let n = notes_of(&ran(OVERFLOW));
    assert_eq!(n.state, Cp0State::Unhandled(ExceptionCause::Overflow));
    assert_eq!(
        texts(&n)[1..],
        [
            "Arithmetic overflow: 1916006400 + 479001600 = 2395008000 needs 33 bits.",
            "line 3 · add $s2, $s2, $v0 — the instruction that overflowed.",
            "Not used by overflow (unchanged).",
        ]
    );
    assert_eq!(hot(&n), [true, true, true, false], "BadVAddr is hot only for address errors");
    assert_eq!(n.cards[1].chips[2], Chip { key: ChipKey::ExcCode, label: "ExcCode 12 · Ov".into(), tone: Alert });

    let n = notes_of(&ran(TRAP));
    assert_eq!(
        texts(&n)[1..],
        [
            "Trap: the condition of teq was true (0 == 0).",
            "line 3 · teq $t1, $zero — the trap that fired.",
            "Not used by traps (unchanged).",
        ]
    );

    let n = notes_of(&ran(BREAK));
    assert_eq!(
        texts(&n)[1..],
        [
            "Breakpoint exception from a break instruction (code 1).",
            "line 2 · break 1 — at too_big.",
            "Not used by break (unchanged).",
        ]
    );

    let m = ran(DIV_ZERO);
    let n = notes_of(&m);
    assert_eq!(n.state, Cp0State::Unhandled(ExceptionCause::Breakpoint));
    let entry = m.program.as_deref().unwrap().text_at(m.cpu.cp0[CP0_EPC]).unwrap().clone();
    let epc = format!(
        "line 3 · the break inside div $s1, $v0, $s0 ({} of its {} words).",
        story::ordinal(u64::from(entry.expansion_index) + 1),
        entry.expansion_len
    );
    assert_eq!(
        texts(&n)[1..],
        [
            "Bp, not a divide error: the div pseudo-instruction checks the divisor and runs break.",
            epc.as_str(),
            "Not used by break (unchanged).",
        ]
    );
}

#[test]
fn other_causes_use_the_exc_code_description() {
    // A syscall the simulator does not know.
    let n = notes_of(&ran("main: li $v0, 999\n syscall\n"));
    assert_eq!(n.state, Cp0State::Unhandled(ExceptionCause::Syscall));
    assert!(n.cards[1].note.starts_with("Syscall"), "{}", n.cards[1].note);
    assert_eq!(n.cards[2].note, "line 2 · syscall — the instruction that faulted.");
    assert_eq!(n.cards[3].note, "Not used by Sys (unchanged).");
}

#[test]
fn the_handler_running() {
    // Just entered: EPC is still the add.
    let m = in_handler(0);
    let n = notes_of(&m);
    assert_eq!(n.state, Cp0State::Handler(ExceptionCause::Overflow));
    assert_eq!(n.banner, Some(Banner { role: Role::Info, text: HANDLER_BANNER.into() }));
    assert_eq!(
        texts(&n),
        [
            "EXL = 1 while handling — interrupts wait.",
            "Arithmetic overflow from add on line 2.",
            "eret will return to line 2 · add $s2, $s2, $s2.",
            "Not used by overflow.",
        ]
    );
    assert_eq!(labels(&n.cards[0]), [("IE 1", On), ("EXL 1", On), ("UM 1", On), ("IM7..0 = ff", On)]);
    assert_eq!(n.cards[1].chips[2].tone, On);
    assert!(n.cards[2].chips.is_empty());
    assert_eq!(hot(&n), [false; 4]);
    assert_eq!((n.footer, n.state.badge_mark()), (None, Some(BadgeMark::Info)));
    // mfc0, addiu, mtc0: EPC moved past the add.
    let n = notes_of(&in_handler(3));
    assert_eq!(n.cards[2].chips, [Chip { key: ChipKey::EpcWas, label: "was 0x00400008".into(), tone: On }]);
    assert_eq!(n.cards[2].note, "Your handler added 4, so eret resumes after the add.");
}

#[test]
fn an_interrupt_being_handled() {
    let n = notes_of(&interrupt());
    assert_eq!(n.state, Cp0State::Interrupt);
    let banner =
        "A key arrived: keyboard interrupt (IP0, Cause bit 8) → jumped to 0x80000180 between two instructions.";
    assert_eq!(n.banner, Some(Banner { role: Role::Info, text: banner.into() }));
    assert_eq!(
        texts(&n),
        [
            "EXL = 1, so a second key waits until eret.",
            "ExcCode 0 means interrupt, not an error. Reading 0xffff0004 clears it.",
            "line 2 — the instruction that runs next. Interrupts don’t need +4.",
            "Not used by interrupts.",
        ]
    );
    assert_eq!(labels(&n.cards[1]), [("BD 0", Off), ("IP0 (bit 8) = 1 · keyboard", On), ("ExcCode 0 · Int", On)]);
    assert_eq!(n.state.badge_mark(), Some(BadgeMark::Info));
    // The display line.
    let mut m = interrupt();
    m.cpu.cp0[CP0_CAUSE] = cause::IP_DISPLAY;
    let n = notes_of(&m);
    let banner = "Display interrupt (IP1, Cause bit 9) → jumped to 0x80000180 between two instructions.";
    assert_eq!(n.banner.map(|b| b.text), Some(banner.into()));
    assert_eq!(n.cards[1].chips[1].label, "IP1 (bit 9) = 1 · display");
}

#[test]
fn a_handler_stuck_on_the_same_exception() {
    let (m, view) = stuck(1_000);
    let n = notes(&Inputs::of(&m, &view, true));
    assert_eq!(n.state, Cp0State::Stuck { cause: ExceptionCause::Overflow, repeats: 1_000 });
    let banner = "Same exception 1,000 times: eret returns to the add that overflows, so it fires again.";
    assert_eq!(n.banner, Some(Banner { role: Role::Error, text: banner.into() }));
    assert_eq!(
        texts(&n),
        [
            "In the handler again (pass 1,000).",
            "Overflow — again.",
            "Still the add on line 2. Add 4 to EPC before eret to skip it.",
            "Not used by overflow.",
        ]
    );
    assert_eq!(hot(&n), [false, true, true, false]);
    assert_eq!(n.cards[1].chips[2].tone, Alert);
    assert_eq!(n.cards[2].chips, [Chip { key: ChipKey::EpcUnchanged, label: "unchanged ✕".into(), tone: Alert }]);
    assert_eq!(n.state.badge_mark(), Some(BadgeMark::Error));
    // Below the threshold it is just the handler; rewound, the count is not trusted (R30).
    let (m, view) = stuck(STUCK_REPEATS - 1);
    assert_eq!(classify(&Inputs::of(&m, &view, true)), Cp0State::Handler(ExceptionCause::Overflow));
    let (m, mut view) = stuck(STUCK_REPEATS);
    assert!(matches!(classify(&Inputs::of(&m, &view, true)), Cp0State::Stuck { .. }));
    view.newest_step = m.stats.instructions + 5;
    assert_eq!(classify(&Inputs::of(&m, &view, true)), Cp0State::Handler(ExceptionCause::Overflow));
}

#[test]
fn an_interrupt_pending_but_masked() {
    let m = masked();
    let n = notes_of(&m);
    assert_eq!(n.state, Cp0State::Masked);
    let banner = "Keyboard interrupt is pending (IP0, Cause bit 8) but your code turned interrupts off (IE = 0), so it \
                  will wait.";
    assert_eq!(n.banner, Some(Banner { role: Role::Hi, text: banner.into() }));
    assert_eq!(
        texts(&n),
        [
            "IE = 0 — set by “mtc0 $t0, $12” on line 2.",
            "An interrupt is waiting; it is taken as soon as IE = 1.",
            EPC_DEFAULT,
            "No address error yet.",
        ]
    );
    assert_eq!(labels(&n.cards[0]), [("IE 0", Alert), ("EXL 0", Off), ("UM 1", On), ("IM7..0 = ff", On)]);
    assert_eq!(labels(&n.cards[1])[1], ("IP0 (bit 8) = 1 · keyboard", On));
    assert_eq!((n.state.badge_mark(), n.footer), (Some(BadgeMark::Partial), Some(FOOTER_NO_HANDLER)));
    // Without the mtc0 in the trace; masked by IM instead: nothing is waiting.
    let mut m = masked();
    m.trace.clear();
    assert_eq!(notes_of(&m).cards[0].note, STATUS_IE_OFF);
    m.cpu.cp0[CP0_STATUS] &= !status::IM_MASK;
    assert_eq!(classify(&Inputs::of(&m, &RunView::default(), true)), Cp0State::Default);
    // EXL = 1 outside the handler holds it too.
    let mut m = masked();
    m.cpu.cp0[CP0_STATUS] |= status::IE | status::EXL;
    let n = notes_of(&m);
    assert_eq!(n.state, Cp0State::Masked);
    assert!(n.banner.unwrap().text.ends_with("but EXL = 1, so it waits until eret."));
}

#[test]
fn a_silent_division_by_zero_warns() {
    let n = notes_of(&silent_div());
    assert_eq!(n.state, Cp0State::SilentDiv);
    assert_eq!(n.banner, Some(Banner { role: Role::Warn, text: DIV_ZERO_BANNER.into() }));
    assert_eq!(texts(&n), [STATUS_DEFAULT, CAUSE_DEFAULT, EPC_DEFAULT, BADVADDR_DEFAULT]);
    assert_eq!((n.state.badge_mark(), n.footer), (None, Some(FOOTER_NO_HANDLER)));
}

#[test]
fn chip_labels() {
    assert_eq!(ip_label(0), "IP7..0 = 00");
    assert_eq!(ip_label(0x0300), "IP7..0 = 03");
    assert_eq!(ip_label(cause::IP_KEYBOARD | cause::BD), "IP0 (bit 8) = 1 · keyboard");
    assert_eq!(ip_label(1 << 13), "IP5 (bit 13) = 1 · hardware");
    assert_eq!(exc_code_label(5 << 2), "ExcCode 5 · AdES");
    assert_eq!(exc_code_label(3 << 2), "ExcCode 3 · ?");
}

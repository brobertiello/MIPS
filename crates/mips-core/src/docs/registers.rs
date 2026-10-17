//! Register reference: general-purpose registers with their software
//! conventions, FPU registers and condition flags, and the coprocessor-0
//! registers with their bit layouts.

use super::RegisterDoc;

const fn reg(name: &'static str, number: u32, usage: &'static str, preserved: bool) -> RegisterDoc {
    RegisterDoc { name, number, usage, preserved }
}

/// Registers outside the caller-saved / callee-saved convention (see
/// [`RegisterDoc::convention`]): `$zero`, the kernel registers, `pc` and every
/// coprocessor-0 register.
pub(super) fn outside_convention(name: &str) -> bool {
    matches!(name, "$zero" | "$k0" | "$k1" | "pc") || CP0_DOCS.iter().any(|d| d.name == name)
}

/// Usage text shared by the temporaries `$t0`..`$t9`.
macro_rules! temp {
    () => {
        "Temporary. Use freely for intermediate values. Not preserved across calls: a function you call may overwrite it, so save it on the stack yourself if you still need it after a jal."
    };
}

/// Usage text shared by the saved registers `$s0`..`$s7`.
macro_rules! saved {
    () => {
        "Saved register for values that must survive function calls (loop counters, pointers, results). A function that wants to use it must first save the caller's value on the stack and restore it before returning."
    };
}

/// Usage text shared by the argument registers `$a0`..`$a3`.
macro_rules! arg {
    ($n:literal) => {
        concat!(
            "Argument ",
            $n,
            " of a function call (and of syscalls). Not preserved: the called function may change it."
        )
    };
}

pub(super) static GPR_DOCS: &[RegisterDoc] = &[
    reg(
        "$zero",
        0,
        "Constant zero. Always reads as 0 and writes to it are ignored. Use it whenever you need a 0: move is addu $rd, $zero, $rs; beq $t0, $zero, ... tests for zero.",
        true,
    ),
    reg(
        "$at",
        1,
        "Assembler temporary. Reserved for the assembler, which uses it inside pseudo-instructions (li with large constants, la, blt, lw from a label, ...). Do not keep your own values in $at: any pseudo-instruction may overwrite it.",
        false,
    ),
    reg(
        "$v0",
        2,
        "Value 0: the first return value of a function. Also selects the service before a syscall, and receives results of input syscalls (read_int, sbrk, ...). Not preserved.",
        false,
    ),
    reg(
        "$v1",
        3,
        "Value 1: second return value of a function (e.g. the high word of a 64-bit result). Not preserved.",
        false,
    ),
    reg("$a0", 4, arg!("1"), false),
    reg("$a1", 5, arg!("2"), false),
    reg("$a2", 6, arg!("3"), false),
    reg("$a3", 7, concat!(arg!("4"), " Further arguments are passed on the stack."), false),
    reg("$t0", 8, temp!(), false),
    reg("$t1", 9, temp!(), false),
    reg("$t2", 10, temp!(), false),
    reg("$t3", 11, temp!(), false),
    reg("$t4", 12, temp!(), false),
    reg("$t5", 13, temp!(), false),
    reg("$t6", 14, temp!(), false),
    reg("$t7", 15, temp!(), false),
    reg("$s0", 16, saved!(), true),
    reg("$s1", 17, saved!(), true),
    reg("$s2", 18, saved!(), true),
    reg("$s3", 19, saved!(), true),
    reg("$s4", 20, saved!(), true),
    reg("$s5", 21, saved!(), true),
    reg("$s6", 22, saved!(), true),
    reg("$s7", 23, saved!(), true),
    reg("$t8", 24, temp!(), false),
    reg(
        "$t9",
        25,
        concat!(temp!(), " By convention it often holds the address of a function called with jalr."),
        false,
    ),
    reg(
        "$k0",
        26,
        "Kernel register 0. Reserved for exception handlers, which may change it at any moment (an interrupt can happen between any two instructions), so user programs must not rely on it.",
        false,
    ),
    reg(
        "$k1",
        27,
        "Kernel register 1. Reserved for exception handlers, like $k0; handlers often use it to save $at.",
        false,
    ),
    reg(
        "$gp",
        28,
        "Global pointer, initialised to 0x10008000, the middle of the 64 KiB .extern area, so global variables there can be reached with one instruction as offset($gp) (offsets -32768..32767). Do not change it.",
        true,
    ),
    reg(
        "$sp",
        29,
        "Stack pointer: the address of the top of the stack (the lowest address in use). Starts at 0x7fffeffc; the stack grows down, so push with addiu $sp, $sp, -4 then sw, and pop in the reverse order. Must hold the same value when a function returns as when it was called.",
        true,
    ),
    reg(
        "$fp",
        30,
        "Frame pointer (also called $s8): optionally points at the current function's stack frame so locals have fixed offsets even while $sp moves. If you do not use it as a frame pointer, treat it as a ninth saved register.",
        true,
    ),
    reg(
        "$ra",
        31,
        "Return address, written by jal, jalr, bal, bltzal and bgezal; a function returns with jr $ra. Every call overwrites it, so a function that calls another function must save $ra on the stack in its prologue and restore it before jr $ra.",
        false,
    ),
    reg(
        "hi",
        0,
        "Special register HI: the upper 32 bits of a mult/multu product, or the remainder of div/divu. Read with mfhi, written with mthi; also an accumulator for madd/msub. Not preserved.",
        false,
    ),
    reg(
        "lo",
        0,
        "Special register LO: the lower 32 bits of a mult/multu product, or the quotient of div/divu. Read with mflo, written with mtlo. Not preserved.",
        false,
    ),
    reg(
        "pc",
        0,
        "Program counter: the address of the next instruction to execute. It cannot be named in instructions; branches, jumps and eret change it. Starts at main if the program defines it (see Settings), otherwise at 0x00400000.",
        false,
    ),
];

/// Usage text shared by the FPU temporaries.
macro_rules! ftemp {
    () => {
        "Temporary floating-point register. Not preserved across calls."
    };
}

/// Usage text shared by the callee-saved FPU registers.
macro_rules! fsaved {
    () => {
        "Saved floating-point register: a function that uses it must save and restore the caller's value. The initial $sp (0x7fffeffc) is not a multiple of 8, so save each register of an even/odd pair with swc1 and restore it with lwc1, or use sdc1/ldc1 only with an address that is a multiple of 8."
    };
}

/// Usage text shared by the condition flags.
macro_rules! flag {
    ($n:literal) => {
        concat!(
            "Floating-point condition flag ",
            $n,
            ": set or cleared by c.eq/c.lt/c.le.s/d ",
            $n,
            ", $fs, $ft and tested by bc1t/bc1f ",
            $n,
            ", label, movt/movf and movt.fmt/movf.fmt. Not preserved."
        )
    };
}

pub(super) static FPR_DOCS: &[RegisterDoc] = &[
    reg(
        "$f0",
        0,
        "Function result: a float result is returned in $f0, a double in $f0/$f1. Also receives the value read by read_float (6), read_double (7) and the random float services. Not preserved.",
        false,
    ),
    reg("$f1", 1, "High word of a double result in $f0/$f1 (or a second float result). Not preserved.", false),
    reg(
        "$f2",
        2,
        "Second function result ($f2/$f3 for a double, e.g. the imaginary part of a complex number). Not preserved.",
        false,
    ),
    reg("$f3", 3, "High word of the second double result in $f2/$f3. Not preserved.", false),
    reg("$f4", 4, ftemp!(), false),
    reg("$f5", 5, ftemp!(), false),
    reg("$f6", 6, ftemp!(), false),
    reg("$f7", 7, ftemp!(), false),
    reg("$f8", 8, ftemp!(), false),
    reg("$f9", 9, ftemp!(), false),
    reg("$f10", 10, ftemp!(), false),
    reg("$f11", 11, ftemp!(), false),
    reg(
        "$f12",
        12,
        "First floating-point argument ($f12/$f13 for a double). Also the value printed by print_float (2) and print_double (3). Not preserved.",
        false,
    ),
    reg("$f13", 13, "High word of a double argument in $f12/$f13. Not preserved.", false),
    reg("$f14", 14, "Second floating-point argument ($f14/$f15 for a double). Not preserved.", false),
    reg("$f15", 15, "High word of a double argument in $f14/$f15. Not preserved.", false),
    reg("$f16", 16, ftemp!(), false),
    reg("$f17", 17, ftemp!(), false),
    reg("$f18", 18, ftemp!(), false),
    reg("$f19", 19, ftemp!(), false),
    reg("$f20", 20, fsaved!(), true),
    reg("$f21", 21, fsaved!(), true),
    reg("$f22", 22, fsaved!(), true),
    reg("$f23", 23, fsaved!(), true),
    reg("$f24", 24, fsaved!(), true),
    reg("$f25", 25, fsaved!(), true),
    reg("$f26", 26, fsaved!(), true),
    reg("$f27", 27, fsaved!(), true),
    reg("$f28", 28, fsaved!(), true),
    reg("$f29", 29, fsaved!(), true),
    reg("$f30", 30, fsaved!(), true),
    reg("$f31", 31, fsaved!(), true),
    reg(
        "FCC0",
        0,
        concat!(
            flag!("0"),
            " Flag 0 is the default: c.eq.s $f0, $f2 and bc1t label use it when no flag number is written."
        ),
        false,
    ),
    reg("FCC1", 1, flag!("1"), false),
    reg("FCC2", 2, flag!("2"), false),
    reg("FCC3", 3, flag!("3"), false),
    reg("FCC4", 4, flag!("4"), false),
    reg("FCC5", 5, flag!("5"), false),
    reg("FCC6", 6, flag!("6"), false),
    reg("FCC7", 7, flag!("7"), false),
];

pub(super) static CP0_DOCS: &[RegisterDoc] = &[
    reg(
        "$8 (BadVAddr)",
        8,
        "Bad virtual address. Bits 31..0: the memory address that caused the most recent address error exception (AdEL or AdES), for example the misaligned address of a lw. Read-only: mtc0 to $8 is ignored. Read it with mfc0 $k0, $8.",
        false,
    ),
    reg(
        "$12 (Status)",
        12,
        "Processor status and interrupt control. Bit 0 IE: interrupt enable (1 = interrupts allowed). Bit 1 EXL: exception level, set to 1 when an exception or interrupt is taken; while it is 1 no further interrupts are taken; eret clears it. Bit 4 UM: user mode. Bits 15..8 IM7..IM0: interrupt mask, one bit per interrupt line (1 = that line may interrupt); bit 8 is the keyboard and bit 9 the display (these two are also the software interrupt lines), bits 10..15 the other hardware lines. The other bits have no effect in this simulator, but they are stored and read back as written (0 after reset). Value at reset: 0x0000ff11 (all lines unmasked, user mode, interrupts enabled). Fully writable with mtc0 $rt, $12.",
        false,
    ),
    reg(
        "$13 (Cause)",
        13,
        "Cause of the most recent exception. Bit 31 BD: 1 if the exception happened in a branch delay slot (EPC then points at the branch). Bits 15..8 IP7..IP0: pending interrupt lines; bit 8 keyboard, bit 9 display, bits 10..15 other hardware lines. Bits 6..2 ExcCode: 0 Int (interrupt), 4 AdEL (address error on load or fetch), 5 AdES (address error on store), 6 IBE, 7 DBE (bus errors), 8 Sys (syscall), 9 Bp (break), 10 RI (reserved instruction), 11 CpU (coprocessor unusable), 12 Ov (arithmetic overflow), 13 Tr (trap), 15 FPE (floating point). Extract ExcCode with srl $k0, $k0, 2 then andi $k0, $k0, 0x1f. Only bits 8 and 9 are writable (mtc0 sets software interrupts; writing back a bit that a device is driving at that moment does not request one).",
        false,
    ),
    reg(
        "$14 (EPC)",
        14,
        "Exception program counter. Bits 31..0: the address of the instruction that caused the exception (or of the branch, when the faulting instruction was in a delay slot); for an interrupt, the address of the instruction that has not run yet. eret jumps to this address. To skip a faulting instruction, add 4 to EPC with mfc0/addiu/mtc0 before eret. With delay slots on, check Cause.BD first: when it is 1, EPC points at the branch, and EPC + 4 would re-execute the faulting delay-slot instruction and then ignore the branch; resume at the branch target instead (or at EPC + 8 if the branch is not taken). Fully writable.",
        false,
    ),
];

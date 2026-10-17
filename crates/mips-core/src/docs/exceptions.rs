//! Exception cause reference (the ExcCode values of CP0 Cause), by code.

use super::ExceptionDoc;
use crate::exceptions::ExceptionCause;

pub(super) static EXCEPTION_DOCS: &[ExceptionDoc] = &[
    ExceptionDoc {
        cause: ExceptionCause::Interrupt,
        description: "A device asked for attention: the keyboard has a key ready (receiver interrupt enabled), the display became ready again (transmitter interrupt enabled), or the program set a software interrupt bit (Cause bit 8 or 9). An interrupt is only taken when the program has an exception handler at 0x80000180, Status.IE is 1, Status.EXL is 0 and the line is unmasked in Status.IM; otherwise it stays pending.",
        advice: "The handler must service the device (for example read the key from 0xffff0004, which clears the request) or the same interrupt is taken again immediately. Return with eret without changing EPC: the interrupted instruction has not run yet.",
    },
    ExceptionDoc {
        cause: ExceptionCause::AddressLoad,
        description: "A load or an instruction fetch used a bad address: not a multiple of the access size (4 for lw, 2 for lh, 8 for ldc1), or below 0x00400000, which is reserved. BadVAddr holds the faulting address.",
        advice: "Look at BadVAddr in the Coprocessor 0 tab. Typical causes: an array index not multiplied by 4 before lw; lw from a label defined with .byte or .asciiz (use .align 2 or .word); an uninitialised pointer (address 0 or a small number); jr to a corrupted $ra, often because $ra was not saved on the stack around a nested jal. For a bad instruction fetch the message names the jump that led there (\"jumped here from 'jr $ra' at ...\"); a jr $ra to address 0 adds \"did main return with jr $ra instead of calling exit (syscall 10)?\": end main with li $v0, 10 and syscall.",
    },
    ExceptionDoc {
        cause: ExceptionCause::AddressStore,
        description: "A store used a bad address: not a multiple of the access size, below 0x00400000, or inside the text segment while self-modifying code is disabled. BadVAddr holds the faulting address.",
        advice: "Check BadVAddr and the base register of the store. Make sure arrays of words are aligned (.word or .align 2 before .space) and that you are not storing through an uninitialised pointer. Writing into code requires enabling self-modifying code in Settings.",
    },
    ExceptionDoc {
        cause: ExceptionCause::BusInstruction,
        description: "Bus error on instruction fetch: on real hardware the memory system could not deliver an instruction. This simulator never raises it (fetching from a place with no instruction stops the program with an error instead).",
        advice: "If the program stops with \"attempt to execute non-instruction\", execution ran into data or past the end of the code: end the program with syscall 10 and check jump targets. The message says how execution got there: the jump that led there, e.g. \"(jumped here from 'jr $t0' at 0x00400008, line 3, with $t0 = 0x10010000)\", or \"(execution ran past the last instruction, at 0x...)\".",
    },
    ExceptionDoc {
        cause: ExceptionCause::BusData,
        description: "Bus error on a data access: on real hardware the memory system could not complete a load or store. This simulator never raises it; every aligned address outside the reserved region can be read and written.",
        advice: "",
    },
    ExceptionDoc {
        cause: ExceptionCause::Syscall,
        description: "The syscall instruction. In this simulator (as in MARS) syscall is always handled directly as a service call and never passed to an exception handler.",
        advice: "Errors inside a syscall, such as an unknown service number in $v0, stop the program with a message that names the service.",
    },
    ExceptionDoc {
        cause: ExceptionCause::Breakpoint,
        description: "A break instruction was executed. Without a handler the program stops with \"break instruction executed (code N)\". The div, divu, rem, remu, mulo and mulou pseudo-instructions use break to report division by zero or overflow; the message then names the statement, e.g. \"division by zero in 'div $t2, $t0, $t1' (the divisor $t1 is 0)\" or \"arithmetic overflow in 'mulo $t2, $t0, $t1' (...)\".",
        advice: "If you did not write break yourself, the message names the pseudo-instruction that found a zero divisor or an overflowing product: check that operand before the statement. Simulator breakpoints (F9) are different: they pause without any exception.",
    },
    ExceptionDoc {
        cause: ExceptionCause::ReservedInstruction,
        description: "The CPU fetched a word that is not a valid instruction, for example a data value placed in .text with .word, or a double-precision operation encoded with an odd register number.",
        advice: "Check the machine code column of the Text Segment for the faulting address. Make sure data lives in .data, not .text.",
    },
    ExceptionDoc {
        cause: ExceptionCause::CoprocessorUnusable,
        description: "An instruction tried to use a coprocessor that is disabled. This simulator never raises it: the FPU (coprocessor 1) and coprocessor 0 are always available.",
        advice: "",
    },
    ExceptionDoc {
        cause: ExceptionCause::Overflow,
        description: "A signed add, addi or sub produced a result that does not fit in 32 bits (for example 0x7fffffff + 1). The destination register is not changed.",
        advice: "Use addu, addiu or subu when wrap-around is acceptable (addresses, hashes, unsigned values). Otherwise check the values involved: a loop that never ends often overflows its counter.",
    },
    ExceptionDoc {
        cause: ExceptionCause::Trap,
        description: "A trap instruction (teq, tne, tge, tgeu, tlt, tltu or their immediate forms) found its condition true.",
        advice: "Traps are deliberate checks: the condition the program asserted did not hold. EPC (or the error message) shows which trap fired.",
    },
    ExceptionDoc {
        cause: ExceptionCause::FloatingPoint,
        description: "A floating-point exception. This simulator never raises it: invalid operations produce NaN, overflow produces Infinity, and division by zero produces Infinity (or NaN for 0/0), as IEEE-754 does with exceptions masked.",
        advice: "Print or inspect the FPU registers: NaN or Infinity results show where a computation went wrong.",
    },
];

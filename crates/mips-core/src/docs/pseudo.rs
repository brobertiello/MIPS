//! Pseudo-instruction reference: one entry per operand form, with the exact
//! expansion the assembler produces (DESIGN.md section 5.5).
//!
//! Expansion notation: `hi(x)`/`lo(x)` are the upper/lower 16 bits of `x`;
//! `hiadj(x)` is `(x + 0x8000) >> 16`, the upper half adjusted for a following
//! sign-extended 16-bit offset; `li $at, imm` stands for the expansion of the
//! `li` pseudo-instruction (one or two instructions); `+1` as a branch target
//! means "skip the next instruction". Lines starting with `#` are annotations.

use super::PseudoDoc;

/// `op reg, label` form of a load or store (also `label+k` and a 32-bit constant address).
macro_rules! mem_label {
    ($mn:literal, $reg:literal, $what:literal, $example:expr) => {
        PseudoDoc {
            mnemonic: $mn,
            syntax: concat!($mn, " ", $reg, ", label"),
            summary: concat!($what, " a label (also label+k or a 32-bit constant address)"),
            expansion: concat!("lui $at, hiadj(label)\n", $mn, " ", $reg, ", lo(label)($at)"),
            example: $example,
        }
    };
}

/// `op reg, label($rs)` form of a load or store (also `label+k($rs)` and `imm32($rs)`).
macro_rules! mem_label_base {
    ($mn:literal, $reg:literal, $what:literal, $example:expr) => {
        PseudoDoc {
            mnemonic: $mn,
            syntax: concat!($mn, " ", $reg, ", label($rs)"),
            summary: concat!($what, " a label plus a register (also imm32($rs) for constants too big for 16 bits)"),
            expansion: concat!("lui $at, hiadj(label)\naddu $at, $at, $rs\n", $mn, " ", $reg, ", lo(label)($at)"),
            example: $example,
        }
    };
}

/// Note appended to expansions that contain internal branches.
macro_rules! delay_slot_note {
    () => {
        "\n# (with delay slots enabled, a nop follows the internal branch)"
    };
}

pub(super) static PSEUDO_DOCS: &[PseudoDoc] = &[
    // ---------------------------------------------------------------- basics
    PseudoDoc {
        mnemonic: "nop",
        syntax: "nop",
        summary: "No operation: do nothing for one instruction",
        expansion: "sll $zero, $zero, 0",
        example: "nop                    # encoded as the all-zero word 0x00000000",
    },
    PseudoDoc {
        mnemonic: "move",
        syntax: "move $rd, $rs",
        summary: "Copy one register into another",
        expansion: "addu $rd, $zero, $rs",
        example: "move $a0, $s0          # $a0 = $s0",
    },
    PseudoDoc {
        mnemonic: "li",
        syntax: "li $rt, imm",
        summary: "Load a 32-bit constant into a register (a number: for the address of a label use la)",
        expansion: "# imm in -32768..32767:\naddiu $rt, $zero, imm\n# imm in 32768..65535:\nori $rt, $zero, imm\n# any other 32-bit value:\nlui $at, hi(imm)\nori $rt, $at, lo(imm)",
        example: "li   $t0, 100000       # too big for 16 bits: lui $at, 1 + ori $t0, $at, 0x86a0",
    },
    PseudoDoc {
        mnemonic: "la",
        syntax: "la $rt, label",
        summary: "Load the address of a label (label+k also allowed)",
        expansion: "lui $at, hi(label)\nori $rt, $at, lo(label)",
        example: "        .data\nmsg:    .asciiz \"Hi\"\n        .text\n        la   $a0, msg          # $a0 = address of msg",
    },
    PseudoDoc {
        mnemonic: "la",
        syntax: "la $rt, imm($rs)",
        summary: "Load the address $rs + imm (compute an address without accessing memory)",
        expansion: "# imm in -32768..32767:\naddi $rt, $rs, imm\n# otherwise:\nlui $at, hi(imm)\nori $at, $at, lo(imm)\nadd $rt, $rs, $at",
        example: "la   $t0, 8($sp)       # $t0 = $sp + 8, the address of a stack slot",
    },
    PseudoDoc {
        mnemonic: "la",
        syntax: "la $rt, ($rs)",
        summary: "Load the address held in $rs (offset 0)",
        expansion: "addi $rt, $rs, 0",
        example: "la   $t0, ($a0)        # $t0 = $a0",
    },
    PseudoDoc {
        mnemonic: "la",
        syntax: "la $rt, label($rs)",
        summary: "Load the address label + $rs, e.g. of an array element (label+k also allowed)",
        expansion: "lui $at, hi(label)\nori $at, $at, lo(label)\nadd $rt, $rs, $at",
        example: "        .data\narray:  .word 1, 2, 3\n        .text\n        li   $t1, 8            # byte offset of element 2\n        la   $t0, array($t1)   # $t0 = address of array[2]",
    },
    PseudoDoc {
        mnemonic: "la",
        syntax: "la $rt, imm",
        summary: "Load a constant address (same as li)",
        expansion: "# imm in -32768..32767:\naddiu $rt, $zero, imm\n# imm in 32768..65535:\nori $rt, $zero, imm\n# any other 32-bit value:\nlui $at, hi(imm)\nori $rt, $at, lo(imm)",
        example: "la   $t0, 0x10010000   # $t0 = 0x10010000, the start of .data",
    },
    PseudoDoc {
        mnemonic: "li.s",
        syntax: "li.s $fd, f",
        summary: "Load a single-precision floating-point constant into an FPU register",
        expansion: "# bits(f) = the 32-bit IEEE-754 pattern of f\nlui $at, hi(bits(f))\nori $at, $at, lo(bits(f))\nmtc1 $at, $fd",
        example: "li.s $f12, 3.14        # $f12 = 3.14 (single precision)",
    },
    PseudoDoc {
        mnemonic: "li.d",
        syntax: "li.d $fd, d",
        summary: "Load a double-precision constant into an FPU register pair ($fd even)",
        expansion: "# low(d)/high(d) = low/high 32 bits of the 64-bit IEEE-754 pattern of d\nlui $at, hi(low(d))\nori $at, $at, lo(low(d))\nmtc1 $at, $fd\nlui $at, hi(high(d))\nori $at, $at, lo(high(d))\nmtc1 $at, $fd+1",
        example: "li.d $f12, 2.5         # $f12/$f13 = 2.5 (double precision)",
    },
    // ---------------------------------------------------------------- arithmetic and logic
    PseudoDoc {
        mnemonic: "neg",
        syntax: "neg $rd, $rs",
        summary: "Negate (traps if $rs is the most negative number)",
        expansion: "sub $rd, $zero, $rs",
        example: "neg  $t0, $t1          # $t0 = -$t1",
    },
    PseudoDoc {
        mnemonic: "negu",
        syntax: "negu $rd, $rs",
        summary: "Negate without overflow trap",
        expansion: "subu $rd, $zero, $rs",
        example: "negu $t0, $t1          # $t0 = -$t1 (wraps around, never traps)",
    },
    PseudoDoc {
        mnemonic: "not",
        syntax: "not $rd, $rs",
        summary: "Bitwise NOT: invert every bit",
        expansion: "nor $rd, $rs, $zero",
        example: "not  $t0, $t1          # $t0 = ~$t1",
    },
    PseudoDoc {
        mnemonic: "abs",
        syntax: "abs $rd, $rs",
        summary: "Absolute value of a signed integer",
        expansion: "sra $at, $rs, 31\nxor $rd, $at, $rs\nsubu $rd, $rd, $at",
        example: "abs  $t0, $t1          # $t0 = |$t1| ($at = 0 or -1, the sign mask)",
    },
    PseudoDoc {
        mnemonic: "addi",
        syntax: "addi $rt, $rs, imm32",
        summary: "Add a constant that does not fit in 16 bits (traps on overflow)",
        expansion: "lui $at, hi(imm)\nori $at, $at, lo(imm)\nadd $rt, $rs, $at",
        example: "addi $t0, $t1, 100000  # the constant is built in $at first",
    },
    PseudoDoc {
        mnemonic: "addiu",
        syntax: "addiu $rt, $rs, imm32",
        summary: "Add a constant that does not fit in 16 bits (no overflow trap)",
        expansion: "lui $at, hi(imm)\nori $at, $at, lo(imm)\naddu $rt, $rs, $at",
        example: "addiu $t0, $t1, 0x12345  # the constant is built in $at first",
    },
    PseudoDoc {
        mnemonic: "slti",
        syntax: "slti $rt, $rs, imm32",
        summary: "Signed less-than with a constant that does not fit in 16 bits",
        expansion: "lui $at, hi(imm)\nori $at, $at, lo(imm)\nslt $rt, $rs, $at",
        example: "slti $t0, $t1, 50000   # $t0 = 1 if $t1 < 50000",
    },
    PseudoDoc {
        mnemonic: "sltiu",
        syntax: "sltiu $rt, $rs, imm32",
        summary: "Unsigned less-than with a constant that does not fit in 16 bits",
        expansion: "lui $at, hi(imm)\nori $at, $at, lo(imm)\nsltu $rt, $rs, $at",
        example: "sltiu $t0, $t1, 70000  # $t0 = 1 if unsigned($t1) < 70000",
    },
    PseudoDoc {
        mnemonic: "andi",
        syntax: "andi $rt, $rs, imm32",
        summary: "AND with a constant outside 0..65535",
        expansion: "lui $at, hi(imm)\nori $at, $at, lo(imm)\nand $rt, $rs, $at",
        example: "andi $t0, $t1, 0xffff0000  # keep only the upper half of $t1",
    },
    PseudoDoc {
        mnemonic: "ori",
        syntax: "ori $rt, $rs, imm32",
        summary: "OR with a constant outside 0..65535",
        expansion: "lui $at, hi(imm)\nori $at, $at, lo(imm)\nor $rt, $rs, $at",
        example: "ori  $t0, $t0, 0x10000 # set bit 16",
    },
    PseudoDoc {
        mnemonic: "xori",
        syntax: "xori $rt, $rs, imm32",
        summary: "XOR with a constant outside 0..65535",
        expansion: "lui $at, hi(imm)\nori $at, $at, lo(imm)\nxor $rt, $rs, $at",
        example: "xori $t0, $t0, -1      # flip all 32 bits (-1 is not in 0..65535)",
    },
    PseudoDoc {
        mnemonic: "addi",
        syntax: "addi $rt, imm",
        summary: "Two-operand form: add a constant to a register in place",
        expansion: "addi $rt, $rt, imm",
        example: "addi $t0, 5            # $t0 = $t0 + 5",
    },
    PseudoDoc {
        mnemonic: "addiu",
        syntax: "addiu $rt, imm",
        summary: "Two-operand form: add a constant in place (no overflow trap)",
        expansion: "addiu $rt, $rt, imm",
        example: "addiu $sp, -16         # $sp = $sp - 16",
    },
    PseudoDoc {
        mnemonic: "andi",
        syntax: "andi $rt, imm",
        summary: "Two-operand form: AND a register with a constant in place",
        expansion: "andi $rt, $rt, imm",
        example: "andi $t0, 0xff         # keep the low byte of $t0",
    },
    PseudoDoc {
        mnemonic: "ori",
        syntax: "ori $rt, imm",
        summary: "Two-operand form: OR a register with a constant in place",
        expansion: "ori $rt, $rt, imm",
        example: "ori  $t0, 1            # set bit 0 of $t0",
    },
    PseudoDoc {
        mnemonic: "xori",
        syntax: "xori $rt, imm",
        summary: "Two-operand form: XOR a register with a constant in place",
        expansion: "xori $rt, $rt, imm",
        example: "xori $t0, 1            # toggle bit 0 of $t0",
    },
    PseudoDoc {
        mnemonic: "subi",
        syntax: "subi $rt, imm",
        summary: "Two-operand form: subtract a constant in place (traps on overflow)",
        expansion: "# same as subi $rt, $rt, imm:\naddi $rt, $rt, -imm",
        example: "subi $t0, 1            # $t0 = $t0 - 1",
    },
    PseudoDoc {
        mnemonic: "subiu",
        syntax: "subiu $rt, imm",
        summary: "Two-operand form: subtract a constant in place (no overflow trap)",
        expansion: "# same as subiu $rt, $rt, imm:\naddiu $rt, $rt, -imm",
        example: "subiu $sp, 16          # $sp = $sp - 16",
    },
    PseudoDoc {
        mnemonic: "subi",
        syntax: "subi $rt, $rs, imm",
        summary: "Subtract a constant (traps on overflow)",
        expansion: "# -imm in -32768..32767:\naddi $rt, $rs, -imm\n# otherwise:\nlui $at, hi(imm)\nori $at, $at, lo(imm)\nsub $rt, $rs, $at",
        example: "subi $t0, $t1, 10      # $t0 = $t1 - 10 (assembled as addi $t0, $t1, -10)",
    },
    PseudoDoc {
        mnemonic: "subiu",
        syntax: "subiu $rt, $rs, imm",
        summary: "Subtract a constant (no overflow trap)",
        expansion: "# -imm in -32768..32767:\naddiu $rt, $rs, -imm\n# otherwise:\nlui $at, hi(imm)\nori $at, $at, lo(imm)\nsubu $rt, $rs, $at",
        example: "subiu $sp, $sp, 8      # $sp = $sp - 8",
    },
    PseudoDoc {
        mnemonic: "add",
        syntax: "add $rd, $rs, imm",
        summary: "Add a constant using the register form (traps on overflow)",
        expansion: "# imm in -32768..32767:\naddi $rd, $rs, imm\n# otherwise:\nli $at, imm\nadd $rd, $rs, $at",
        example: "add  $t0, $t1, 5       # assembled as addi $t0, $t1, 5",
    },
    PseudoDoc {
        mnemonic: "addu",
        syntax: "addu $rd, $rs, imm",
        summary: "Add a constant using the register form (no overflow trap)",
        expansion: "# imm in -32768..32767:\naddiu $rd, $rs, imm\n# otherwise:\nli $at, imm\naddu $rd, $rs, $at",
        example: "addu $t0, $t1, 5       # assembled as addiu $t0, $t1, 5",
    },
    PseudoDoc {
        mnemonic: "sub",
        syntax: "sub $rd, $rs, imm",
        summary: "Subtract a constant using the register form (traps on overflow)",
        expansion: "# -imm in -32768..32767:\naddi $rd, $rs, -imm\n# otherwise:\nli $at, imm\nsub $rd, $rs, $at",
        example: "sub  $t0, $t1, 5       # assembled as addi $t0, $t1, -5",
    },
    PseudoDoc {
        mnemonic: "subu",
        syntax: "subu $rd, $rs, imm",
        summary: "Subtract a constant using the register form (no overflow trap)",
        expansion: "# -imm in -32768..32767:\naddiu $rd, $rs, -imm\n# otherwise:\nli $at, imm\nsubu $rd, $rs, $at",
        example: "subu $t0, $t1, 5       # assembled as addiu $t0, $t1, -5",
    },
    PseudoDoc {
        mnemonic: "and",
        syntax: "and $rd, $rs, imm",
        summary: "AND with a constant using the register form",
        expansion: "# imm in 0..65535:\nandi $rd, $rs, imm\n# otherwise:\nli $at, imm\nand $rd, $rs, $at",
        example: "and  $t0, $t1, 0x0f    # assembled as andi $t0, $t1, 0x0f",
    },
    PseudoDoc {
        mnemonic: "or",
        syntax: "or $rd, $rs, imm",
        summary: "OR with a constant using the register form",
        expansion: "# imm in 0..65535:\nori $rd, $rs, imm\n# otherwise:\nli $at, imm\nor $rd, $rs, $at",
        example: "or   $t0, $t1, 0x80    # assembled as ori $t0, $t1, 0x80",
    },
    PseudoDoc {
        mnemonic: "xor",
        syntax: "xor $rd, $rs, imm",
        summary: "XOR with a constant using the register form",
        expansion: "# imm in 0..65535:\nxori $rd, $rs, imm\n# otherwise:\nli $at, imm\nxor $rd, $rs, $at",
        example: "xor  $t0, $t1, 0xff    # assembled as xori $t0, $t1, 0xff",
    },
    PseudoDoc {
        mnemonic: "nor",
        syntax: "nor $rd, $rs, imm",
        summary: "NOR with a constant (there is no nori, so the constant always goes through $at)",
        expansion: "li $at, imm\nnor $rd, $rs, $at",
        example: "nor  $t0, $t1, 0x0f    # $t0 = ~($t1 | 0x0f)",
    },
    PseudoDoc {
        mnemonic: "slt",
        syntax: "slt $rd, $rs, imm",
        summary: "Signed less-than with a constant using the register form",
        expansion: "# imm in -32768..32767:\nslti $rd, $rs, imm\n# otherwise:\nli $at, imm\nslt $rd, $rs, $at",
        example: "slt  $t0, $t1, 10      # assembled as slti $t0, $t1, 10",
    },
    PseudoDoc {
        mnemonic: "sltu",
        syntax: "sltu $rd, $rs, imm",
        summary: "Unsigned less-than with a constant using the register form",
        expansion: "# imm in -32768..32767:\nsltiu $rd, $rs, imm\n# otherwise:\nli $at, imm\nsltu $rd, $rs, $at",
        example: "sltu $t0, $t1, 10      # assembled as sltiu $t0, $t1, 10",
    },
    // ---------------------------------------------------------------- multiply and divide
    PseudoDoc {
        mnemonic: "mul",
        syntax: "mul $rd, $rs, imm",
        summary: "Multiply by a constant (low 32 bits of the product)",
        expansion: "li $at, imm\nmul $rd, $rs, $at",
        example: "mul  $t0, $t1, 10      # $t0 = $t1 * 10",
    },
    PseudoDoc {
        mnemonic: "mulu",
        syntax: "mulu $rd, $rs, $rt",
        summary: "Unsigned multiply, low 32 bits of the product to $rd",
        expansion: "multu $rs, $rt\nmflo $rd",
        example: "mulu $t0, $t1, $t2     # $t0 = low word of unsigned($t1) * unsigned($t2)",
    },
    PseudoDoc {
        mnemonic: "mulu",
        syntax: "mulu $rd, $rs, imm",
        summary: "Unsigned multiply by a constant, low 32 bits to $rd",
        expansion: "li $at, imm\nmultu $rs, $at\nmflo $rd",
        example: "mulu $t0, $t1, 3       # $t0 = low word of unsigned($t1) * 3",
    },
    PseudoDoc {
        mnemonic: "mulo",
        syntax: "mulo $rd, $rs, $rt",
        summary: "Signed multiply that stops with break if the product does not fit in 32 bits",
        expansion: concat!(
            "mult $rs, $rt\nmfhi $at\nmflo $rd\nsra $rd, $rd, 31\nbeq $at, $rd, +1     # HI == sign of LO: no overflow\nbreak\nmflo $rd",
            delay_slot_note!()
        ),
        example: "mulo $t0, $t1, $t2     # $t0 = $t1 * $t2, break on overflow",
    },
    PseudoDoc {
        mnemonic: "mulo",
        syntax: "mulo $rd, $rs, imm",
        summary: "Signed multiply by a constant, break on overflow",
        expansion: concat!(
            "li $at, imm\nmult $rs, $at\nmfhi $at\nmflo $rd\nsra $rd, $rd, 31\nbeq $at, $rd, +1     # HI == sign of LO: no overflow\nbreak\nmflo $rd",
            delay_slot_note!()
        ),
        example: "mulo $t0, $t1, 1000   # $t0 = $t1 * 1000, break on overflow",
    },
    PseudoDoc {
        mnemonic: "mulou",
        syntax: "mulou $rd, $rs, $rt",
        summary: "Unsigned multiply that stops with break if the product does not fit in 32 bits",
        expansion: concat!(
            "multu $rs, $rt\nmfhi $at\nbeq $at, $zero, +1   # HI == 0: no overflow\nbreak\nmflo $rd",
            delay_slot_note!()
        ),
        example: "mulou $t0, $t1, $t2    # unsigned product, break on overflow",
    },
    PseudoDoc {
        mnemonic: "mulou",
        syntax: "mulou $rd, $rs, imm",
        summary: "Unsigned multiply by a constant, break on overflow",
        expansion: concat!(
            "li $at, imm\nmultu $rs, $at\nmfhi $at\nbeq $at, $zero, +1   # HI == 0: no overflow\nbreak\nmflo $rd",
            delay_slot_note!()
        ),
        example: "mulou $t0, $t1, 100    # unsigned $t1 * 100, break on overflow",
    },
    PseudoDoc {
        mnemonic: "div",
        syntax: "div $rd, $rs, $rt",
        summary: "Signed quotient into a register, break if dividing by zero",
        expansion: concat!(
            "bne $rt, $zero, +1   # divisor not zero: skip the break\nbreak\ndiv $rs, $rt\nmflo $rd",
            delay_slot_note!()
        ),
        example: "div  $t0, $t1, $t2     # $t0 = $t1 / $t2 (truncated toward zero)",
    },
    PseudoDoc {
        mnemonic: "div",
        syntax: "div $rd, $rs, imm",
        summary: "Signed quotient by a constant (a constant 0 is an assembly error)",
        expansion: "li $at, imm\ndiv $rs, $at\nmflo $rd",
        example: "div  $t0, $t1, 10      # $t0 = $t1 / 10",
    },
    PseudoDoc {
        mnemonic: "divu",
        syntax: "divu $rd, $rs, $rt",
        summary: "Unsigned quotient into a register, break if dividing by zero",
        expansion: concat!(
            "bne $rt, $zero, +1   # divisor not zero: skip the break\nbreak\ndivu $rs, $rt\nmflo $rd",
            delay_slot_note!()
        ),
        example: "divu $t0, $t1, $t2     # $t0 = unsigned($t1) / unsigned($t2)",
    },
    PseudoDoc {
        mnemonic: "divu",
        syntax: "divu $rd, $rs, imm",
        summary: "Unsigned quotient by a constant (a constant 0 is an assembly error)",
        expansion: "li $at, imm\ndivu $rs, $at\nmflo $rd",
        example: "divu $t0, $t1, 16      # $t0 = unsigned($t1) / 16",
    },
    PseudoDoc {
        mnemonic: "rem",
        syntax: "rem $rd, $rs, $rt",
        summary: "Signed remainder into a register, break if dividing by zero",
        expansion: concat!(
            "bne $rt, $zero, +1   # divisor not zero: skip the break\nbreak\ndiv $rs, $rt\nmfhi $rd",
            delay_slot_note!()
        ),
        example: "rem  $t0, $t1, $t2     # $t0 = $t1 % $t2 (same sign as $t1)",
    },
    PseudoDoc {
        mnemonic: "rem",
        syntax: "rem $rd, $rs, imm",
        summary: "Signed remainder by a constant",
        expansion: "li $at, imm\ndiv $rs, $at\nmfhi $rd",
        example: "rem  $t0, $t1, 10      # $t0 = last decimal digit of $t1 (for $t1 >= 0)",
    },
    PseudoDoc {
        mnemonic: "remu",
        syntax: "remu $rd, $rs, $rt",
        summary: "Unsigned remainder into a register, break if dividing by zero",
        expansion: concat!(
            "bne $rt, $zero, +1   # divisor not zero: skip the break\nbreak\ndivu $rs, $rt\nmfhi $rd",
            delay_slot_note!()
        ),
        example: "remu $t0, $t1, $t2     # $t0 = unsigned($t1) % unsigned($t2)",
    },
    PseudoDoc {
        mnemonic: "remu",
        syntax: "remu $rd, $rs, imm",
        summary: "Unsigned remainder by a constant",
        expansion: "li $at, imm\ndivu $rs, $at\nmfhi $rd",
        example: "remu $t0, $t1, 8       # $t0 = unsigned($t1) % 8",
    },
    // ---------------------------------------------------------------- set on condition
    PseudoDoc {
        mnemonic: "seq",
        syntax: "seq $rd, $rs, $rt",
        summary: "Set $rd to 1 if $rs == $rt, else 0",
        expansion: "subu $rd, $rs, $rt\nsltiu $rd, $rd, 1",
        example: "seq  $t0, $t1, $t2     # $t0 = ($t1 == $t2) ? 1 : 0",
    },
    PseudoDoc {
        mnemonic: "seq",
        syntax: "seq $rd, $rs, imm",
        summary: "Set $rd to 1 if $rs equals a constant, else 0",
        expansion: "li $at, imm\nsubu $rd, $rs, $at\nsltiu $rd, $rd, 1",
        example: "seq  $t0, $t1, 5       # $t0 = ($t1 == 5) ? 1 : 0",
    },
    PseudoDoc {
        mnemonic: "sne",
        syntax: "sne $rd, $rs, $rt",
        summary: "Set $rd to 1 if $rs != $rt, else 0",
        expansion: "subu $rd, $rs, $rt\nsltu $rd, $zero, $rd",
        example: "sne  $t0, $t1, $t2     # $t0 = ($t1 != $t2) ? 1 : 0",
    },
    PseudoDoc {
        mnemonic: "sne",
        syntax: "sne $rd, $rs, imm",
        summary: "Set $rd to 1 if $rs differs from a constant, else 0",
        expansion: "li $at, imm\nsubu $rd, $rs, $at\nsltu $rd, $zero, $rd",
        example: "sne  $t0, $t1, 0       # $t0 = ($t1 != 0) ? 1 : 0",
    },
    PseudoDoc {
        mnemonic: "sge",
        syntax: "sge $rd, $rs, $rt",
        summary: "Set $rd to 1 if $rs >= $rt (signed), else 0",
        expansion: "slt $rd, $rs, $rt\nxori $rd, $rd, 1",
        example: "sge  $t0, $t1, $t2     # $t0 = ($t1 >= $t2) ? 1 : 0",
    },
    PseudoDoc {
        mnemonic: "sge",
        syntax: "sge $rd, $rs, imm",
        summary: "Set $rd to 1 if $rs >= a constant (signed), else 0",
        expansion: "li $at, imm\nslt $rd, $rs, $at\nxori $rd, $rd, 1",
        example: "sge  $t0, $t1, 18      # $t0 = ($t1 >= 18) ? 1 : 0",
    },
    PseudoDoc {
        mnemonic: "sgeu",
        syntax: "sgeu $rd, $rs, $rt",
        summary: "Set $rd to 1 if $rs >= $rt (unsigned), else 0",
        expansion: "sltu $rd, $rs, $rt\nxori $rd, $rd, 1",
        example: "sgeu $t0, $t1, $t2     # unsigned comparison",
    },
    PseudoDoc {
        mnemonic: "sgeu",
        syntax: "sgeu $rd, $rs, imm",
        summary: "Set $rd to 1 if $rs >= a constant (unsigned), else 0",
        expansion: "li $at, imm\nsltu $rd, $rs, $at\nxori $rd, $rd, 1",
        example: "sgeu $t0, $t1, 100     # $t0 = (unsigned($t1) >= 100) ? 1 : 0",
    },
    PseudoDoc {
        mnemonic: "sgt",
        syntax: "sgt $rd, $rs, $rt",
        summary: "Set $rd to 1 if $rs > $rt (signed), else 0",
        expansion: "slt $rd, $rt, $rs",
        example: "sgt  $t0, $t1, $t2     # $t0 = ($t1 > $t2) ? 1 : 0",
    },
    PseudoDoc {
        mnemonic: "sgt",
        syntax: "sgt $rd, $rs, imm",
        summary: "Set $rd to 1 if $rs > a constant (signed), else 0",
        expansion: "li $at, imm\nslt $rd, $at, $rs",
        example: "sgt  $t0, $t1, 0       # $t0 = ($t1 > 0) ? 1 : 0",
    },
    PseudoDoc {
        mnemonic: "sgtu",
        syntax: "sgtu $rd, $rs, $rt",
        summary: "Set $rd to 1 if $rs > $rt (unsigned), else 0",
        expansion: "sltu $rd, $rt, $rs",
        example: "sgtu $t0, $t1, $t2     # unsigned comparison",
    },
    PseudoDoc {
        mnemonic: "sgtu",
        syntax: "sgtu $rd, $rs, imm",
        summary: "Set $rd to 1 if $rs > a constant (unsigned), else 0",
        expansion: "li $at, imm\nsltu $rd, $at, $rs",
        example: "sgtu $t0, $t1, 9       # $t0 = (unsigned($t1) > 9) ? 1 : 0",
    },
    PseudoDoc {
        mnemonic: "sle",
        syntax: "sle $rd, $rs, $rt",
        summary: "Set $rd to 1 if $rs <= $rt (signed), else 0",
        expansion: "slt $rd, $rt, $rs\nxori $rd, $rd, 1",
        example: "sle  $t0, $t1, $t2     # $t0 = ($t1 <= $t2) ? 1 : 0",
    },
    PseudoDoc {
        mnemonic: "sle",
        syntax: "sle $rd, $rs, imm",
        summary: "Set $rd to 1 if $rs <= a constant (signed), else 0",
        expansion: "li $at, imm\nslt $rd, $at, $rs\nxori $rd, $rd, 1",
        example: "sle  $t0, $t1, 100     # $t0 = ($t1 <= 100) ? 1 : 0",
    },
    PseudoDoc {
        mnemonic: "sleu",
        syntax: "sleu $rd, $rs, $rt",
        summary: "Set $rd to 1 if $rs <= $rt (unsigned), else 0",
        expansion: "sltu $rd, $rt, $rs\nxori $rd, $rd, 1",
        example: "sleu $t0, $t1, $t2     # unsigned comparison",
    },
    PseudoDoc {
        mnemonic: "sleu",
        syntax: "sleu $rd, $rs, imm",
        summary: "Set $rd to 1 if $rs <= a constant (unsigned), else 0",
        expansion: "li $at, imm\nsltu $rd, $at, $rs\nxori $rd, $rd, 1",
        example: "sleu $t0, $t1, 255     # $t0 = (unsigned($t1) <= 255) ? 1 : 0",
    },
    // ---------------------------------------------------------------- branches
    PseudoDoc {
        mnemonic: "b",
        syntax: "b label",
        summary: "Unconditional branch (PC-relative)",
        expansion: "beq $zero, $zero, label",
        example: "        b    skip              # always go to skip\n        li   $t0, 1            # never executed\nskip:",
    },
    PseudoDoc {
        mnemonic: "bal",
        syntax: "bal label",
        summary: "Unconditional PC-relative call: $ra = return address",
        expansion: "bgezal $zero, label",
        example: "        bal  helper            # call helper; $ra = return address\n        j    done\nhelper: jr   $ra               # return\ndone:",
    },
    PseudoDoc {
        mnemonic: "beqz",
        syntax: "beqz $rs, label",
        summary: "Branch if the register is zero",
        expansion: "beq $rs, $zero, label",
        example: "        beqz $t0, target       # go to target if $t0 == 0\n        addi $t1, $t1, 1       # runs when $t0 != 0\ntarget:",
    },
    PseudoDoc {
        mnemonic: "bnez",
        syntax: "bnez $rs, label",
        summary: "Branch if the register is not zero",
        expansion: "bne $rs, $zero, label",
        example: "        bnez $t0, target       # go to target if $t0 != 0\n        addi $t1, $t1, 1       # runs when $t0 == 0\ntarget:",
    },
    PseudoDoc {
        mnemonic: "beq",
        syntax: "beq $rs, imm, label",
        summary: "Branch if the register equals a constant",
        expansion: "li $at, imm\nbeq $rs, $at, label",
        example: "        beq  $t0, 10, target   # go to target if $t0 == 10\n        addi $t1, $t1, 1       # runs when $t0 != 10\ntarget:",
    },
    PseudoDoc {
        mnemonic: "bne",
        syntax: "bne $rs, imm, label",
        summary: "Branch if the register differs from a constant",
        expansion: "li $at, imm\nbne $rs, $at, label",
        example: "        bne  $v0, 'q', target  # go to target unless the key is 'q'\n        addi $t1, $t1, 1       # runs when $v0 == 'q'\ntarget:",
    },
    PseudoDoc {
        mnemonic: "blt",
        syntax: "blt $rs, $rt, label",
        summary: "Branch if less than (signed)",
        expansion: "slt $at, $rs, $rt\nbne $at, $zero, label",
        example: "        blt  $t0, $t1, target  # go to target if $t0 < $t1\n        addi $t2, $t2, 1       # runs when $t0 >= $t1\ntarget:",
    },
    PseudoDoc {
        mnemonic: "blt",
        syntax: "blt $rs, imm, label",
        summary: "Branch if less than a constant (signed)",
        expansion: "li $at, imm\nslt $at, $rs, $at\nbne $at, $zero, label",
        example: "        blt  $t0, 10, target   # go to target if $t0 < 10\n        addi $t2, $t2, 1       # runs when $t0 >= 10\ntarget:",
    },
    PseudoDoc {
        mnemonic: "bltu",
        syntax: "bltu $rs, $rt, label",
        summary: "Branch if less than (unsigned)",
        expansion: "sltu $at, $rs, $rt\nbne $at, $zero, label",
        example: "        bltu $t0, $t1, target  # unsigned $t0 < $t1\n        addi $t2, $t2, 1\ntarget:",
    },
    PseudoDoc {
        mnemonic: "bltu",
        syntax: "bltu $rs, imm, label",
        summary: "Branch if less than a constant (unsigned)",
        expansion: "li $at, imm\nsltu $at, $rs, $at\nbne $at, $zero, label",
        example: "        bltu $t0, 10, target   # unsigned $t0 < 10 (false for negative $t0)\n        addi $t2, $t2, 1\ntarget:",
    },
    PseudoDoc {
        mnemonic: "bgt",
        syntax: "bgt $rs, $rt, label",
        summary: "Branch if greater than (signed)",
        expansion: "slt $at, $rt, $rs\nbne $at, $zero, label",
        example: "        bgt  $t0, $t1, target  # go to target if $t0 > $t1\n        addi $t2, $t2, 1       # runs when $t0 <= $t1\ntarget:",
    },
    PseudoDoc {
        mnemonic: "bgt",
        syntax: "bgt $rs, imm, label",
        summary: "Branch if greater than a constant (signed)",
        expansion: "li $at, imm\nslt $at, $at, $rs\nbne $at, $zero, label",
        example: "        bgt  $t0, 100, target  # go to target if $t0 > 100\n        addi $t2, $t2, 1\ntarget:",
    },
    PseudoDoc {
        mnemonic: "bgtu",
        syntax: "bgtu $rs, $rt, label",
        summary: "Branch if greater than (unsigned)",
        expansion: "sltu $at, $rt, $rs\nbne $at, $zero, label",
        example: "        bgtu $t0, $t1, target  # unsigned $t0 > $t1\n        addi $t2, $t2, 1\ntarget:",
    },
    PseudoDoc {
        mnemonic: "bgtu",
        syntax: "bgtu $rs, imm, label",
        summary: "Branch if greater than a constant (unsigned)",
        expansion: "li $at, imm\nsltu $at, $at, $rs\nbne $at, $zero, label",
        example: "        bgtu $t0, 9, target    # unsigned $t0 > 9\n        addi $t2, $t2, 1\ntarget:",
    },
    PseudoDoc {
        mnemonic: "ble",
        syntax: "ble $rs, $rt, label",
        summary: "Branch if less than or equal (signed)",
        expansion: "slt $at, $rt, $rs\nbeq $at, $zero, label",
        example: "        ble  $t0, $t1, target  # go to target if $t0 <= $t1\n        addi $t2, $t2, 1       # runs when $t0 > $t1\ntarget:",
    },
    PseudoDoc {
        mnemonic: "ble",
        syntax: "ble $rs, imm, label",
        summary: "Branch if less than or equal to a constant (signed)",
        expansion: "li $at, imm\nslt $at, $at, $rs\nbeq $at, $zero, label",
        example: "        ble  $t0, 0, target    # go to target if $t0 <= 0\n        addi $t2, $t2, 1\ntarget:",
    },
    PseudoDoc {
        mnemonic: "bleu",
        syntax: "bleu $rs, $rt, label",
        summary: "Branch if less than or equal (unsigned)",
        expansion: "sltu $at, $rt, $rs\nbeq $at, $zero, label",
        example: "        bleu $t0, $t1, target  # unsigned $t0 <= $t1\n        addi $t2, $t2, 1\ntarget:",
    },
    PseudoDoc {
        mnemonic: "bleu",
        syntax: "bleu $rs, imm, label",
        summary: "Branch if less than or equal to a constant (unsigned)",
        expansion: "li $at, imm\nsltu $at, $at, $rs\nbeq $at, $zero, label",
        example: "        bleu $t0, 255, target  # unsigned $t0 <= 255\n        addi $t2, $t2, 1\ntarget:",
    },
    PseudoDoc {
        mnemonic: "bge",
        syntax: "bge $rs, $rt, label",
        summary: "Branch if greater than or equal (signed)",
        expansion: "slt $at, $rs, $rt\nbeq $at, $zero, label",
        example: "        bge  $t0, $t1, target  # go to target if $t0 >= $t1\n        addi $t2, $t2, 1       # runs when $t0 < $t1\ntarget:",
    },
    PseudoDoc {
        mnemonic: "bge",
        syntax: "bge $rs, imm, label",
        summary: "Branch if greater than or equal to a constant (signed)",
        expansion: "li $at, imm\nslt $at, $rs, $at\nbeq $at, $zero, label",
        example: "        bge  $t0, 10, target   # go to target if $t0 >= 10\n        addi $t2, $t2, 1\ntarget:",
    },
    PseudoDoc {
        mnemonic: "bgeu",
        syntax: "bgeu $rs, $rt, label",
        summary: "Branch if greater than or equal (unsigned)",
        expansion: "sltu $at, $rs, $rt\nbeq $at, $zero, label",
        example: "        bgeu $t0, $t1, target  # unsigned $t0 >= $t1\n        addi $t2, $t2, 1\ntarget:",
    },
    PseudoDoc {
        mnemonic: "bgeu",
        syntax: "bgeu $rs, imm, label",
        summary: "Branch if greater than or equal to a constant (unsigned)",
        expansion: "li $at, imm\nsltu $at, $rs, $at\nbeq $at, $zero, label",
        example: "        bgeu $t0, 10, target   # unsigned $t0 >= 10 (true for negative $t0)\n        addi $t2, $t2, 1\ntarget:",
    },
    // ---------------------------------------------------------------- rotates
    PseudoDoc {
        mnemonic: "rol",
        syntax: "rol $rd, $rt, $rs",
        summary: "Rotate left by a register amount",
        expansion: "subu $at, $zero, $rs\nrotrv $rd, $rt, $at",
        example: "rol  $t0, $t1, $t2     # rotate $t1 left by $t2 bits",
    },
    PseudoDoc {
        mnemonic: "rol",
        syntax: "rol $rd, $rt, sa",
        summary: "Rotate left by a constant amount",
        expansion: "rotr $rd, $rt, (32 - sa) & 31",
        example: "rol  $t0, $t1, 8       # 0x11223344 becomes 0x22334411",
    },
    PseudoDoc {
        mnemonic: "ror",
        syntax: "ror $rd, $rt, $rs",
        summary: "Rotate right by a register amount",
        expansion: "rotrv $rd, $rt, $rs",
        example: "ror  $t0, $t1, $t2     # rotate $t1 right by $t2 bits",
    },
    PseudoDoc {
        mnemonic: "ror",
        syntax: "ror $rd, $rt, sa",
        summary: "Rotate right by a constant amount",
        expansion: "rotr $rd, $rt, sa",
        example: "ror  $t0, $t1, 8       # 0x11223344 becomes 0x44112233",
    },
    // ---------------------------------------------------------------- loads and stores with labels
    mem_label!(
        "lb",
        "$rt",
        "Load a signed byte from",
        "        .data\nvalue:  .byte -5\n        .text\n        lb   $t0, value        # $t0 = -5"
    ),
    mem_label_base!(
        "lb",
        "$rt",
        "Load a signed byte from",
        "        .data\nbytes:  .byte 1, -2, 3\n        .text\n        li   $t1, 1\n        lb   $t0, bytes($t1)   # $t0 = -2"
    ),
    mem_label!(
        "lbu",
        "$rt",
        "Load an unsigned byte from",
        "        .data\nvalue:  .byte 200\n        .text\n        lbu  $t0, value        # $t0 = 200"
    ),
    mem_label_base!(
        "lbu",
        "$rt",
        "Load an unsigned byte from",
        "        .data\nstr:    .asciiz \"MIPS\"\n        .text\n        li   $t1, 2\n        lbu  $t0, str($t1)     # $t0 = 'P' (80)"
    ),
    mem_label!(
        "lh",
        "$rt",
        "Load a signed halfword from",
        "        .data\nvalue:  .half -300\n        .text\n        lh   $t0, value        # $t0 = -300"
    ),
    mem_label_base!(
        "lh",
        "$rt",
        "Load a signed halfword from",
        "        .data\nhalves: .half 1, 2, 3\n        .text\n        li   $t1, 4            # byte offset of element 2\n        lh   $t0, halves($t1)  # $t0 = 3"
    ),
    mem_label!(
        "lhu",
        "$rt",
        "Load an unsigned halfword from",
        "        .data\nvalue:  .half 0xffff\n        .text\n        lhu  $t0, value        # $t0 = 65535"
    ),
    mem_label_base!(
        "lhu",
        "$rt",
        "Load an unsigned halfword from",
        "        .data\nhalves: .half 10, 20, 30\n        .text\n        li   $t1, 2\n        lhu  $t0, halves($t1)  # $t0 = 20"
    ),
    mem_label!(
        "lw",
        "$rt",
        "Load a word from",
        "        .data\nvalue:  .word 42\n        .text\n        lw   $t0, value        # $t0 = 42"
    ),
    mem_label_base!(
        "lw",
        "$rt",
        "Load a word from",
        "        .data\narray:  .word 10, 20, 30\n        .text\n        li   $t1, 8            # byte offset of element 2\n        lw   $t0, array($t1)   # $t0 = 30"
    ),
    mem_label!(
        "lwl",
        "$rt",
        "Load word left (unaligned load) from",
        "        .data\nbytes:  .byte 1, 2, 3, 4, 5, 6, 7, 8\n        .text\n        lwr  $t0, bytes+1      # unaligned word at bytes+1:\n        lwl  $t0, bytes+4      # $t0 = 0x05040302"
    ),
    mem_label_base!(
        "lwl",
        "$rt",
        "Load word left (unaligned load) from",
        "        .data\nbytes:  .byte 1, 2, 3, 4, 5, 6, 7, 8\n        .text\n        li   $t1, 1\n        lwr  $t0, bytes($t1)   # unaligned word at bytes+1:\n        lwl  $t0, bytes+3($t1) # $t0 = 0x05040302"
    ),
    mem_label!(
        "lwr",
        "$rt",
        "Load word right (unaligned load) from",
        "        .data\nbytes:  .byte 1, 2, 3, 4, 5, 6, 7, 8\n        .text\n        lwr  $t0, bytes+1      # unaligned word at bytes+1:\n        lwl  $t0, bytes+4      # $t0 = 0x05040302"
    ),
    mem_label_base!(
        "lwr",
        "$rt",
        "Load word right (unaligned load) from",
        "        .data\nbytes:  .byte 1, 2, 3, 4, 5, 6, 7, 8\n        .text\n        li   $t1, 1\n        lwr  $t0, bytes($t1)   # unaligned word at bytes+1:\n        lwl  $t0, bytes+3($t1) # $t0 = 0x05040302"
    ),
    mem_label!(
        "ll",
        "$rt",
        "Load linked word from",
        "        .data\ncounter: .word 0\n        .text\n        ll   $t0, counter      # load and set LLbit"
    ),
    mem_label_base!(
        "ll",
        "$rt",
        "Load linked word from",
        "        .data\ncounters: .word 0, 0\n        .text\n        li   $t1, 4\n        ll   $t0, counters($t1) # load counters[1] and set LLbit"
    ),
    mem_label!(
        "sb",
        "$rt",
        "Store a byte to",
        "        .data\nbuf:    .space 4\n        .text\n        li   $t0, 'A'\n        sb   $t0, buf          # buf[0] = 'A'"
    ),
    mem_label_base!(
        "sb",
        "$rt",
        "Store a byte to",
        "        .data\nbuf:    .space 4\n        .text\n        li   $t0, 'A'\n        li   $t1, 2\n        sb   $t0, buf($t1)     # buf[2] = 'A'"
    ),
    mem_label!(
        "sh",
        "$rt",
        "Store a halfword to",
        "        .data\nvalue:  .half 0\n        .text\n        li   $t0, 1000\n        sh   $t0, value        # value = 1000"
    ),
    mem_label_base!(
        "sh",
        "$rt",
        "Store a halfword to",
        "        .data\nhalves: .half 0, 0, 0\n        .text\n        li   $t0, 7\n        li   $t1, 2\n        sh   $t0, halves($t1)  # halves[1] = 7"
    ),
    mem_label!(
        "sw",
        "$rt",
        "Store a word to",
        "        .data\nvalue:  .word 0\n        .text\n        li   $t0, 99\n        sw   $t0, value        # value = 99"
    ),
    mem_label_base!(
        "sw",
        "$rt",
        "Store a word to",
        "        .data\narray:  .word 0, 0, 0\n        .text\n        li   $t0, 99\n        li   $t1, 4\n        sw   $t0, array($t1)   # array[1] = 99"
    ),
    mem_label!(
        "swl",
        "$rt",
        "Store word left (unaligned store) to",
        "        .data\nbuf:    .space 8\n        .text\n        li   $t0, 0x11223344\n        swr  $t0, buf+1        # unaligned store at buf+1:\n        swl  $t0, buf+4        # bytes 44 33 22 11 at buf+1..buf+4"
    ),
    mem_label_base!(
        "swl",
        "$rt",
        "Store word left (unaligned store) to",
        "        .data\nbuf:    .space 8\n        .text\n        li   $t0, 0x11223344\n        li   $t1, 1\n        swr  $t0, buf($t1)     # unaligned store at buf+1:\n        swl  $t0, buf+3($t1)"
    ),
    mem_label!(
        "swr",
        "$rt",
        "Store word right (unaligned store) to",
        "        .data\nbuf:    .space 8\n        .text\n        li   $t0, 0x11223344\n        swr  $t0, buf+1        # unaligned store at buf+1:\n        swl  $t0, buf+4        # bytes 44 33 22 11 at buf+1..buf+4"
    ),
    mem_label_base!(
        "swr",
        "$rt",
        "Store word right (unaligned store) to",
        "        .data\nbuf:    .space 8\n        .text\n        li   $t0, 0x11223344\n        li   $t1, 1\n        swr  $t0, buf($t1)     # unaligned store at buf+1:\n        swl  $t0, buf+3($t1)"
    ),
    mem_label!(
        "sc",
        "$rt",
        "Store conditional word to",
        "        .data\ncounter: .word 0\n        .text\n        ll   $t0, counter\n        addi $t0, $t0, 1\n        sc   $t0, counter      # $t0 = 1 if the store happened"
    ),
    mem_label_base!(
        "sc",
        "$rt",
        "Store conditional word to",
        "        .data\ncounters: .word 0, 0\n        .text\n        li   $t1, 4\n        ll   $t0, counters($t1)\n        addi $t0, $t0, 1\n        sc   $t0, counters($t1) # $t0 = 1 if the store happened"
    ),
    mem_label!(
        "lwc1",
        "$ft",
        "Load a single-precision float from",
        "        .data\nvalue:  .float 1.5\n        .text\n        lwc1 $f0, value        # $f0 = 1.5"
    ),
    mem_label_base!(
        "lwc1",
        "$ft",
        "Load a single-precision float from",
        "        .data\nfloats: .float 1.5, 2.5\n        .text\n        li   $t1, 4\n        lwc1 $f0, floats($t1)  # $f0 = 2.5"
    ),
    mem_label!(
        "swc1",
        "$ft",
        "Store a single-precision float to",
        "        .data\nresult: .float 0.0\n        .text\n        swc1 $f0, result       # result = $f0"
    ),
    mem_label_base!(
        "swc1",
        "$ft",
        "Store a single-precision float to",
        "        .data\nfloats: .float 0.0, 0.0\n        .text\n        li   $t1, 4\n        swc1 $f0, floats($t1)  # floats[1] = $f0"
    ),
    mem_label!(
        "ldc1",
        "$ft",
        "Load a double (into an even/odd register pair) from",
        "        .data\nvalue:  .double 3.25\n        .text\n        ldc1 $f2, value        # $f2/$f3 = 3.25"
    ),
    mem_label_base!(
        "ldc1",
        "$ft",
        "Load a double (into an even/odd register pair) from",
        "        .data\ndoubles: .double 1.0, 2.0\n        .text\n        li   $t1, 8\n        ldc1 $f2, doubles($t1) # $f2/$f3 = 2.0"
    ),
    mem_label!(
        "sdc1",
        "$ft",
        "Store a double (from an even/odd register pair) to",
        "        .data\nresult: .double 0.0\n        .text\n        sdc1 $f2, result       # result = $f2/$f3"
    ),
    mem_label_base!(
        "sdc1",
        "$ft",
        "Store a double (from an even/odd register pair) to",
        "        .data\ndoubles: .double 0.0, 0.0\n        .text\n        li   $t1, 8\n        sdc1 $f2, doubles($t1) # doubles[1] = $f2/$f3"
    ),
    // ---------------------------------------------------------------- FPU load/store aliases
    PseudoDoc {
        mnemonic: "l.s",
        syntax: "l.s $ft, offset($rs)",
        summary: "Load single-precision float (alias of lwc1)",
        expansion: "lwc1 $ft, offset($rs)",
        example: "l.s  $f0, 0($a0)       # $f0 = the float at address $a0",
    },
    PseudoDoc {
        mnemonic: "l.s",
        syntax: "l.s $ft, label",
        summary: "Load single-precision float from a label (also label+k or a 32-bit address)",
        expansion: "lui $at, hiadj(label)\nlwc1 $ft, lo(label)($at)",
        example: "        .data\npi:     .float 3.14159\n        .text\n        l.s  $f12, pi          # $f12 = 3.14159",
    },
    PseudoDoc {
        mnemonic: "l.s",
        syntax: "l.s $ft, label($rs)",
        summary: "Load single-precision float from a label plus a register",
        expansion: "lui $at, hiadj(label)\naddu $at, $at, $rs\nlwc1 $ft, lo(label)($at)",
        example: "        .data\nfloats: .float 1.5, 2.5\n        .text\n        li   $t1, 4\n        l.s  $f0, floats($t1)  # $f0 = 2.5",
    },
    PseudoDoc {
        mnemonic: "s.s",
        syntax: "s.s $ft, offset($rs)",
        summary: "Store single-precision float (alias of swc1)",
        expansion: "swc1 $ft, offset($rs)",
        example: "s.s  $f0, 0($sp)       # store $f0 on the stack",
    },
    PseudoDoc {
        mnemonic: "s.s",
        syntax: "s.s $ft, label",
        summary: "Store single-precision float to a label (also label+k or a 32-bit address)",
        expansion: "lui $at, hiadj(label)\nswc1 $ft, lo(label)($at)",
        example: "        .data\nresult: .float 0.0\n        .text\n        s.s  $f0, result       # result = $f0",
    },
    PseudoDoc {
        mnemonic: "s.s",
        syntax: "s.s $ft, label($rs)",
        summary: "Store single-precision float to a label plus a register",
        expansion: "lui $at, hiadj(label)\naddu $at, $at, $rs\nswc1 $ft, lo(label)($at)",
        example: "        .data\nfloats: .float 0.0, 0.0\n        .text\n        li   $t1, 4\n        s.s  $f0, floats($t1)  # floats[1] = $f0",
    },
    PseudoDoc {
        mnemonic: "l.d",
        syntax: "l.d $ft, offset($rs)",
        summary: "Load double (alias of ldc1; $ft even)",
        expansion: "ldc1 $ft, offset($rs)",
        example: "l.d  $f2, 0($a0)       # $f2/$f3 = the double at address $a0",
    },
    PseudoDoc {
        mnemonic: "l.d",
        syntax: "l.d $ft, label",
        summary: "Load double from a label (also label+k or a 32-bit address)",
        expansion: "lui $at, hiadj(label)\nldc1 $ft, lo(label)($at)",
        example: "        .data\nvalue:  .double 2.718281828\n        .text\n        l.d  $f12, value       # $f12/$f13 = 2.718281828",
    },
    PseudoDoc {
        mnemonic: "l.d",
        syntax: "l.d $ft, label($rs)",
        summary: "Load double from a label plus a register",
        expansion: "lui $at, hiadj(label)\naddu $at, $at, $rs\nldc1 $ft, lo(label)($at)",
        example: "        .data\ndoubles: .double 1.0, 2.0\n        .text\n        li   $t1, 8\n        l.d  $f2, doubles($t1) # $f2/$f3 = 2.0",
    },
    PseudoDoc {
        mnemonic: "s.d",
        syntax: "s.d $ft, offset($rs)",
        summary: "Store double (alias of sdc1; $ft even)",
        expansion: "sdc1 $ft, offset($rs)",
        example: "s.d  $f2, 0($a0)       # store $f2/$f3 at address $a0 (a multiple of 8)",
    },
    PseudoDoc {
        mnemonic: "s.d",
        syntax: "s.d $ft, label",
        summary: "Store double to a label (also label+k or a 32-bit address)",
        expansion: "lui $at, hiadj(label)\nsdc1 $ft, lo(label)($at)",
        example: "        .data\nresult: .double 0.0\n        .text\n        s.d  $f0, result       # result = $f0/$f1",
    },
    PseudoDoc {
        mnemonic: "s.d",
        syntax: "s.d $ft, label($rs)",
        summary: "Store double to a label plus a register",
        expansion: "lui $at, hiadj(label)\naddu $at, $at, $rs\nsdc1 $ft, lo(label)($at)",
        example: "        .data\ndoubles: .double 0.0, 0.0\n        .text\n        li   $t1, 8\n        s.d  $f2, doubles($t1) # doubles[1] = $f2/$f3",
    },
    // ---------------------------------------------------------------- unaligned loads and stores
    PseudoDoc {
        mnemonic: "ulw",
        syntax: "ulw $rt, offset($rs)",
        summary: "Load a word from any address, aligned or not",
        expansion: "lwr $rt, offset($rs)\nlwl $rt, offset+3($rs)",
        example: "ulw  $t0, 1($a0)       # the word at $a0 + 1, whatever its alignment",
    },
    PseudoDoc {
        mnemonic: "ulw",
        syntax: "ulw $rt, label",
        summary: "Load a word from a possibly unaligned label (also label+k or a 32-bit address)",
        expansion: "lui $at, hi(label)\nori $at, $at, lo(label)\nlwr $rt, 0($at)\nlwl $rt, 3($at)",
        example: "        .data\nbytes:  .byte 1, 2, 3, 4, 5\n        .text\n        ulw  $t0, bytes+1      # $t0 = 0x05040302",
    },
    PseudoDoc {
        mnemonic: "ulw",
        syntax: "ulw $rt, label($rs)",
        summary: "Load a word from a possibly unaligned label plus a register",
        expansion: "lui $at, hi(label)\nori $at, $at, lo(label)\nadd $at, $rs, $at\nlwr $rt, 0($at)\nlwl $rt, 3($at)",
        example: "        .data\nbytes:  .byte 1, 2, 3, 4, 5\n        .text\n        li   $t1, 1\n        ulw  $t0, bytes($t1)   # $t0 = 0x05040302",
    },
    PseudoDoc {
        mnemonic: "usw",
        syntax: "usw $rt, offset($rs)",
        summary: "Store a word to any address, aligned or not",
        expansion: "swr $rt, offset($rs)\nswl $rt, offset+3($rs)",
        example: "usw  $t0, 1($a0)       # store $t0 at $a0 + 1, whatever its alignment",
    },
    PseudoDoc {
        mnemonic: "usw",
        syntax: "usw $rt, label",
        summary: "Store a word to a possibly unaligned label (also label+k or a 32-bit address)",
        expansion: "lui $at, hi(label)\nori $at, $at, lo(label)\nswr $rt, 0($at)\nswl $rt, 3($at)",
        example: "        .data\nbuf:    .space 8\n        .text\n        li   $t0, 0x11223344\n        usw  $t0, buf+1        # bytes 44 33 22 11 at buf+1..buf+4",
    },
    PseudoDoc {
        mnemonic: "usw",
        syntax: "usw $rt, label($rs)",
        summary: "Store a word to a possibly unaligned label plus a register",
        expansion: "lui $at, hi(label)\nori $at, $at, lo(label)\nadd $at, $rs, $at\nswr $rt, 0($at)\nswl $rt, 3($at)",
        example: "        .data\nbuf:    .space 8\n        .text\n        li   $t0, 0x11223344\n        li   $t1, 3\n        usw  $t0, buf($t1)     # store $t0 at buf+3",
    },
    PseudoDoc {
        mnemonic: "ulh",
        syntax: "ulh $rt, offset($rs)",
        summary: "Load a signed halfword from any address, aligned or not",
        expansion: "lb $at, offset+1($rs)\nlbu $rt, offset($rs)\nsll $at, $at, 8\nor $rt, $rt, $at",
        example: "ulh  $t0, 1($a0)       # signed halfword at $a0 + 1",
    },
    PseudoDoc {
        mnemonic: "ulh",
        syntax: "ulh $rt, label",
        summary: "Load a signed halfword from a possibly unaligned label",
        expansion: "lui $at, hi(label)\nori $at, $at, lo(label)\n# the base is $at, so $rt is loaded first:\nlbu $rt, 0($at)\nlb $at, 1($at)\nsll $at, $at, 8\nor $rt, $rt, $at",
        example: "        .data\nbytes:  .byte 0, 0x34, 0xff\n        .text\n        ulh  $t0, bytes+1      # $t0 = 0xffffff34 (sign-extended)",
    },
    PseudoDoc {
        mnemonic: "ulh",
        syntax: "ulh $rt, label($rs)",
        summary: "Load a signed halfword from a possibly unaligned label plus a register",
        expansion: "lui $at, hi(label)\nori $at, $at, lo(label)\nadd $at, $rs, $at\n# the base is $at, so $rt is loaded first:\nlbu $rt, 0($at)\nlb $at, 1($at)\nsll $at, $at, 8\nor $rt, $rt, $at",
        example: "        .data\nbytes:  .byte 0, 0x34, 0xff\n        .text\n        li   $t1, 1\n        ulh  $t0, bytes($t1)   # $t0 = 0xffffff34",
    },
    PseudoDoc {
        mnemonic: "ulhu",
        syntax: "ulhu $rt, offset($rs)",
        summary: "Load an unsigned halfword from any address, aligned or not",
        expansion: "lbu $at, offset+1($rs)\nlbu $rt, offset($rs)\nsll $at, $at, 8\nor $rt, $rt, $at",
        example: "ulhu $t0, 1($a0)       # unsigned halfword at $a0 + 1",
    },
    PseudoDoc {
        mnemonic: "ulhu",
        syntax: "ulhu $rt, label",
        summary: "Load an unsigned halfword from a possibly unaligned label",
        expansion: "lui $at, hi(label)\nori $at, $at, lo(label)\n# the base is $at, so $rt is loaded first:\nlbu $rt, 0($at)\nlbu $at, 1($at)\nsll $at, $at, 8\nor $rt, $rt, $at",
        example: "        .data\nbytes:  .byte 0, 0x34, 0xff\n        .text\n        ulhu $t0, bytes+1      # $t0 = 0x0000ff34",
    },
    PseudoDoc {
        mnemonic: "ulhu",
        syntax: "ulhu $rt, label($rs)",
        summary: "Load an unsigned halfword from a possibly unaligned label plus a register",
        expansion: "lui $at, hi(label)\nori $at, $at, lo(label)\nadd $at, $rs, $at\n# the base is $at, so $rt is loaded first:\nlbu $rt, 0($at)\nlbu $at, 1($at)\nsll $at, $at, 8\nor $rt, $rt, $at",
        example: "        .data\nbytes:  .byte 0, 0x34, 0xff\n        .text\n        li   $t1, 1\n        ulhu $t0, bytes($t1)   # $t0 = 0x0000ff34",
    },
    PseudoDoc {
        mnemonic: "ush",
        syntax: "ush $rt, offset($rs)",
        summary: "Store a halfword to any address, aligned or not ($rt ends up unchanged)",
        expansion: "sb $rt, offset($rs)\nrotr $rt, $rt, 8\nsb $rt, offset+1($rs)\nrotr $rt, $rt, 24",
        example: "ush  $t0, 1($a0)       # store the low halfword of $t0 at $a0 + 1",
    },
    PseudoDoc {
        mnemonic: "ush",
        syntax: "ush $rt, label",
        summary: "Store a halfword to a possibly unaligned label ($rt ends up unchanged)",
        expansion: "lui $at, hi(label)\nori $at, $at, lo(label)\nsb $rt, 0($at)\nrotr $rt, $rt, 8\nsb $rt, 1($at)\nrotr $rt, $rt, 24",
        example: "        .data\nbuf:    .space 4\n        .text\n        li   $t0, 0x1234\n        ush  $t0, buf+1        # bytes 34 12 at buf+1, buf+2",
    },
    PseudoDoc {
        mnemonic: "ush",
        syntax: "ush $rt, label($rs)",
        summary: "Store a halfword to a possibly unaligned label plus a register",
        expansion: "lui $at, hi(label)\nori $at, $at, lo(label)\nadd $at, $rs, $at\nsb $rt, 0($at)\nrotr $rt, $rt, 8\nsb $rt, 1($at)\nrotr $rt, $rt, 24",
        example: "        .data\nbuf:    .space 4\n        .text\n        li   $t0, 0x1234\n        li   $t1, 1\n        ush  $t0, buf($t1)     # bytes 34 12 at buf+1, buf+2",
    },
    // ---------------------------------------------------------------- doubleword pairs of integer registers
    PseudoDoc {
        mnemonic: "ld",
        syntax: "ld $rt, offset($rs)",
        summary: "Load two consecutive words into $rt and $rt+1 ($rt cannot be $ra)",
        expansion: "lw $rt, offset($rs)\nlw $rt+1, offset+4($rs)\n# (if $rs is $rt, the second load is done first so the base survives)",
        example: "ld   $t0, 0($a0)       # $t0 = word at $a0, $t1 = word at $a0 + 4",
    },
    PseudoDoc {
        mnemonic: "ld",
        syntax: "ld $rt, label",
        summary: "Load two consecutive words at a label into $rt and $rt+1 (also label+k or a 32-bit address)",
        expansion: "lui $at, hiadj(label)\nlw $rt, lo(label)($at)\nlui $at, hiadj(label+4)\nlw $rt+1, lo(label+4)($at)",
        example: "        .data\npair:   .word 1, 2\n        .text\n        ld   $t0, pair         # $t0 = 1, $t1 = 2",
    },
    PseudoDoc {
        mnemonic: "ld",
        syntax: "ld $rt, label($rs)",
        summary: "Load two consecutive words at a label plus a register into $rt and $rt+1 (also label+k($rs) or a 32-bit address($rs))",
        expansion: "lui $at, hiadj(label)\naddu $at, $at, $rs\nlw $rt, lo(label)($at)\nlui $at, hiadj(label+4)\naddu $at, $at, $rs\nlw $rt+1, lo(label+4)($at)\n# (if $rs is $rt, the second word is loaded first so the base survives)",
        example: "        .data\npairs:  .word 1, 2, 3, 4\n        .text\n        li   $t2, 8\n        ld   $t0, pairs($t2)   # $t0 = 3, $t1 = 4",
    },
    PseudoDoc {
        mnemonic: "sd",
        syntax: "sd $rt, offset($rs)",
        summary: "Store $rt and $rt+1 into two consecutive words ($rt cannot be $ra)",
        expansion: "sw $rt, offset($rs)\nsw $rt+1, offset+4($rs)",
        example: "sd   $t0, 0($sp)       # word at $sp = $t0, word at $sp + 4 = $t1",
    },
    PseudoDoc {
        mnemonic: "sd",
        syntax: "sd $rt, label",
        summary: "Store $rt and $rt+1 into two consecutive words at a label (also label+k or a 32-bit address)",
        expansion: "lui $at, hiadj(label)\nsw $rt, lo(label)($at)\nlui $at, hiadj(label+4)\nsw $rt+1, lo(label+4)($at)",
        example: "        .data\npair:   .word 0, 0\n        .text\n        li   $t0, 1\n        li   $t1, 2\n        sd   $t0, pair         # pair = 1, 2",
    },
    PseudoDoc {
        mnemonic: "sd",
        syntax: "sd $rt, label($rs)",
        summary: "Store $rt and $rt+1 into two consecutive words at a label plus a register (also label+k($rs) or a 32-bit address($rs))",
        expansion: "lui $at, hiadj(label)\naddu $at, $at, $rs\nsw $rt, lo(label)($at)\nlui $at, hiadj(label+4)\naddu $at, $at, $rs\nsw $rt+1, lo(label+4)($at)",
        example: "        .data\npairs:  .word 0, 0, 0, 0\n        .text\n        li   $t0, 1\n        li   $t1, 2\n        li   $t2, 8\n        sd   $t0, pairs($t2)   # pairs[2] = 1, pairs[3] = 2",
    },
    // ---------------------------------------------------------------- FPU register pair moves
    PseudoDoc {
        mnemonic: "mfc1.d",
        syntax: "mfc1.d $rt, $fs",
        summary: "Copy the raw bits of a double register pair into $rt and $rt+1 ($fs even)",
        expansion: "mfc1 $rt, $fs\nmfc1 $rt+1, $fs+1",
        example: "mfc1.d $t0, $f2        # $t0 = low word, $t1 = high word of $f2/$f3",
    },
    PseudoDoc {
        mnemonic: "mtc1.d",
        syntax: "mtc1.d $rt, $fs",
        summary: "Copy $rt and $rt+1 into a double register pair as raw bits ($fs even)",
        expansion: "mtc1 $rt, $fs\nmtc1 $rt+1, $fs+1",
        example: "mtc1.d $t0, $f2        # $f2 = $t0 (low word), $f3 = $t1 (high word)",
    },
];

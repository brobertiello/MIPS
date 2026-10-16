//! Error reporting: every error kind, beginner-friendly messages, line and
//! column information, and continuing past bad statements.

use super::{errs, messages, one_error};
use crate::program::Severity;

#[test]
fn unknown_instruction_with_suggestion() {
    let d = errs("nop\n   addd $t0, $t1, $t2");
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].message, "unknown instruction 'addd' - did you mean 'add'?");
    assert_eq!(d[0].loc.line, 2);
    assert_eq!(d[0].column, Some(4));
    assert_eq!(d[0].severity, Severity::Error);
    assert_eq!(one_error("lii $t0, 4"), "unknown instruction 'lii' - did you mean 'li'?");
    assert_eq!(
        one_error("mov $t0, $t1"),
        "unknown instruction 'mov' - did you mean 'move'? (to load a constant use 'li')"
    );
    assert_eq!(one_error("frobnicate $t0"), "unknown instruction 'frobnicate'");
    assert!(one_error("main\nnop").contains("add a ':' after it"));
}

#[test]
fn words_from_other_assembly_languages_get_mips_advice() {
    // Plain edit distance would suggest unrelated instructions here
    // (exit -> ext, push -> ush, ret -> rem, inc -> ins, end -> and).
    assert_eq!(
        one_error("exit"),
        "unknown instruction 'exit' - if 'exit' is meant to be a label, add a ':' after it; to end the program use \
         'li $v0, 10' followed by 'syscall'"
    );
    assert_eq!(
        one_error("end"),
        "unknown instruction 'end' - if 'end' is meant to be a label, add a ':' after it; to end the program use \
         'li $v0, 10' followed by 'syscall'"
    );
    assert_eq!(one_error("ret"), "unknown instruction 'ret' - to return from a function use 'jr $ra'");
    assert_eq!(
        one_error("push $s0"),
        "unknown instruction 'push' - MIPS has no push: use 'addi $sp, $sp, -4' followed by 'sw $s0, 0($sp)'"
    );
    assert_eq!(
        one_error("pop $s0"),
        "unknown instruction 'pop' - MIPS has no pop: use 'lw $s0, 0($sp)' followed by 'addi $sp, $sp, 4'"
    );
    assert_eq!(one_error("inc $t3"), "unknown instruction 'inc' - to add 1 use 'addi $t3, $t3, 1'");
    assert_eq!(one_error("DEC $t3"), "unknown instruction 'DEC' - to subtract 1 use 'addi $t3, $t3, -1'");
    assert!(one_error("call foo").contains("use 'jal label'"));
    assert!(one_error("cmp $t0, $t1").contains("MIPS has no compare instruction"));
    assert!(one_error("jmp foo").contains("did you mean 'j'?"));
    assert!(!one_error("exit 0").contains("label"));
}

#[test]
fn suggestions_are_not_unrelated_near_misses() {
    // A one-letter word is never a typo of another one-letter instruction.
    assert_eq!(one_error("x $t0"), "unknown instruction 'x'");
    // Without operands, a word is more likely a label missing its ':' than
    // a misspelt instruction that needs operands...
    assert_eq!(
        one_error("sum\nnop"),
        "unknown instruction 'sum' (if 'sum' is meant to be a label, add a ':' after it)"
    );
    // ...but instructions that take no operands are still suggested.
    assert_eq!(one_error("syscal"), "unknown instruction 'syscal' - did you mean 'syscall'?");
    assert_eq!(one_error("sum $t0, $t1, $t2"), "unknown instruction 'sum' - did you mean 'sub'?");
    // Labels: 'z' is not a likely typo of 'q'.
    assert_eq!(one_error("j q\nz: nop"), "label 'q' is not defined");
    assert_eq!(one_error("j L1\nL2: nop"), "label 'L1' is not defined - did you mean 'L2'?");
}

#[test]
fn undefined_labels() {
    let d = errs("j loop");
    assert_eq!(d[0].message, "label 'loop' is not defined");
    assert_eq!(d[0].column, Some(3));
    assert_eq!(one_error("Loop: nop\nj loop"), "label 'loop' is not defined - did you mean 'Loop'?");
    assert_eq!(
        one_error("la $a0, mesage\n.data\nmessage: .asciiz \"x\""),
        "label 'mesage' is not defined - did you mean 'message'?"
    );
    assert_eq!(one_error(".data\n.word nowhere"), "label 'nowhere' is not defined");
    assert!(one_error("add t0, $t1, $t2").contains("did you mean '$t0'"));
}

#[test]
fn bad_registers() {
    let d = errs("add $t10, $t1, $t2");
    assert_eq!(d[0].message, "'$t10' is not a register");
    assert_eq!(d[0].column, Some(5));
    assert_eq!(one_error("lw $t0, 4($x)"), "'$x' is not a register");
    assert_eq!(one_error("mtc1 $t0, $f32"), "'$f32' is not a register");
    assert!(one_error("lw $t0, 4($f2)").contains("base address register"));
    assert!(one_error("add $f0, $f1, $f2").contains("use 'add.s' or 'add.d'"));
    assert!(one_error("add.s $t0, $f1, $f2").contains("needs a $f register"));
    assert!(one_error("mfc0 $t0, $status").contains("not a register"));
    assert!(one_error("mfc0 $t0, $t5").contains("is not a coprocessor 0 register"));
}

#[test]
fn immediate_range_errors() {
    assert_eq!(
        one_error("lui $t0, 70000"),
        "immediate 70000 does not fit in 16 bits ('lui' takes 0 to 65535; use li for 32-bit values)"
    );
    assert!(one_error("teqi $t0, 40000").contains("does not fit in 16 bits"));
    assert!(one_error("sll $t0, $t1, 32").contains("shift amount 32 is out of range (0 to 31)"));
    assert!(one_error("rol $t0, $t1, -1").contains("rotate amount -1 is out of range"));
    assert!(one_error("syscall 0x100000").contains("code 1048576 is out of range"));
    assert!(one_error("c.eq.s 8, $f0, $f1").contains("condition code 8 is out of range (0 to 7)"));
    assert!(one_error("ext $t0, $t1, 30, 4").contains("at most 32"));
    assert!(one_error("ins $t0, $t1, 0, 0").contains("field size 0 is out of range (1 to 32)"));
    assert!(one_error("li $t0, 0x100000000").contains("does not fit in 32 bits"));
    assert!(one_error("div $t0, $t1, 0").contains("division by zero"));
    assert!(one_error("li $t0, 1/0").contains("division by zero"));
}

#[test]
fn data_range_errors() {
    assert_eq!(one_error(".data\n.byte 256"), "value 256 does not fit in a byte (-128 to 255)");
    assert_eq!(one_error(".data\n.byte -129"), "value -129 does not fit in a byte (-128 to 255)");
    assert_eq!(one_error(".data\n.half 65536"), "value 65536 does not fit in a halfword (-32768 to 65535)");
    assert!(one_error(".data\n.word 0x100000000").contains("does not fit in a word"));
    assert!(one_error(".data\nx: .half x").contains("does not fit in a halfword"));
    assert!(one_error(".data\n.float 1e40").contains("too large for a single-precision float"));
    // Literals beyond the double range used to become Infinity silently.
    for src in [".data\n.float 1e400", "li.s $f0, 1e400", ".data\n.float -1e309", "li.s $f0, -1e400"] {
        assert!(one_error(src).contains("is too large for a single-precision float"), "{src}");
    }
    assert_eq!(
        one_error(".data\n.double 1e309"),
        "1e309 is too large for a double (the largest is about 1.7976931348623157E308)"
    );
    assert!(one_error("li.d $f0, -1e309").contains("-1e309 is too large for a double"));
    assert!(one_error(".data\n.double 1.5, 2e400:3").contains("2e400 is too large for a double"));
    assert!(one_error(".data\n.float abc").contains("not a valid floating-point number"));
    assert!(one_error(".data\n.word 1:0").contains("repeat count 0 must be at least 1"));
    assert!(one_error(".data\n.space -1").contains("can't be negative"));
    assert!(one_error(".data\n.space x\nx:").contains("must be a constant"));
    assert!(one_error(".data\n.asciiz 5").contains("expects strings in double quotes"));
    assert!(one_error(".data\n.align 4").contains("use 0, 1, 2 or 3"));
    assert!(one_error(".data\n.word").contains("needs at least one value"));
    assert!(one_error(".data\n.word 0:100000000").contains("the limit is 64 MiB"));
    assert!(one_error(".data\n.word 0:9223372036854775807, 1:9223372036854775807").contains("the limit is 64 MiB"));
    assert!(one_error(".data\n.double 0:9223372036854775807").contains("the limit is 64 MiB"));
    assert!(one_error(".text\n.word 0:0x7fffffffffffffff").contains("the limit is 4 MiB"));
    // The program-wide limit is reported once, not for every directive.
    assert!(one_error(".data\n.word 0:10000000\n.word 0:10000000\n.word 0:10000000").contains("the limit is 64 MiB"));
    assert!(one_error(".data\n.space 0x7fffffffffffffff").contains("does not fit in the .data segment"));
    assert!(one_error(".extern big 0x7fffffffffffffff").contains("is full"));
}

#[test]
fn huge_values_do_not_overflow() {
    assert!(one_error("lw $t0, 0x7fffffffffffffff($t1)").contains("does not fit in 32 bits"));
    assert!(one_error("ulw $t0, 0x7fffffffffffffff").contains("does not fit in 32 bits"));
    assert!(one_error("ld $t0, 0x7fffffffffffffff").contains("does not fit in 32 bits"));
    assert!(one_error("beq $t0, $t1, 0x7fffffffffffffff").contains("not a valid address"));
    assert!(one_error("li $t0, -0x7fffffffffffffff - 1").contains("does not fit in 32 bits"));
    assert!(one_error("subi $t0, $t1, -0x7fffffffffffffff - 1").contains("does not fit in 32 bits"));
}

#[test]
fn branch_and_jump_range_errors() {
    let m = one_error("beq $t0, $t1, far\n.text 0x00500000\nfar: nop");
    assert!(m.starts_with("branch target 'far' (0x00500000) is too far away"), "{m}");
    let m = one_error("j 0x10000000");
    assert!(m.contains("outside the 256 MB region"), "{m}");
    let m = one_error("beq $t0, $t1, 0x00400002");
    assert!(m.contains("not word-aligned"), "{m}");
    let m = one_error("j -4");
    assert!(m.contains("not a valid address"), "{m}");
    // Within range is fine, including the extremes.
    let p = super::asm("b far\n.text 0x00420000\nfar: b back\n.text 0x00400004\nback: nop");
    assert_eq!(p.text.len(), 3);
    assert_eq!(p.text[0].word & 0xFFFF, 0x7FFF);
    let p = super::asm(".text 0x00420004\nb back\n.text 0x00400008\nback: nop");
    assert_eq!(p.text[1].word & 0xFFFF, 0x8000);
    assert!(one_error(".text 0x00420008\nb back\n.text 0x00400008\nback: nop").contains("too far away"));
}

#[test]
fn even_register_checks() {
    assert!(one_error("add.d $f1, $f2, $f4").contains("'$f1' is an odd-numbered register"));
    assert!(one_error("add.d $f0, $f3, $f4").contains("'$f3'"));
    assert!(one_error("mul.d $f0, $f2, $f5").contains("'$f5'"));
    assert!(one_error("ldc1 $f1, 0($t0)").contains("odd-numbered"));
    assert!(one_error("l.d $f3, 0($t0)").contains("odd-numbered"));
    assert!(one_error("cvt.s.d $f0, $f1").contains("odd-numbered"));
    assert!(one_error("cvt.d.s $f1, $f0").contains("odd-numbered"));
    assert!(one_error("c.eq.d $f1, $f2").contains("odd-numbered"));
    assert!(one_error("li.d $f1, 1.0").contains("odd-numbered"));
    assert!(one_error("mfc1.d $t0, $f1").contains("odd-numbered"));
    // Single precision and conversions to doubles from words are fine.
    super::asm("add.s $f1, $f3, $f5\ncvt.d.w $f2, $f1\ncvt.s.d $f1, $f2");
}

#[test]
fn register_pairs() {
    assert!(one_error("ld $ra, 0($t0)").contains("register pair"));
    assert!(one_error("mtc1.d $ra, $f0").contains("register pair"));
}

#[test]
fn wrong_operands() {
    assert_eq!(
        one_error("add $t0, $t1"),
        "'add' expects 3 operands, but 2 were given (usage: 'add $rd, $rs, $rt' or 'add $rd, $rs, imm')"
    );
    assert_eq!(
        one_error("syscall $t0, 5"),
        "'syscall' expects 0 or 1 operands, but 2 were given (usage: 'syscall' or 'syscall code')"
    );
    assert_eq!(one_error("nop $t0"), "'nop' expects no operands, but 1 was given (usage: 'nop')");
    assert_eq!(one_error("jr"), "'jr' expects 1 operand, but none were given (usage: 'jr $rs')");
    let m = one_error("addi $t0, $t1, $t2");
    assert!(m.starts_with("operand 3 of 'addi' must be a number or label, but '$t2' is an integer register"), "{m}");
    assert!(one_error("sll $t0, $t1, $t2").contains("use 'sllv'"));
    assert!(one_error("sllv $t0, $t1, 4").contains("use 'sll'"));
    assert!(one_error("j $ra").contains("use 'jr'"));
    assert!(one_error("jal $t9").contains("use 'jalr'"));
    assert!(one_error("li $t0, $t1").contains("use 'move'"));
    assert!(one_error("lw $t0, $t1").contains("did you mean '($t1)'?"));
    // A base register without its '$', or without its ')'.
    let d = errs("sw $ra, 0(sp)");
    assert_eq!(d[0].message, "'sp' is not a register - did you mean '$sp'? (registers start with '$')");
    assert_eq!(d[0].column, Some(11));
    assert_eq!(one_error("lw $t0, 4(t1)"), "'t1' is not a register - did you mean '$t1'? (registers start with '$')");
    assert!(one_error("lw $t0, label(fp)\nlabel:").contains("did you mean '$fp'?"));
    let d = errs("lw $t0, 4($t1");
    assert_eq!(d[0].message, "missing ')' after the base register '$t1'");
    assert_eq!(d[0].column, Some(10));
    assert_eq!(one_error("sw $t0, ($sp"), "missing ')' after the base register '$sp'");
    // A parenthesised label stays an expression.
    super::asm("li $t0, -(sp)\n.data\nsp: .word 0");
    assert!(one_error("lw 4($t0), $t1").contains("operand 1 of 'lw'"));
    assert!(one_error("li.s $f0, x").contains("not a valid floating-point number"));
    assert!(one_error("add $t0, $t1, 1.5").contains("floating-point number 1.5 can't be used here"));
    assert!(one_error("li $t0, \"str\"").contains("can't be used"));
}

#[test]
fn label_errors() {
    assert_eq!(one_error("x: nop\nx: nop"), "label 'x' is already defined on line 1");
    assert_eq!(one_error("add: nop"), "'add' is an instruction name and can't be used as a label");
    assert_eq!(one_error("B: nop"), "'B' is an instruction name and can't be used as a label");
    assert_eq!(one_error("$t0: nop"), "'$t0' is a register name and can't be used as a label");
    assert_eq!(one_error(".text: nop"), "'.text' is a directive, not a label - remove the ':' after it");
    assert_eq!(one_error(".word: nop"), "'.word' is a directive, not a label - remove the ':' after it");
    assert!(one_error(".eqv N 1\nN: nop").contains("already defined with '.eqv'"));
    assert!(one_error(".extern x 4\nx: nop").contains("already defined"));
}

#[test]
fn segment_directive_with_a_colon_still_switches_segments() {
    // One error per slip, and no follow-up "put data after a '.data'
    // directive" for the lines below.
    let d = errs(".data:\nmsg: .asciiz \"hi\"\n.text:\nmain: li $v0, 4\nla $a0, msg");
    let errors: Vec<(u32, &str)> =
        d.iter().filter(|d| d.is_error()).map(|d| (d.loc.line, d.message.as_str())).collect();
    assert_eq!(
        errors,
        [
            (1, "'.data' is a directive, not a label - remove the ':' after it"),
            (3, "'.text' is a directive, not a label - remove the ':' after it"),
        ]
    );
    assert_eq!(d[0].column, Some(1));
    // Also between other labels, and before a statement on the same line.
    assert_eq!(
        messages("before: .kdata: after: .word 1\n.ktext: nop"),
        [
            "'.kdata' is a directive, not a label - remove the ':' after it",
            "'.ktext' is a directive, not a label - remove the ':' after it"
        ]
    );
}

#[test]
fn eqv_errors() {
    assert!(one_error(".eqv N 1\n.eqv N 2").contains("already defined by '.eqv' on line 1"));
    assert!(one_error(".eqv $t0 1").contains("is a register"));
    assert!(one_error(".eqv add 1").contains("instruction name"));
    assert!(one_error(".eqv N").contains("needs a value"));
    assert!(one_error(".eqv").contains("needs a name and a value"));
}

#[test]
fn segment_errors() {
    assert_eq!(
        one_error(".data\nadd $t0, $t1, $t2"),
        "instructions can't go in the .data segment - add '.text' before your code"
    );
    assert!(one_error(".byte 1").contains("can't be used in the .text segment"));
    assert!(one_error(".ktext\n.asciiz \"x\"").contains("can't be used in the .ktext segment"));
    assert!(one_error(".kdata\nnop").contains(".kdata segment"));
    assert!(one_error(".text 0x10010000").contains("outside the .text segment"));
    assert!(one_error(".text 0x00400002").contains("multiple of 4"));
    assert!(one_error(".data 0x00400000").contains("outside the .data segment"));
    assert!(one_error(".ktext 0x00400000").contains("outside the .ktext segment"));
    assert!(one_error(".text label\nlabel:").contains("must be a constant"));
    assert!(one_error(".data\n.space 0x70000000").contains("does not fit in the .data segment"));
    assert!(one_error("nop\n.text 0x00400000\nnop").contains("overlaps code from line 1"));
}

#[test]
fn directive_errors() {
    assert_eq!(one_error(".wrod 5"), "unknown directive '.wrod' - did you mean '.word'?");
    // '.ascii' (no terminating zero) must not win a tie against '.asciiz'.
    assert_eq!(one_error(".data\n.asciia \"x\""), "unknown directive '.asciia' - did you mean '.asciiz'?");
    assert_eq!(
        one_error(".data\n.string \"x\""),
        "unknown directive '.string' - did you mean '.asciiz'? (it stores the string followed by a zero byte)"
    );
    assert_eq!(one_error(".frobnicate"), "unknown directive '.frobnicate'");
    assert!(one_error(".globl $t0").contains("expects label names"));
    assert!(one_error(".extern x").contains("needs a name and a size"));
    assert!(one_error(".extern x 0").contains("must be at least 1"));
    assert!(one_error(".extern big 0x10001").contains("is full"));
    assert!(one_error(".data 1, 2").contains("takes one value"));
}

#[test]
fn lexical_errors() {
    assert!(one_error("li $t0, 12abc").contains("'12abc' is not a valid number"));
    assert!(one_error(".data\n.asciiz \"abc").contains("missing its closing"));
    assert!(one_error("li $t0, 'ab'").contains("more than one character"));
    assert!(one_error("li $t0, 1 @ 2").contains("unexpected character '@'"));
    assert!(one_error("nop; nop").contains("own line"));
    assert!(one_error(".data\n.asciiz \"\\q\"").contains("unknown escape sequence"));
    assert!(one_error("li $t0, (1 + 2").contains("missing ')'"));
    assert!(one_error("add $t0,, $t1").contains("missing operand"));
}

#[test]
fn all_errors_are_reported_sorted_with_locations() {
    let src = "addd $t0, $t1, $t2\nnop\nj nowhere\n.data\n.byte 300\n.text\nlw $t0, 4($t9x)\nadd $t10, $t1, $t2";
    let d = errs(src);
    let lines: Vec<u32> = d.iter().map(|d| d.loc.line).collect();
    assert_eq!(lines, [1, 3, 5, 7, 8], "{d:#?}");
    assert!(d.iter().all(|d| d.is_error() && d.column.is_some()));
    // Pass-2 errors (undefined labels) are merged in order.
    let d = errs("j a\nj b\naddd\nj c");
    let lines: Vec<u32> = d.iter().map(|d| d.loc.line).collect();
    assert_eq!(lines, [1, 2, 3, 4]);
}

#[test]
fn failure_returns_warnings_too() {
    let d = errs(".globl nothing\naddd");
    assert_eq!(d.len(), 2);
    assert_eq!(d[0].severity, Severity::Warning);
    assert_eq!(d[1].severity, Severity::Error);
}

#[test]
fn messages_helper_counts_only_errors() {
    assert_eq!(messages(".ent x\nfoo $t0").len(), 1);
}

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
    // 'sum' is not 'sub' (the opposite).
    assert_eq!(
        one_error("sum $t0, $t1, $t2"),
        "unknown instruction 'sum' - to add use 'add' (e.g. 'add $t0, $t1, $t2')"
    );
    // Labels: 'z' is not a likely typo of 'q'.
    assert_eq!(one_error("j q\nz: nop"), "label 'q' is not defined");
    assert_eq!(one_error("j L1\nL2: nop"), "label 'L1' is not defined - did you mean 'L2'?");
}

#[test]
fn suggestions_fit_the_operands_written() {
    // Swapped letters are one edit; 'beq' is listed before 'bne'.
    assert_eq!(crate::assembler::edit_distance("bqe", "beq"), 1);
    assert_eq!(crate::assembler::edit_distance("abc", "abc"), 0);
    assert_eq!(crate::assembler::edit_distance("ca", "abc"), 3);
    assert_eq!(crate::assembler::edit_distance("Lw", "wl"), 1);
    assert_eq!(one_error("x: bqe $t0, $t1, x"), "unknown instruction 'bqe' - did you mean 'beq'?");
    assert_eq!(one_error("lw.s $f0, 0($t0)"), "unknown instruction 'lw.s' - did you mean 'l.s'?");
    // Near misses whose operands don't fit are not suggested.
    assert_eq!(
        one_error("read $t0"),
        "unknown instruction 'read' - to read input, put a service number in $v0 and use 'syscall' (e.g. 'li $v0, 5' reads an integer into $v0)"
    );
    assert_eq!(one_error("done $t0"), "unknown instruction 'done'");
    assert_eq!(one_error("sti $t0, 0($t0)"), "unknown instruction 'sti'");
}

#[test]
fn foreign_mnemonics_get_mips_advice() {
    let advice = |src: &str| {
        let m = one_error(src);
        assert!(!m.contains("did you mean '") || m.contains("did you mean 'j'"), "{src}: {m}");
        m
    };
    assert!(advice("shl $t0, $t0, 2").contains("use 'sll' (e.g. 'sll $t0, $t0, 2')"));
    assert!(advice("sal $t1, $t1, 2").contains("use 'sll'"));
    assert!(advice("shr $t0, $t0, 1").contains("use 'srl'"));
    assert!(advice("sar $t0, $t0, 1").contains("use 'sra'"));
    assert!(advice("x: bra x").contains("'b label'"));
    assert!(advice("x: br x").contains("'b label'"));
    assert!(advice("x: jz $t0, x").contains("'beqz $t0, label'"));
    assert!(advice("x: jnz $t2, x").contains("'bnez $t2, label'"));
    assert!(advice("x: jge x").contains("'bge $t0, $t1, label'"));
    assert!(advice("x: bl x").contains("'jal label'"));
    assert!(advice("int 0x80").contains("'syscall'"));
    assert!(advice("test $t0, $t1").contains("MIPS has no compare instruction"));
    assert!(advice("test").starts_with("unknown instruction 'test' - if 'test' is meant to be a label"));
    assert!(advice("ldr $t0, 0($t1)").contains("use 'lw'"));
    assert!(advice("str $t0, 0($t1)").contains("use 'sw'"));
    assert!(advice("lea $t0, 0($t1)").contains("use 'la'"));
    assert_eq!(advice("incr $s1"), "unknown instruction 'incr' - to add 1 use 'addi $s1, $s1, 1'");
    assert_eq!(advice("decr $s1"), "unknown instruction 'decr' - to subtract 1 use 'addi $s1, $s1, -1'");
    assert!(advice("mod $t0, $t1, $t2").contains("use 'rem'"));
    assert!(advice("print $a0").contains("'li $v0, 4'"));
    // Directives from other assemblers.
    assert_eq!(one_error(".data\n.int 4"), "unknown directive '.int' - use '.word' for 32-bit integers");
    assert_eq!(one_error(".data\n.long 4"), "unknown directive '.long' - use '.word' for 32-bit integers");
    assert_eq!(one_error(".data\n.short 4"), "unknown directive '.short' - use '.half' for 16-bit integers");
    assert!(one_error(".data\n.balign 4").contains("'.align n', which aligns to 2^n bytes"));
    assert!(one_error(".data\n.skip 8").contains("'.space n'"));
    assert!(one_error(".equ N, 4").contains("'.eqv NAME value'"));
    assert!(one_error(".bss").contains("after '.data'"));
}

#[test]
fn directives_without_their_dot() {
    // In any segment: not "instructions can't go in the .data segment".
    let d = errs(".data\narr: word 1, 2\nmsg: asciiz \"hi\"\n.text\nspace 4\ndata\n.data");
    let m: Vec<&str> = d.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(
        m,
        [
            "unknown instruction 'word' - did you mean the directive '.word'? (directives start with '.')",
            "unknown instruction 'asciiz' - did you mean the directive '.asciiz'? (directives start with '.')",
            "unknown instruction 'space' - did you mean the directive '.space'? (directives start with '.')",
            "unknown instruction 'data' - did you mean the directive '.data'? (directives start with '.')",
        ]
    );
    assert_eq!(d[0].column, Some(6));
    // A label written with a space.
    assert_eq!(
        one_error(".data\nmy label: .word 1"),
        "unknown instruction 'my' - labels can't contain spaces: write 'my_label:' (or 'mylabel:')"
    );
    // Real instructions in .data still get the segment advice.
    assert!(one_error(".data\nli $t0, 1").starts_with("instructions can't go in the .data segment"));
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
    let m = one_error("j 0x80000180");
    assert!(m.contains("outside the 256 MB region"), "{m}");
    let m = one_error("j 0x10000000");
    assert_eq!(
        m,
        "jump target 0x10000000 is in the .extern segment, not in code - branches and jumps must go to \
         instructions in .text (or .ktext)"
    );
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
fn branches_and_jumps_to_data_labels() {
    // Not "use 'j' for long jumps": 'j' can't reach data either.
    let d = errs(".data\nd: .word 0\n.text\nbeq $t0, $t0, d");
    assert_eq!(
        d[0].message,
        "branch target 'd' (0x10010000) is in the .data segment, not in code - branches and jumps must go to \
         instructions in .text (or .ktext)"
    );
    assert_eq!(d[0].column, Some(15));
    assert!(
        one_error(".data\nd: .word 0\n.text\nj d").starts_with("jump target 'd' (0x10010000) is in the .data segment")
    );
    assert!(one_error(".data\nd: .word 0\n.text\njal d").contains("not in code"));
    assert!(one_error(".kdata\nk: .word 0\n.text\nbnez $t0, k").contains("is in the .kdata segment"));
    assert!(one_error(".extern e 4\n.text\nb e").contains("is in the .extern segment"));
    assert!(one_error("li $t0, 1\nbeq $t0, $zero, 0x7ffff000").contains("is in the stack"));
    // Numeric targets that can be encoded are taken as written (a disassembly
    // reassembles), and code labels in .ktext are fine.
    super::asm("beq $t0, $t1, 0x003ffff4");
    super::asm(".ktext\nh: nop\nb h");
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
    super::asm("la $t0, -(sp)\n.data\nsp: .word 0");
    assert!(one_error("lw 4($t0), $t1").contains("operand 1 of 'lw'"));
    assert!(one_error("li.s $f0, x").contains("not a valid floating-point number"));
    assert!(one_error("add $t0, $t1, 1.5").contains("floating-point number 1.5 can't be used here"));
    assert!(one_error("li $t0, \"str\"").contains("can't be used"));
}

#[test]
fn swapped_and_misplaced_fp_registers() {
    assert_eq!(
        one_error("mtc1 $f0, $t0"),
        "operand 1 of 'mtc1' must be an integer register (like $t0), but '$f0' is a floating-point register - the \
         operands look swapped: 'mtc1 $rt, $fs' copies integer register $rt into $fs, so write 'mtc1 $t0, $f0' \
         (usage: 'mtc1 $rt, $fs')"
    );
    assert!(
        one_error("mfc1 $f2, $v0")
            .contains("'mfc1 $rt, $fs' copies $fs into integer register $rt, so write 'mfc1 $v0, $f2'")
    );
    assert!(one_error("mtc1.d $f2, $t0").contains("so write 'mtc1.d $t0, $f2'"));
    assert!(one_error("move $f0, $f2").contains("use 'mov.s' (or 'mov.d' for a double)"));
    assert!(one_error("move $f0, $t1").contains("use 'mtc1 $t1, $f0'"));
    assert!(one_error("move $t1, $f0").contains("use 'mfc1 $t1, $f0'"));
    assert!(one_error("lw $f0, 0($sp)").contains("use 'lwc1' (or 'l.s')"));
    assert!(one_error("sw $f0, 0($sp)").contains("use 'swc1' (or 's.s')"));
    assert!(one_error("li $f0, 5").contains("use 'li.s' or 'li.d'"));
}

#[test]
fn label_errors() {
    assert_eq!(one_error("x: nop\nx: nop"), "label 'x' is already defined on line 1");
    assert_eq!(one_error("B: nop\nB: nop"), "label 'B' is already defined on line 1");
    assert_eq!(one_error("$t0: nop"), "'$t0' is a register name and can't be used as a label");
    assert_eq!(one_error(".text: nop"), "'.text' is a directive, not a label - remove the ':' after it");
    assert_eq!(one_error(".word: nop"), "'.word' is a directive, not a label - remove the ':' after it");
    assert!(one_error(".eqv N 1\nN: nop").contains("already defined with '.eqv'"));
    assert!(one_error(".extern x 4\nx: nop").contains("already defined"));
}

#[test]
fn directive_written_as_a_label_is_one_error() {
    // The rest of the line is the directive's operands: no follow-up error
    // (and no advice to *add* a ':').
    for (src, directive) in [
        (".globl: main\nmain: nop", ".globl"),
        (".data\n.word: 7", ".word"),
        (".data\n.asciiz: \"hi\"", ".asciiz"),
        (".eqv: X 5\nli $t0, X", ".eqv"),
        (".data:\n.word 1", ".data"),
    ] {
        assert_eq!(
            one_error(src),
            format!("'{directive}' is a directive, not a label - remove the ':' after it"),
            "{src}"
        );
    }
    // ...and it does what the directive does.
    let d = errs(".data\nx: .word: 7, 8\n.text\nlw $t0, x");
    assert_eq!(d.len(), 1, "{d:?}");
    let d = errs(".macro: twice(%r)\nadd %r, %r, %r\n.end_macro:\ntwice($t0)");
    let m: Vec<(u32, &str)> = d.iter().map(|d| (d.loc.line, d.message.as_str())).collect();
    assert_eq!(
        m,
        [
            (1, "'.macro' is a directive, not a label - remove the ':' after it"),
            (3, "'.end_macro' is a directive, not a label - remove the ':' after it"),
        ]
    );
}

#[test]
fn labels_may_be_named_after_instructions() {
    // As in MARS: matrices A, B, C; the quadratic formula's a, b, c; abs:, div:.
    let src = "
        .data
A:      .word 1, 2
B:      .word 9, 8
b:      .double -3.0
li:     .word 2
        .text
main:   la   $t0, A
        lw   $t3, B($zero)
        lw   $t4, li
        l.d  $f4, b
        jal  abs
        b    done
abs:    abs  $v0, $a0
        jr   $ra
div:    div  $t0, $t1, $t2
done:   b    b2
b2:     nop
";
    let p = super::asm(src);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    assert_eq!(super::sym(&p, "B"), 0x1001_0008);
    assert_eq!(super::sym(&p, "b"), 0x1001_0010);
    assert_eq!(super::sym(&p, "li"), 0x1001_0018);
    let dis = super::dis(&p);
    // `b done` is the branch pseudo-instruction, `jal abs` calls the label.
    assert!(dis.contains(&format!("jal 0x{:08x}", super::sym(&p, "abs"))), "{dis:?}");
    assert!(dis.contains(&format!("beq $zero, $zero, 0x{:08x}", super::sym(&p, "done"))), "{dis:?}");
    // `b: ...` defines a label, `b b` branches to it, `.word B` stores it.
    let p = super::asm("b: nop\nb b\nB: .word B");
    assert_eq!(super::dis(&p)[1], "beq $zero, $zero, 0x00400000");
    assert_eq!(p.text[2].word, 0x0040_0008);
    // In a macro body the local label is renamed per expansion, the
    // mnemonic of the same name is not.
    let p = super::asm(".macro spin\nb: nop\nb b\n.end_macro\nspin\nspin");
    assert_eq!(super::dis(&p), ["nop", "beq $zero, $zero, 0x00400000", "nop", "beq $zero, $zero, 0x00400008"]);
    // Register names are still not labels.
    assert_eq!(one_error("$t1: nop\nj main\nmain: nop"), "'$t1' is a register name and can't be used as a label");
}

#[test]
fn labels_are_not_integer_immediates() {
    // `li $t1, len` loads the address, not the value stored there (MARS
    // rejects it too).
    let src = ".data\nlen: .word 3\n.text\nli $t1, len";
    let d = errs(src);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(
        d[0].message,
        "'len' is a label (an address): use la to load its address, or lw to load the word stored there"
    );
    assert_eq!((d[0].loc.line, d[0].column), (4, Some(9)));
    for line in [
        "addi $t2, $zero, len",
        "ori $t0, $t0, len",
        "add $t0, $t1, len",
        "subi $t0, $t1, len",
        "mul $t0, $t1, len",
        "div $t0, $t1, len",
        "seq $t0, $t1, len",
        "beq $t0, len, len",
        "blt $t0, len, len",
        "sll $t0, $t1, len",
        "lui $t0, len",
        "teqi $t0, len",
        "syscall len",
        "andi $t0, len",
    ] {
        let m = messages(&format!(".data\nlen: .word 3\n.text\n{line}"));
        assert_eq!(m.len(), 1, "{line}: {m:?}");
        assert!(m[0].starts_with("'len' is a label (an address)"), "{line}: {m:?}");
    }
    assert_eq!(
        one_error(".data\nlen: .word 3\n.text\nli $t0, len + 4"),
        "'len + 4' is an address (it uses the label 'len'): use la to load an address, or lw to load the word \
         stored there"
    );
    // Addresses where addresses belong, and constants made from labels.
    let p = super::asm(
        ".data\nstart: .word 1, 2, 3\nend:\n.text\nla $t0, start\nlw $t1, start\nlw $t1, start+4($t0)\n\
         li $t2, end - start\naddi $t3, $zero, (end - start) / 4\nbeq $t0, $t1, next\nnext: nop\n.data\n.word start",
    );
    assert!(p.diagnostics.is_empty());
    // An undefined name is reported as undefined.
    assert_eq!(one_error("li $t0, nowhere"), "label 'nowhere' is not defined");
}

#[test]
fn at_used_where_the_expansion_needs_it() {
    let ok = |line: &str| {
        super::asm(&format!(".data\nlab: .word 0, 0\n.text\n{line}"));
    };
    let bad = |line: &str| {
        let d = errs(&format!(".data\nlab: .word 0, 0\n.space 40000\nfar: .word 0\n.text\n{line}"));
        assert_eq!(d.len(), 1, "{line}: {d:?}");
        assert!(d[0].message.contains("needs $at as a scratch register"), "{line}: {}", d[0].message);
        d[0].clone()
    };
    // The base register of a long address.
    let d = bad("lw $t0, 40000($at)");
    assert_eq!(
        d.message,
        "'lw' can't use '$at' as the base register here: with this offset its expansion needs $at as a scratch \
         register - use another register"
    );
    assert_eq!(d.column, Some(9));
    for line in [
        "sw $t0, lab($at)",
        "l.s $f0, 40000($at)",
        "la $t0, 40000($at)",
        "ulw $t0, 40000($at)",
        "usw $t0, 40000($at)",
        "ld $t0, 40000($at)",
    ] {
        bad(line);
    }
    // A stored (or merged) $at with a long address.
    let d = bad("sw $at, lab");
    assert_eq!(
        d.message,
        "'sw' can't use '$at' here: its expansion needs $at as a scratch register - use another register"
    );
    assert_eq!(d.column, Some(4));
    for line in ["sb $at, lab", "sc $at, lab", "lwl $at, lab", "sw $at, 40000($t0)", "sd $at, lab", "ld $at, lab"] {
        bad(line);
    }
    let d = bad("sd $zero, lab");
    assert!(d.message.contains("register pair $zero/$at"), "{}", d.message);
    // A source register read after `li $at, imm` / `li32 $at, imm`.
    for line in [
        "addi $t0, $at, 40000",
        "addi $at, 40000",
        "ori $t0, $at, 0x10000",
        "add $t0, $at, 100000",
        "nor $t0, $at, 5",
        "subi $t0, $at, 40000",
        "mul $t0, $at, 5",
        "mulo $t0, $at, 5",
        "mulo $at, $t0, $t1",
        "div $t0, $at, 5",
        "rem $t0, $at, 5",
        "seq $t0, $at, 5",
        "beq $at, 5, lab2",
        "blt $at, 5, lab2",
        "abs $t0, $at",
        "abs $at, $t0",
        "rol $t0, $at, $t1",
    ] {
        let d = errs(&format!("{line}\nlab2: nop"));
        assert_eq!(d.len(), 1, "{line}: {d:?}");
        assert!(d[0].message.contains("needs $at as a scratch register"), "{line}: {}", d[0].message);
    }
    // Uses of $at that are correct.
    for line in [
        "lw $at, lab",
        "lw $t0, 4($at)",
        "sw $at, 4($t0)",
        "li $at, 0x12345678",
        "la $at, lab",
        "addi $t0, $at, 5",
        "add $t0, $at, 5",
        "x: blt $at, $t0, x",
        "rol $t0, $t1, $at",
        "mulo $t0, $at, $t1",
        "ld $zero, lab",
        "sd $at, 4($t0)",
        "move $at, $t0",
        "div $at, $t0, 5",
    ] {
        ok(line);
    }
}

#[test]
fn syscall_code_does_not_choose_the_service() {
    let p = super::asm("li $v0, 4\nsyscall 10\nsyscall 0\nsyscall");
    assert_eq!(p.diagnostics.len(), 1, "{:?}", p.diagnostics);
    let w = &p.diagnostics[0];
    assert_eq!(w.severity, Severity::Warning);
    assert_eq!((w.loc.line, w.column), (2, Some(9)));
    assert_eq!(
        w.message,
        "the code operand of 'syscall' does not choose the service (the simulator ignores it): put the service \
         number in $v0 first, e.g. 'li $v0, 10' followed by 'syscall'"
    );
}

#[test]
fn whole_numbers_beyond_64_bits_in_float_contexts() {
    let p = super::asm(".data\nd: .double 10000000000000000000\nf: .float 99999999999999999999");
    assert_eq!(super::data_at(&p, 0x1001_0000, 8), 1e19f64.to_le_bytes());
    assert_eq!(super::data_at(&p, 0x1001_0008, 4), 1e20f32.to_le_bytes());
    super::asm("li.d $f0, 10000000000000000000");
    assert_eq!(one_error("li $t0, 99999999999999999999"), "number 99999999999999999999 is too large");
    assert_eq!(one_error(".data\n.word 99999999999999999999"), "number 99999999999999999999 is too large");
}

#[test]
fn utf16_source_is_one_clear_error() {
    // What a UTF-16 file looks like when read as UTF-8 (BOM FF FE, then NULs).
    let utf16: String = "\u{fffd}\u{fffd}main: li $v0, 10\r\nsyscall\r\n".chars().flat_map(|c| [c, '\0']).collect();
    let d = errs(&utf16);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].message, "this file looks like UTF-16 text; save it as UTF-8 or ASCII");
    assert_eq!(d[0].loc.line, 1);
    for src in ["\u{feff}m\0a\0i\0n\0", "\u{fffe}nop", "\u{ff}\u{fe}n\0", "nop\nnop\0"] {
        assert_eq!(messages(src), ["this file looks like UTF-16 text; save it as UTF-8 or ASCII"], "{src:?}");
    }
    // A UTF-8 byte-order mark alone is fine.
    super::asm("\u{feff}main: nop");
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

#[test]
fn the_report_keeps_symbols_and_data_items_on_failure() {
    use crate::assembler::{AsmOptions, assemble_report};
    use crate::layout::{DATA_BASE, TEXT_BASE};
    use crate::program::DataKind;

    let src = ".data
nums:   .word 1, 2, 3
msg:    .asciiz \"hi\"
        .text
        .globl main
main:   la   $t0, nums
        j    nowhere
done:   li   $v0, 10
        syscall";
    let report = assemble_report(src, &AsmOptions::default());
    assert!(report.program.is_none());
    assert_eq!(report.diagnostics.iter().filter(|d| d.is_error()).count(), 1, "{:#?}", report.diagnostics);
    assert!(report.diagnostics[0].message.contains("nowhere"), "{:#?}", report.diagnostics);
    // Every other label is still reported, with its address.
    let addr = |name: &str| report.symbols.iter().find(|s| s.name == name).map(|s| s.addr);
    assert_eq!(addr("nums"), Some(DATA_BASE));
    assert_eq!(addr("msg"), Some(DATA_BASE + 12));
    assert_eq!(addr("main"), Some(TEXT_BASE));
    assert_eq!(addr("done"), Some(TEXT_BASE + 12), "la is two words, j one");
    assert_eq!(addr("nowhere"), None);
    assert!(report.symbols.iter().find(|s| s.name == "main").is_some_and(|s| s.global));
    let items: Vec<(u32, DataKind, u32)> = report.data_items.iter().map(|d| (d.addr, d.kind, d.size)).collect();
    assert_eq!(items, [(DATA_BASE, DataKind::Word, 12), (DATA_BASE + 12, DataKind::Asciiz, 3)]);
    assert_eq!(report.data_items[0].labels, ["nums"]);

    // On success the report carries the program's own lists.
    let report = assemble_report(&src.replace("nowhere", "done"), &AsmOptions::default());
    let program = report.program.as_ref().expect("assembles");
    assert_eq!(report.symbols, program.symbols);
    assert_eq!(report.data_items, program.data_items);
    assert_eq!(report.symbols.len(), 4);
    assert_eq!(report.data_items.len(), 2);

    // A failure before any label is placed reports empty lists.
    let report = assemble_report("addd $t0, $t1, $t2", &AsmOptions::default());
    assert!(report.program.is_none() && report.symbols.is_empty() && report.data_items.is_empty());
}

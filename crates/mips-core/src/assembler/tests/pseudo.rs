//! Every pseudo-instruction form expands to exactly the documented sequence
//! (DESIGN.md §5.5), compared through the disassembler.

use super::{asm, asm_with, dis, dis_src, errs, errs_with};
use crate::assembler::AsmOptions;
use crate::config::MachineConfig;
use crate::machine::{Halt, Machine, Status};
use std::sync::Arc;

/// A data label at 0x10010000 (`data`) plus the line under test in `.text`.
fn expand(line: &str) -> Vec<String> {
    dis_src(&format!(".data\ndata: .word 0, 0\n.text\n{line}"))
}

fn expand_ds(line: &str) -> Vec<String> {
    let opts = AsmOptions { delay_slots: true, ..Default::default() };
    dis(&asm_with(&format!(".data\ndata: .word 0, 0\n.text\n{line}"), &opts))
}

fn check(cases: &[(&str, &[&str])]) {
    for (line, expected) in cases {
        assert_eq!(expand(line), *expected, "expansion of '{line}'");
    }
}

#[test]
fn moves_and_loads_of_constants() {
    check(&[
        ("nop", &["nop"]),
        ("move $t0, $t1", &["addu $t0, $zero, $t1"]),
        ("li $t0, 5", &["addiu $t0, $zero, 5"]),
        ("li $t0, -5", &["addiu $t0, $zero, -5"]),
        ("li $t0, 32767", &["addiu $t0, $zero, 32767"]),
        ("li $t0, -32768", &["addiu $t0, $zero, -32768"]),
        ("li $t0, 40000", &["ori $t0, $zero, 0x9c40"]),
        ("li $t0, 65535", &["ori $t0, $zero, 0xffff"]),
        ("li $t0, 65536", &["lui $at, 1", "ori $t0, $at, 0"]),
        ("li $t0, 0x12345678", &["lui $at, 0x1234", "ori $t0, $at, 0x5678"]),
        ("li $t0, -40000", &["lui $at, 0xffff", "ori $t0, $at, 0x63c0"]),
        ("li $t0, 0xffffffff", &["lui $at, 0xffff", "ori $t0, $at, 0xffff"]),
        ("la $t0, data", &["lui $at, 0x1001", "ori $t0, $at, 0"]),
        ("la $t0, data+4", &["lui $at, 0x1001", "ori $t0, $at, 4"]),
        ("la $t0, 100", &["addiu $t0, $zero, 100"]),
        ("la $t0, 0x10010004", &["lui $at, 0x1001", "ori $t0, $at, 4"]),
        ("la $t0, 8($t1)", &["addi $t0, $t1, 8"]),
        ("la $t0, ($t1)", &["addi $t0, $t1, 0"]),
        ("la $t0, 100000($t1)", &["lui $at, 1", "ori $at, $at, 0x86a0", "add $t0, $t1, $at"]),
        ("la $t0, data+4($t1)", &["lui $at, 0x1001", "ori $at, $at, 4", "add $t0, $t1, $at"]),
        ("li.s $f0, 1.5", &["lui $at, 0x3fc0", "ori $at, $at, 0", "mtc1 $at, $f0"]),
        ("li.s $f1, -2.0e-3", &["lui $at, 0xbb03", "ori $at, $at, 0x126f", "mtc1 $at, $f1"]),
        (
            "li.d $f2, 1.5",
            &["lui $at, 0", "ori $at, $at, 0", "mtc1 $at, $f2", "lui $at, 0x3ff8", "ori $at, $at, 0", "mtc1 $at, $f3"],
        ),
    ]);
}

#[test]
fn simple_arithmetic_pseudos() {
    check(&[
        ("neg $t0, $t1", &["sub $t0, $zero, $t1"]),
        ("negu $t0, $t1", &["subu $t0, $zero, $t1"]),
        ("not $t0, $t1", &["nor $t0, $t1, $zero"]),
        ("abs $t0, $t1", &["sra $at, $t1, 31", "xor $t0, $at, $t1", "subu $t0, $t0, $at"]),
    ]);
}

#[test]
fn immediate_instructions_out_of_range() {
    check(&[
        ("addi $t0, $t1, 5", &["addi $t0, $t1, 5"]),
        ("addi $t0, $t1, 70000", &["lui $at, 1", "ori $at, $at, 0x1170", "add $t0, $t1, $at"]),
        ("addiu $t0, $t1, 0x8000", &["lui $at, 0", "ori $at, $at, 0x8000", "addu $t0, $t1, $at"]),
        ("addi $t0, $t1, data - data", &["lui $at, 0", "ori $at, $at, 0", "add $t0, $t1, $at"]),
        ("slti $t0, $t1, 40000", &["lui $at, 0", "ori $at, $at, 0x9c40", "slt $t0, $t1, $at"]),
        ("sltiu $t0, $t1, -40000", &["lui $at, 0xffff", "ori $at, $at, 0x63c0", "sltu $t0, $t1, $at"]),
        ("andi $t0, $t1, -1", &["lui $at, 0xffff", "ori $at, $at, 0xffff", "and $t0, $t1, $at"]),
        ("ori $t0, $t1, 0x10000", &["lui $at, 1", "ori $at, $at, 0", "or $t0, $t1, $at"]),
        ("xori $t0, $t1, 0x12345", &["lui $at, 1", "ori $at, $at, 0x2345", "xor $t0, $t1, $at"]),
        ("andi $t0, $t1, 0xffff", &["andi $t0, $t1, 0xffff"]),
    ]);
}

#[test]
fn two_operand_immediates() {
    check(&[
        ("addi $t0, 5", &["addi $t0, $t0, 5"]),
        ("addiu $t0, -5", &["addiu $t0, $t0, -5"]),
        ("andi $t0, 0xff", &["andi $t0, $t0, 0x00ff"]),
        ("ori $t0, 1", &["ori $t0, $t0, 1"]),
        ("xori $t0, 3", &["xori $t0, $t0, 3"]),
        ("subi $t0, 5", &["addi $t0, $t0, -5"]),
        ("subiu $t0, 5", &["addiu $t0, $t0, -5"]),
        ("addi $t0, 70000", &["lui $at, 1", "ori $at, $at, 0x1170", "add $t0, $t0, $at"]),
    ]);
}

#[test]
fn subtract_immediate() {
    check(&[
        ("subi $t0, $t1, 5", &["addi $t0, $t1, -5"]),
        ("subiu $t0, $t1, 5", &["addiu $t0, $t1, -5"]),
        ("subi $t0, $t1, -32767", &["addi $t0, $t1, 32767"]),
        ("subi $t0, $t1, -32768", &["lui $at, 0xffff", "ori $at, $at, 0x8000", "sub $t0, $t1, $at"]),
        ("subiu $t0, $t1, 100000", &["lui $at, 1", "ori $at, $at, 0x86a0", "subu $t0, $t1, $at"]),
    ]);
}

#[test]
fn register_instructions_with_immediates() {
    check(&[
        ("add $t0, $t1, 5", &["addi $t0, $t1, 5"]),
        ("add $t0, $t1, 40000", &["ori $at, $zero, 0x9c40", "add $t0, $t1, $at"]),
        ("add $t0, $t1, 0x12345678", &["lui $at, 0x1234", "ori $at, $at, 0x5678", "add $t0, $t1, $at"]),
        ("addu $t0, $t1, -5", &["addiu $t0, $t1, -5"]),
        ("sub $t0, $t1, 5", &["addi $t0, $t1, -5"]),
        ("sub $t0, $t1, -32768", &["addiu $at, $zero, -32768", "sub $t0, $t1, $at"]),
        ("subu $t0, $t1, 5", &["addiu $t0, $t1, -5"]),
        ("and $t0, $t1, 0xff", &["andi $t0, $t1, 0x00ff"]),
        ("and $t0, $t1, -1", &["addiu $at, $zero, -1", "and $t0, $t1, $at"]),
        ("or $t0, $t1, 3", &["ori $t0, $t1, 3"]),
        ("xor $t0, $t1, 3", &["xori $t0, $t1, 3"]),
        ("nor $t0, $t1, 5", &["addiu $at, $zero, 5", "nor $t0, $t1, $at"]),
        ("slt $t0, $t1, 5", &["slti $t0, $t1, 5"]),
        ("sltu $t0, $t1, 5", &["sltiu $t0, $t1, 5"]),
        ("slt $t0, $t1, 40000", &["ori $at, $zero, 0x9c40", "slt $t0, $t1, $at"]),
        ("add $t0, $t1, data+8 - data", &["lui $at, 0", "ori $at, $at, 8", "add $t0, $t1, $at"]),
    ]);
}

#[test]
fn multiply_and_divide() {
    check(&[
        ("mul $t0, $t1, $t2", &["mul $t0, $t1, $t2"]),
        ("mul $t0, $t1, 5", &["addiu $at, $zero, 5", "mul $t0, $t1, $at"]),
        ("mulu $t0, $t1, $t2", &["multu $t1, $t2", "mflo $t0"]),
        ("mulu $t0, $t1, 5", &["addiu $at, $zero, 5", "multu $t1, $at", "mflo $t0"]),
        (
            "mulo $t0, $t1, $t2",
            &[
                "mult $t1, $t2",
                "mfhi $at",
                "mflo $t0",
                "sra $t0, $t0, 31",
                "beq $at, $t0, 0x00400018",
                "break",
                "mflo $t0",
            ],
        ),
        (
            "mulo $t0, $t1, 5",
            &[
                "addiu $at, $zero, 5",
                "mult $t1, $at",
                "mfhi $at",
                "mflo $t0",
                "sra $t0, $t0, 31",
                "beq $at, $t0, 0x0040001c",
                "break",
                "mflo $t0",
            ],
        ),
        ("mulou $t0, $t1, $t2", &["multu $t1, $t2", "mfhi $at", "beq $at, $zero, 0x00400010", "break", "mflo $t0"]),
        (
            "mulou $t0, $t1, 5",
            &["addiu $at, $zero, 5", "multu $t1, $at", "mfhi $at", "beq $at, $zero, 0x00400014", "break", "mflo $t0"],
        ),
        ("div $t1, $t2", &["div $t1, $t2"]),
        ("divu $t1, $t2", &["divu $t1, $t2"]),
        ("div $t0, $t1, $t2", &["bne $t2, $zero, 0x00400008", "break", "div $t1, $t2", "mflo $t0"]),
        ("divu $t0, $t1, $t2", &["bne $t2, $zero, 0x00400008", "break", "divu $t1, $t2", "mflo $t0"]),
        ("div $t0, $t1, 5", &["addiu $at, $zero, 5", "div $t1, $at", "mflo $t0"]),
        ("divu $t0, $t1, 100000", &["lui $at, 1", "ori $at, $at, 0x86a0", "divu $t1, $at", "mflo $t0"]),
        ("rem $t0, $t1, $t2", &["bne $t2, $zero, 0x00400008", "break", "div $t1, $t2", "mfhi $t0"]),
        ("remu $t0, $t1, $t2", &["bne $t2, $zero, 0x00400008", "break", "divu $t1, $t2", "mfhi $t0"]),
        ("rem $t0, $t1, 5", &["addiu $at, $zero, 5", "div $t1, $at", "mfhi $t0"]),
        ("remu $t0, $t1, 5", &["addiu $at, $zero, 5", "divu $t1, $at", "mfhi $t0"]),
    ]);
}

#[test]
fn set_instructions() {
    check(&[
        ("seq $t0, $t1, $t2", &["subu $t0, $t1, $t2", "sltiu $t0, $t0, 1"]),
        ("sne $t0, $t1, $t2", &["subu $t0, $t1, $t2", "sltu $t0, $zero, $t0"]),
        ("sge $t0, $t1, $t2", &["slt $t0, $t1, $t2", "xori $t0, $t0, 1"]),
        ("sgeu $t0, $t1, $t2", &["sltu $t0, $t1, $t2", "xori $t0, $t0, 1"]),
        ("sgt $t0, $t1, $t2", &["slt $t0, $t2, $t1"]),
        ("sgtu $t0, $t1, $t2", &["sltu $t0, $t2, $t1"]),
        ("sle $t0, $t1, $t2", &["slt $t0, $t2, $t1", "xori $t0, $t0, 1"]),
        ("sleu $t0, $t1, $t2", &["sltu $t0, $t2, $t1", "xori $t0, $t0, 1"]),
        ("seq $t0, $t1, 5", &["addiu $at, $zero, 5", "subu $t0, $t1, $at", "sltiu $t0, $t0, 1"]),
        ("sne $t0, $t1, 5", &["addiu $at, $zero, 5", "subu $t0, $t1, $at", "sltu $t0, $zero, $t0"]),
        ("sge $t0, $t1, 5", &["addiu $at, $zero, 5", "slt $t0, $t1, $at", "xori $t0, $t0, 1"]),
        ("sgeu $t0, $t1, 5", &["addiu $at, $zero, 5", "sltu $t0, $t1, $at", "xori $t0, $t0, 1"]),
        ("sgt $t0, $t1, 5", &["addiu $at, $zero, 5", "slt $t0, $at, $t1"]),
        ("sgtu $t0, $t1, 5", &["addiu $at, $zero, 5", "sltu $t0, $at, $t1"]),
        ("sle $t0, $t1, 5", &["addiu $at, $zero, 5", "slt $t0, $at, $t1", "xori $t0, $t0, 1"]),
        ("sleu $t0, $t1, 5", &["addiu $at, $zero, 5", "sltu $t0, $at, $t1", "xori $t0, $t0, 1"]),
    ]);
}

#[test]
fn branches() {
    const T: &str = "0x00400100";
    let cases: Vec<(String, Vec<String>)> = [
        ("b", vec!["beq $zero, $zero, T"]),
        ("bal", vec!["bgezal $zero, T"]),
        ("beqz $t0,", vec!["beq $t0, $zero, T"]),
        ("bnez $t0,", vec!["bne $t0, $zero, T"]),
        ("beq $t0, 5,", vec!["addiu $at, $zero, 5", "beq $t0, $at, T"]),
        ("bne $t0, 40000,", vec!["ori $at, $zero, 0x9c40", "bne $t0, $at, T"]),
        ("blt $t0, $t1,", vec!["slt $at, $t0, $t1", "bne $at, $zero, T"]),
        ("bltu $t0, $t1,", vec!["sltu $at, $t0, $t1", "bne $at, $zero, T"]),
        ("bgt $t0, $t1,", vec!["slt $at, $t1, $t0", "bne $at, $zero, T"]),
        ("bgtu $t0, $t1,", vec!["sltu $at, $t1, $t0", "bne $at, $zero, T"]),
        ("ble $t0, $t1,", vec!["slt $at, $t1, $t0", "beq $at, $zero, T"]),
        ("bleu $t0, $t1,", vec!["sltu $at, $t1, $t0", "beq $at, $zero, T"]),
        ("bge $t0, $t1,", vec!["slt $at, $t0, $t1", "beq $at, $zero, T"]),
        ("bgeu $t0, $t1,", vec!["sltu $at, $t0, $t1", "beq $at, $zero, T"]),
        ("blt $t0, 5,", vec!["addiu $at, $zero, 5", "slt $at, $t0, $at", "bne $at, $zero, T"]),
        ("bltu $t0, 5,", vec!["addiu $at, $zero, 5", "sltu $at, $t0, $at", "bne $at, $zero, T"]),
        ("bgt $t0, 5,", vec!["addiu $at, $zero, 5", "slt $at, $at, $t0", "bne $at, $zero, T"]),
        ("bgtu $t0, 5,", vec!["addiu $at, $zero, 5", "sltu $at, $at, $t0", "bne $at, $zero, T"]),
        ("ble $t0, 5,", vec!["addiu $at, $zero, 5", "slt $at, $at, $t0", "beq $at, $zero, T"]),
        ("bleu $t0, 5,", vec!["addiu $at, $zero, 5", "sltu $at, $at, $t0", "beq $at, $zero, T"]),
        ("bge $t0, 5,", vec!["addiu $at, $zero, 5", "slt $at, $t0, $at", "beq $at, $zero, T"]),
        ("bgeu $t0, 5,", vec!["addiu $at, $zero, 5", "sltu $at, $t0, $at", "beq $at, $zero, T"]),
        ("beq $t0, $t1,", vec!["beq $t0, $t1, T"]),
    ]
    .into_iter()
    .map(|(l, e)| (format!("{l} {T}"), e.into_iter().map(|s| s.replace('T', T)).collect()))
    .collect();
    for (line, expected) in cases {
        assert_eq!(expand(&line), expected, "expansion of '{line}'");
    }
    // Branches to labels, forwards and backwards.
    assert_eq!(
        dis_src("top: blt $t0, $t1, top\nbgt $t0, 3, end\nend: nop"),
        [
            "slt $at, $t0, $t1",
            "bne $at, $zero, 0x00400000",
            "addiu $at, $zero, 3",
            "slt $at, $at, $t0",
            "bne $at, $zero, 0x00400014",
            "nop"
        ]
    );
}

#[test]
fn rotates() {
    check(&[
        ("rol $t0, $t1, $t2", &["subu $at, $zero, $t2", "rotrv $t0, $t1, $at"]),
        ("rol $t0, $t1, 8", &["rotr $t0, $t1, 24"]),
        ("rol $t0, $t1, 0", &["rotr $t0, $t1, 0"]),
        ("ror $t0, $t1, $t2", &["rotrv $t0, $t1, $t2"]),
        ("ror $t0, $t1, 8", &["rotr $t0, $t1, 8"]),
    ]);
}

#[test]
fn loads_and_stores_with_any_address() {
    check(&[
        ("lw $t0, 4($t1)", &["lw $t0, 4($t1)"]),
        ("lw $t0, ($t1)", &["lw $t0, 0($t1)"]),
        ("lw $t0, 8", &["lw $t0, 8($zero)"]),
        ("lw $t0, -8", &["lw $t0, -8($zero)"]),
        ("lw $t0, 0x10010004", &["lui $at, 0x1001", "lw $t0, 4($at)"]),
        ("lw $t0, 0x10018000", &["lui $at, 0x1002", "lw $t0, -32768($at)"]),
        ("lw $t0, 100000($t1)", &["lui $at, 2", "addu $at, $at, $t1", "lw $t0, -31072($at)"]),
        ("lw $t0, data", &["lui $at, 0x1001", "lw $t0, 0($at)"]),
        ("lw $t0, data+4", &["lui $at, 0x1001", "lw $t0, 4($at)"]),
        ("sw $t0, data+4($t1)", &["lui $at, 0x1001", "addu $at, $at, $t1", "sw $t0, 4($at)"]),
        ("lb $t0, data", &["lui $at, 0x1001", "lb $t0, 0($at)"]),
        ("lbu $t0, data", &["lui $at, 0x1001", "lbu $t0, 0($at)"]),
        ("lh $t0, data", &["lui $at, 0x1001", "lh $t0, 0($at)"]),
        ("lhu $t0, data", &["lui $at, 0x1001", "lhu $t0, 0($at)"]),
        ("lwl $t0, data", &["lui $at, 0x1001", "lwl $t0, 0($at)"]),
        ("lwr $t0, data", &["lui $at, 0x1001", "lwr $t0, 0($at)"]),
        ("ll $t0, data", &["lui $at, 0x1001", "ll $t0, 0($at)"]),
        ("sb $t0, data", &["lui $at, 0x1001", "sb $t0, 0($at)"]),
        ("sh $t0, data", &["lui $at, 0x1001", "sh $t0, 0($at)"]),
        ("swl $t0, data", &["lui $at, 0x1001", "swl $t0, 0($at)"]),
        ("swr $t0, data", &["lui $at, 0x1001", "swr $t0, 0($at)"]),
        ("sc $t0, data", &["lui $at, 0x1001", "sc $t0, 0($at)"]),
        ("lwc1 $f0, data", &["lui $at, 0x1001", "lwc1 $f0, 0($at)"]),
        ("swc1 $f1, data($t0)", &["lui $at, 0x1001", "addu $at, $at, $t0", "swc1 $f1, 0($at)"]),
        ("ldc1 $f2, data", &["lui $at, 0x1001", "ldc1 $f2, 0($at)"]),
        ("sdc1 $f2, data+4", &["lui $at, 0x1001", "sdc1 $f2, 4($at)"]),
    ]);
}

#[test]
fn fp_load_store_aliases() {
    check(&[
        ("l.s $f0, 4($t0)", &["lwc1 $f0, 4($t0)"]),
        ("s.s $f0, ($t0)", &["swc1 $f0, 0($t0)"]),
        ("l.d $f2, 8($sp)", &["ldc1 $f2, 8($sp)"]),
        ("s.d $f4, -8($sp)", &["sdc1 $f4, -8($sp)"]),
        ("l.s $f0, data", &["lui $at, 0x1001", "lwc1 $f0, 0($at)"]),
        ("l.d $f2, data", &["lui $at, 0x1001", "ldc1 $f2, 0($at)"]),
        ("s.d $f2, data($t1)", &["lui $at, 0x1001", "addu $at, $at, $t1", "sdc1 $f2, 0($at)"]),
    ]);
}

#[test]
fn unaligned_accesses() {
    check(&[
        ("ulw $t0, 4($t1)", &["lwr $t0, 4($t1)", "lwl $t0, 7($t1)"]),
        ("ulw $t0, ($t1)", &["lwr $t0, 0($t1)", "lwl $t0, 3($t1)"]),
        ("ulw $t0, 8", &["lwr $t0, 8($zero)", "lwl $t0, 11($zero)"]),
        ("ulw $t0, data", &["lui $at, 0x1001", "ori $at, $at, 0", "lwr $t0, 0($at)", "lwl $t0, 3($at)"]),
        ("ulw $t0, 32766($t1)", &["addi $at, $t1, 32766", "lwr $t0, 0($at)", "lwl $t0, 3($at)"]),
        (
            "ulw $t0, data+1($t1)",
            &["lui $at, 0x1001", "ori $at, $at, 1", "add $at, $t1, $at", "lwr $t0, 0($at)", "lwl $t0, 3($at)"],
        ),
        ("usw $t0, 4($t1)", &["swr $t0, 4($t1)", "swl $t0, 7($t1)"]),
        ("usw $t0, data", &["lui $at, 0x1001", "ori $at, $at, 0", "swr $t0, 0($at)", "swl $t0, 3($at)"]),
        ("ulh $t0, 4($t1)", &["lb $at, 5($t1)", "lbu $t0, 4($t1)", "sll $at, $at, 8", "or $t0, $t0, $at"]),
        ("ulhu $t0, 4($t1)", &["lbu $at, 5($t1)", "lbu $t0, 4($t1)", "sll $at, $at, 8", "or $t0, $t0, $at"]),
        (
            "ulh $t0, data",
            &[
                "lui $at, 0x1001",
                "ori $at, $at, 0",
                "lbu $t0, 0($at)",
                "lb $at, 1($at)",
                "sll $at, $at, 8",
                "or $t0, $t0, $at",
            ],
        ),
        ("ush $t0, 4($t1)", &["sb $t0, 4($t1)", "rotr $t0, $t0, 8", "sb $t0, 5($t1)", "rotr $t0, $t0, 24"]),
        (
            "ush $t0, data",
            &[
                "lui $at, 0x1001",
                "ori $at, $at, 0",
                "sb $t0, 0($at)",
                "rotr $t0, $t0, 8",
                "sb $t0, 1($at)",
                "rotr $t0, $t0, 24",
            ],
        ),
    ]);
}

#[test]
fn unaligned_accesses_through_their_own_register() {
    check(&[
        // `lwr` would overwrite the base before `lwl` uses it.
        ("ulw $t0, 0($t0)", &["addiu $at, $t0, 0", "lwr $t0, 0($at)", "lwl $t0, 3($at)"]),
        ("ulw $t0, -5($t0)", &["addiu $at, $t0, -5", "lwr $t0, 0($at)", "lwl $t0, 3($at)"]),
        ("ulw $t0, ($t0)", &["addiu $at, $t0, 0", "lwr $t0, 0($at)", "lwl $t0, 3($at)"]),
        // Rotating the source would move the base.
        ("ush $t0, 0($t0)", &["sb $t0, 0($t0)", "srl $at, $t0, 8", "sb $at, 1($t0)"]),
        ("ush $t0, 7($t0)", &["sb $t0, 7($t0)", "srl $at, $t0, 8", "sb $at, 8($t0)"]),
        // Stores and halfword loads are already safe.
        ("usw $t0, 0($t0)", &["swr $t0, 0($t0)", "swl $t0, 3($t0)"]),
        ("ulh $t0, 0($t0)", &["lb $at, 1($t0)", "lbu $t0, 0($t0)", "sll $at, $at, 8", "or $t0, $t0, $at"]),
        ("usw $at, 0($at)", &["swr $at, 0($at)", "swl $at, 3($at)"]),
        ("ush $at, 2($t1)", &["sb $at, 2($t1)", "rotr $at, $at, 8", "sb $at, 3($t1)", "rotr $at, $at, 24"]),
    ]);
    // Where $at is needed both for the value and as the scratch register,
    // no correct expansion exists.
    for line in [
        "ulw $at, 0($at)",
        "ulw $at, data",
        "usw $at, data",
        "usw $at, 40000($t0)",
        "ulh $at, 0($t0)",
        "ulhu $at, data",
        "ush $at, 0($at)",
        "ush $at, data",
    ] {
        let src = format!(".data\ndata: .word 0\n.text\n{line}");
        let d = errs(&src);
        assert_eq!(d.len(), 1, "{line}: {d:?}");
        assert!(d[0].message.contains("needs $at as a scratch register"), "{line}: {}", d[0].message);
        assert_eq!(d[0].column, Some(line.find('$').unwrap() as u32 + 1), "{line}");
    }
}

#[test]
fn unaligned_accesses_through_their_own_register_run_correctly() {
    let src = "
        .data
        .byte 0
val:    .byte 0x78, 0x56, 0x34, 0x12
        .space 0x200
buf:    .space 8
        .text
        la   $t0, val
        ulw  $t0, 0($t0)
        la   $t1, val
        ulw  $t1, -1($t1)
        la   $t2, buf+1
        li   $t3, 0xbeef
        ush  $t3, 0($t2)
        ush  $t2, 2($t2)
    ";
    let mut m = Machine::new(MachineConfig::default());
    m.load(Arc::new(asm(src)));
    m.run(1_000);
    assert!(matches!(m.status, Status::Halted(Halt::DroppedOff { .. })), "{:?}", m.status);
    assert_eq!(m.cpu.gpr[8], 0x1234_5678);
    assert_eq!(m.cpu.gpr[9], 0x3456_7800);
    // ush leaves its register unchanged and stores its low halfword.
    let buf = 0x1001_0205;
    assert_eq!(m.cpu.gpr[10], buf + 1);
    let stored: Vec<u8> = (0..5).map(|i| m.mem.peek_u8(buf + i)).collect();
    assert_eq!(stored, [0x00, 0xef, 0xbe, 0x06, 0x02]);
}

#[test]
fn doubleword_pseudos() {
    check(&[
        ("ld $t0, 4($t1)", &["lw $t0, 4($t1)", "lw $t1, 8($t1)"]),
        ("ld $t0, 0($t0)", &["lw $t1, 4($t0)", "lw $t0, 0($t0)"]),
        ("ld $t0, ($t2)", &["lw $t0, 0($t2)", "lw $t1, 4($t2)"]),
        ("sd $t0, 0($t0)", &["sw $t0, 0($t0)", "sw $t1, 4($t0)"]),
        ("sd $t0, 32764($sp)", &["sw $t0, 32764($sp)", "lui $at, 1", "addu $at, $at, $sp", "sw $t1, -32768($at)"]),
        ("ld $t0, data", &["lui $at, 0x1001", "lw $t0, 0($at)", "lui $at, 0x1001", "lw $t1, 4($at)"]),
        ("sd $t0, data", &["lui $at, 0x1001", "sw $t0, 0($at)", "lui $at, 0x1001", "sw $t1, 4($at)"]),
        ("mfc1.d $t0, $f2", &["mfc1 $t0, $f2", "mfc1 $t1, $f3"]),
        ("mtc1.d $t0, $f2", &["mtc1 $t0, $f2", "mtc1 $t1, $f3"]),
    ]);
}

#[test]
fn delay_slots_put_nops_after_internal_branches() {
    assert_eq!(
        expand_ds("div $t0, $t1, $t2"),
        ["bne $t2, $zero, 0x0040000c", "nop", "break", "div $t1, $t2", "mflo $t0"]
    );
    assert_eq!(
        expand_ds("rem $t0, $t1, $t2"),
        ["bne $t2, $zero, 0x0040000c", "nop", "break", "div $t1, $t2", "mfhi $t0"]
    );
    assert_eq!(
        expand_ds("mulo $t0, $t1, $t2"),
        [
            "mult $t1, $t2",
            "mfhi $at",
            "mflo $t0",
            "sra $t0, $t0, 31",
            "beq $at, $t0, 0x0040001c",
            "nop",
            "break",
            "mflo $t0"
        ]
    );
    assert_eq!(
        expand_ds("mulou $t0, $t1, $t2"),
        ["multu $t1, $t2", "mfhi $at", "beq $at, $zero, 0x00400014", "nop", "break", "mflo $t0"]
    );
    // The final branch of a pseudo-branch is not internal: no nop.
    assert_eq!(expand_ds("blt $t0, $t1, 0x00400100"), ["slt $at, $t0, $t1", "bne $at, $zero, 0x00400100"]);
    // Without internal branches nothing changes.
    assert_eq!(expand_ds("div $t0, $t1, 5"), ["addiu $at, $zero, 5", "div $t1, $at", "mflo $t0"]);
}

#[test]
fn labels_always_use_the_long_form() {
    // Even when the label's address would fit in 16 bits.
    let p = dis_src(".text 0x00400000\nsmall: nop\n.text\naddi $t0, $t0, small - small\nli $t1, small - small");
    assert_eq!(p, ["nop", "lui $at, 0", "ori $at, $at, 0", "add $t0, $t0, $at", "lui $at, 0", "ori $t1, $at, 0"]);
}

#[test]
fn extern_symbols_use_the_long_form() {
    assert_eq!(dis_src(".extern counter 4\nlw $t0, counter"), ["lui $at, 0x1000", "lw $t0, 0($at)"]);
}

#[test]
fn pseudo_instructions_rejected_when_disabled() {
    let opts = AsmOptions { allow_pseudo: false, ..Default::default() };
    let rejected = [
        "li $t0, 5",
        "la $t0, x",
        "move $t0, $t1",
        "add $t0, $t1, 5",
        "addi $t0, 5",
        "beq $t0, 5, x",
        "blt $t0, $t1, x",
        "b x",
        "div $t0, $t1, $t2",
        "mul $t0, $t1, 5",
        "l.s $f0, 0($t0)",
        "lw $t0, x",
        "lw $t0, x($t1)",
        "li.s $f0, 1.0",
        "ulw $t0, 0($t1)",
        "subi $t0, $t1, 1",
        "neg $t0, $t1",
    ];
    for line in rejected {
        let src = format!("x: nop\n{line}");
        let d = errs_with(&src, &opts);
        assert_eq!(d.len(), 1, "{line}: {d:?}");
        assert!(d[0].message.contains("not allowed (turn on pseudo-instructions)"), "{line}: {}", d[0].message);
        assert!(d[0].message.starts_with("pseudo-instruction"), "{line}: {}", d[0].message);
        assert_eq!(d[0].loc.line, 2);
    }
    // Extended forms chosen because of an out-of-range value.
    let d = errs_with("addi $t0, $t1, 70000", &opts);
    assert_eq!(
        d[0].message,
        "immediate 70000 is out of range for 'addi' (-32768 to 32767, sign-extended) - build the value in a \
         register with lui and ori, or turn on pseudo-instructions"
    );
    // The message names the real range (65535 fits 16 bits, but not signed),
    // and never suggests 'li', which is itself a pseudo-instruction.
    let d = errs_with("addiu $t0, $t1, 65535", &opts);
    assert!(d[0].message.starts_with("immediate 65535 is out of range for 'addiu' (-32768 to 32767, sign-extended)"));
    let d = errs_with("andi $t0, $t1, -1", &opts);
    assert!(d[0].message.starts_with("immediate -1 is out of range for 'andi' (0 to 65535, zero-extended)"));
    let d = errs_with("lui $t0, 70000", &opts);
    assert_eq!(d[0].message, "immediate 70000 does not fit in 16 bits ('lui' takes 0 to 65535)");
    for line in ["addi $t0, $t1, 70000", "sltiu $t0, $t1, 40000", "ori $t0, $t1, 0x10000", "lui $t0, -1"] {
        let d = errs_with(line, &opts);
        assert!(!d[0].message.contains("use li"), "{line}: {}", d[0].message);
    }
    let d = errs_with("lw $t0, 100000", &opts);
    assert!(d[0].message.contains("offset 100000 does not fit in 16 bits"), "{}", d[0].message);
    // Every hint about pseudo-instructions uses the same words, so a front end
    // can recognise it (the CLI names its --no-pseudo switch).
    for line in ["addi $t0, $t1, 70000", "lw $t0, 100000", "x: lw $t0, x", "li $t0, 1", "andi $t0, $t1, -1"] {
        let d = errs_with(line, &opts);
        assert!(d[0].message.contains("turn on pseudo-instructions"), "{line}: {}", d[0].message);
    }
    // Real instructions are fine.
    let p = asm_with("x: addi $t0, $t1, -5\nlw $t0, 4($sp)\nbeq $t0, $t1, x\nmul $t0, $t1, $t2\ndiv $t0, $t1", &opts);
    assert_eq!(p.text.len(), 5);
}

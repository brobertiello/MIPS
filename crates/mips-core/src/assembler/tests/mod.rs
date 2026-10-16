//! Assembler tests: shared helpers plus one submodule per area.

mod directives;
mod errors;
mod macros;
mod pseudo;
mod roundtrip;

use super::{AsmOptions, assemble};
use crate::isa::{DisasmOptions, decode, disassemble};
use crate::program::{Diagnostic, Program};

/// Assemble with default options, panicking with the diagnostics on failure.
pub(super) fn asm(src: &str) -> Program {
    asm_with(src, &AsmOptions::default())
}

pub(super) fn asm_with(src: &str, opts: &AsmOptions) -> Program {
    assemble(src, opts).unwrap_or_else(|d| panic!("assembly failed for:\n{src}\n{d:#?}"))
}

/// Assemble expecting failure; returns the diagnostics.
pub(super) fn errs(src: &str) -> Vec<Diagnostic> {
    errs_with(src, &AsmOptions::default())
}

pub(super) fn errs_with(src: &str, opts: &AsmOptions) -> Vec<Diagnostic> {
    match assemble(src, opts) {
        Ok(p) => panic!("expected assembly of:\n{src}\nto fail, got {} words", p.text.len()),
        Err(d) => d,
    }
}

/// Messages of the error diagnostics.
pub(super) fn messages(src: &str) -> Vec<String> {
    errs(src).into_iter().filter(|d| d.is_error()).map(|d| d.message).collect()
}

/// The single error message for `src` (panics if there is not exactly one).
pub(super) fn one_error(src: &str) -> String {
    let m = messages(src);
    assert_eq!(m.len(), 1, "expected exactly one error for:\n{src}\ngot {m:#?}");
    m.into_iter().next().unwrap_or_default()
}

/// Disassembly of every text word, at its own address.
pub(super) fn dis(p: &Program) -> Vec<String> {
    p.text
        .iter()
        .map(|e| match decode(e.word) {
            Some(i) => disassemble(&i, e.addr, &DisasmOptions::default()),
            None => format!(".word 0x{:08x}", e.word),
        })
        .collect()
}

/// Assemble `src` and return the disassembly of its words.
pub(super) fn dis_src(src: &str) -> Vec<String> {
    dis(&asm(src))
}

/// Instruction words of `src`.
pub(super) fn words(src: &str) -> Vec<u32> {
    asm(src).text.iter().map(|e| e.word).collect()
}

/// Data bytes starting at `addr` (from contiguous chunks), `len` bytes.
pub(super) fn data_at(p: &Program, addr: u32, len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    for c in &p.data {
        for (i, b) in c.bytes.iter().enumerate() {
            let a = c.addr as u64 + i as u64;
            if a >= addr as u64 && a < addr as u64 + len as u64 {
                out[(a - addr as u64) as usize] = *b;
            }
        }
    }
    out
}

/// Address of a label.
pub(super) fn sym(p: &Program, name: &str) -> u32 {
    p.symbol(name).unwrap_or_else(|| panic!("no symbol {name} in {:?}", p.symbols)).addr
}

#[test]
fn empty_program() {
    let p = asm("");
    assert!(p.text.is_empty());
    assert!(p.data.is_empty());
    assert_eq!(p.files.len(), 1);
    assert_eq!(p.files[0].name, "untitled.asm");
    assert_eq!(p.files[0].path, None);
    let p = asm("# only a comment\n\n   \n");
    assert!(p.text.is_empty());
}

#[test]
fn main_file_path_uses_base_dir() {
    let opts = AsmOptions {
        file_name: "prog.asm".into(),
        base_dir: Some(std::path::PathBuf::from("some_dir")),
        ..Default::default()
    };
    let p = asm_with("nop", &opts);
    assert_eq!(p.files[0].name, "prog.asm");
    assert_eq!(p.files[0].path, Some(std::path::PathBuf::from("some_dir").join("prog.asm")));
}

#[test]
fn hello_world() {
    let src = r#"
        .data
msg:    .asciiz "Hello, world!\n"
        .text
        .globl main
main:   li $v0, 4
        la $a0, msg
        syscall
        li $v0, 10
        syscall
"#;
    let p = asm(src);
    assert_eq!(
        dis(&p),
        ["addiu $v0, $zero, 4", "lui $at, 0x1001", "ori $a0, $at, 0", "syscall", "addiu $v0, $zero, 10", "syscall"]
    );
    assert_eq!(sym(&p, "msg"), 0x1001_0000);
    assert_eq!(sym(&p, "main"), 0x0040_0000);
    assert!(p.symbol("main").unwrap().global);
    assert!(!p.symbol("msg").unwrap().global);
    assert_eq!(data_at(&p, 0x1001_0000, 15), b"Hello, world!\n\0");
    assert_eq!(p.entry_point(true), 0x0040_0000);
    assert!(p.diagnostics.is_empty());
}

#[test]
fn text_entries_carry_source_and_expansion_info() {
    let src = "  lw   $t0 ,4( $sp )   # load\nloop: add $t0,$t1,$t2\n li $t0, 0x12345678\n";
    let p = asm(src);
    assert_eq!(p.text.len(), 4);
    assert_eq!(p.text[0].source, "lw $t0, 4($sp)");
    assert_eq!(p.text[0].loc.line, 1);
    assert_eq!((p.text[0].expansion_index, p.text[0].expansion_len), (0, 1));
    assert_eq!(p.text[1].source, "add $t0, $t1, $t2");
    assert_eq!(p.text[1].loc.line, 2);
    assert_eq!(p.text[2].source, "li $t0, 0x12345678");
    assert_eq!((p.text[2].expansion_index, p.text[2].expansion_len), (0, 2));
    assert_eq!((p.text[3].expansion_index, p.text[3].expansion_len), (1, 2));
    assert!(p.text[3].is_expanded());
    assert_eq!(p.addresses_for_line(p.text[2].loc), vec![0x0040_0008, 0x0040_000c]);
    // Expressions keep single spaces; macro/eqv text is substituted.
    let p = asm(".eqv N 5\naddi   $t0,  $t0,   N  +  1");
    assert_eq!(p.text[0].source, "addi $t0, $t0, 5 + 1");
}

#[test]
fn mnemonics_and_directives_are_case_insensitive() {
    let p = asm(".DATA\nx: .WORD 1\n.Text\nADD $t0, $T1, $t2\nLw $t0, x");
    assert_eq!(dis(&p)[0], "add $t0, $t1, $t2");
    assert_eq!(p.text.len(), 3);
}

#[test]
fn labels_are_case_sensitive() {
    let p = asm("Loop: nop\nloop: nop\nj Loop\nj loop");
    assert_eq!(sym(&p, "Loop"), 0x0040_0000);
    assert_eq!(sym(&p, "loop"), 0x0040_0004);
}

#[test]
fn commas_are_optional_like_mars() {
    assert_eq!(words("add $t0 $t1 $t2"), words("add $t0, $t1, $t2"));
    assert_eq!(words("addi $t0 $t1 -5"), words("addi $t0, $t1, -5"));
    assert_eq!(words("lw $t0 4($sp)"), words("lw $t0, 4($sp)"));
}

#[test]
fn random_input_never_panics() {
    const POOL: &[&str] = &[
        "add",
        "li",
        "la",
        "lw",
        "sw",
        "beq",
        "blt",
        "j",
        "jal",
        ".word",
        ".half",
        ".byte",
        ".data",
        ".text",
        ".ktext",
        ".macro",
        ".end_macro",
        ".eqv",
        ".align",
        ".space",
        ".asciiz",
        ".double",
        ".float",
        "$t0",
        "$f2",
        "$f3",
        "$t10",
        "$ra",
        "label",
        "x:",
        "y:",
        "(",
        ")",
        ",",
        ",",
        "4",
        "-1",
        "0",
        "31",
        "32",
        "0x7fffffff",
        "0xffffffff",
        "'a'",
        "\"s\"",
        "%a",
        ":",
        "+",
        "-",
        "*",
        "/",
        "<<",
        "~",
        "1.5",
        "m",
        "m(",
        "ld",
        "ulh",
        "li.d",
        "li.s",
        ".extern",
        ".globl",
        "#c",
        "$12",
        "mfc0",
        "c.eq.d",
        "bc1t",
        "nop",
        "div",
        "rem",
        "mulo",
        "ext",
        "x",
        "y",
        "rol",
        "ush",
        "mfc1.d",
        "l.d",
        "syscall",
        "break",
        "addi",
        "andi",
        ".set",
        ".ent",
        ":3",
        "x+4($t1)",
    ];
    let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let mut program = String::new();
    for _ in 0..3_000 {
        let len = next(7);
        let line: Vec<&str> = (0..len).map(|_| POOL[next(POOL.len())]).collect();
        let line = line.join(if next(2) == 0 { " " } else { "" });
        for opts in [AsmOptions::default(), AsmOptions { allow_pseudo: false, delay_slots: true, ..Default::default() }]
        {
            let _ = assemble(&line, &opts);
            let _ = assemble(&format!(".macro m(%a)\n{line}\n.end_macro\nm(x)\nx: {line}"), &opts);
        }
        program.push_str(&line);
        program.push('\n');
    }
    // The whole soup at once (macros defined on one line get used later).
    let start = std::time::Instant::now();
    let _ = assemble(&program, &AsmOptions::default());
    let _ = assemble(&program, &AsmOptions { allow_pseudo: false, ..Default::default() });
    assert!(start.elapsed().as_secs() < 10, "random program took {:?}", start.elapsed());
}

#[test]
fn runaway_macro_recursion_is_stopped() {
    // Each level calls itself twice: without a limit this would be 2^32 lines.
    let d = errs(".macro twice\ntwice\ntwice\n.end_macro\ntwice\nnop");
    assert_eq!(d.len(), 1, "{d:#?}");
    assert!(d[0].message.contains("nested more than 32 levels"), "{}", d[0].message);
    // Lots of legitimate-looking expansion is capped too.
    let mut src = String::from(".macro big\n");
    src.push_str(&"nop\n".repeat(1_000));
    src.push_str(".end_macro\n");
    src.push_str(&"big\n".repeat(300));
    let d = errs(&src);
    assert_eq!(d.len(), 1);
    assert!(d[0].message.contains("produced more than 250000 lines"), "{}", d[0].message);
}

#[test]
fn ten_thousand_lines_assemble_quickly() {
    let mut src = String::from(".data\narr: .word 1, 2, 3\n.text\nmain:\n");
    for i in 0..2_500 {
        src.push_str(&format!("loop{i}: addi $t0, $t0, {i}\n"));
        src.push_str("    lw $t1, arr($t0)\n");
        src.push_str(&format!("    blt $t0, $t1, loop{i}\n"));
        src.push_str("    li $t2, 0x12345678   # comment\n");
    }
    let start = std::time::Instant::now();
    let p = asm(&src);
    let elapsed = start.elapsed();
    assert_eq!(p.text.len(), 2_500 * 8);
    // Generous bound for unoptimised CI machines; typically far less.
    assert!(elapsed.as_millis() < 2_000, "assembling 10k lines took {elapsed:?}");
}

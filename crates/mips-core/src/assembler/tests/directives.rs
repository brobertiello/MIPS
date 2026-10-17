//! Segments, data directives, alignment, labels, `.extern`, `.globl`,
//! `.include`.

use super::{asm, asm_with, data_at, dis, errs_with, messages, sym, words};
use crate::assembler::AsmOptions;
use crate::layout::{EXCEPTION_HANDLER, KDATA_BASE, KTEXT_BASE};
use crate::program::{DataKind, Severity, SourceLoc};
use std::path::{Path, PathBuf};

#[test]
fn data_layout_and_automatic_alignment() {
    let p = asm(".data\nx: .word 1, 2\ny: .byte 3\nz: .half 4\nw: .word 5\nv: .byte 6\nd: .double 1.0");
    assert_eq!(sym(&p, "x"), 0x1001_0000);
    assert_eq!(sym(&p, "y"), 0x1001_0008);
    assert_eq!(sym(&p, "z"), 0x1001_000a);
    assert_eq!(sym(&p, "w"), 0x1001_000c);
    assert_eq!(sym(&p, "v"), 0x1001_0010);
    assert_eq!(sym(&p, "d"), 0x1001_0018);
    assert_eq!(data_at(&p, 0x1001_0000, 20), [1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 4, 0, 5, 0, 0, 0, 6, 0, 0, 0]);
    assert_eq!(data_at(&p, 0x1001_0018, 8), 1.0f64.to_le_bytes());
    // Contiguous data (including alignment padding) forms one chunk.
    assert_eq!(p.data.len(), 1);
    assert_eq!(p.data[0].addr, 0x1001_0000);
    assert_eq!(p.data_size(), 32);
}

#[test]
fn data_declarations_are_recorded() {
    let src = "
        .extern counter 6
        .data
nums:   .word 1, 2, 3
        .byte 'a'
arr:
first:  .half 7:3
pi:     .float 3.14
e:      .double 2.71, 1.0
s:      .ascii \"ab\"
z:      .asciiz \"hi\", \"x\"
buf:    .space 10
none:   .space 0
        .align 2
w:      .word nums
        .text
code:   .word 0x00000000
        .kdata
k:      .word 5
";
    let p = asm(src);
    let items: Vec<(u32, DataKind, u32, Vec<&str>, u32)> = p
        .data_items
        .iter()
        .map(|d| (d.addr, d.kind, d.size, d.labels.iter().map(String::as_str).collect(), d.loc.line))
        .collect();
    let d = 0x1001_0000;
    assert_eq!(
        items,
        [
            (0x1000_0000, DataKind::Extern, 6, vec!["counter"], 2),
            (d, DataKind::Word, 12, vec!["nums"], 4),
            (d + 12, DataKind::Byte, 1, vec![], 5),
            (d + 14, DataKind::Half, 6, vec!["arr", "first"], 7),
            (d + 20, DataKind::Float, 4, vec!["pi"], 8),
            (d + 24, DataKind::Double, 16, vec!["e"], 9),
            (d + 40, DataKind::Ascii, 2, vec!["s"], 10),
            (d + 42, DataKind::Asciiz, 5, vec!["z"], 11),
            (d + 47, DataKind::Space, 10, vec!["buf"], 12),
            (d + 57, DataKind::Space, 0, vec!["none"], 13),
            (d + 60, DataKind::Word, 4, vec!["w"], 15),
            (KDATA_BASE, DataKind::Word, 4, vec!["k"], 19),
        ]
    );
    // `.word` in .text is code, not a variable.
    assert!(p.data_items.iter().all(|i| i.labels != ["code"]));
    assert_eq!(p.data_items[3].count(), 3);
    assert_eq!(p.data_item_at(d + 50).map(|i| i.kind), Some(DataKind::Space));
    assert_eq!(p.data_item_at(d + 13), None, "alignment padding");
    // Data ranges cover the .space and .extern areas too.
    assert_eq!(p.data_ranges(), [(0x1000_0000, 0x1000_0006), (d, d + 64), (KDATA_BASE, KDATA_BASE + 4)]);
}

#[test]
fn label_on_its_own_line_binds_to_the_aligned_address() {
    let p = asm(".data\n.byte 1\narr:\n\n.word 7\n");
    assert_eq!(sym(&p, "arr"), 0x1001_0004);
    // ...but a label before a segment switch stays in the old segment.
    let p = asm(".data\n.byte 1\nend_data:\n.text\nmain: nop");
    assert_eq!(sym(&p, "end_data"), 0x1001_0001);
    assert_eq!(sym(&p, "main"), 0x0040_0000);
}

#[test]
fn explicit_align_and_align_zero() {
    let p = asm(".data\n.byte 1\n.align 2\na: .byte 2\n.align 3\nbb: .byte 3\n.align 1\nc: .byte 4");
    assert_eq!(sym(&p, "a"), 0x1001_0004);
    assert_eq!(sym(&p, "bb"), 0x1001_0008);
    assert_eq!(sym(&p, "c"), 0x1001_000a);
    let p = asm(".data\n.byte 1\n.align 0\nw: .word 2\nh: .half 3\nd: .double 1.5");
    assert_eq!(sym(&p, "w"), 0x1001_0001);
    assert_eq!(sym(&p, "h"), 0x1001_0005);
    assert_eq!(sym(&p, "d"), 0x1001_0007);
    assert_eq!(data_at(&p, 0x1001_0001, 6), [2, 0, 0, 0, 3, 0]);
    // A segment directive turns automatic alignment back on.
    let p = asm(".data\n.align 0\n.byte 1\n.data\nw: .word 2");
    assert_eq!(sym(&p, "w"), 0x1001_0004);
}

#[test]
fn align_in_text_pads_with_nops() {
    let p = asm("nop\n.align 3\nnext: addi $t0, $t0, 1");
    assert_eq!(p.text.len(), 3);
    assert_eq!(p.text[1].word, 0);
    assert_eq!(p.text[1].source, ".align 3");
    assert_eq!(sym(&p, "next"), 0x0040_0008);
}

#[test]
fn repeat_counts_space_and_values() {
    let p = asm(".data\na: .word 7:3\nbs: .byte 'a':2, 'b'\nc: .space 5\nd: .half -1, 65535\ne: .byte -128, 255");
    assert_eq!(sym(&p, "a"), 0x1001_0000);
    assert_eq!(data_at(&p, 0x1001_0000, 12), [7, 0, 0, 0, 7, 0, 0, 0, 7, 0, 0, 0]);
    assert_eq!(sym(&p, "bs"), 0x1001_000c);
    assert_eq!(data_at(&p, 0x1001_000c, 3), *b"aab");
    assert_eq!(sym(&p, "c"), 0x1001_000f);
    assert_eq!(sym(&p, "d"), 0x1001_0014);
    assert_eq!(data_at(&p, 0x1001_0014, 4), [0xff, 0xff, 0xff, 0xff]);
    assert_eq!(sym(&p, "e"), 0x1001_0018);
    assert_eq!(data_at(&p, 0x1001_0018, 2), [0x80, 0xff]);
    let p = asm(".data\n.float 2.5:2\n.word 0xffffffff, -1, -2147483648");
    assert_eq!(data_at(&p, 0x1001_0000, 8), [2.5f32.to_le_bytes(), 2.5f32.to_le_bytes()].concat());
    assert_eq!(data_at(&p, 0x1001_0008, 12), [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0x80]);
}

#[test]
fn strings_and_escapes() {
    let p = asm(
        ".data\ns: .ascii \"ab\"\nt: .asciiz \"c\", \"d\"\nu: .asciiz \"q\\n\\t\\r\\\\\\\"\\'\\0\\x41#not a comment\"",
    );
    assert_eq!(sym(&p, "s"), 0x1001_0000);
    assert_eq!(sym(&p, "t"), 0x1001_0002);
    assert_eq!(data_at(&p, 0x1001_0000, 6), *b"abc\0d\0");
    assert_eq!(sym(&p, "u"), 0x1001_0006);
    let expected = b"q\n\t\r\\\"'\0A#not a comment\0";
    assert_eq!(data_at(&p, 0x1001_0006, expected.len()), expected);
    // Characters are single Latin-1 bytes, as in MARS: 'é' is the same byte
    // in a string and as a character literal, and "café" is 4 bytes long.
    let p = asm(".data\ns: .asciiz \"café\"\nc: .byte 'é'");
    assert_eq!(data_at(&p, 0x1001_0000, 6), [b'c', b'a', b'f', 0xe9, 0, 0xe9]);
    assert_eq!(sym(&p, "c"), 0x1001_0005);
    assert!(messages(".data\n.asciiz \"→\"")[0].contains("only characters up to U+00FF are allowed"));
}

#[test]
fn float_and_double_bits() {
    let p = asm(".data\nf: .float 1.5, -2.0e-3, 3, inf, -inf\nd: .double 0.1, nan");
    let mut expected = Vec::new();
    for v in [1.5f32, -2.0e-3, 3.0, f32::INFINITY, f32::NEG_INFINITY] {
        expected.extend_from_slice(&v.to_le_bytes());
    }
    assert_eq!(data_at(&p, 0x1001_0000, 20), expected);
    assert_eq!(sym(&p, "d"), 0x1001_0018);
    assert_eq!(data_at(&p, 0x1001_0018, 8), 0.1f64.to_le_bytes());
    let nan = f64::from_le_bytes(data_at(&p, 0x1001_0020, 8).try_into().unwrap());
    assert!(nan.is_nan());
}

#[test]
fn words_can_hold_labels_and_expressions() {
    let p = asm(".data\ntable: .word a, bb, table+8, bb-a\n.text\na: nop\nbb: nop");
    assert_eq!(
        data_at(&p, 0x1001_0000, 16),
        [0x00, 0x00, 0x40, 0x00, 0x04, 0x00, 0x40, 0x00, 0x08, 0x00, 0x01, 0x10, 4, 0, 0, 0]
    );
}

#[test]
fn word_in_text_is_an_instruction_word() {
    let p = asm("main: .word 0x012A4020, main\n.word 0:2\nnop");
    assert_eq!(p.text.len(), 5);
    assert_eq!(p.text[0].word, 0x012A_4020);
    assert_eq!(p.text[0].source, ".word 0x012A4020, main");
    assert_eq!(p.text[1].word, 0x0040_0000);
    assert_eq!(p.text[2].word, 0);
    assert_eq!(p.text[4].addr, 0x0040_0010);
    assert_eq!(dis(&p)[0], "add $t0, $t1, $t2");
}

#[test]
fn segment_addresses_and_resuming() {
    let p = asm(".text\nnop\n.data\n.word 1\n.text\nsecond: nop\n.data\nnext: .word 2");
    assert_eq!(sym(&p, "second"), 0x0040_0004);
    assert_eq!(sym(&p, "next"), 0x1001_0004);
    let p = asm(".text 0x00400100\nstart: nop\n.data 0x10010100\nd: .byte 1");
    assert_eq!(sym(&p, "start"), 0x0040_0100);
    assert_eq!(sym(&p, "d"), 0x1001_0100);
    assert_eq!(p.entry_point(false), 0x0040_0100);
}

#[test]
fn kernel_segments() {
    let src =
        ".kdata\nsave: .word 0\n.ktext 0x80000180\nhandler: mfc0 $k0, $14\neret\n.ktext\nother: nop\n.text\nmain: nop";
    let p = asm(src);
    assert_eq!(sym(&p, "save"), KDATA_BASE);
    assert_eq!(sym(&p, "handler"), EXCEPTION_HANDLER);
    assert!(p.has_exception_handler());
    assert_eq!(sym(&p, "other"), EXCEPTION_HANDLER + 8);
    // Text is sorted by address: user code first, then kernel code.
    assert_eq!(p.text[0].addr, 0x0040_0000);
    assert_eq!(p.text[1].addr, EXCEPTION_HANDLER);
    let p = asm(".ktext\nk: nop");
    assert_eq!(sym(&p, "k"), KTEXT_BASE);
    assert!(!p.has_exception_handler());
}

#[test]
fn extern_symbols() {
    let p = asm(".extern foo 4\n.extern bar 6\n.extern baz 1\n.text\nlw $t0, foo\nsw $t0, bar");
    assert_eq!(sym(&p, "foo"), 0x1000_0000);
    assert_eq!(sym(&p, "bar"), 0x1000_0004);
    assert_eq!(sym(&p, "baz"), 0x1000_000c);
    assert!(p.symbol("foo").unwrap().global);
    assert_eq!(dis(&p), ["lui $at, 0x1000", "lw $t0, 0($at)", "lui $at, 0x1000", "sw $t0, 4($at)"]);
}

#[test]
fn symbols_are_sorted_by_address_then_name() {
    let p = asm(".data\nzeta: alpha: .word 1\n.text\nmain: nop\nbee: a: nop");
    let names: Vec<&str> = p.symbols.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["main", "a", "bee", "alpha", "zeta"]);
    assert_eq!(p.label_at(0x0040_0004), Some("a"));
    assert_eq!(p.symbol("bee").unwrap().loc, SourceLoc::new(0, 5));
}

#[test]
fn forward_and_backward_references() {
    let src = "main: beq $t0, $t1, end\nloop: addi $t0, $t0, 1\n bne $t0, $t1, loop\n j loop\n jal main\nend: nop";
    assert_eq!(words(src), [0x1109_0004, 0x2108_0001, 0x1509_FFFE, 0x0810_0001, 0x0C10_0000, 0]);
}

#[test]
fn label_plus_offset() {
    let p = asm(
        ".data\narr: .word 1, 2, 3\n.text\nla $t0, arr+8\nlw $t1, arr+4($t2)\nbeq $t0, $t0, after+4\nafter: nop\nnop",
    );
    assert_eq!(
        dis(&p),
        [
            "lui $at, 0x1001",
            "ori $t0, $at, 8",
            "lui $at, 0x1001",
            "addu $at, $at, $t2",
            "lw $t1, 4($at)",
            "beq $t0, $t0, 0x0040001c",
            "nop",
            "nop"
        ]
    );
}

#[test]
fn globl_and_ignored_directive_warnings() {
    let p = asm(".globl main, helper\n.ent main\nmain: nop\n.end main\n.set noreorder");
    assert!(p.symbol("main").unwrap().global);
    let warnings: Vec<&str> = p.diagnostics.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(warnings.len(), 3, "{warnings:?}");
    assert!(p.diagnostics.iter().all(|d| d.severity == Severity::Warning));
    assert!(warnings[0].contains("'helper' is never defined"));
    assert!(warnings[1].contains("'.ent' is not supported"));
    assert_eq!(p.diagnostics[1].loc.line, 2);
    assert!(warnings[2].contains("'.end'"));
}

#[test]
fn gcc_directives_with_at_signs_are_ignored_with_a_warning() {
    let src = "main: nop\n.type main, @function\n.section .text.startup,\"ax\",@progbits\nlbl: .size main, 4 @ x";
    let p = asm(src);
    let warnings: Vec<(u32, &str)> = p.diagnostics.iter().map(|d| (d.loc.line, d.message.as_str())).collect();
    assert_eq!(
        warnings,
        [
            (2, "'.type' is not supported and was ignored"),
            (3, "'.section' is not supported and was ignored"),
            (4, "'.size' is not supported and was ignored"),
        ]
    );
    assert!(p.diagnostics.iter().all(|d| d.severity == Severity::Warning));
    assert_eq!(p.diagnostics[0].column, Some(1));
    // The label in front of the ignored directive is still defined.
    assert_eq!(sym(&p, "lbl"), 0x0040_0004);
    // Other statements still report the bad character.
    assert_eq!(messages(".word 1 @ 2\n.typo x, @y"), ["unexpected character '@'", "unexpected character '@'"]);
}

#[test]
fn comma_less_lists_with_signed_numbers() {
    // Like MARS, a sign written against a number but apart from the value
    // before it starts a new item...
    let p = asm(".data\na: .word 1 -2\nb2: .word 1, -2\nc: .byte 3 -7 +12 'a' -1\nf: .float 1.5 -2.5");
    assert_eq!(sym(&p, "b2"), sym(&p, "a") + 8);
    assert_eq!(data_at(&p, sym(&p, "a"), 8), data_at(&p, sym(&p, "b2"), 8));
    assert_eq!(data_at(&p, sym(&p, "c"), 5), [3, 0xf9, 12, b'a', 0xff]);
    let f = sym(&p, "f");
    assert_eq!(data_at(&p, f, 8), [1.5f32.to_le_bytes(), (-2.5f32).to_le_bytes()].concat());
    // ...while these stay expressions: after a binary operator a signed
    // number ends the expression, and with commas nothing is split.
    let p = asm(
        ".data\na: .word 1 - 2\nb2: .word 1-2\nc: .word c -4\nd: .word (1) -2\ne: .word 5 - 2 -1\nf: .word 10 * 2 -1\n\
         g: .word 'z' - 'a' +1\nh: .word 1, 10 -1\ni: .word 0",
    );
    assert_eq!(data_at(&p, sym(&p, "a"), 4), (-1i32).to_le_bytes());
    assert_eq!(data_at(&p, sym(&p, "b2"), 4), (-1i32).to_le_bytes());
    assert_eq!(data_at(&p, sym(&p, "c"), 4), (sym(&p, "c") - 4).to_le_bytes());
    assert_eq!(data_at(&p, sym(&p, "d"), 4), (-1i32).to_le_bytes());
    for (label, value) in [("e", 2u32), ("f", 19), ("g", 26)] {
        assert_eq!(data_at(&p, sym(&p, label), 4), value.to_le_bytes(), "{label}");
    }
    assert_eq!(sym(&p, "f") - sym(&p, "e"), 4);
    assert_eq!(data_at(&p, sym(&p, "h"), 8), [1u32.to_le_bytes(), 9u32.to_le_bytes()].concat());
    assert_eq!(sym(&p, "i") - sym(&p, "h"), 8);
    // Instruction operands too (as in `sw $ra, FRAME -4($sp)`).
    assert_eq!(
        words(".eqv FRAME 32\nsw $ra, FRAME -4($sp)\nlw $t0, 8 -4($sp)\nli $t0, 'z' - 'a' +1"),
        words("sw $ra, 28($sp)\nlw $t0, 4($sp)\nli $t0, 26")
    );
    // `.eqv` substitutes text, as in MARS: `SIZE -1` reads like `10 -1`, two values.
    let p = asm(".eqv SIZE 10\n.data\na: .word SIZE -1\nb: .word (SIZE) -1\nc: .word SIZE - 1");
    assert_eq!(data_at(&p, sym(&p, "a"), 8), [10u32.to_le_bytes(), (-1i32).to_le_bytes()].concat());
    assert_eq!(data_at(&p, sym(&p, "b"), 4), 9u32.to_le_bytes());
    assert_eq!(data_at(&p, sym(&p, "c"), 4), 9u32.to_le_bytes());
}

#[test]
fn asciz_is_an_alias_of_asciiz() {
    let p = asm(".data\ns: .asciz \"hi\", \"x\"\nt: .ASCIZ \"y\"");
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    assert_eq!(data_at(&p, sym(&p, "s"), 7), *b"hi\0x\0y\0");
    assert_eq!(sym(&p, "t"), sym(&p, "s") + 5);
    // It is a directive name like any other.
    assert!(messages(".asciz: nop")[0].contains("is a directive"));
    assert!(messages(".eqv .asciz 1")[0].contains("is a directive"));
}

#[test]
fn eqv_substitution() {
    assert_eq!(words(".eqv N 10\nli $t0, N"), words("li $t0, 10"));
    assert_eq!(words(".eqv REG $t1\nadd REG, REG, REG"), words("add $t1, $t1, $t1"));
    assert_eq!(words(".eqv FOUR 4\n.eqv EIGHT FOUR*2\nli $t0, EIGHT"), words("li $t0, 8"));
    assert_eq!(words(".eqv EXIT li $v0, 10\nEXIT\nsyscall"), words("li $v0, 10\nsyscall"));
    let p = asm(".eqv SIZE 12\n.data\nbuf: .space SIZE\nafter: .word SIZE");
    assert_eq!(sym(&p, "after"), 0x1001_000c);
    assert_eq!(data_at(&p, 0x1001_000c, 4), [12, 0, 0, 0]);
    // Substitution only applies after the definition.
    let m = messages("li $t0, N\n.eqv N 3");
    assert_eq!(m, ["label 'N' is not defined"]);
}

/// A fresh, empty temporary directory for include tests.
fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mips-asm-test-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &Path, name: &str, text: &str) {
    std::fs::write(dir.join(name), text).unwrap();
}

#[test]
fn include_files() {
    let dir = temp_dir("include");
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    write(&dir, "defs.asm", ".eqv COUNT 3\n.include \"lib/macros.asm\"\n");
    write(&dir.join("lib"), "macros.asm", ".macro exit\n  li $v0, 10\n  syscall\n.end_macro\n");
    write(&dir, "data.asm", ".data\nvalues: .word 1, 2, COUNT\n");
    let src = ".include \"defs.asm\"\n.include \"data.asm\"\n.text\nmain: lw $t0, values\nexit\n";
    let opts = AsmOptions { file_name: "main.asm".into(), base_dir: Some(dir.clone()), ..Default::default() };
    let p = asm_with(src, &opts);
    // Included files are named relative to the main file's folder.
    let names: Vec<&str> = p.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["main.asm", "defs.asm", "lib/macros.asm", "data.asm"]);
    assert_eq!(data_at(&p, 0x1001_0008, 4), [3, 0, 0, 0]);
    assert_eq!(p.symbol("values").unwrap().loc, SourceLoc::new(3, 2));
    assert_eq!(p.text.len(), 4);
    // Macro expansion statements carry the invocation line in the main file.
    assert_eq!(p.text[2].loc, SourceLoc::new(0, 5));
    // Errors inside an included file point into that file.
    write(&dir, "bad.asm", "nop\naddd $t0, $t1, $t2\n");
    let d = errs_with(".include \"bad.asm\"", &opts);
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].loc, SourceLoc::new(1, 2));
    assert_eq!(d[0].column, Some(1));
    // File names may use any character (strings themselves hold Latin-1 bytes).
    write(&dir, "café.asm", "nop\n");
    write(&dir, "日本.asm", "nop\nnop\n");
    let p = asm_with(".include \"café.asm\"\n.include \"日本.asm\"", &opts);
    assert_eq!(p.text.len(), 3);
    assert_eq!(p.files[2].name, "日本.asm");
    // An included UTF-16 file with a byte-order mark (Notepad's "Unicode",
    // PowerShell 5.1's `>`) is converted, with a warning, as front ends
    // convert the main file.
    let utf16: Vec<u8> = [0xff, 0xfe].into_iter().chain("nop\r\n".encode_utf16().flat_map(u16::to_le_bytes)).collect();
    std::fs::write(dir.join("wide.asm"), &utf16).unwrap();
    let p = asm_with("nop\n.include \"wide.asm\"", &opts);
    assert_eq!(p.text.len(), 2);
    let warnings: Vec<&str> = p.diagnostics.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(warnings, ["'wide.asm' is saved as UTF-16 (little-endian); it was converted (save it as UTF-8)"]);
    assert_eq!(p.diagnostics[0].loc, SourceLoc::new(0, 2));
    // Without the mark it is one error, in that file.
    std::fs::write(dir.join("wide.asm"), &utf16[2..]).unwrap();
    let d = errs_with("nop\n.include \"wide.asm\"", &opts);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].message, "this file looks like UTF-16 text; save it as UTF-8 or ASCII");
    assert_eq!(d[0].loc, SourceLoc::new(1, 1));
    // Other bytes that are not UTF-8 are replaced, with a warning.
    std::fs::write(dir.join("latin1.asm"), b"# caf\xe9\nnop\n").unwrap();
    let p = asm_with(".include \"latin1.asm\"", &opts);
    assert_eq!(p.text.len(), 1);
    assert_eq!(p.diagnostics.len(), 1, "{:?}", p.diagnostics);
    assert_eq!(p.diagnostics[0].severity, Severity::Warning);
    assert_eq!(
        p.diagnostics[0].message,
        "'latin1.asm' is not valid UTF-8 text; unreadable bytes were replaced (save it as UTF-8)"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn included_files_are_named_relative_to_the_main_file() {
    use crate::assembler::preprocess::include_display_name as name;
    let base = Some(Path::new("course/hw1"));
    assert_eq!(name(Path::new("course/hw1/util.asm"), base), "util.asm");
    assert_eq!(name(Path::new("course/hw1/a/util.asm"), base), "a/util.asm");
    assert_eq!(name(Path::new("course/hw1/./b/../b/util.asm"), base), "b/util.asm");
    assert_eq!(name(Path::new("course/hw1/../lib/io.asm"), base), "../lib/io.asm");
    assert_eq!(name(Path::new("./x.asm"), Some(Path::new("."))), "x.asm");
    assert_eq!(name(Path::new("lib/x.asm"), None), "lib/x.asm", "no base folder: relative to the current one");
    // Two included files with the same name in different folders are told apart.
    let dir = temp_dir("same_name");
    for sub in ["a", "b"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
        write(&dir.join(sub), "util.asm", "nop\n");
    }
    let opts = AsmOptions { file_name: "main.asm".into(), base_dir: Some(dir.clone()), ..Default::default() };
    let p = asm_with(".include \"a/util.asm\"\n.include \"b/util.asm\"\n", &opts);
    let names: Vec<&str> = p.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["main.asm", "a/util.asm", "b/util.asm"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn include_cycles_and_missing_files() {
    let dir = temp_dir("cycle");
    write(&dir, "a.asm", "nop\n.include \"b.asm\"\n");
    write(&dir, "b.asm", ".include \"a.asm\"\n");
    let opts = AsmOptions { file_name: "main.asm".into(), base_dir: Some(dir.clone()), ..Default::default() };
    let d = errs_with(".include \"a.asm\"\nnop", &opts);
    assert_eq!(d.len(), 1, "{d:?}");
    assert!(d[0].message.contains("circular '.include'"), "{}", d[0].message);
    assert_eq!(d[0].loc.line, 1);
    // A file that includes itself.
    write(&dir, "main.asm", ".include \"main.asm\"\n");
    let d = errs_with(".include \"main.asm\"", &opts);
    assert!(d[0].message.contains("circular"), "{}", d[0].message);
    // Including the same file twice (no cycle) is fine and reuses its entry.
    write(&dir, "c.asm", "nop\n");
    let p = asm_with(".include \"c.asm\"\n.include \"c.asm\"", &opts);
    assert_eq!(p.text.len(), 2);
    assert_eq!(p.files.len(), 2);
    let d = errs_with(".include \"missing.asm\"", &opts);
    assert!(d[0].message.starts_with("cannot read included file"), "{}", d[0].message);
    let d = errs_with(".include missing.asm", &opts);
    assert!(d[0].message.contains("double quotes"), "{}", d[0].message);
    let _ = std::fs::remove_dir_all(&dir);
}

//! Every real instruction re-assembles from its disassembly, plus known
//! encodings and the operand-form tables.

use super::{asm, asm_with, words};
use crate::assembler::instr::{Expander, Val, forms_for, pseudo_form_mnemonics};
use crate::assembler::operands::{K, Opnd};
use crate::assembler::{AsmOptions, directive_names, pseudo_mnemonics};
use crate::isa::{DisasmOptions, Fields, OPS, Op, Syntax, decode, disassemble, encode};
use crate::layout::TEXT_BASE;

fn sample_fields(op: Op, variant: usize) -> Fields {
    let mut f = Fields {
        rs: 9,
        rt: 10,
        rd: 8,
        sa: 3,
        imm: 0xFFFC,
        target: 0x0010_0004,
        code: 0,
        fs: 2,
        ft: 4,
        fd: 6,
        cc: 3,
        pos: 4,
        size: 8,
    };
    if variant == 1 {
        // Alternate (short) forms: cc 0, no code, positive immediates, $ra link.
        f = Fields { rs: 4, rt: 17, rd: 31, sa: 31, imm: 0x7FFF, target: 0x0010_0100, cc: 0, pos: 0, size: 32, ..f };
        f.fs = 30;
        f.ft = 0;
        f.fd = 28;
    }
    match op.syntax() {
        Syntax::Code => f.code = if variant == 1 { 0 } else { 0xF_FFFF },
        Syntax::RsLabel => f.rt = 0,
        _ => {}
    }
    f
}

fn round_trip(opts: &DisasmOptions, variant: usize, allow_pseudo: bool) {
    let asm_opts = AsmOptions { allow_pseudo, ..Default::default() };
    for info in OPS {
        let f = sample_fields(info.op, variant);
        let word = encode(info.op, &f);
        let instr = decode(word).unwrap_or_else(|| panic!("{} did not decode", info.mnemonic));
        let text = disassemble(&instr, TEXT_BASE, opts);
        let p = asm_with(&text, &asm_opts);
        assert_eq!(p.text.len(), 1, "'{text}' assembled to {} words", p.text.len());
        assert_eq!(
            p.text[0].word, word,
            "'{text}' assembled to 0x{:08x}, expected 0x{word:08x} ({})",
            p.text[0].word, info.mnemonic
        );
    }
}

#[test]
fn every_op_reassembles_from_its_disassembly() {
    round_trip(&DisasmOptions::default(), 0, true);
    round_trip(&DisasmOptions::default(), 1, true);
}

#[test]
fn every_op_reassembles_with_numeric_registers_and_hex() {
    let opts = DisasmOptions { reg_names: false, hex_imm: true, symbols: None };
    round_trip(&opts, 0, true);
    round_trip(&opts, 1, true);
}

#[test]
fn every_op_reassembles_with_pseudo_instructions_disabled() {
    round_trip(&DisasmOptions::default(), 0, false);
    round_trip(&DisasmOptions::default(), 1, false);
}

#[test]
fn disassembly_with_labels_reassembles() {
    let src = "main: beq $t0, $t1, done\n j main\n jal done\n bc1t 2, main\ndone: jr $ra";
    let p = asm(src);
    let lookup = |a: u32| p.label_at(a).map(str::to_string);
    let opts = DisasmOptions { symbols: Some(&lookup), ..Default::default() };
    let lines: Vec<String> = p
        .text
        .iter()
        .zip(["main: ", "", "", "", "done: "])
        .map(|(e, l)| format!("{l}{}", disassemble(&decode(e.word).unwrap(), e.addr, &opts)))
        .collect();
    let again = asm(&lines.join("\n"));
    assert_eq!(
        again.text.iter().map(|e| e.word).collect::<Vec<_>>(),
        p.text.iter().map(|e| e.word).collect::<Vec<_>>()
    );
}

#[test]
fn known_encodings() {
    let cases: &[(&str, u32)] = &[
        ("add $t0, $t1, $t2", 0x012A_4020),
        ("addi $t0, $zero, 5", 0x2008_0005),
        ("lw $t0, 4($sp)", 0x8FA8_0004),
        ("sw $ra, -4($sp)", 0xAFBF_FFFC),
        ("syscall", 0x0000_000C),
        ("break", 0x0000_000D),
        ("break 3", 0x0000_00CD),
        ("eret", 0x4200_0018),
        ("nop", 0x0000_0000),
        ("sll $t0, $t1, 4", 0x0009_4100),
        ("srl $t0, $t1, 4", 0x0009_4102),
        ("rotr $t0, $t1, 4", 0x0029_4102),
        ("jr $ra", 0x03E0_0008),
        ("jalr $t9", 0x0320_F809),
        ("mult $t0, $t1", 0x0109_0018),
        ("mflo $t2", 0x0000_5012),
        ("mul $t0, $t1, $t2", 0x712A_4002),
        ("lui $t0, 0x1001", 0x3C08_1001),
        ("ori $t0, $t0, 0xffff", 0x3508_FFFF),
        ("add.s $f0, $f1, $f2", 0x4602_0800),
        ("c.eq.d $f2, $f4", 0x4624_1032),
        ("mfc0 $k0, $13", 0x401A_6800),
        ("mtc1 $t0, $f12", 0x4488_6000),
        ("lwc1 $f0, 8($sp)", 0xC7A0_0008),
        ("cvt.s.w $f0, $f0", 0x4680_0020),
        ("teqi $t0, 7", 0x050C_0007),
    ];
    for (src, word) in cases {
        assert_eq!(words(src), vec![*word], "{src}");
    }
    // j / jal to an address in the same region.
    assert_eq!(words("jal 0x00400000"), vec![0x0C10_0000]);
    assert_eq!(words("j 0x00400010"), vec![0x0810_0004]);
    // Branch to itself: offset -1.
    assert_eq!(words("here: beq $zero, $zero, here"), vec![0x1000_FFFF]);
    assert_eq!(words("bgez $t0, 0x00400008"), vec![0x0501_0001]);
}

#[test]
fn register_spellings() {
    assert_eq!(words("add $8, $9, $10"), words("add $t0, $t1, $t2"));
    assert_eq!(words("move $s8, $zero"), words("move $fp, $0"));
    assert_eq!(words("add $T0, $T1, $ZERO"), words("add $t0, $t1, $zero"));
}

#[test]
fn alternate_real_forms() {
    let opts = AsmOptions { allow_pseudo: false, ..Default::default() };
    let w = |s: &str| asm_with(s, &opts).text.iter().map(|e| e.word).collect::<Vec<_>>();
    assert_eq!(w("jalr $t1"), w("jalr $ra, $t1"));
    assert_eq!(w("x: bc1t x"), w("x: bc1t 0, x"));
    assert_eq!(w("x: bc1f x"), w("x: bc1f 0, x"));
    assert_eq!(w("c.lt.s $f0, $f1"), w("c.lt.s 0, $f0, $f1"));
    assert_eq!(w("c.le.d $f0, $f2"), w("c.le.d 0, $f0, $f2"));
    assert_eq!(w("movf $t0, $t1"), w("movf $t0, $t1, 0"));
    assert_eq!(w("movt $t0, $t1"), w("movt $t0, $t1, 0"));
    assert_eq!(w("movf.s $f0, $f1"), w("movf.s $f0, $f1, 0"));
    assert_eq!(w("movt.d $f0, $f2"), w("movt.d $f0, $f2, 0"));
    assert_eq!(w("syscall"), w("syscall 0"));
    assert_eq!(w("break"), w("break 0"));
    assert_eq!(w("lw $t0, ($t1)"), w("lw $t0, 0($t1)"));
    assert_eq!(w("lw $t0, 8"), w("lw $t0, 8($zero)"));
    assert_eq!(w("sb $t0, -8"), w("sb $t0, -8($zero)"));
    assert_eq!(w("lwc1 $f0, ($sp)"), w("lwc1 $f0, 0($sp)"));
    assert_eq!(w("sdc1 $f2, 16"), w("sdc1 $f2, 16($zero)"));
    // `nop` is a basic instruction in MARS, so it works without pseudo-instructions.
    assert_eq!(w("nop"), vec![0]);
}

#[test]
fn expression_operands() {
    assert_eq!(words("addi $t0, $t0, 2 * (3 + 4)"), words("addi $t0, $t0, 14"));
    assert_eq!(words("li $t0, 1 << 4 | 1"), words("li $t0, 17"));
    assert_eq!(words("li $t0, 'A' + 1"), words("li $t0, 66"));
    assert_eq!(words("li $t0, '\\n'"), words("li $t0, 10"));
    assert_eq!(words("li $t0, 0b1010"), words("li $t0, 10"));
    assert_eq!(words("lw $t0, 4*2($sp)"), words("lw $t0, 8($sp)"));
    assert_eq!(words("sll $t0, $t0, 32 - 30"), words("sll $t0, $t0, 2"));
    assert_eq!(words("andi $t0, $t0, ~0xff00 & 0xffff"), words("andi $t0, $t0, 0x00ff"));
}

/// Sample operand text for each kind, chosen to be valid in every position.
fn sample(k: K) -> &'static str {
    match k {
        K::G => "$12",
        K::F => "$f2",
        K::I => "main",
        K::M => "4($t1)",
        K::X => "1.5",
    }
}

#[test]
fn every_listed_form_is_accepted() {
    use crate::assembler::lexer::lex_line;
    use crate::assembler::operands::{parse_float, parse_operand};
    let mut mnemonics: Vec<&str> = Op::all().map(|o| o.mnemonic()).collect();
    mnemonics.extend(pseudo_form_mnemonics());
    mnemonics.sort_unstable();
    mnemonics.dedup();
    for mn in mnemonics {
        let forms = forms_for(mn);
        assert!(!forms.is_empty(), "{mn} has no forms");
        for form in forms {
            let ops: Vec<Opnd> = form
                .kinds
                .iter()
                .map(|k| {
                    let toks = lex_line(sample(*k)).unwrap();
                    if *k == K::X {
                        Opnd::Float { v: parse_float(&toks, &|_| false).unwrap(), col: 1, text: "1.5".into() }
                    } else {
                        parse_operand(&toks, &|_| false).unwrap()
                    }
                })
                .collect();
            let mut resolve = |e: &crate::assembler::expr::Expr| {
                Ok(if e.has_label { Val { v: 0, label: true, known: false } } else { Val::constant(e.eval_const()?) })
            };
            let mut ex = Expander::new(true, false, &mut resolve);
            let r = ex.expand(mn, &ops);
            assert!(matches!(r, Ok(Some(ref g)) if !g.is_empty()), "form '{}' was rejected: {r:?}", form.syntax);
        }
    }
}

#[test]
fn pseudo_mnemonics_match_what_is_accepted() {
    let accepted: Vec<&str> = pseudo_form_mnemonics().collect();
    for mn in pseudo_mnemonics() {
        assert!(accepted.contains(mn), "{mn} is listed but has no pseudo form");
        assert_eq!(mn.to_ascii_lowercase(), *mn);
    }
    for mn in &accepted {
        if Op::from_mnemonic(mn).is_none() {
            assert!(pseudo_mnemonics().contains(mn), "pseudo mnemonic {mn} is missing from pseudo_mnemonics()");
        }
    }
    // Real mnemonics listed as pseudo must have a pseudo form different from
    // their real syntax.
    for mn in ["mul", "div", "divu", "beq", "bne"] {
        assert!(pseudo_mnemonics().contains(&mn));
    }
}

#[test]
fn every_directive_name_is_accepted() {
    for d in directive_names() {
        let line = match *d {
            ".text" | ".data" | ".ktext" | ".kdata" | ".set" => d.to_string(),
            ".word" | ".half" | ".byte" | ".float" | ".double" | ".space" | ".align" => format!(".data\n{d} 1"),
            ".ascii" | ".asciiz" | ".asciz" => format!(".data\n{d} \"x\""),
            ".globl" | ".global" => format!("{d} main\nmain: nop"),
            ".extern" => format!("{d} buf 4"),
            ".eqv" => format!("{d} N 4"),
            ".macro" => format!("{d} m\nnop\n.end_macro\nm"),
            ".end_macro" => ".macro m\n.end_macro".to_string(),
            ".include" => continue, // needs a file; covered in directives tests
            other => panic!("untested directive {other}"),
        };
        let p = asm(&line);
        assert!(p.diagnostics.is_empty(), "{d}: {:?}", p.diagnostics);
    }
}

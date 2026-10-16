//! `.macro` / `.end_macro`: parameters, invocation styles, overloading,
//! nesting, label renaming and error reporting.

use super::{asm, dis, errs, messages, one_error, sym, words};
use crate::program::SourceLoc;

const PRINT_INT: &str = ".macro print_int(%x)\n  li $v0, 1\n  move $a0, %x\n  syscall\n.end_macro\n";

#[test]
fn macro_with_parameter() {
    let p = asm(&format!("{PRINT_INT}main: print_int($t0)\nprint_int $t1\n"));
    assert_eq!(
        dis(&p),
        [
            "addiu $v0, $zero, 1",
            "addu $a0, $zero, $t0",
            "syscall",
            "addiu $v0, $zero, 1",
            "addu $a0, $zero, $t1",
            "syscall"
        ]
    );
    assert_eq!(p.text[1].source, "move $a0, $t0");
    // Expanded statements carry the invocation line.
    assert!(p.text[..3].iter().all(|e| e.loc == SourceLoc::new(0, 6)));
    assert!(p.text[3..].iter().all(|e| e.loc == SourceLoc::new(0, 7)));
    // A label on the invocation line binds to the first expanded instruction.
    assert_eq!(sym(&p, "main"), 0x0040_0000);
}

#[test]
fn parameter_list_styles() {
    let a = words(".macro add3 %d, %a, %b\nadd %d, %a, %b\n.end_macro\nadd3 $t0, $t1, $t2");
    let b = words(".macro add3(%d, %a, %b)\nadd %d, %a, %b\n.end_macro\nadd3($t0, $t1, $t2)");
    let c = words(".macro add3 (%d %a %b)\nadd %d, %a, %b\n.end_macro\nadd3 $t0 $t1 $t2");
    assert_eq!(a, words("add $t0, $t1, $t2"));
    assert_eq!(a, b);
    assert_eq!(a, c);
}

#[test]
fn arguments_can_be_expressions_and_memory_operands() {
    let src = ".data\nv: .word 0\n.text\n.macro load(%r, %addr)\nlw %r, %addr\n.end_macro\nload($t0, 4($sp))\nload($t1, v + 4)\n";
    assert_eq!(dis(&asm(src)), ["lw $t0, 4($sp)", "lui $at, 0x1001", "lw $t1, 4($at)"]);
}

#[test]
fn overloading_by_parameter_count() {
    let src = ".macro m\nnop\n.end_macro\n.macro m(%a)\naddi %a, %a, 1\n.end_macro\n.macro m(%a, %b)\nadd %a, %a, %b\n.end_macro\nm\nm($t0)\nm($t0, $t1)\nm()";
    assert_eq!(dis(&asm(src)), ["nop", "addi $t0, $t0, 1", "add $t0, $t0, $t1", "nop"]);
}

#[test]
fn nested_macros() {
    let src = format!(
        "{PRINT_INT}.macro print_twice(%r)\nprint_int(%r)\nprint_int(%r)\n.end_macro\n.macro exit\nli $v0, 10\nsyscall\n.end_macro\nprint_twice($s0)\nexit"
    );
    let p = asm(&src);
    assert_eq!(p.text.len(), 8);
    assert_eq!(dis(&p)[1], "addu $a0, $zero, $s0");
    assert_eq!(dis(&p)[4], "addu $a0, $zero, $s0");
    assert_eq!(dis(&p)[6], "addiu $v0, $zero, 10");
}

#[test]
fn labels_inside_macros_are_renamed_per_expansion() {
    let src = ".macro countdown(%n)\n  li $t0, %n\nloop: addi $t0, $t0, -1\n  bnez $t0, loop\n  j done\ndone:\n.end_macro\ncountdown(3)\ncountdown(5)\nloop: nop";
    let p = asm(src);
    assert_eq!(sym(&p, "loop_M0"), 0x0040_0004);
    assert_eq!(sym(&p, "done_M0"), 0x0040_0010);
    assert_eq!(sym(&p, "loop_M1"), 0x0040_0014);
    assert_eq!(sym(&p, "done_M1"), 0x0040_0020);
    // The user's own `loop` label is untouched.
    assert_eq!(sym(&p, "loop"), 0x0040_0020);
    let d = dis(&p);
    assert_eq!(d[2], "bne $t0, $zero, 0x00400004");
    assert_eq!(d[3], "j 0x00400010");
    assert_eq!(d[6], "bne $t0, $zero, 0x00400014");
    assert_eq!(d[7], "j 0x00400020");
}

#[test]
fn macros_can_use_eqv_and_define_data() {
    let src = ".eqv STEP 4\n.macro bump(%r)\naddi %r, %r, STEP\n.end_macro\n.macro str(%label, %text)\n.data\n%label: .asciiz %text\n.text\n.end_macro\nstr(greeting, \"hi\")\nbump($t0)\nla $a0, greeting";
    let p = asm(src);
    assert_eq!(dis(&p)[0], "addi $t0, $t0, 4");
    assert_eq!(sym(&p, "greeting"), 0x1001_0000);
    assert_eq!(super::data_at(&p, 0x1001_0000, 3), *b"hi\0");
}

#[test]
fn errors_in_expansions_name_the_macro() {
    let src = ".macro bad(%r)\naddi %r, %r, 70000x\n.end_macro\nnop\nbad($t0)";
    let d = errs(src);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].loc, SourceLoc::new(0, 2));
    // Lexical errors in a body are reported at the definition.
    let src = ".macro m(%r)\nmove %r, $t10\n.end_macro\nnop\nm($t0)";
    let d = errs(src);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].message, "'$t10' is not a register (in expansion of macro 'm')");
    assert_eq!(d[0].loc, SourceLoc::new(0, 5));
    assert_eq!(d[0].column, Some(1));
}

#[test]
fn macro_definition_errors() {
    assert!(one_error(".macro m\nnop\n").contains("missing its '.end_macro'"));
    assert!(one_error("nop\n.end_macro").contains("without a matching '.macro'"));
    assert!(one_error(".macro m\n.macro n\n.end_macro").contains("can't be defined inside another macro"));
    assert!(one_error(".macro m(%a, %a)\n.end_macro").contains("listed twice"));
    assert!(one_error(".macro m(a)\n.end_macro").contains("must start with '%'"));
    assert!(one_error(".macro m(%a)\nadd %b, %a, %a\n.end_macro").contains("'%b' is not a parameter of macro 'm'"));
    assert!(one_error(".macro m(%a)\n.end_macro\n.macro m(%b)\n.end_macro").contains("already defined"));
    assert!(one_error(".macro\n.end_macro").contains("expected a macro name"));
}

#[test]
fn macro_invocation_errors() {
    let m = one_error(&format!("{PRINT_INT}print_int($t0, $t1)"));
    assert_eq!(m, "macro 'print_int' takes 1 argument(s), but 2 were given");
    let m = one_error("later\n.macro later\nnop\n.end_macro");
    assert!(m.contains("used before it is defined"), "{m}");
    let m = one_error(".macro forever\nforever\n.end_macro\nforever");
    assert!(m.contains("nested more than 32 levels"), "{m}");
    let m = messages(&format!("{PRINT_INT}print_int($t0"));
    assert!(m[0].contains("missing ')'"), "{m:?}");
}

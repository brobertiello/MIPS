//! Loads, stores, addressing forms, data directives and alignment, unaligned
//! pseudo-instructions, ll/sc, .extern, and memory protection.

mod common;

use common::{Setup, check, check_with, expect_runtime_error, sym};
use mips_core::ExceptionCause;

#[test]
fn loads_sign_and_zero_extend() {
    check(
        r#"
        .data
bytes:  .byte  0x80, 0x7f, 1, 2
halves: .half  0x8001, 0x1234
words:  .word  0xdeadbeef, 0x11223344
        .text
        la    $t0, bytes
        lb    $s0, 0($t0)
        lbu   $s1, 0($t0)
        lb    $s2, 1($t0)
        lh    $s3, halves           # label form
        lhu   $s4, halves
        lw    $s5, words+4          # label + offset
        lbu   $s6, words            # little-endian: the low byte comes first
        lhu   $s7, words+2
        li    $t1, 8
        lw    $t2, bytes($t1)       # label($reg) form
        lw    $t3, ($t0)            # (reg) form
        lh    $t4, 6($t0)
        "#,
        &[
            ("$s0", 0xffff_ff80),
            ("$s1", 0x80),
            ("$s2", 0x7f),
            ("$s3", 0xffff_8001),
            ("$s4", 0x8001),
            ("$s5", 0x1122_3344),
            ("$s6", 0xef),
            ("$s7", 0xdead),
            ("$t2", 0xdead_beef),
            ("$t3", 0x0201_7f80),
            ("$t4", 0x1234),
        ],
    );
}

#[test]
fn stores_write_little_endian_bytes() {
    check(
        r#"
        .data
buf:    .space 16
        .text
        la    $t0, buf
        li    $t1, 0x11223344
        sw    $t1, 0($t0)
        sb    $zero, 1($t0)         # word becomes 0x11220044
        li    $t2, 0xabcd
        sh    $t2, 6($t0)           # bytes 6, 7 = cd ab
        lw    $s0, 0($t0)
        lw    $s1, 4($t0)
        sw    $t1, buf+8            # store to a label
        lw    $s2, 8($t0)
        li    $t3, 4
        lw    $s3, buf($t3)
        sb    $t1, buf+12           # only the low byte is stored
        lbu   $s4, 12($t0)
        sh    $t1, buf+14
        "#,
        &[
            ("$s0", 0x1122_0044),
            ("$s1", 0xabcd_0000),
            ("$s2", 0x1122_3344),
            ("$s3", 0xabcd_0000),
            ("$s4", 0x44),
            ("word:buf", 0x1122_0044),
            ("byte:buf+3", 0x11),
            ("half:buf+6", 0xabcd),
            ("half:buf+14", 0x3344),
        ],
    );
}

#[test]
fn large_offsets_and_absolute_addresses() {
    check(
        r#"
        .data
arr:    .word 1, 2, 3
        .text
        la    $t0, arr
        li    $t1, 0x12345
        sw    $t1, 0x10010008       # 32-bit absolute address
        lw    $s0, 0x10010008
        addi  $t2, $t0, -100000
        lw    $s1, 100000($t2)      # offset that needs lui/addu
        lw    $s2, arr+4($zero)     # label + offset with a base register
        "#,
        &[("$s0", 0x12345), ("$s1", 1), ("$s2", 2), ("word:arr+8", 0x12345)],
    );
}

#[test]
fn data_directives_and_alignment() {
    let m = check(
        r#"
        .data
b1:     .byte   1
w1:     .word   2                   # aligned up to 0x10010004
h1:     .half   3                   # 0x10010008
d1:     .double 1.5                 # aligned up to 0x10010010
s1:     .asciiz "ab"                # 0x10010018
a1:     .ascii  "cd"                # 0x1001001b, no terminator
sp1:    .space  3                   # 0x1001001d
        .align  2
w2:     .word   7:3, -1             # 0x10010020: 7, 7, 7, -1
        .align  0                   # no more automatic alignment
b2:     .byte   9
w3:     .word   0x12345678          # unaligned at 0x10010031
str:    .asciiz "x\ty\n\\\"q\x41"
f1:     .float  -0.5
h2:     .half   -2, 65535
bytes:  .byte   -128, 255, 'z'
        .text
        lw    $s0, w2+12
        ulw   $s1, w3
        "#,
        &[
            ("$s0", -1),
            ("$s1", 0x1234_5678),
            ("word:w1", 2),
            ("half:h1", 3),
            ("byte:s1", b'a' as i64),
            ("byte:s1+2", 0),
            ("byte:a1+1", b'd' as i64),
            ("byte:sp1", 0),
            ("word:w2", 7),
            ("word:w2+8", 7),
            ("byte:str+1", 9),
            ("byte:str+3", 10),
            ("byte:str+4", b'\\' as i64),
            ("byte:str+5", b'"' as i64),
            ("byte:str+6", b'q' as i64),
            ("byte:str+7", 0x41),
            ("byte:str+8", 0),
        ],
    );
    let addr = |name: &str| sym(&m, name);
    assert_eq!(addr("b1"), 0x1001_0000);
    assert_eq!(addr("w1"), 0x1001_0004);
    assert_eq!(addr("h1"), 0x1001_0008);
    assert_eq!(addr("d1"), 0x1001_0010);
    assert_eq!(addr("s1"), 0x1001_0018);
    assert_eq!(addr("a1"), 0x1001_001b);
    assert_eq!(addr("sp1"), 0x1001_001d);
    assert_eq!(addr("w2"), 0x1001_0020);
    assert_eq!(addr("b2"), 0x1001_0030);
    assert_eq!(addr("w3"), 0x1001_0031);
    assert_eq!(m.mem.peek_u32(addr("d1") + 4), 0x3ff8_0000, "high word of 1.5");
    assert_eq!(m.mem.peek_u32(addr("f1")), 0xbf00_0000, "-0.5f");
    assert_eq!(m.mem.peek_u16(addr("h2")), 0xfffe);
    assert_eq!(m.mem.peek_u16(addr("h2") + 2), 0xffff);
    assert_eq!(m.mem.peek_u8(addr("bytes")), 0x80);
    assert_eq!(m.mem.peek_u8(addr("bytes") + 1), 0xff);
    assert_eq!(m.mem.peek_u8(addr("bytes") + 2), b'z');
}

#[test]
fn data_segment_addresses_can_be_chosen() {
    let m = check(
        r#"
        .data 0x10011000
x:      .word 5
        .kdata
k:      .word 6
        .text
        lw    $s0, x
        lw    $s1, k
        "#,
        &[("$s0", 5), ("$s1", 6)],
    );
    assert_eq!(sym(&m, "x"), 0x1001_1000);
    assert_eq!(sym(&m, "k"), 0x9000_0000);
}

#[test]
fn extern_symbols_live_below_gp() {
    let m = check(
        r#"
        .extern counter 4
        .extern table 16
        .text
        la    $s0, counter
        la    $s1, table
        li    $t0, 42
        sw    $t0, counter
        lw    $s2, counter
        lw    $s3, -0x8000($gp)     # $gp = 0x10008000 points into .extern
        "#,
        &[("$s0", 0x1000_0000), ("$s1", 0x1000_0004), ("$s2", 42), ("$s3", 42)],
    );
    assert_eq!(sym(&m, "table"), 0x1000_0004);
}

#[test]
fn unaligned_pseudo_instructions() {
    check(
        r#"
        .data
src:    .byte 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88
dst:    .space 8
        .text
        la    $t0, src
        ulw   $s0, 1($t0)           # bytes 22 33 44 55
        ulh   $s1, 3($t0)           # bytes 44 55
        ulhu  $s2, 6($t0)           # bytes 77 88
        ulh   $s3, 6($t0)           # sign-extended
        li    $t1, 0xaabbccdd
        la    $t2, dst
        usw   $t1, 1($t2)           # dst bytes: 00 dd cc bb | aa 00 00 00
        lw    $s4, 0($t2)
        lw    $s5, 4($t2)
        li    $t3, 0x1234
        ush   $t3, 5($t2)           # bytes 5, 6 = 34 12
        lw    $s6, 4($t2)
        move  $s7, $t3              # ush leaves its source register unchanged
        ulw   $t4, src+3            # label form
        ulhu  $t5, src+1
        "#,
        &[
            ("$s0", 0x5544_3322),
            ("$s1", 0x5544),
            ("$s2", 0x8877),
            ("$s3", 0xffff_8877),
            ("$s4", 0xbbcc_dd00),
            ("$s5", 0x0000_00aa),
            ("$s6", 0x0012_34aa),
            ("$s7", 0x1234),
            ("$t4", 0x7766_5544),
            ("$t5", 0x3322),
        ],
    );
}

#[test]
fn lwl_lwr_swl_swr_follow_little_endian_rules() {
    check(
        r#"
        .data
src:    .byte 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88
dst:    .word 0, 0
        .text
        la    $t0, src
        li    $s0, 0
        lwr   $s0, 1($t0)           # low three bytes from src+1..src+3
        move  $s1, $s0
        lwl   $s0, 4($t0)           # top byte from src+4
        li    $s2, -1
        lwl   $s2, 1($t0)           # top two bytes from src+0..src+1
        li    $s3, -1
        lwr   $s3, 3($t0)           # low byte from src+3
        la    $t1, dst
        li    $t2, 0xaabbccdd
        swr   $t2, 2($t1)           # dst+2..dst+3 = dd cc
        swl   $t2, 5($t1)           # dst+4..dst+5 = bb aa
        "#,
        &[
            ("$s1", 0x0044_3322),
            ("$s0", 0x5544_3322),
            ("$s2", 0x2211_ffff),
            ("$s3", 0xffff_ff44),
            ("word:dst", 0xccdd_0000),
            ("word:dst+4", 0x0000_aabb),
        ],
    );
}

#[test]
fn ld_and_sd_move_register_pairs() {
    check(
        r#"
        .data
pair:   .word 0x11111111, 0x22222222
out:    .space 8
        .text
        ld    $t0, pair             # $t0 and $t1
        sd    $t0, out
        lw    $s0, out
        lw    $s1, out+4
        la    $t4, pair
        ld    $t4, 0($t4)           # base = destination: loads $t5 first
        "#,
        &[
            ("$t0", 0x1111_1111),
            ("$t1", 0x2222_2222),
            ("$s0", 0x1111_1111),
            ("$s1", 0x2222_2222),
            ("$t4", 0x1111_1111),
            ("$t5", 0x2222_2222),
        ],
    );
}

#[test]
fn load_linked_and_store_conditional() {
    check(
        r#"
        .data
cell:   .word 5
        .text
        la    $t0, cell
        li    $t3, 9
        sc    $t3, 0($t0)           # no ll yet: fails, memory unchanged
        ll    $t2, 0($t0)           # 5, and sets the link bit
        addi  $t2, $t2, 1
        sc    $t2, 0($t0)           # succeeds: writes 6, $t2 = 1
        lw    $s0, 0($t0)
        "#,
        &[("$t3", 0), ("$t2", 1), ("$s0", 6), ("word:cell", 6)],
    );
}

#[test]
fn misaligned_accesses_raise_address_errors() {
    let cases = [
        ("la $t0, w\nlw $t1, 1($t0)", ExceptionCause::AddressLoad, 0x1001_0001),
        ("la $t0, w\nlh $t1, 3($t0)", ExceptionCause::AddressLoad, 0x1001_0003),
        ("la $t0, w\nsw $t1, 2($t0)", ExceptionCause::AddressStore, 0x1001_0002),
        ("la $t0, w\nsh $t1, 1($t0)", ExceptionCause::AddressStore, 0x1001_0001),
        ("la $t0, w\nldc1 $f0, 4($t0)", ExceptionCause::AddressLoad, 0x1001_0004),
        ("lw $t1, 0($zero)", ExceptionCause::AddressLoad, 0),
        ("sw $t1, 16($zero)", ExceptionCause::AddressStore, 16),
    ];
    for (code, cause, bad) in cases {
        let src = format!(".data\nw: .word 1, 2\n.text\nli $t1, 33\n{code}\n");
        let (m, err) = expect_runtime_error(&Setup::default(), &src);
        assert_eq!(err.cause, Some(cause), "{code}");
        assert_eq!(err.bad_addr, Some(bad), "{code}");
        assert_eq!(common::reg(&m, "$t1"), 33, "a failed load leaves its destination alone: {code}");
    }
}

#[test]
fn text_segment_is_read_only_by_default() {
    let (_, err) = expect_runtime_error(&Setup::default(), "la $t0, target\nsw $zero, 0($t0)\ntarget: nop\n");
    assert_eq!(err.cause, Some(ExceptionCause::AddressStore));
    assert_eq!(err.bad_addr, Some(0x0040_000c));
}

#[test]
fn self_modifying_code_executes_the_new_instruction() {
    check_with(
        &Setup::self_modifying(),
        r#"
        la    $t0, patch
        li    $t1, 0x24030007       # machine code of "addiu $v1, $zero, 7"
        sw    $t1, 0($t0)
patch:  addiu $v1, $zero, 1         # overwritten before it runs
        "#,
        &[("$v1", 7)],
    );
}

#[test]
fn the_text_segment_holds_the_machine_code() {
    let m = check(".text\nmain: addi $t0, $zero, 5\nori $t1, $zero, 0xffff\n", &[("$t0", 5), ("$t1", 0xffff)]);
    assert_eq!(m.mem.peek_u32(0x0040_0000), 0x2008_0005);
    assert_eq!(m.mem.peek_u32(0x0040_0004), 0x3409_ffff);
}

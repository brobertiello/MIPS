//! Instruction semantics tests: small programs built from encoded words are
//! run on a [`Machine`] and the resulting registers / memory are checked.

use super::{extract_bits, insert_bits, lwl_merge, lwr_merge};
use crate::exceptions::{ExceptionCause, RuntimeError};
use crate::isa::Op::{self, *};
use crate::layout::{DATA_BASE, TEXT_BASE};
use crate::machine::test_support::reg::*;
use crate::machine::test_support::*;
use crate::machine::{Halt, Machine, RunOutcome, Status};

/// Run `words` (no handler) and require that it simply drops off the end.
fn run_ok(words: Vec<u32>) -> Machine {
    run_ok_with(ProgramBuilder::new(words))
}

fn run_ok_with(builder: ProgramBuilder) -> Machine {
    let program = builder.build();
    let end = program.user_text_range().map_or(TEXT_BASE, |(_, e)| e);
    let mut m = machine(program);
    assert_eq!(m.run(1_000_000), RunOutcome::Halted);
    assert_eq!(m.status, Status::Halted(Halt::DroppedOff { pc: end }), "unexpected halt");
    m
}

/// Run `words` (no handler) and require a runtime error; returns it.
fn run_err(words: Vec<u32>) -> (Machine, RuntimeError) {
    run_err_with(ProgramBuilder::new(words))
}

fn run_err_with(builder: ProgramBuilder) -> (Machine, RuntimeError) {
    let mut m = machine(builder.build());
    assert_eq!(m.run(1_000_000), RunOutcome::Halted);
    match m.status.clone() {
        Status::Halted(Halt::Error(e)) => (m, e),
        other => panic!("expected a runtime error, got {other:?}"),
    }
}

fn r(m: &Machine, reg: u32) -> u32 {
    m.cpu.reg(reg as usize)
}

fn ri32(m: &Machine, reg: u32) -> i32 {
    m.cpu.reg(reg as usize) as i32
}

// ===================================================================== helpers

#[test]
fn lwl_lwr_merge_tables() {
    let reg = 0xAABB_CCDD;
    let word = 0x4433_2211; // bytes 11 22 33 44 at offsets 0..3
    assert_eq!(lwl_merge(reg, word, 0), 0x11BB_CCDD);
    assert_eq!(lwl_merge(reg, word, 1), 0x2211_CCDD);
    assert_eq!(lwl_merge(reg, word, 2), 0x3322_11DD);
    assert_eq!(lwl_merge(reg, word, 3), 0x4433_2211);
    assert_eq!(lwr_merge(reg, word, 0), 0x4433_2211);
    assert_eq!(lwr_merge(reg, word, 1), 0xAA44_3322);
    assert_eq!(lwr_merge(reg, word, 2), 0xAABB_4433);
    assert_eq!(lwr_merge(reg, word, 3), 0xAABB_CC44);
}

#[test]
fn ext_ins_helpers() {
    assert_eq!(extract_bits(0xDEAD_BEEF, 4, 8), 0xEE);
    assert_eq!(extract_bits(0xDEAD_BEEF, 0, 32), 0xDEAD_BEEF);
    assert_eq!(extract_bits(0x8000_0000, 31, 1), 1);
    assert_eq!(insert_bits(0xFFFF_FFFF, 0, 8, 8), 0xFFFF_00FF);
    assert_eq!(insert_bits(0, 0xABCD, 16, 16), 0xABCD_0000);
    assert_eq!(insert_bits(0x1234_5678, 0xFFFF_FFFF, 0, 32), 0xFFFF_FFFF);
    assert_eq!(insert_bits(0x1234_5678, 0xF, 0, 0), 0x1234_5678);
}

// ===================================================================== arithmetic

#[test]
fn add_sub_and_unsigned_forms() {
    let m = run_ok(code![
        li(T0, 5),
        li(T1, (-3i32) as u32),
        r3(Add, S0, T0, T1),
        r3(Sub, S1, T0, T1),
        r3(Addu, S2, T1, T1),
        r3(Subu, T2, T1, T0),
        li(T3, 0x7FFF_FFFF),
        r3(Addu, T4, T3, T0),
        r3(Subu, T5, T1, T3),
        ri(Addi, T6, T0, -10),
        ri(Addiu, T7, ZERO, -1),
    ]);
    assert_eq!(ri32(&m, S0), 2);
    assert_eq!(ri32(&m, S1), 8);
    assert_eq!(ri32(&m, S2), -6);
    assert_eq!(ri32(&m, T2), -8);
    assert_eq!(r(&m, T4), 0x8000_0004, "addu wraps without trapping");
    assert_eq!(r(&m, T5), 0x7FFF_FFFE, "subu wraps without trapping");
    assert_eq!(ri32(&m, T6), -5);
    assert_eq!(r(&m, T7), 0xFFFF_FFFF, "addiu sign-extends its immediate");
}

#[test]
fn addiu_does_not_trap_on_overflow() {
    let m = run_ok(code![li(T0, 0x7FFF_FFFF), ri(Addiu, T1, T0, 1)]);
    assert_eq!(r(&m, T1), 0x8000_0000);
}

#[test]
fn add_overflow_traps_and_leaves_destination() {
    let (m, e) = run_err(code![li(T0, 0x7FFF_FFFF), li(T1, 1), li(T2, 0x1234), r3(Add, T2, T0, T1)]);
    assert_eq!(e.cause, Some(ExceptionCause::Overflow));
    assert_eq!(e.pc, at(6));
    assert_eq!(r(&m, T2), 0x1234, "destination must not be written");
    assert_eq!(m.cpu.pc, at(6), "PC stays on the faulting instruction");
    assert!(e.to_string().starts_with("Runtime exception at 0x00400018: arithmetic overflow"), "message was: {e}");
    assert_eq!(m.stats.exceptions, 1);
    assert_eq!(m.stats.instructions, 7);
}

#[test]
fn addi_and_sub_overflow() {
    let (m, e) = run_err(code![li(T0, 0x7FFF_FFFF), ri(Addi, T1, T0, 1)]);
    assert_eq!(e.cause, Some(ExceptionCause::Overflow));
    assert_eq!(r(&m, T1), 0);
    let (_, e) = run_err(code![li(T0, 0x8000_0000), li(T1, 1), r3(Sub, T2, T0, T1)]);
    assert_eq!(e.cause, Some(ExceptionCause::Overflow));
    let (_, e) = run_err(code![li(T0, 0x8000_0000), li(T1, 0xFFFF_FFFF), r3(Add, T2, T0, T1)]);
    assert_eq!(e.cause, Some(ExceptionCause::Overflow), "INT_MIN + -1 overflows");
    let (_, e) = run_err(code![li(T0, 0x8000_0000), ri(Addi, T1, T0, -1)]);
    assert_eq!(e.cause, Some(ExceptionCause::Overflow));
    // Boundaries that do fit.
    let m = run_ok(code![li(T0, 0x8000_0000), li(T1, 0xFFFF_FFFF), r3(Sub, T2, T0, T1), ri(Addi, T3, T0, 32767)]);
    assert_eq!(r(&m, T2), 0x8000_0001);
    assert_eq!(r(&m, T3), 0x8000_7FFF);
}

#[test]
fn multiply_family() {
    let m = run_ok(code![
        li(T0, (-3i32) as u32),
        li(T1, 4),
        r2(Mult, T0, T1),
        mf(Mfhi, S0),
        mf(Mflo, S1),
        li(T2, 0xFFFF_FFFF),
        li(T3, 2),
        r2(Multu, T2, T3),
        mf(Mfhi, S2),
        mf(Mflo, T4),
        // mul leaves HI/LO untouched.
        r3(Mul, T5, T0, T1),
        mf(Mfhi, T6),
        mf(Mflo, T7),
    ]);
    assert_eq!((r(&m, S0), r(&m, S1)), (0xFFFF_FFFF, 0xFFFF_FFF4));
    assert_eq!((r(&m, S2), r(&m, T4)), (1, 0xFFFF_FFFE));
    assert_eq!(ri32(&m, T5), -12);
    assert_eq!((r(&m, T6), r(&m, T7)), (1, 0xFFFF_FFFE));
}

#[test]
fn multiply_accumulate() {
    let m = run_ok(code![
        li(T0, 1),
        rs_only(Mthi, T0),
        rs_only(Mtlo, ZERO),
        li(T1, 2),
        li(T2, 3),
        r2(Madd, T1, T2),
        mf(Mfhi, S0),
        mf(Mflo, S1),
        // 0 - 2*3 = -6 (signed)
        rs_only(Mthi, ZERO),
        rs_only(Mtlo, ZERO),
        r2(Msub, T1, T2),
        mf(Mfhi, S2),
        mf(Mflo, T3),
        // 0x00000000_ffffffff + 1*1 carries into HI (unsigned)
        rs_only(Mthi, ZERO),
        li(T4, 0xFFFF_FFFF),
        rs_only(Mtlo, T4),
        li(T5, 1),
        r2(Maddu, T5, T5),
        mf(Mfhi, T6),
        mf(Mflo, T7),
        // 0 - 1 borrows through HI (unsigned)
        rs_only(Mthi, ZERO),
        rs_only(Mtlo, ZERO),
        r2(Msubu, T5, T5),
        mf(Mfhi, A0),
        mf(Mflo, A1),
    ]);
    assert_eq!((r(&m, S0), r(&m, S1)), (1, 6));
    assert_eq!((r(&m, S2), r(&m, T3)), (0xFFFF_FFFF, 0xFFFF_FFFA));
    assert_eq!((r(&m, T6), r(&m, T7)), (1, 0));
    assert_eq!((r(&m, A0), r(&m, A1)), (0xFFFF_FFFF, 0xFFFF_FFFF));
}

#[test]
fn division_rules() {
    let m = run_ok(code![
        li(T0, 7),
        li(T1, (-2i32) as u32),
        r2(Div, T0, T1),
        mf(Mflo, S0),
        mf(Mfhi, S1),
        li(T0, (-7i32) as u32),
        li(T1, 2),
        r2(Div, T0, T1),
        mf(Mflo, S2),
        mf(Mfhi, T2),
        li(T0, 0xFFFF_FFFF),
        r2(Divu, T0, T1),
        mf(Mflo, T3),
        mf(Mfhi, T4),
    ]);
    assert_eq!((ri32(&m, S0), ri32(&m, S1)), (-3, 1), "truncating division");
    assert_eq!((ri32(&m, S2), ri32(&m, T2)), (-3, -1), "remainder has the dividend's sign");
    assert_eq!((r(&m, T3), r(&m, T4)), (0x7FFF_FFFF, 1));
}

#[test]
fn division_by_zero_and_int_min_by_minus_one() {
    let m = run_ok(code![
        li(T0, 0x1111),
        rs_only(Mthi, T0),
        li(T0, 0x2222),
        rs_only(Mtlo, T0),
        li(T1, 5),
        r2(Div, T1, ZERO),
        r2(Divu, T1, ZERO),
        mf(Mfhi, S0),
        mf(Mflo, S1),
        li(T2, 0x8000_0000),
        li(T3, 0xFFFF_FFFF),
        r2(Div, T2, T3),
        mf(Mfhi, S2),
        mf(Mflo, T4),
    ]);
    assert_eq!((r(&m, S0), r(&m, S1)), (0x1111, 0x2222), "division by zero leaves HI/LO");
    assert_eq!((r(&m, S2), r(&m, T4)), (0, 0x8000_0000));
}

// ===================================================================== logical / shifts

#[test]
fn logical_operations_zero_extend_immediates() {
    let m = run_ok(code![
        li(T0, 0xF0F0_1234),
        li(T1, 0x0FF0_FF00),
        r3(And, S0, T0, T1),
        r3(Or, S1, T0, T1),
        r3(Xor, S2, T0, T1),
        r3(Nor, T2, T0, T1),
        li(T3, 0xFFFF_FFFF),
        ri(Andi, T4, T3, 0x8000),
        ri(Ori, T5, ZERO, 0x8000),
        ri(Xori, T6, T3, 0xFFFF),
        ri(Lui, T7, ZERO, 0x8001),
    ]);
    assert_eq!(r(&m, S0), 0x00F0_1200);
    assert_eq!(r(&m, S1), 0xFFF0_FF34);
    assert_eq!(r(&m, S2), 0xFF00_ED34);
    assert_eq!(r(&m, T2), 0x000F_00CB);
    assert_eq!(r(&m, T4), 0x0000_8000);
    assert_eq!(r(&m, T5), 0x0000_8000);
    assert_eq!(r(&m, T6), 0xFFFF_0000);
    assert_eq!(r(&m, T7), 0x8001_0000);
}

#[test]
fn shifts_and_rotates() {
    let m = run_ok(code![
        li(T0, 0x8000_0001),
        sh(Sll, S0, T0, 0),
        sh(Sll, S1, T0, 31),
        sh(Srl, S2, T0, 31),
        sh(Sra, T1, T0, 31),
        sh(Sra, T2, T0, 4),
        li(T3, 33), // variable shifts use only the low 5 bits
        shv(Sllv, T4, T0, T3),
        shv(Srlv, T5, T0, T3),
        shv(Srav, T6, T0, T3),
        sh(Rotr, T7, T0, 4),
        sh(Rotr, A0, T0, 0),
        li(A1, 36),
        shv(Rotrv, V0, T0, A1),
    ]);
    assert_eq!(r(&m, S0), 0x8000_0001);
    assert_eq!(r(&m, S1), 0x8000_0000);
    assert_eq!(r(&m, S2), 1);
    assert_eq!(r(&m, T1), 0xFFFF_FFFF);
    assert_eq!(r(&m, T2), 0xF800_0000);
    assert_eq!(r(&m, T4), 0x0000_0002);
    assert_eq!(r(&m, T5), 0x4000_0000);
    assert_eq!(r(&m, T6), 0xC000_0000);
    assert_eq!(r(&m, T7), 0x1800_0000);
    assert_eq!(r(&m, A0), 0x8000_0001);
    assert_eq!(r(&m, V0), 0x1800_0000);
}

#[test]
fn comparisons() {
    let m = run_ok(code![
        li(T0, 0xFFFF_FFFF),
        li(T1, 1),
        r3(Slt, S0, T0, T1),
        r3(Sltu, S1, T0, T1),
        ri(Slti, S2, T0, 0),
        ri(Slti, T2, T1, -4),
        // sltiu sign-extends: -1 becomes 0xffffffff, the largest unsigned value.
        ri(Sltiu, T3, T1, -1),
        ri(Sltiu, T4, T0, -1),
        ri(Sltiu, T5, ZERO, 1),
        ri(Sltiu, T6, T1, 1),
    ]);
    assert_eq!(r(&m, S0), 1, "-1 < 1 signed");
    assert_eq!(r(&m, S1), 0, "0xffffffff > 1 unsigned");
    assert_eq!(r(&m, S2), 1);
    assert_eq!(r(&m, T2), 0);
    assert_eq!(r(&m, T3), 1);
    assert_eq!(r(&m, T4), 0);
    assert_eq!(r(&m, T5), 1);
    assert_eq!(r(&m, T6), 0);
}

#[test]
fn conditional_moves() {
    let m = run_ok(code![
        li(T0, 7),
        li(S0, 1),
        li(S1, 1),
        li(S2, 1),
        li(T2, 1),
        r3(Movn, S0, T0, T0),   // t0 != 0 → move
        r3(Movn, S1, T0, ZERO), // rt == 0 → no move
        r3(Movz, S2, T0, ZERO), // rt == 0 → move
        r3(Movz, T2, T0, T0),   // no move
        // FP condition flag 3 := (1.0 == 1.0)
        li_s(0, 1.0),
        fcmp(CEqS, 3, 0, 0),
        li(T3, 0),
        li(T4, 0),
        li(T5, 0),
        li(T6, 0),
        movcc(Movt, T3, T0, 3),
        movcc(Movf, T4, T0, 3),
        movcc(Movt, T5, T0, 2),
        movcc(Movf, T6, T0, 2),
    ]);
    assert_eq!((r(&m, S0), r(&m, S1), r(&m, S2), r(&m, T2)), (7, 1, 7, 1));
    assert_eq!((r(&m, T3), r(&m, T4), r(&m, T5), r(&m, T6)), (7, 0, 0, 7));
}

#[test]
fn bit_manipulation() {
    let m = run_ok(code![
        li(T0, 0),
        rd_rs(Clz, S0, T0),
        rd_rs(Clo, S1, T0),
        li(T1, 1),
        rd_rs(Clz, S2, T1),
        li(T2, 0xF000_0000),
        rd_rs(Clo, T3, T2),
        li(T4, 0xFFFF_FFFF),
        rd_rs(Clo, T5, T4),
        li(T6, 0x1234_5680),
        rd_rt(Seb, T7, T6),
        li(A0, 0x7F),
        rd_rt(Seb, A1, A0),
        li(V0, 0x0000_8001),
        rd_rt(Seh, V1, V0),
        li(K0, 0x1122_3344),
        rd_rt(Wsbh, K1, K0),
    ]);
    assert_eq!((r(&m, S0), r(&m, S1), r(&m, S2)), (32, 0, 31));
    assert_eq!((r(&m, T3), r(&m, T5)), (4, 32));
    assert_eq!(r(&m, T7), 0xFFFF_FF80);
    assert_eq!(r(&m, A1), 0x7F);
    assert_eq!(r(&m, V1), 0xFFFF_8001);
    assert_eq!(r(&m, K1), 0x2211_4433);
}

#[test]
fn ext_and_ins() {
    let m = run_ok(code![
        li(T0, 0xDEAD_BEEF),
        bitfield(Ext, S0, T0, 4, 8),
        bitfield(Ext, S1, T0, 0, 32),
        bitfield(Ext, S2, T0, 31, 1),
        li(T1, 0xFFFF_FFFF),
        li(T2, 0xA5),
        bitfield(Ins, T1, T2, 8, 8),
        li(T3, 0),
        bitfield(Ins, T3, T0, 16, 16),
    ]);
    assert_eq!(r(&m, S0), 0xEE);
    assert_eq!(r(&m, S1), 0xDEAD_BEEF);
    assert_eq!(r(&m, S2), 1);
    assert_eq!(r(&m, T1), 0xFFFF_A5FF);
    assert_eq!(r(&m, T3), 0xBEEF_0000);
}

#[test]
fn writes_to_zero_are_discarded() {
    let m = run_ok(code![ri(Addiu, ZERO, ZERO, 5), ri(Lui, ZERO, ZERO, 1), r3(Addu, T0, ZERO, ZERO)]);
    assert_eq!(r(&m, ZERO), 0);
    assert_eq!(r(&m, T0), 0);
}

// ===================================================================== loads / stores

const BYTES: [u8; 16] = [0x80, 0x7F, 0xFF, 0x01, 0x00, 0x80, 0x34, 0x12, 8, 9, 10, 11, 12, 13, 14, 15];

#[test]
fn loads_extend_correctly() {
    let m = run_ok_with(
        ProgramBuilder::new(code![
            li(S0, DATA_BASE),
            ls(Lb, T0, 0, S0),
            ls(Lbu, T1, 0, S0),
            ls(Lb, T2, 1, S0),
            ls(Lh, T3, 4, S0),
            ls(Lh, T4, 2, S0),
            ls(Lhu, T5, 4, S0),
            ls(Lw, T6, 4, S0),
            ri(Addiu, S1, S0, 8),
            ls(Lw, T7, -8, S1), // negative offset
        ])
        .data(DATA_BASE, &BYTES),
    );
    assert_eq!(r(&m, T0), 0xFFFF_FF80);
    assert_eq!(r(&m, T1), 0x80);
    assert_eq!(r(&m, T2), 0x7F);
    assert_eq!(r(&m, T3), 0xFFFF_8000);
    assert_eq!(r(&m, T4), 0x01FF);
    assert_eq!(r(&m, T5), 0x8000);
    assert_eq!(r(&m, T6), 0x1234_8000);
    assert_eq!(r(&m, T7), 0x01FF_7F80);
}

#[test]
fn stores_write_little_endian() {
    let m = run_ok(code![
        li(S0, DATA_BASE),
        li(T0, 0x1122_3344),
        ls(Sw, T0, 0, S0),
        ls(Sh, T0, 4, S0),
        ls(Sb, T0, 7, S0),
        ls(Sw, T0, 12, S0),
        ls(Sb, ZERO, 12, S0),
    ]);
    assert_eq!(m.mem.peek_u32(DATA_BASE), 0x1122_3344);
    assert_eq!(m.mem.peek_u8(DATA_BASE), 0x44);
    assert_eq!(m.mem.peek_u32(DATA_BASE + 4), 0x4400_3344);
    assert_eq!(m.mem.peek_u32(DATA_BASE + 12), 0x1122_3300);
}

#[test]
fn unaligned_and_reserved_accesses_fault() {
    // The messages follow MARS's wording.
    let cases: [(Op, i32, u32, ExceptionCause, &str); 10] = [
        (Lw, 1, DATA_BASE, ExceptionCause::AddressLoad, "fetch address not aligned on word boundary 0x10010001"),
        (Lh, 3, DATA_BASE, ExceptionCause::AddressLoad, "fetch address not aligned on halfword boundary 0x10010003"),
        (Lhu, 1, DATA_BASE, ExceptionCause::AddressLoad, "fetch address not aligned on halfword boundary 0x10010001"),
        (Sw, 2, DATA_BASE, ExceptionCause::AddressStore, "store address not aligned on word boundary 0x10010002"),
        (Sh, 1, DATA_BASE, ExceptionCause::AddressStore, "store address not aligned on halfword boundary 0x10010001"),
        (
            Ldc1,
            4,
            DATA_BASE,
            ExceptionCause::AddressLoad,
            "fetch address not aligned on doubleword boundary 0x10010004",
        ),
        (
            Sdc1,
            4,
            DATA_BASE,
            ExceptionCause::AddressStore,
            "store address not aligned on doubleword boundary 0x10010004",
        ),
        (Lw, 0, 0, ExceptionCause::AddressLoad, "address out of range 0x00000000"),
        (Sb, 3, 0, ExceptionCause::AddressStore, "address out of range 0x00000003"),
        (
            Sw,
            0,
            TEXT_BASE,
            ExceptionCause::AddressStore,
            "store to text segment address 0x00400000 is not allowed (turn on self-modifying code)",
        ),
    ];
    for (op, offset, base, cause, message) in cases {
        let (m, e) = run_err(code![li(S0, base), li(T0, 0x55), ls(op, T0, offset, S0)]);
        assert_eq!(e.cause, Some(cause), "{op:?}");
        assert_eq!(e.bad_addr, Some(base.wrapping_add(offset as u32)), "{op:?}");
        assert_eq!(e.message, message, "{op:?}");
        assert_eq!(r(&m, T0), 0x55, "{op:?}: destination unchanged");
    }
    let (_, e) = run_err(code![li(S0, DATA_BASE), ls(Lw, T0, 2, S0)]);
    assert_eq!(
        e.to_string(),
        "Runtime exception at 0x00400008: fetch address not aligned on word boundary 0x10010002 \
         [AdEL - address error on load or instruction fetch]"
    );
}

#[test]
fn partial_word_accesses_report_the_effective_address() {
    // lwl/lwr/swl/swr access the aligned word, but BadVAddr (and the
    // message) name the address the instruction was given, as in MIPS32.
    let cases: [(Op, i32, u32, ExceptionCause); 4] = [
        (Lwl, 3, 0, ExceptionCause::AddressLoad),
        (Lwr, 3, 0, ExceptionCause::AddressLoad),
        (Swl, 2, TEXT_BASE, ExceptionCause::AddressStore),
        (Swr, 2, TEXT_BASE, ExceptionCause::AddressStore),
    ];
    for (op, offset, base, cause) in cases {
        let ea = base + offset as u32;
        let (m, e) = run_err(code![li(S0, base), ls(op, T0, offset, S0)]);
        assert_eq!((e.cause, e.bad_addr), (Some(cause), Some(ea)), "{op:?}");
        assert!(e.message.contains(&format!("0x{ea:08x}")), "{op:?}: {}", e.message);
        assert_eq!(m.cpu.cp0[8], ea, "{op:?}: BadVAddr");
    }
}

#[test]
fn unaligned_word_loads_with_lwl_lwr() {
    let mut words = code![li(S0, DATA_BASE)];
    let dests = [T0, T1, T2, T3];
    for (k, &d) in dests.iter().enumerate() {
        // ulw $d, k($s0) = lwr $d, k($s0) + lwl $d, k+3($s0)
        words.push(ls(Lwr, d, k as i32, S0));
        words.push(ls(Lwl, d, k as i32 + 3, S0));
    }
    // Partial loads merge into the existing register value.
    words.extend(code![li(T4, 0xAABB_CCDD), ls(Lwl, T4, 1, S0), li(T5, 0xAABB_CCDD), ls(Lwr, T5, 2, S0)]);
    let m = run_ok_with(ProgramBuilder::new(words).data(DATA_BASE, &BYTES));
    for (k, &d) in dests.iter().enumerate() {
        let expected = u32::from_le_bytes([BYTES[k], BYTES[k + 1], BYTES[k + 2], BYTES[k + 3]]);
        assert_eq!(r(&m, d), expected, "ulw at offset {k}");
    }
    assert_eq!(r(&m, T4), 0x7F80_CCDD);
    assert_eq!(r(&m, T5), 0xAABB_01FF);
}

/// Only an access that includes byte 0 of a device register has side effects
/// (DESIGN 6.1): `lwr` at receiver data + 1..3 reads bytes 1-3 only and must
/// leave the key in the receiver; `lwr`/`lwl` that include byte 0 consume it.
#[test]
fn lwr_of_receiver_data_bytes_1_to_3_does_not_consume_the_key() {
    use crate::layout::RECEIVER_CONTROL;
    let run = |load: u32| {
        let mut m = machine(ProgramBuilder::new(code![li(S1, RECEIVER_CONTROL), load, nop()]).build());
        m.mem.devices.push_key(b'k');
        assert_eq!(m.run(100), RunOutcome::Halted);
        (m.mem.devices.receiver_ready(), r(&m, T1))
    };
    for offset in 5..=7 {
        let (ready, value) = run(ls(Lwr, T1, offset, S1));
        assert!(ready, "lwr {offset}($s1) must not consume the key");
        assert_eq!(value, 0, "lwr {offset}($s1) merges the (zero) upper bytes of the data register");
    }
    // Accesses that include byte 0 of receiver data consume the key.
    assert_eq!(run(ls(Lwr, T1, 4, S1)), (false, b'k' as u32));
    assert!(!run(ls(Lwl, T1, 4, S1)).0);
    // So does byte 0 read by lb, but not bytes 1-3 (unchanged behaviour).
    assert!(!run(ls(Lb, T1, 4, S1)).0);
    assert!(run(ls(Lb, T1, 5, S1)).0);
    // The receiver control register has no read side effects at all.
    assert!(run(ls(Lwr, T1, 1, S1)).0);
}

#[test]
fn unaligned_word_stores_with_swl_swr() {
    let value = 0x4433_2211u32;
    let area = DATA_BASE + 0x40;
    let mut words = code![li(T0, value)];
    for k in 0..4u32 {
        let base = area + 16 * k;
        words.extend(code![
            li(S0, base + k),
            // usw $t0, 0($s0) = swr $t0, 0($s0) + swl $t0, 3($s0)
            ls(Swr, T0, 0, S0),
            ls(Swl, T0, 3, S0),
        ]);
    }
    let m = run_ok_with(ProgramBuilder::new(words).data(area, &[0xAA; 64]));
    for k in 0..4u32 {
        let base = area + 16 * k;
        for i in 0..16u32 {
            let expected = if (k..k + 4).contains(&i) { value.to_le_bytes()[(i - k) as usize] } else { 0xAA };
            assert_eq!(m.mem.peek_u8(base + i), expected, "usw at offset {k}, byte {i}");
        }
    }
}

#[test]
fn partial_stores_touch_only_their_bytes() {
    let m = run_ok_with(
        ProgramBuilder::new(code![
            li(S0, DATA_BASE),
            li(T0, 0x4433_2211),
            ls(Swl, T0, 1, S0),  // bytes 0..=1 ← 0x33, 0x44 (the two high bytes)
            ls(Swr, T0, 6, S0),  // bytes 6..=7 ← 0x11, 0x22 (the two low bytes)
            ls(Swl, T0, 8, S0),  // byte 8 ← 0x44
            ls(Swr, T0, 15, S0), // byte 15 ← 0x11
        ])
        .data(DATA_BASE, &[0xAA; 16]),
    );
    assert_eq!(m.mem.peek_u32(DATA_BASE), 0xAAAA_4433);
    assert_eq!(m.mem.peek_u32(DATA_BASE + 4), 0x2211_AAAA);
    assert_eq!(m.mem.peek_u32(DATA_BASE + 8), 0xAAAA_AA44);
    assert_eq!(m.mem.peek_u32(DATA_BASE + 12), 0x11AA_AAAA);
}

#[test]
fn load_linked_store_conditional() {
    let m = run_ok_with(
        ProgramBuilder::new(code![
            li(S0, DATA_BASE),
            ls(Ll, T0, 0, S0),
            ri(Addiu, T0, T0, 1),
            ls(Sc, T0, 0, S0), // succeeds: t0 = 1
            li(T1, 99),
            ls(Sc, T1, 0, S0), // no link any more: fails, t1 = 0
        ])
        .words(DATA_BASE, &[41]),
    );
    assert_eq!(r(&m, T0), 1);
    assert_eq!(r(&m, T1), 0);
    assert_eq!(m.mem.peek_u32(DATA_BASE), 42);
    assert!(!m.cpu.ll_bit);
}

#[test]
fn failing_sc_still_checks_alignment() {
    let (_, e) = run_err(code![li(S0, DATA_BASE + 2), ls(Sc, T0, 0, S0)]);
    assert_eq!(e.cause, Some(ExceptionCause::AddressStore));
}

// ===================================================================== traps / break / CP0

#[test]
fn traps_fire_only_when_true() {
    let setup = || code![li(T0, 5), li(T1, 5), li(T2, (-1i32) as u32)];
    let cases: Vec<(u32, bool)> = vec![
        (r2(Teq, T0, T1), true),
        (r2(Teq, T0, T2), false),
        (r2(Tne, T0, T2), true),
        (r2(Tne, T0, T1), false),
        (r2(Tge, T0, T2), true),
        (r2(Tge, T2, T0), false),
        (r2(Tgeu, T2, T0), true),
        (r2(Tgeu, T0, T2), false),
        (r2(Tlt, T2, T0), true),
        (r2(Tlt, T0, T1), false),
        (r2(Tltu, T0, T2), true),
        (r2(Tltu, T2, T0), false),
        (rs_imm(Teqi, T0, 5), true),
        (rs_imm(Teqi, T0, 4), false),
        (rs_imm(Tnei, T0, 4), true),
        (rs_imm(Tnei, T2, -1), false),
        (rs_imm(Tgei, T0, -3), true),
        (rs_imm(Tgei, T2, 0), false),
        // tgeiu compares unsigned against the sign-extended immediate (-1 = 0xffffffff).
        (rs_imm(Tgeiu, T2, -1), true),
        (rs_imm(Tgeiu, T0, -1), false),
        (rs_imm(Tlti, T2, 0), true),
        (rs_imm(Tlti, T0, 5), false),
        (rs_imm(Tltiu, T0, -1), true),
        (rs_imm(Tltiu, T2, 5), false),
    ];
    for (word, fires) in cases {
        let words = code![setup(), word];
        if fires {
            let (_, e) = run_err(words);
            assert_eq!(e.cause, Some(ExceptionCause::Trap), "0x{word:08x}");
            assert!(e.message.starts_with("trap"), "{}", e.message);
        } else {
            run_ok(words);
        }
    }
}

#[test]
fn trap_messages_show_operands() {
    let (_, e) = run_err(code![li(T0, (-2i32) as u32), rs_imm(Tlti, T0, 0)]);
    assert_eq!(e.message, "trap: the condition of tlti was true (comparing -2 with 0)");
    let (_, e) = run_err(code![li(T0, (-2i32) as u32), rs_imm(Tgeiu, T0, 3)]);
    assert_eq!(e.message, "trap: the condition of tgeiu was true (comparing 4294967294 with 3)");
}

#[test]
fn break_halts_with_code() {
    let (m, e) = run_err(code![nop(), brk(7)]);
    assert_eq!(e.cause, Some(ExceptionCause::Breakpoint));
    assert_eq!(e.pc, at(1));
    assert_eq!(e.message, "break instruction executed (code 7)");
    assert_eq!(
        e.to_string(),
        "Runtime exception at 0x00400004: break instruction executed (code 7) [Bp - breakpoint (break instruction)]"
    );
    assert_eq!(m.cpu.pc, at(1));
}

#[test]
fn coprocessor0_read_and_write_rules() {
    let m = run_ok(code![
        cop0(Mfc0, S0, 12), // Status at reset
        li(T0, 0x0000_ff13),
        cop0(Mtc0, T0, 12), // Status is fully writable
        cop0(Mfc0, S1, 12),
        li(T1, 0x1234_5678),
        cop0(Mtc0, T1, 14), // EPC is fully writable
        cop0(Mfc0, S2, 14),
        cop0(Mtc0, T1, 8), // BadVAddr is read-only
        cop0(Mfc0, T2, 8),
        li(T3, 0xFFFF_FFFF),
        cop0(Mtc0, T3, 13), // only Cause bits 8-9 are writable
        cop0(Mfc0, T4, 13),
        cop0(Mtc0, T3, 22), // unmodelled registers ignore writes...
        cop0(Mfc0, T5, 22), // ...and read as 0
        cop0(Mfc0, T6, 9),
    ]);
    assert_eq!(r(&m, S0), 0x0000_ff11);
    assert_eq!(r(&m, S1), 0x0000_ff13);
    assert_eq!(r(&m, S2), 0x1234_5678);
    assert_eq!(r(&m, T2), 0);
    assert_eq!(r(&m, T4), 0x0000_0300);
    assert_eq!(r(&m, T5), 0);
    assert_eq!(r(&m, T6), 0);
}

// ===================================================================== FPU

fn f32_of(m: &Machine, f: usize) -> f32 {
    m.cpu.f32(f)
}

#[test]
fn single_precision_arithmetic() {
    let m = run_ok(code![
        li_s(0, 1.5),
        li_s(1, 2.25),
        f3(AddS, 2, 0, 1),
        f3(SubS, 3, 0, 1),
        f3(MulS, 4, 0, 1),
        f3(DivS, 5, 1, 0),
        li_s(6, 2.0),
        f2(SqrtS, 7, 6),
        li_s(8, -3.0),
        f2(AbsS, 9, 8),
        f2(NegS, 10, 8),
        f2(MovS, 11, 1),
        li_s(12, 0.0),
        f3(DivS, 13, 0, 12),
        f3(DivS, 14, 12, 12),
        li_s(15, -4.0),
        f2(SqrtS, 16, 15),
    ]);
    assert_eq!(f32_of(&m, 2), 3.75);
    assert_eq!(f32_of(&m, 3), -0.75);
    assert_eq!(f32_of(&m, 4), 3.375);
    assert_eq!(f32_of(&m, 5), 1.5);
    assert_eq!(f32_of(&m, 7), 2f32.sqrt());
    assert_eq!(f32_of(&m, 9), 3.0);
    assert_eq!(f32_of(&m, 10), 3.0);
    assert_eq!(f32_of(&m, 11), 2.25);
    assert_eq!(f32_of(&m, 13), f32::INFINITY, "x / 0 = inf, no exception");
    assert!(f32_of(&m, 14).is_nan(), "0 / 0 = NaN");
    assert!(f32_of(&m, 16).is_nan(), "sqrt of a negative = NaN");
}

#[test]
fn invalid_operations_give_the_canonical_nan_on_every_host() {
    // Whatever NaN the host FPU produces, the registers hold the one MARS
    // shows (Java's canonical NaN), so the bits are the same on every machine.
    const NAN_S: u32 = 0x7fc0_0000;
    const NAN_D: u64 = 0x7ff8_0000_0000_0000;
    let payload_s = 0xffc0_1234u32; // a negative NaN with a payload
    let payload_d = 0xfff0_0000_0000_5678u64; // a signalling NaN with a payload
    let m = run_ok(code![
        li(T0, payload_s),
        cop1(Mtc1, T0, 30),
        li_d(28, f64::from_bits(payload_d)),
        li_s(0, 0.0),
        li_s(1, -1.0),
        li_s(2, f32::INFINITY),
        f3(DivS, 3, 0, 0),  // 0 / 0
        f2(SqrtS, 4, 1),    // sqrt(-1)
        f3(SubS, 5, 2, 2),  // inf - inf
        f3(MulS, 6, 0, 2),  // 0 * inf
        f3(AddS, 7, 2, 30), // inf + NaN with a payload
        li_d(8, 0.0),
        li_d(10, -1.0),
        li_d(12, f64::INFINITY),
        f3(DivD, 14, 8, 8),
        f2(SqrtD, 16, 10),
        f3(SubD, 18, 12, 12),
        f3(MulD, 20, 8, 28), // 0 * NaN with a payload
        f2(CvtSD, 22, 28),   // NaN converted
        f2(CvtDS, 24, 30),
        f2(NegS, 26, 3), // neg/abs only flip the sign bit, as on MIPS
        f2(AbsS, 27, 26),
    ]);
    let d = |m: &Machine, f: usize| m.cpu.f64(f).to_bits();
    for f in 3..=7 {
        assert_eq!(m.cpu.fpr[f], NAN_S, "$f{f} = 0x{:08x}", m.cpu.fpr[f]);
    }
    assert_eq!(m.cpu.fpr[22], NAN_S, "cvt.s.d");
    for f in [14, 16, 18, 20, 24] {
        assert_eq!(d(&m, f), NAN_D, "$f{f} = 0x{:016x}", d(&m, f));
    }
    assert_eq!(m.cpu.fpr[26], 0xffc0_0000, "neg.s");
    assert_eq!(m.cpu.fpr[27], NAN_S, "abs.s");
    assert_eq!(m.cpu.fpr[30], payload_s, "moves keep the raw bits");
    assert_eq!(d(&m, 28), payload_d);
}

#[test]
fn double_precision_uses_even_odd_pairs() {
    let value = 1.0f64 / 3.0;
    let bits = value.to_bits();
    let m = run_ok_with(
        ProgramBuilder::new(code![
            li(S0, DATA_BASE),
            ls(Ldc1, 4, 0, S0),
            f3(AddD, 6, 4, 4),
            f3(SubD, 8, 6, 4),
            f3(MulD, 10, 4, 6),
            f3(DivD, 12, 6, 4),
            f2(SqrtD, 14, 12),
            f2(NegD, 16, 4),
            f2(AbsD, 18, 16),
            f2(MovD, 20, 4),
            ls(Sdc1, 6, 8, S0),
        ])
        .words(DATA_BASE, &[bits as u32, (bits >> 32) as u32]),
    );
    assert_eq!(m.cpu.fpr[4], bits as u32, "low word in the even register");
    assert_eq!(m.cpu.fpr[5], (bits >> 32) as u32, "high word in the odd register");
    assert_eq!(m.cpu.f64(4), value);
    assert_eq!(m.cpu.f64(6), value + value);
    assert_eq!(m.cpu.f64(8), (value + value) - value);
    assert_eq!(m.cpu.f64(10), value * (value + value));
    assert_eq!(m.cpu.f64(12), 2.0);
    assert_eq!(m.cpu.f64(14), 2f64.sqrt());
    assert_eq!(m.cpu.f64(16), -value);
    assert_eq!(m.cpu.f64(18), value);
    assert_eq!(m.cpu.f64(20), value);
    let stored = (m.mem.peek_u32(DATA_BASE + 12) as u64) << 32 | m.mem.peek_u32(DATA_BASE + 8) as u64;
    assert_eq!(f64::from_bits(stored), value + value, "sdc1 stores the low word first");
}

#[test]
fn conversions_between_formats() {
    let m = run_ok(code![
        li(T0, (-7i32) as u32),
        cop1(Mtc1, T0, 0),
        f2(CvtSW, 1, 0),
        f2(CvtDW, 2, 0),
        li_s(4, 2.7),
        f2(CvtWS, 5, 4),
        f2(CvtDS, 6, 4),
        li_d(8, -2.7),
        f2(CvtWD, 10, 8),
        li_d(12, 1.0 / 3.0),
        f2(CvtSD, 14, 12),
        li(T1, 16_777_217), // not representable as f32: rounds to nearest even
        cop1(Mtc1, T1, 15),
        f2(CvtSW, 16, 15),
        cop1(Mfc1, S0, 5),
        cop1(Mfc1, S1, 10),
    ]);
    assert_eq!(f32_of(&m, 1), -7.0);
    assert_eq!(m.cpu.f64(2), -7.0);
    assert_eq!(r(&m, S0), 2, "cvt.w.s truncates (as MARS)");
    assert_eq!(m.cpu.f64(6), 2.7f32 as f64);
    assert_eq!(ri32(&m, S1), -2, "cvt.w.d truncates (as MARS)");
    assert_eq!(f32_of(&m, 14), (1.0f64 / 3.0) as f32);
    assert_eq!(f32_of(&m, 16), 16_777_216.0);
}

#[test]
fn float_to_word_rounding_modes() {
    let ops = [RoundWS, TruncWS, CeilWS, FloorWS];
    let inputs: [f32; 6] = [2.5, 3.5, -2.5, -2.1, 2.1, -0.5];
    let expected: [[i32; 4]; 6] =
        [[2, 2, 3, 2], [4, 3, 4, 3], [-2, -2, -2, -3], [-2, -2, -2, -3], [2, 2, 3, 2], [0, 0, 0, -1]];
    for (x, want) in inputs.iter().zip(expected) {
        for (op, w) in ops.iter().zip(want) {
            let m = run_ok(code![li_s(2, *x), f2(*op, 4, 2)]);
            assert_eq!(m.cpu.fpr[4] as i32, w, "{} of {x}", op.mnemonic());
        }
    }
    let dops = [RoundWD, TruncWD, CeilWD, FloorWD];
    for (x, want) in inputs.iter().zip(expected) {
        for (op, w) in dops.iter().zip(want) {
            let m = run_ok(code![li_d(2, *x as f64), f2(*op, 4, 2)]);
            assert_eq!(m.cpu.fpr[4] as i32, w, "{} of {x}", op.mnemonic());
        }
    }
}

#[test]
fn invalid_conversions_give_int_max() {
    for x in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 3e9, -3e9] {
        for op in [CvtWS, RoundWS, TruncWS, CeilWS, FloorWS] {
            let m = run_ok(code![li_s(2, x), f2(op, 4, 2)]);
            assert_eq!(m.cpu.fpr[4], 0x7FFF_FFFF, "{} of {x}", op.mnemonic());
        }
    }
    for x in [f64::NAN, f64::INFINITY, 2_147_483_648.0, -2_147_483_649.0] {
        for op in [CvtWD, RoundWD, TruncWD, CeilWD, FloorWD] {
            let m = run_ok(code![li_d(2, x), f2(op, 4, 2)]);
            assert_eq!(m.cpu.fpr[4], 0x7FFF_FFFF, "{} of {x}", op.mnemonic());
        }
    }
    let m = run_ok(code![li_d(2, -2_147_483_648.0), f2(TruncWD, 4, 2)]);
    assert_eq!(m.cpu.fpr[4], 0x8000_0000, "INT_MIN itself is in range");
}

#[test]
fn compares_set_condition_flags() {
    let m = run_ok(code![
        li_s(0, 1.0),
        li_s(1, 2.0),
        li(T0, 0x7FC0_0000), // NaN
        cop1(Mtc1, T0, 2),
        fcmp(CEqS, 0, 0, 0),
        fcmp(CLtS, 1, 0, 1),
        fcmp(CLeS, 2, 1, 0),
        fcmp(CLeS, 3, 0, 0),
        fcmp(CEqS, 4, 2, 2),
        fcmp(CLtS, 5, 2, 0),
        fcmp(CLeS, 6, 0, 2),
        li_d(4, 1.5),
        li_d(6, -1.5),
        fcmp(CLtD, 7, 6, 4),
    ]);
    assert_eq!(m.cpu.fcc, 0b1000_1011, "flags: eq, lt, !le, le, NaN==NaN false, NaN< false, <=NaN false, lt.d");
}

#[test]
fn fp_branches_follow_flags() {
    // c.lt.s 2, f0, f1 (true) ; bc1t 2 → skip ; bc1f 2 → not taken
    let m = run_ok(code![
        li_s(0, 1.0),
        li_s(1, 2.0),
        fcmp(CLtS, 2, 0, 1),
        fbr(Bc1t, 2, 1),
        ri(Addiu, S0, ZERO, 1), // skipped
        fbr(Bc1f, 2, 1),
        ri(Addiu, S1, ZERO, 1), // executed
        fbr(Bc1f, 0, 1),
        ri(Addiu, S2, ZERO, 1), // skipped (flag 0 is false)
    ]);
    assert_eq!((r(&m, S0), r(&m, S1), r(&m, S2)), (0, 1, 0));
    assert_eq!(m.stats.branches, 3);
    assert_eq!(m.stats.branches_taken, 2);
}

#[test]
fn fp_conditional_moves() {
    let m = run_ok(code![
        li_s(0, 1.0),
        li_s(1, 5.0),
        fcmp(CEqS, 1, 0, 0), // flag 1 true
        fmovcc(MovtS, 2, 1, 1),
        fmovcc(MovfS, 3, 1, 1),
        li(T0, 0),
        li(T1, 1),
        fmovr(MovzS, 4, 1, T0),
        fmovr(MovnS, 5, 1, T0),
        fmovr(MovnS, 6, 1, T1),
        li_d(8, 2.5),
        fmovcc(MovtD, 10, 8, 1),
        fmovcc(MovfD, 12, 8, 1),
        fmovr(MovzD, 14, 8, T0),
        fmovr(MovnD, 16, 8, T0),
    ]);
    assert_eq!((f32_of(&m, 2), f32_of(&m, 3)), (5.0, 0.0));
    assert_eq!((f32_of(&m, 4), f32_of(&m, 5), f32_of(&m, 6)), (5.0, 0.0, 5.0));
    assert_eq!((m.cpu.f64(10), m.cpu.f64(12)), (2.5, 0.0));
    assert_eq!((m.cpu.f64(14), m.cpu.f64(16)), (2.5, 0.0));
}

#[test]
fn moves_and_single_loads_stores_are_raw_bits() {
    let m = run_ok_with(
        ProgramBuilder::new(code![
            li(S0, DATA_BASE),
            li(T0, 0x7FC0_0001), // a NaN payload must survive untouched
            cop1(Mtc1, T0, 3),
            cop1(Mfc1, T1, 3),
            ls(Swc1, 3, 4, S0),
            ls(Lwc1, 7, 0, S0),
        ])
        .words(DATA_BASE, &[0x4049_0FDB]),
    );
    assert_eq!(r(&m, T1), 0x7FC0_0001);
    assert_eq!(m.mem.peek_u32(DATA_BASE + 4), 0x7FC0_0001);
    assert_eq!(m.cpu.fpr[7], 0x4049_0FDB);
    assert_eq!(m.stats.fp, 2, "mtc1 and mfc1 count as FP moves");
    assert_eq!((m.stats.loads, m.stats.stores), (1, 1));
}

#[test]
fn doubleword_accesses_need_8_byte_alignment() {
    let (_, e) = run_err(code![li(S0, DATA_BASE + 4), ls(Ldc1, 2, 0, S0)]);
    assert_eq!(e.cause, Some(ExceptionCause::AddressLoad));
    assert_eq!(e.bad_addr, Some(DATA_BASE + 4));
    assert!(e.message.contains("doubleword"), "{}", e.message);
    let (_, e) = run_err(code![li(S0, DATA_BASE + 4), ls(Sdc1, 2, 0, S0)]);
    assert_eq!(e.cause, Some(ExceptionCause::AddressStore));
}

#[test]
fn odd_double_registers_are_reserved_instructions() {
    for word in [f3(AddD, 1, 2, 4), f3(AddD, 0, 3, 4), f3(AddD, 0, 2, 5), f2(CvtSD, 0, 3), ls(Ldc1, 1, 0, T0)] {
        let (_, e) = run_err(code![li(T0, DATA_BASE), word]);
        assert_eq!(e.cause, Some(ExceptionCause::ReservedInstruction), "0x{word:08x}");
        assert!(e.message.contains("even-numbered"), "{}", e.message);
    }
    // Single-precision ops may use odd registers.
    run_ok(code![f3(AddS, 1, 3, 5), f2(CvtDS, 2, 3)]);
}

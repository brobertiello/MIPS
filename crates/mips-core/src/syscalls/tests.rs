//! Tests of every syscall service through [`handle`], including the undo
//! records they leave and the "NeedsInput before any change" rule.

use super::*;
use crate::config::MachineConfig;
use crate::cpu::CpuState;
use crate::io::{ConfirmChoice, DialogResponse, MessageKind};
use crate::layout::{DATA_BASE, MMIO_BASE, TEXT_BASE};
use crate::machine::MachineEvent;
use std::path::{Path, PathBuf};

const STR: u32 = DATA_BASE;
const BUF: u32 = DATA_BASE + 0x100;
const SEED: u64 = 2024;

fn machine() -> Machine {
    Machine::new(MachineConfig { random_seed: Some(SEED), ..MachineConfig::default() })
}

/// Run service `number` the way the machine does: with a fresh record and
/// memory journaling on.
fn call(m: &mut Machine, number: u32) -> (SysResult, StepRecord) {
    m.cpu.set_reg(V0, number);
    let mut rec = StepRecord::new(m.cpu, m.stats, m.status.clone());
    m.mem.begin_log();
    let result = handle(m, &mut rec);
    rec.mem = m.mem.end_log();
    (result, rec)
}

/// Run a service that must succeed with `Continue`.
fn ok(m: &mut Machine, number: u32) -> StepRecord {
    let (result, rec) = call(m, number);
    assert_eq!(result, Ok(SyscallOutcome::Continue), "service {number}");
    rec
}

/// Run a service that must fail; returns the error.
fn fail(m: &mut Machine, number: u32) -> Exception {
    match call(m, number).0 {
        Err(e) => e,
        other => panic!("service {number} should fail, got {other:?}"),
    }
}

/// Undo a step the way `Machine::step_back` does.
fn undo(m: &mut Machine, rec: StepRecord) {
    m.cpu = rec.cpu;
    m.mem.rollback(rec.mem);
    if let Some(sys) = rec.sys {
        m.sys = *sys;
    }
    if let Some(len) = rec.console_len {
        m.console.truncate(len);
    }
    m.input.unread(&rec.input_consumed);
}

/// Everything a syscall could change (except files).
#[derive(Debug, PartialEq)]
struct Snapshot {
    cpu: CpuState,
    console: String,
    input: String,
    sys: SysState,
    memory: Vec<u8>,
    dialog: Option<DialogResponse>,
    events: usize,
}

fn snapshot(m: &Machine) -> Snapshot {
    Snapshot {
        cpu: m.cpu,
        console: m.console.text().to_string(),
        input: m.input.pending(),
        sys: m.sys.clone(),
        memory: (0..0x200).map(|i| m.mem.peek_u8(DATA_BASE + i)).collect(),
        dialog: m.dialog_response.clone(),
        events: m.events.len(),
    }
}

/// Asserts that a call asked for `request` and changed nothing at all.
fn assert_needs_input(m: &mut Machine, number: u32, request: IoRequest) {
    m.cpu.set_reg(V0, number);
    let before = snapshot(m);
    let (result, rec) = call(m, number);
    assert_eq!(result, Ok(SyscallOutcome::NeedsInput(request)), "service {number}");
    assert_eq!(snapshot(m), before, "service {number} changed state before getting input");
    assert!(rec.console_len.is_none() && rec.input_consumed.is_empty() && rec.sys.is_none());
    assert!(rec.mem.is_empty());
}

fn put_str(m: &mut Machine, addr: u32, s: &str) {
    m.mem.load_image(addr, s.as_bytes());
    m.mem.load_image(addr + s.len() as u32, &[0]);
}

fn bytes_at(m: &Machine, addr: u32, len: usize) -> Vec<u8> {
    (0..len as u32).map(|i| m.mem.peek_u8(addr + i)).collect()
}

fn set_args(m: &mut Machine, a0: u32, a1: u32, a2: u32) {
    m.cpu.set_reg(A0, a0);
    m.cpu.set_reg(A1, a1);
    m.cpu.set_reg(A2, a2);
}

fn last_info(m: &Machine) -> String {
    match m.events.last() {
        Some(MachineEvent::Info(s)) => s.clone(),
        other => panic!("expected an info event, got {other:?}"),
    }
}

// ------------------------------------------------------------------ dispatch

#[test]
fn invalid_services() {
    let mut m = machine();
    let e = fail(&mut m, 99);
    assert!(e.message.starts_with("invalid or unimplemented syscall service 99"), "{}", e.message);
    assert_eq!(e.cause, ExceptionCause::Syscall);
    assert!(fail(&mut m, 0).message.contains("service 0"));
    assert!(fail(&mut m, 18).message.contains("service 18"));
    assert!(fail(&mut m, -1i32 as u32).message.contains("service -1"));
    assert!(fail(&mut m, 60).message.contains("service 60"));
}

#[test]
fn service_names() {
    assert_eq!(service_name(1), Some("print_int"));
    assert_eq!(service_name(42), Some("random_int_range"));
    assert_eq!(service_name(59), Some("MessageDialogString"));
    assert_eq!(service_name(20), None);
    let numbers: Vec<u32> = service_numbers().collect();
    let expected: Vec<u32> = (1..=17).chain(30..=36).chain(40..=44).chain(50..=59).collect();
    assert_eq!(numbers, expected);
}

// ------------------------------------------------------------------ printing

#[test]
fn print_int_values() {
    let mut m = machine();
    for (v, text) in [(42u32, "42"), (-7i32 as u32, "-7"), (0, "0"), (0x8000_0000, "-2147483648")] {
        m.console.clear();
        m.cpu.set_reg(A0, v);
        let rec = ok(&mut m, 1);
        assert_eq!(m.console.text(), text);
        assert_eq!(rec.console_len, Some(0));
    }
}

#[test]
fn print_float_and_double() {
    let mut m = machine();
    m.cpu.set_f32(12, 1.5);
    ok(&mut m, 2);
    m.cpu.set_f32(12, 1.0E7);
    ok(&mut m, 2);
    m.cpu.set_f64(12, 0.1 + 0.2);
    ok(&mut m, 3);
    m.cpu.set_f64(12, -0.0);
    ok(&mut m, 3);
    assert_eq!(m.console.text(), "1.51.0E70.30000000000000004-0.0");
}

#[test]
fn print_double_uses_the_register_pair() {
    let mut m = machine();
    let bits = 2.75f64.to_bits();
    m.cpu.fpr[12] = bits as u32;
    m.cpu.fpr[13] = (bits >> 32) as u32;
    ok(&mut m, 3);
    assert_eq!(m.console.text(), "2.75");
}

#[test]
fn print_string_values() {
    let mut m = machine();
    put_str(&mut m, STR, "Hello, world!\n");
    m.cpu.set_reg(A0, STR);
    let rec = ok(&mut m, 4);
    assert_eq!(m.console.text(), "Hello, world!\n");
    assert_eq!(rec.console_len, Some(0));
    // Printing starts at any byte, and an empty string prints nothing.
    m.cpu.set_reg(A0, STR + 7);
    ok(&mut m, 4);
    put_str(&mut m, BUF, "");
    m.cpu.set_reg(A0, BUF);
    let rec = ok(&mut m, 4);
    assert_eq!(rec.console_len, None, "nothing printed, nothing to undo");
    // One Latin-1 character per byte, as the assembler stores "naïve".
    m.mem.load_image(BUF, b"na\xefve\0");
    ok(&mut m, 4);
    assert_eq!(m.console.text(), "Hello, world!\nworld!\nnaïve");
}

#[test]
fn print_string_shows_each_byte_as_one_character() {
    let mut m = machine();
    // The UTF-8 bytes of "é" are two characters in MARS too.
    m.mem.load_image(STR, &[0xC3, 0xA9, b' ', 0x80, 0xFF, 0]);
    m.cpu.set_reg(A0, STR);
    ok(&mut m, 4);
    assert_eq!(m.console.text(), "Ã© \u{80}ÿ");
}

#[test]
fn print_string_errors() {
    let mut m = machine();
    m.cpu.set_reg(A0, 0);
    let e = fail(&mut m, 4);
    assert!(e.message.starts_with("print_string: address 0x00000000 is out of range"), "{}", e.message);
    assert_eq!(e.bad_addr, Some(0));
    assert_eq!(e.cause, ExceptionCause::AddressLoad);
    m.cpu.set_reg(A0, 0x003f_fff0);
    assert!(fail(&mut m, 4).message.contains("0x003ffff0 is out of range"));
    // Unterminated within 1 MiB.
    m.mem.load_image(DATA_BASE, &vec![b'x'; MAX_STRING_LEN + 1]);
    m.cpu.set_reg(A0, DATA_BASE);
    let e = fail(&mut m, 4);
    assert!(e.message.contains("no NUL terminator within 1 MiB"), "{}", e.message);
    assert!(m.console.is_empty(), "nothing is printed on error");
}

#[test]
fn print_string_from_mmio_does_not_consume_keys() {
    let mut m = machine();
    m.mem.devices.push_key(b'z');
    m.mem.devices.tick();
    m.cpu.set_reg(A0, MMIO_BASE + 4);
    ok(&mut m, 4);
    assert_eq!(m.console.text(), "z");
    assert!(m.mem.devices.receiver_ready());
}

#[test]
fn print_char_values() {
    let mut m = machine();
    for v in [b'A' as u32, 0x141, b'\n' as u32, 0xE9] {
        m.cpu.set_reg(A0, v);
        ok(&mut m, 11);
    }
    assert_eq!(m.console.text(), "AA\né");
}

#[test]
fn print_hex_binary_unsigned() {
    let mut m = machine();
    m.cpu.set_reg(A0, 0xdead_beef);
    ok(&mut m, 34);
    m.console.print("|");
    m.cpu.set_reg(A0, 5);
    ok(&mut m, 34);
    m.console.print("|");
    ok(&mut m, 35);
    m.console.print("|");
    m.cpu.set_reg(A0, -1i32 as u32);
    ok(&mut m, 35);
    m.console.print("|");
    ok(&mut m, 36);
    m.console.print("|");
    m.cpu.set_reg(A0, 0);
    ok(&mut m, 36);
    assert_eq!(
        m.console.text(),
        "0xdeadbeef|0x00000005|00000000000000000000000000000101|11111111111111111111111111111111|4294967295|0"
    );
}

// ------------------------------------------------------------------ reading

#[test]
fn read_int_with_buffered_input() {
    let mut m = machine();
    m.input.push("42\n-17\n  0x1F  \n");
    let rec = ok(&mut m, 5);
    assert_eq!(m.cpu.reg(V0), 42);
    assert_eq!(rec.input_consumed, "42\n");
    assert_eq!(rec.console_len, Some(0));
    assert_eq!(m.console.text(), "42\n", "consumed input is echoed");
    ok(&mut m, 5);
    assert_eq!(m.cpu.reg(V0) as i32, -17);
    ok(&mut m, 5);
    assert_eq!(m.cpu.reg(V0), 31);
    assert!(m.input.is_empty());
}

#[test]
fn read_int_waits_for_input() {
    let mut m = machine();
    m.cpu.set_reg(V0, 5);
    assert_needs_input(&mut m, 5, IoRequest::ReadInt);
    // A partial line is not enough.
    m.input.push("12");
    assert_needs_input(&mut m, 5, IoRequest::ReadInt);
    m.input.push("3\n");
    ok(&mut m, 5);
    assert_eq!(m.cpu.reg(V0), 123);
}

#[test]
fn read_int_invalid_input() {
    let mut m = machine();
    m.input.push("abc\n");
    let e = fail(&mut m, 5);
    assert!(e.message.contains("invalid integer input"), "{}", e.message);
    assert!(e.message.contains("'abc' is not a valid integer"), "{}", e.message);
    m.input.push("\n");
    assert!(fail(&mut m, 5).message.contains("the line was empty"));
    m.input.push("99999999999\n");
    assert!(fail(&mut m, 5).message.contains("'99999999999'"));
}

#[test]
fn read_without_echo() {
    let mut m = machine();
    m.config.echo_input = false;
    m.input.push("5\n");
    let rec = ok(&mut m, 5);
    assert_eq!(m.cpu.reg(V0), 5);
    assert!(m.console.is_empty());
    assert_eq!(rec.console_len, None);
    assert_eq!(rec.input_consumed, "5\n");
}

#[test]
fn read_float_and_double() {
    let mut m = machine();
    m.input.push("3.25\n-1e-3\n0.1\n");
    ok(&mut m, 6);
    assert_eq!(m.cpu.f32(0), 3.25);
    ok(&mut m, 6);
    assert_eq!(m.cpu.f32(0), -1e-3);
    ok(&mut m, 7);
    assert_eq!(m.cpu.f64(0), 0.1);
    assert_eq!(m.cpu.fpr[1], (0.1f64.to_bits() >> 32) as u32);
    assert_needs_input(&mut m, 6, IoRequest::ReadFloat);
    assert_needs_input(&mut m, 7, IoRequest::ReadDouble);
    m.input.push("pi\n");
    let e = fail(&mut m, 6);
    assert!(e.message.starts_with("read_float: invalid floating-point input: 'pi'"), "{}", e.message);
    m.input.push("\n");
    assert!(fail(&mut m, 7).message.starts_with("read_double: invalid floating-point input: the line was empty"));
}

#[test]
fn read_string_sizes() {
    // (n, bytes stored) for the line "hello\n"; 0xAA marks untouched bytes.
    let cases: &[(i32, &[u8])] = &[
        (10, b"hello\n\0\xAA"),
        (8, b"hello\n\0\xAA"),
        (7, b"hello\n\0\xAA"),
        (6, b"hello\0\xAA"),
        (3, b"he\0\xAA"),
        (2, b"h\0\xAA"),
        (1, b"\0\xAA"),
        (0, b"\xAA"),
        (-5, b"\xAA"),
    ];
    for &(n, expected) in cases {
        let mut m = machine();
        m.mem.load_image(BUF, &[0xAA; 16]);
        m.input.push("hello\nnext\n");
        set_args(&mut m, BUF, n as u32, 0);
        let rec = ok(&mut m, 8);
        assert_eq!(bytes_at(&m, BUF, expected.len()), expected, "n = {n}");
        assert_eq!(rec.input_consumed, "hello\n", "n = {n}: one whole line is consumed");
        assert_eq!(m.input.pending(), "next\n");
        assert_eq!(m.console.text(), "hello\n");
    }
}

#[test]
fn read_string_long_line_is_truncated_and_consumed() {
    let mut m = machine();
    m.input.push("abcdefghijklmnop\nrest\n");
    set_args(&mut m, BUF, 5, 0);
    ok(&mut m, 8);
    assert_eq!(bytes_at(&m, BUF, 5), b"abcd\0");
    assert_eq!(m.input.pending(), "rest\n");
}

#[test]
fn read_string_empty_line_and_crlf() {
    let mut m = machine();
    m.input.push("\nwin\r\n");
    set_args(&mut m, BUF, 10, 0);
    ok(&mut m, 8);
    assert_eq!(bytes_at(&m, BUF, 2), b"\n\0");
    ok(&mut m, 8);
    assert_eq!(bytes_at(&m, BUF, 5), b"win\n\0");
}

#[test]
fn read_string_stores_one_latin1_byte_per_character() {
    let mut m = machine();
    m.mem.load_image(BUF, &[0xAA; 8]);
    m.input.push("héé\nhéé\n5€✓x\n");
    set_args(&mut m, BUF, 5, 0);
    ok(&mut m, 8);
    // "héé" is 3 bytes in memory: room for all of it and the '\n'.
    assert_eq!(bytes_at(&m, BUF, 6), [b'h', 0xE9, 0xE9, b'\n', 0, 0xAA]);
    // 3 bytes of room: the line fills it exactly, so no '\n' (MARS stores it
    // only when the whole line fits).
    m.mem.load_image(BUF, &[0xAA; 8]);
    set_args(&mut m, BUF, 4, 0);
    ok(&mut m, 8);
    assert_eq!(bytes_at(&m, BUF, 5), [b'h', 0xE9, 0xE9, 0, 0xAA]);
    // Characters above U+00FF have no byte: each becomes '?'.
    set_args(&mut m, BUF, 8, 0);
    ok(&mut m, 8);
    assert_eq!(bytes_at(&m, BUF, 6), b"5??x\n\0");
    assert_eq!(m.console.text(), "héé\nhéé\n5€✓x\n", "the echo shows what was typed");
}

#[test]
fn read_string_waits_and_validates() {
    let mut m = machine();
    set_args(&mut m, BUF, 20, 0);
    assert_needs_input(&mut m, 8, IoRequest::ReadString { max_len: 20 });
    set_args(&mut m, BUF, -3i32 as u32, 0);
    assert_needs_input(&mut m, 8, IoRequest::ReadString { max_len: 0 });
    // A bad buffer is reported before waiting for input.
    set_args(&mut m, 0, 20, 0);
    let e = fail(&mut m, 8);
    assert!(e.message.starts_with("read_string: buffer address 0x00000000 is out of range"), "{}", e.message);
    assert_eq!(e.cause, ExceptionCause::AddressStore);
    set_args(&mut m, TEXT_BASE, 20, 0);
    assert!(fail(&mut m, 8).message.contains("cannot store into the text segment"));
    m.mem.allow_text_write = true;
    assert_needs_input(&mut m, 8, IoRequest::ReadString { max_len: 20 });
}

#[test]
fn read_string_is_undoable() {
    let mut m = machine();
    m.mem.load_image(BUF, b"old contents\0");
    m.input.push("new\n");
    set_args(&mut m, BUF, 20, 0);
    m.cpu.set_reg(V0, 8);
    let before = snapshot(&m);
    let rec = ok(&mut m, 8);
    assert_eq!(bytes_at(&m, BUF, 5), b"new\n\0");
    undo(&mut m, rec);
    assert_eq!(snapshot(&m), before);
}

#[test]
fn read_char_values() {
    let mut m = machine();
    assert_needs_input(&mut m, 12, IoRequest::ReadChar);
    m.input.push("aé€\n");
    let rec = ok(&mut m, 12);
    assert_eq!(m.cpu.reg(V0), 'a' as u32);
    assert_eq!(rec.input_consumed, "a");
    ok(&mut m, 12);
    assert_eq!(m.cpu.reg(V0), 0xE9, "the Latin-1 byte of é");
    let rec = ok(&mut m, 12);
    assert_eq!(m.cpu.reg(V0), u32::from(b'?'), "no byte for €");
    assert_eq!(rec.input_consumed, "€");
    ok(&mut m, 12);
    assert_eq!(m.cpu.reg(V0), 10);
    assert_eq!(m.console.text(), "aé€\n");
    assert_needs_input(&mut m, 12, IoRequest::ReadChar);
}

#[test]
fn end_of_input() {
    let mut m = machine();
    m.files.set_stdin_eof(true);
    m.input.push("7");
    ok(&mut m, 5);
    assert_eq!(m.cpu.reg(V0), 7, "a final line without newline still counts");
    let e = fail(&mut m, 5);
    assert!(e.message.contains("read_int: end of input reached"), "{}", e.message);
    assert!(fail(&mut m, 6).message.contains("end of input"));
    assert!(fail(&mut m, 12).message.contains("end of input"));
    m.mem.load_image(BUF, b"xyz");
    set_args(&mut m, BUF, 10, 0);
    ok(&mut m, 8);
    assert_eq!(bytes_at(&m, BUF, 2), b"\0y", "read_string stores an empty string");
    m.input.push("tail");
    ok(&mut m, 8);
    assert_eq!(bytes_at(&m, BUF, 6), b"tail\n\0");
}

// ------------------------------------------------------------------ heap and exit

#[test]
fn sbrk_alignment_and_sequence() {
    let mut m = machine();
    let alloc = |m: &mut Machine, n: i32| {
        m.cpu.set_reg(A0, n as u32);
        ok(m, 9);
        m.cpu.reg(V0)
    };
    assert_eq!(alloc(&mut m, 5), HEAP_BASE);
    assert_eq!(alloc(&mut m, 4), HEAP_BASE + 8);
    assert_eq!(alloc(&mut m, 0), HEAP_BASE + 12);
    assert_eq!(alloc(&mut m, 1), HEAP_BASE + 12);
    assert_eq!(alloc(&mut m, 3), HEAP_BASE + 16);
    assert_eq!(alloc(&mut m, 400), HEAP_BASE + 20);
    assert_eq!(m.sys.heap_ptr, HEAP_BASE + 420);
    assert_eq!(m.sys.heap_used(), 420);
}

#[test]
fn sbrk_errors_and_undo() {
    let mut m = machine();
    m.cpu.set_reg(A0, -4i32 as u32);
    let e = fail(&mut m, 9);
    assert!(e.message.contains("sbrk: cannot allocate a negative number of bytes (-4)"), "{}", e.message);
    m.cpu.set_reg(A0, 0x7fff_ffff);
    assert!(fail(&mut m, 9).message.contains("exceeds the available heap space"));
    assert_eq!(m.sys.heap_ptr, HEAP_BASE);
    // Undo restores the heap pointer.
    m.cpu.set_reg(A0, 16);
    let rec = ok(&mut m, 9);
    assert_eq!(rec.sys.as_ref().unwrap().heap_ptr, HEAP_BASE);
    assert_eq!(m.sys.heap_ptr, HEAP_BASE + 16);
    undo(&mut m, rec);
    assert_eq!(m.sys.heap_ptr, HEAP_BASE);
    // sbrk(0) changes nothing, so it records nothing.
    m.cpu.set_reg(A0, 0);
    assert!(ok(&mut m, 9).sys.is_none());
}

#[test]
fn exits() {
    let mut m = machine();
    m.cpu.set_reg(A0, 3);
    assert_eq!(call(&mut m, 10).0, Ok(SyscallOutcome::Exit(0)));
    assert_eq!(call(&mut m, 17).0, Ok(SyscallOutcome::Exit(3)));
    m.cpu.set_reg(A0, -2i32 as u32);
    assert_eq!(call(&mut m, 17).0, Ok(SyscallOutcome::Exit(-2)));
}

// ------------------------------------------------------------------ time, sleep, midi

#[test]
fn time_is_milliseconds_since_the_epoch() {
    let mut m = machine();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
    ok(&mut m, 30);
    let t = ((m.cpu.reg(A1) as u64) << 32) | m.cpu.reg(A0) as u64;
    assert!(t >= now && t < now + 60_000, "{t} vs {now}");
    assert_eq!(m.cpu.reg(V0), 30, "$v0 is not a result register for time");
}

#[test]
fn sleep_and_midi() {
    let mut m = machine();
    set_args(&mut m, 250, 700, 0);
    assert_eq!(call(&mut m, 32).0, Ok(SyscallOutcome::Sleep(250)));
    assert_eq!(call(&mut m, 31).0, Ok(SyscallOutcome::Continue));
    assert_eq!(call(&mut m, 33).0, Ok(SyscallOutcome::Sleep(700)));
    set_args(&mut m, -5i32 as u32, -1i32 as u32, 0);
    assert_eq!(call(&mut m, 32).0, Ok(SyscallOutcome::Sleep(0)));
    assert_eq!(call(&mut m, 33).0, Ok(SyscallOutcome::Sleep(1000)));
    assert!(m.console.is_empty());
}

// ------------------------------------------------------------------ random numbers

fn random_int(m: &mut Machine, id: u32) -> i32 {
    m.cpu.set_reg(A0, id);
    ok(m, 41);
    m.cpu.reg(A0) as i32
}

#[test]
fn seeded_generator_matches_mars() {
    let mut m = machine();
    set_args(&mut m, 0, 42, 0);
    ok(&mut m, 40);
    // `new java.util.Random(42).nextInt()`, which MARS returns.
    assert_eq!(random_int(&mut m, 0), -1170105035);
    // Re-seeding restarts the sequence.
    set_args(&mut m, 0, 42, 0);
    ok(&mut m, 40);
    assert_eq!(random_int(&mut m, 0), -1170105035);
}

#[test]
fn random_is_reproducible_with_a_config_seed() {
    let mut a = machine();
    let mut b = machine();
    let seq_a: Vec<i32> = (0..10).map(|_| random_int(&mut a, 0)).collect();
    let seq_b: Vec<i32> = (0..10).map(|_| random_int(&mut b, 0)).collect();
    assert_eq!(seq_a, seq_b);
    // A different generator id gives a different stream.
    let other: Vec<i32> = (0..10).map(|_| random_int(&mut b, 1)).collect();
    assert_ne!(seq_a, other);
    // A different configured seed gives a different stream.
    let mut c = Machine::new(MachineConfig { random_seed: Some(SEED + 1), ..MachineConfig::default() });
    let seq_c: Vec<i32> = (0..10).map(|_| random_int(&mut c, 0)).collect();
    assert_ne!(seq_a, seq_c);
}

#[test]
fn generators_are_independent() {
    let mut a = machine();
    let mut b = machine();
    // Interleaving draws from generator 1 does not disturb generator 0.
    let plain: Vec<i32> = (0..5).map(|_| random_int(&mut a, 0)).collect();
    let interleaved: Vec<i32> = (0..5)
        .map(|_| {
            random_int(&mut b, 1);
            random_int(&mut b, 0)
        })
        .collect();
    assert_eq!(plain, interleaved);
    assert_eq!(b.sys.generator_ids(), vec![0, 1]);
}

#[test]
fn clock_seeded_generators_differ() {
    let config = MachineConfig { random_seed: None, ..MachineConfig::default() };
    let mut a = Machine::new(config.clone());
    let mut b = Machine::new(config);
    let seq_a: Vec<i32> = (0..4).map(|_| random_int(&mut a, 0)).collect();
    let seq_b: Vec<i32> = (0..4).map(|_| random_int(&mut b, 0)).collect();
    assert_ne!(seq_a, seq_b);
}

#[test]
fn random_range_bounds() {
    let mut m = machine();
    let mut seen = [false; 10];
    for _ in 0..500 {
        set_args(&mut m, 3, 10, 0);
        ok(&mut m, 42);
        let v = m.cpu.reg(A0) as i32;
        assert!((0..10).contains(&v), "{v}");
        seen[v as usize] = true;
    }
    assert!(seen.iter().all(|&s| s));
    set_args(&mut m, 3, 1, 0);
    ok(&mut m, 42);
    assert_eq!(m.cpu.reg(A0), 0);
    set_args(&mut m, 3, i32::MAX as u32, 0);
    ok(&mut m, 42);
    for bad in [0, -1i32 as u32, 0x8000_0000] {
        set_args(&mut m, 3, bad, 0);
        let before = snapshot(&m);
        let e = fail(&mut m, 42);
        assert!(e.message.contains("random_int_range: the upper bound in $a1 must be positive"), "{}", e.message);
        assert_eq!(snapshot(&m), before);
    }
}

#[test]
fn random_float_and_double() {
    let mut m = machine();
    for _ in 0..200 {
        m.cpu.set_reg(A0, 0);
        ok(&mut m, 43);
        assert!((0.0..1.0).contains(&m.cpu.f32(0)));
        ok(&mut m, 44);
        assert!((0.0..1.0).contains(&m.cpu.f64(0)));
    }
    set_args(&mut m, 7, 42, 0);
    ok(&mut m, 40);
    m.cpu.set_reg(A0, 7);
    ok(&mut m, 44);
    assert_eq!(m.cpu.f64(0), 0.7275636800328681, "new Random(42).nextDouble()");
    set_args(&mut m, 7, 42, 0);
    ok(&mut m, 40);
    m.cpu.set_reg(A0, 7);
    ok(&mut m, 43);
    assert_eq!(m.cpu.f32(0), 0.7275637, "new Random(42).nextFloat()");
}

#[test]
fn random_is_undoable() {
    for seed in [Some(SEED), None] {
        let mut m = Machine::new(MachineConfig { random_seed: seed, ..MachineConfig::default() });
        random_int(&mut m, 0);
        m.cpu.set_reg(A0, 0);
        let before = snapshot(&m);
        let rec = ok(&mut m, 41);
        let first = m.cpu.reg(A0);
        undo(&mut m, rec);
        assert_eq!(snapshot(&m), before);
        // Re-executing after undo gives the same number again.
        ok(&mut m, 41);
        assert_eq!(m.cpu.reg(A0), first);
        // Even for the step that created the generator.
        let mut fresh = Machine::new(MachineConfig { random_seed: seed, ..MachineConfig::default() });
        fresh.cpu.set_reg(A0, 9);
        let rec = ok(&mut fresh, 41);
        let v = fresh.cpu.reg(A0);
        undo(&mut fresh, rec);
        assert!(fresh.sys.generator_ids().is_empty());
        ok(&mut fresh, 41);
        assert_eq!(fresh.cpu.reg(A0), v);
    }
}

// ------------------------------------------------------------------ files

/// A temporary directory removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "mips-core-syscalls-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn file_machine(dir: &TempDir) -> Machine {
    Machine::new(MachineConfig { working_dir: Some(dir.path().to_path_buf()), ..MachineConfig::default() })
}

const NAME: u32 = DATA_BASE + 0x40;

fn open(m: &mut Machine, name: &str, flags: i32) -> i32 {
    put_str(m, NAME, name);
    set_args(m, NAME, flags as u32, 0);
    ok(m, 13);
    m.cpu.reg(V0) as i32
}

fn write(m: &mut Machine, fd: i32, data: &[u8]) -> i32 {
    m.mem.load_image(BUF, data);
    set_args(m, fd as u32, BUF, data.len() as u32);
    ok(m, 15);
    m.cpu.reg(V0) as i32
}

fn read(m: &mut Machine, fd: i32, max: i32) -> i32 {
    set_args(m, fd as u32, BUF, max as u32);
    ok(m, 14);
    m.cpu.reg(V0) as i32
}

fn close(m: &mut Machine, fd: i32) {
    m.cpu.set_reg(A0, fd as u32);
    ok(m, 16);
}

#[test]
fn file_round_trip() {
    let dir = TempDir::new("roundtrip");
    let mut m = file_machine(&dir);
    let fd = open(&mut m, "out.txt", 1);
    assert_eq!(fd, 3);
    assert_eq!(m.files.open_count(), 1);
    assert_eq!(m.files.open_files()[0].mode, FileMode::Write);
    assert_eq!(write(&mut m, fd, b"hello"), 5);
    close(&mut m, fd);
    assert_eq!(m.files.open_count(), 0);
    assert_eq!(std::fs::read(dir.path().join("out.txt")).unwrap(), b"hello");

    // Append.
    let fd = open(&mut m, "out.txt", 9);
    assert_eq!(write(&mut m, fd, b", world"), 7);
    close(&mut m, fd);
    assert_eq!(std::fs::read_to_string(dir.path().join("out.txt")).unwrap(), "hello, world");

    // Read it back in pieces.
    let fd = open(&mut m, "out.txt", 0);
    m.mem.load_image(BUF, &[0xAA; 32]);
    assert_eq!(read(&mut m, fd, 5), 5);
    assert_eq!(bytes_at(&m, BUF, 6), b"hello\xAA");
    assert_eq!(read(&mut m, fd, 100), 7);
    assert_eq!(bytes_at(&m, BUF, 8), b", world\xAA");
    assert_eq!(read(&mut m, fd, 100), 0, "end of file");
    close(&mut m, fd);

    // Truncate on write.
    let fd = open(&mut m, "out.txt", 1);
    write(&mut m, fd, b"new");
    close(&mut m, fd);
    assert_eq!(std::fs::read(dir.path().join("out.txt")).unwrap(), b"new");
}

#[test]
fn file_read_is_undoable_in_memory() {
    let dir = TempDir::new("undo");
    std::fs::write(dir.path().join("data.bin"), b"\x01\x02\x03").unwrap();
    let mut m = file_machine(&dir);
    let fd = open(&mut m, "data.bin", 0);
    m.mem.load_image(BUF, &[9, 9, 9, 9]);
    set_args(&mut m, fd as u32, BUF, 10);
    let rec = ok(&mut m, 14);
    assert_eq!(bytes_at(&m, BUF, 4), [1, 2, 3, 9]);
    undo(&mut m, rec);
    assert_eq!(bytes_at(&m, BUF, 4), [9, 9, 9, 9]);
}

#[test]
fn absolute_paths_and_descriptor_reuse() {
    let dir = TempDir::new("abs");
    let mut m = machine();
    let path = dir.path().join("a.txt");
    let a = open(&mut m, path.to_str().unwrap(), 1);
    let b = open(&mut m, dir.path().join("b.txt").to_str().unwrap(), 1);
    assert_eq!((a, b), (3, 4));
    close(&mut m, a);
    let c = open(&mut m, dir.path().join("c.txt").to_str().unwrap(), 1);
    assert_eq!(c, 3, "the lowest free descriptor is reused");
    m.files.close_all();
    assert_eq!(m.files.open_count(), 0);
    assert!(path.exists());
}

#[test]
fn file_open_failures() {
    let dir = TempDir::new("fail");
    let mut m = file_machine(&dir);
    assert_eq!(open(&mut m, "missing.txt", 0), -1);
    assert!(last_info(&m).contains("could not open"), "{}", last_info(&m));
    assert!(last_info(&m).contains("missing.txt"));
    assert_eq!(open(&mut m, "x.txt", 5), -1);
    assert!(last_info(&m).contains("unsupported flags 5"));
    assert_eq!(open(&mut m, "", 1), -1);
    assert!(last_info(&m).contains("file name is empty"));
    assert_eq!(open(&mut m, ".", 0), -1, "a directory is not a file");
    // Bad name address is an error.
    set_args(&mut m, 0, 0, 0);
    assert!(fail(&mut m, 13).message.starts_with("open: address 0x00000000 is out of range"));
    // Too many open files.
    std::fs::write(dir.path().join("f.txt"), b"x").unwrap();
    let fds: Vec<i32> = (0..(MAX_FDS - FIRST_FILE_FD)).map(|_| open(&mut m, "f.txt", 0)).collect();
    assert!(fds.iter().all(|&fd| fd >= 3));
    assert_eq!(open(&mut m, "f.txt", 0), -1);
    assert!(last_info(&m).contains("too many open files"));
}

#[test]
fn file_io_disabled() {
    let dir = TempDir::new("disabled");
    let mut m = file_machine(&dir);
    m.config.file_io = false;
    assert_eq!(open(&mut m, "out.txt", 1), -1);
    // Neutral wording: the GUI has a setting for this, the CLI does not.
    assert!(last_info(&m).contains("file I/O is turned off"), "{}", last_info(&m));
    assert!(!last_info(&m).contains("settings"), "{}", last_info(&m));
    assert!(!dir.path().join("out.txt").exists());
    // The console descriptors still work.
    assert_eq!(write(&mut m, 1, b"still here"), 10);
    assert_eq!(m.console.text(), "still here");
}

#[test]
fn bad_descriptors() {
    let dir = TempDir::new("badfd");
    let mut m = file_machine(&dir);
    assert_eq!(read(&mut m, 7, 10), -1);
    assert!(last_info(&m).contains("file descriptor 7 is not open"));
    assert_eq!(write(&mut m, 7, b"x"), -1);
    assert_eq!(read(&mut m, 1, 10), -1);
    assert_eq!(read(&mut m, -3, 10), -1);
    assert_eq!(write(&mut m, 0, b"x"), -1);
    assert_eq!(write(&mut m, -1, b"x"), -1);
    let w = open(&mut m, "w.txt", 1);
    assert_eq!(read(&mut m, w, 10), -1, "write-only file");
    assert!(last_info(&m).contains("opened for writing, not reading"));
    let r = open(&mut m, "w.txt", 0);
    assert_eq!(write(&mut m, r, b"x"), -1, "read-only file");
    assert_eq!(read(&mut m, r, -1), -1);
    // Closing console or unknown descriptors is harmless.
    close(&mut m, 0);
    close(&mut m, 1);
    close(&mut m, 12);
    assert_eq!(m.files.open_count(), 2);
}

#[test]
fn write_to_console_descriptors() {
    let mut m = machine();
    assert_eq!(write(&mut m, 1, b"out "), 4);
    assert_eq!(write(&mut m, 2, b"err"), 3);
    assert_eq!(write(&mut m, 1, b""), 0);
    assert_eq!(m.console.text(), "out err");
    // Exactly `len` bytes are written, NULs included.
    assert_eq!(write(&mut m, 1, b"a\0b"), 3);
    assert_eq!(m.console.text(), "out erra\0b");
    // One Latin-1 character per byte.
    m.console.clear();
    assert_eq!(write(&mut m, 1, b"caf\xe9 \xc3\xa9"), 7);
    assert_eq!(m.console.text(), "café Ã©");
}

#[test]
fn a_successful_open_names_the_absolute_path() {
    let dir = TempDir::new("opened");
    let mut m = file_machine(&dir);
    let fd = open(&mut m, "made.txt", 1);
    assert_eq!(fd, 3);
    let expected = std::path::absolute(dir.path().join("made.txt")).unwrap();
    assert_eq!(last_info(&m), format!("open: opened \"{}\" for writing (file descriptor 3)", expected.display()));
    assert!(expected.is_absolute());
    close(&mut m, fd);
    open(&mut m, "made.txt", 9);
    assert!(last_info(&m).ends_with("for appending (file descriptor 3)"), "{}", last_info(&m));
    // Without a working directory an absolute name is shown as it is.
    let mut m = machine();
    let name = dir.path().join("abs.txt");
    open(&mut m, name.to_str().unwrap(), 1);
    assert!(last_info(&m).contains(&format!("\"{}\"", name.display())), "{}", last_info(&m));
    // A file name is one Latin-1 character per byte.
    let mut m = file_machine(&dir);
    m.mem.load_image(NAME, b"caf\xe9.txt\0");
    set_args(&mut m, NAME, 1, 0);
    ok(&mut m, 13);
    assert_eq!(m.cpu.reg(V0), 3);
    assert!(dir.path().join("café.txt").exists());
}

#[test]
fn write_errors() {
    let mut m = machine();
    set_args(&mut m, 1, 0, 4);
    let e = fail(&mut m, 15);
    assert!(e.message.starts_with("write: buffer address 0x00000000 is out of range"), "{}", e.message);
    set_args(&mut m, 1, BUF, -1i32 as u32);
    ok(&mut m, 15);
    assert_eq!(m.cpu.reg(V0) as i32, -1);
    set_args(&mut m, 1, BUF, 0x1001_0000);
    assert!(fail(&mut m, 15).message.contains("is too large"));
    assert!(m.console.is_empty());
}

#[test]
fn read_from_console_descriptor() {
    let mut m = machine();
    set_args(&mut m, 0, BUF, 100);
    assert_needs_input(&mut m, 14, IoRequest::ReadFile);
    m.input.push("ab");
    assert_needs_input(&mut m, 14, IoRequest::ReadFile);
    m.input.push("c\nxyz\n");
    let rec = ok(&mut m, 14);
    assert_eq!(m.cpu.reg(V0), 4);
    assert_eq!(bytes_at(&m, BUF, 4), b"abc\n");
    assert_eq!(rec.input_consumed, "abc\n");
    assert_eq!(m.console.text(), "abc\n");
    // A small buffer takes part of a line; the rest stays for the next read.
    assert_eq!(read(&mut m, 0, 2), 2);
    assert_eq!(bytes_at(&m, BUF, 2), b"xy");
    assert_eq!(read(&mut m, 0, 2), 2);
    assert_eq!(bytes_at(&m, BUF, 2), b"z\n");
    assert_eq!(read(&mut m, 0, 0), 0);
    assert_eq!(read(&mut m, 0, -1), -1);
    // A buffer that cannot hold input is reported before waiting.
    set_args(&mut m, 0, TEXT_BASE, 10);
    assert!(fail(&mut m, 14).message.contains("text segment"));
    // End of input: remaining text, then 0.
    m.files.set_stdin_eof(true);
    m.input.push("end");
    assert_eq!(read(&mut m, 0, 10), 3);
    assert_eq!(read(&mut m, 0, 10), 0);
}

#[test]
fn reading_the_console_one_byte_at_a_time_loses_nothing() {
    // The usual getc loop: read(0, buf, 1) until it returns 0. Every
    // character arrives, as one Latin-1 byte ('?' when it has none).
    let mut m = machine();
    m.input.push("café €\n");
    m.files.set_stdin_eof(true);
    let mut got = Vec::new();
    loop {
        match read(&mut m, 0, 1) {
            0 => break,
            1 => got.push(m.mem.peek_u8(BUF)),
            n => panic!("read returned {n}"),
        }
    }
    assert_eq!(got, b"caf\xe9 ?\n");
    assert!(m.input.is_empty());
    // A larger buffer stores the same bytes.
    let mut m = machine();
    m.input.push("é€\n");
    assert_eq!(read(&mut m, 0, 10), 3);
    assert_eq!(bytes_at(&m, BUF, 3), b"\xe9?\n");
    assert_eq!(m.console.text(), "é€\n", "the echo shows what was typed");
}

// ------------------------------------------------------------------ dialogs

fn respond(m: &mut Machine, number: u32, response: DialogResponse) -> StepRecord {
    m.dialog_response = Some(response);
    let rec = ok(m, number);
    assert_eq!(m.dialog_response, None, "the response is consumed");
    rec
}

#[test]
fn confirm_dialog() {
    let mut m = machine();
    put_str(&mut m, STR, "Continue?");
    m.cpu.set_reg(A0, STR);
    assert_needs_input(&mut m, 50, IoRequest::Confirm { message: "Continue?".into() });
    for (choice, code) in [(ConfirmChoice::Yes, 0), (ConfirmChoice::No, 1), (ConfirmChoice::Cancel, 2)] {
        m.cpu.set_reg(A0, STR);
        respond(&mut m, 50, DialogResponse::Confirm(choice));
        assert_eq!(m.cpu.reg(A0), code);
    }
    m.cpu.set_reg(A0, STR);
    respond(&mut m, 50, DialogResponse::Ack);
    assert_eq!(m.cpu.reg(A0), 2, "an unexpected answer counts as cancel");
}

#[test]
fn input_int_dialog() {
    let mut m = machine();
    put_str(&mut m, STR, "Age?");
    let cases: &[(Option<&str>, i32, i32)] = &[
        (Some("42"), 42, 0),
        (Some("-8"), -8, 0),
        (Some("+5"), 5, 0),
        (Some("abc"), 0, -1),
        (Some("4.5"), 0, -1),
        // Java's Integer.parseInt (MARS) takes no blanks and no hex.
        (Some(" -8 "), 0, -1),
        (Some("42 "), 0, -1),
        (Some("0x10"), 0, -1),
        (Some("2147483648"), 0, -1),
        (None, 0, -2),
        (Some(""), 0, -3),
        // MARS: only a zero-length answer is "empty"; blanks do not parse.
        (Some("   "), 0, -1),
    ];
    for &(text, value, status) in cases {
        set_args(&mut m, STR, 77, 0);
        assert_needs_input(&mut m, 51, IoRequest::InputInt { message: "Age?".into() });
        respond(&mut m, 51, DialogResponse::Input(text.map(String::from)));
        assert_eq!((m.cpu.reg(A0) as i32, m.cpu.reg(A1) as i32), (value, status), "{text:?}");
    }
}

#[test]
fn input_float_and_double_dialogs() {
    let mut m = machine();
    put_str(&mut m, STR, "x =");
    m.cpu.set_reg(A0, STR);
    assert_needs_input(&mut m, 52, IoRequest::InputFloat { message: "x =".into() });
    respond(&mut m, 52, DialogResponse::Input(Some("2.5".into())));
    assert_eq!((m.cpu.f32(0), m.cpu.reg(A1) as i32), (2.5, 0));
    m.cpu.set_reg(A0, STR);
    respond(&mut m, 52, DialogResponse::Input(Some("two".into())));
    assert_eq!((m.cpu.f32(0), m.cpu.reg(A1) as i32), (0.0, -1));
    m.cpu.set_reg(A0, STR);
    respond(&mut m, 52, DialogResponse::Input(None));
    assert_eq!(m.cpu.reg(A1) as i32, -2);

    m.cpu.set_reg(A0, STR);
    assert_needs_input(&mut m, 53, IoRequest::InputDouble { message: "x =".into() });
    respond(&mut m, 53, DialogResponse::Input(Some("0.1".into())));
    assert_eq!((m.cpu.f64(0), m.cpu.reg(A1) as i32), (0.1, 0));
    m.cpu.set_reg(A0, STR);
    respond(&mut m, 53, DialogResponse::Input(Some("".into())));
    assert_eq!((m.cpu.f64(0), m.cpu.reg(A1) as i32), (0.0, -3));
    m.cpu.set_reg(A0, STR);
    respond(&mut m, 53, DialogResponse::Input(Some("  ".into())));
    assert_eq!((m.cpu.f64(0), m.cpu.reg(A1) as i32), (0.0, -1), "blanks are not empty, they do not parse");
    m.cpu.set_reg(A0, STR);
    respond(&mut m, 52, DialogResponse::Input(Some(" \t".into())));
    assert_eq!((m.cpu.f32(0), m.cpu.reg(A1) as i32), (0.0, -1));
}

#[test]
fn input_string_dialog() {
    let mut m = machine();
    put_str(&mut m, STR, "Name?");
    // (answer, buffer size, bytes expected at BUF, status); 0xAA = untouched.
    let cases: &[(Option<&str>, i32, &[u8], i32)] = &[
        (Some("Ada"), 10, b"Ada\0\xAA", 0),
        (Some("Ada"), 4, b"Ada\0\xAA", 0),
        (Some("Grace Hopper"), 6, b"Grace\0\xAA", -4),
        (Some("Al"), 1, b"\0\xAA", -4),
        (Some("Al"), 0, b"\xAA", -4),
        (Some("Al"), -1, b"\xAA", -4),
        (Some("Al"), i32::MIN, b"\xAA", -4),
        (Some(""), 10, b"\xAA", -3),
        (None, 10, b"\xAA", -2),
        // One Latin-1 byte per character; '?' for characters above U+00FF.
        (Some("José"), 5, b"Jos\xe9\0\xAA", 0),
        (Some("José"), 4, b"Jos\0\xAA", -4),
        (Some("5€"), 8, b"5?\0\xAA", 0),
    ];
    for &(text, size, expected, status) in cases {
        m.mem.load_image(BUF, &[0xAA; 16]);
        set_args(&mut m, STR, BUF, size as u32);
        assert_needs_input(&mut m, 54, IoRequest::InputString { message: "Name?".into(), max_len: size.max(0) as u32 });
        respond(&mut m, 54, DialogResponse::Input(text.map(String::from)));
        assert_eq!(bytes_at(&m, BUF, expected.len()), expected, "{text:?} into {size}");
        assert_eq!(m.cpu.reg(A1) as i32, status, "{text:?} into {size}");
    }
    // A bad buffer is reported before showing the dialog.
    set_args(&mut m, STR, TEXT_BASE, 8);
    assert!(fail(&mut m, 54).message.starts_with("InputDialogString: cannot store into the text segment"));
}

#[test]
fn input_string_dialog_is_undoable() {
    let mut m = machine();
    put_str(&mut m, STR, "?");
    m.mem.load_image(BUF, b"before\0");
    set_args(&mut m, STR, BUF, 16);
    m.dialog_response = Some(DialogResponse::Input(Some("after".into())));
    m.cpu.set_reg(V0, 54);
    let before = Snapshot { dialog: None, ..snapshot(&m) };
    let rec = ok(&mut m, 54);
    undo(&mut m, rec);
    assert_eq!(snapshot(&m), before);
}

#[test]
fn message_dialogs() {
    let mut m = machine();
    put_str(&mut m, STR, "Result: ");
    put_str(&mut m, BUF, "done");
    let kinds = [
        (0, MessageKind::Error),
        (1, MessageKind::Information),
        (2, MessageKind::Warning),
        (3, MessageKind::Question),
        (9, MessageKind::Plain),
        (-1i32 as u32, MessageKind::Plain),
    ];
    for (code, kind) in kinds {
        set_args(&mut m, STR, code, 0);
        assert_needs_input(&mut m, 55, IoRequest::Message { message: "Result: ".into(), kind });
        respond(&mut m, 55, DialogResponse::Ack);
    }

    let value_request = |value: &str| IoRequest::MessageValue { message: "Result: ".into(), value: value.into() };
    set_args(&mut m, STR, -5i32 as u32, 0);
    assert_needs_input(&mut m, 56, value_request("-5"));
    m.cpu.set_f32(12, 1.5);
    assert_needs_input(&mut m, 57, value_request("1.5"));
    m.cpu.set_f64(12, 0.1 + 0.2);
    assert_needs_input(&mut m, 58, value_request("0.30000000000000004"));
    set_args(&mut m, STR, BUF, 0);
    assert_needs_input(&mut m, 59, value_request("done"));
    for number in 56..=59 {
        m.cpu.set_reg(V0, number);
        let before = Snapshot { dialog: None, ..snapshot(&m) };
        let rec = respond(&mut m, number, DialogResponse::Ack);
        assert_eq!(snapshot(&m), before, "message dialogs change no registers");
        assert!(rec.console_len.is_none());
    }
    // Any answer acknowledges a message dialog.
    respond(&mut m, 59, DialogResponse::Input(None));
}

#[test]
fn dialog_bad_addresses() {
    let mut m = machine();
    for number in 50..=59 {
        set_args(&mut m, 0, BUF, 8);
        m.cpu.set_reg(V0, number);
        let before = snapshot(&m);
        let e = fail(&mut m, number);
        assert!(e.message.contains("address 0x00000000 is out of range"), "{number}: {}", e.message);
        assert!(e.message.starts_with(service_name(number).unwrap()), "{}", e.message);
        assert_eq!(snapshot(&m), before);
    }
    put_str(&mut m, STR, "msg");
    set_args(&mut m, STR, 0x10, 0);
    let e = fail(&mut m, 59);
    assert!(e.message.starts_with("MessageDialogString: address 0x00000010 is out of range"), "{}", e.message);
    assert!(e.message.contains("$a1"));
}

// ------------------------------------------------------------------ undo

#[test]
fn a_sequence_of_services_undoes_exactly() {
    let mut m = machine();
    put_str(&mut m, STR, "Enter: ");
    m.input.push("12\nhello\nx");
    let initial = snapshot(&m);
    let mut records = Vec::new();
    let mut step = |m: &mut Machine, number: u32, a0: u32, a1: u32| {
        set_args(m, a0, a1, 0);
        records.push(ok(m, number));
    };
    step(&mut m, 4, STR, 0); // print prompt
    step(&mut m, 5, 0, 0); // read 12
    step(&mut m, 1, 99, 0); // print 99
    step(&mut m, 8, BUF, 16); // read "hello"
    step(&mut m, 9, 10, 0); // sbrk
    step(&mut m, 41, 0, 0); // random
    step(&mut m, 12, 0, 0); // read 'x'
    step(&mut m, 34, 255, 0); // print hex
    assert_eq!(m.console.text(), "Enter: 12\n99hello\nx0x000000ff");
    assert!(m.input.is_empty());
    // Undoing restores the registers as they were just before the first syscall.
    let first_cpu = records[0].cpu;
    while let Some(rec) = records.pop() {
        undo(&mut m, rec);
    }
    assert_eq!(snapshot(&m), Snapshot { cpu: first_cpu, ..initial });
}

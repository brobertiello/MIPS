//! System calls: console output formats, console input (with and without
//! echo), blocking for input, sbrk, exit codes, sleep, time, random numbers,
//! file access and invalid services.

mod common;

use common::{End, Setup, check, check_with, expect_runtime_error, load_program, run_program, run_to_end};
use mips_core::{Halt, IoRequest, RunOutcome, Status, StepOutcome};

#[test]
fn integer_and_string_output() {
    let m = run_program(
        &Setup::default(),
        r#"
        .data
s:      .asciiz "str"
        .text
        li $v0, 1
        li $a0, -42
        syscall                     # print_int
        li $v0, 11
        li $a0, ' '
        syscall                     # print_char
        li $v0, 36
        li $a0, -1
        syscall                     # print_unsigned
        li $v0, 11
        li $a0, ' '
        syscall
        li $v0, 34
        li $a0, 255
        syscall                     # print_hex
        li $v0, 11
        li $a0, ' '
        syscall
        li $v0, 35
        li $a0, 5
        syscall                     # print_binary
        li $v0, 4
        la $a0, s
        syscall                     # print_string
        li $v0, 15
        li $a0, 1
        la $a1, s
        li $a2, 2
        syscall                     # write 2 bytes to stdout
        move $s0, $v0
        li $v0, 15
        li $a0, 2
        la $a1, s
        li $a2, 1
        syscall                     # write to stderr: also the console
        li $v0, 11
        li $a0, 0x141               # only the low byte is printed: 'A'
        syscall
        "#,
    );
    assert_eq!(m.console.text(), "-42 4294967295 0x000000ff 00000000000000000000000000000101strstsA");
    assert_eq!(common::reg(&m, "$s0"), 2, "write returns the number of bytes written");
}

#[test]
fn float_output_follows_java_formatting() {
    let m = run_program(
        &Setup::default(),
        r#"
        .data
floats: .float  1.0, 0.1, 123.456, 1.0e7, 1.234e-5, -3.4028235e38, nan, inf, 0.0, 0.001, 9999999.0, 100.0
nfloat: .word   12
doubles: .double 0.30000000000000004, 1.0e-4, 12345678.9, 2.0, -0.5, 1.0e21, 0.001
ndouble:.word   7
        .text
        la    $s0, floats
        lw    $s1, nfloat
f_loop: lwc1  $f12, 0($s0)
        li    $v0, 2                # print_float
        syscall
        li    $v0, 11
        li    $a0, '\n'
        syscall
        addi  $s0, $s0, 4
        addi  $s1, $s1, -1
        bnez  $s1, f_loop

        li.s  $f0, inf              # -infinity and -0.0 via neg.s
        neg.s $f12, $f0
        li    $v0, 2
        syscall
        li    $v0, 11
        li    $a0, '\n'
        syscall
        li.s  $f0, 0.0
        neg.s $f12, $f0
        li    $v0, 2
        syscall
        li    $v0, 11
        li    $a0, '\n'
        syscall

        la    $s0, doubles
        lw    $s1, ndouble
d_loop: ldc1  $f12, 0($s0)
        li    $v0, 3                # print_double
        syscall
        li    $v0, 11
        li    $a0, '\n'
        syscall
        addi  $s0, $s0, 8
        addi  $s1, $s1, -1
        bnez  $s1, d_loop
        "#,
    );
    let expected = [
        "1.0",
        "0.1",
        "123.456",
        "1.0E7",
        "1.234E-5",
        "-3.4028235E38",
        "NaN",
        "Infinity",
        "0.0",
        "0.001",
        "9999999.0",
        "100.0",
        "-Infinity",
        "-0.0",
        "0.30000000000000004",
        "1.0E-4",
        "1.23456789E7",
        "2.0",
        "-0.5",
        "1.0E21",
        "0.001",
    ];
    let actual: Vec<&str> = m.console.text().lines().collect();
    assert_eq!(actual, expected);
}

#[test]
fn reading_integers_echoes_the_input() {
    let src = r#"
        li $v0, 5
        syscall
        move $s0, $v0
        li $v0, 5
        syscall
        move $s1, $v0
        li $v0, 5
        syscall
        move $s2, $v0
        li $v0, 5
        syscall
        move $s3, $v0
        "#;
    let input = "  42  \n-17\n0x1F\n+5\n";
    let m = check_with(&Setup::default().with_input(input), src, &[("$s0", 42), ("$s1", -17), ("$s2", 31), ("$s3", 5)]);
    assert_eq!(m.console.text(), input, "every consumed line is echoed");

    let mut quiet = Setup::default().with_input(input);
    quiet.config.echo_input = false;
    let m = check_with(&quiet, src, &[("$s0", 42), ("$s3", 5)]);
    assert_eq!(m.console.text(), "", "no echo when echo_input is off");
}

#[test]
fn reading_strings_respects_the_buffer_size() {
    let m = check_with(
        &Setup::default().with_input("hello world\nab\nxyz\n"),
        r#"
        .data
buf1:   .ascii  "QQQQQQQQQQQQ"
buf2:   .ascii  "QQQQQQQQ"
buf3:   .ascii  "QQQQ"
        .text
        li $v0, 8
        la $a0, buf1
        li $a1, 8                   # at most 7 characters + NUL
        syscall
        li $v0, 8
        la $a0, buf2
        li $a1, 8                   # "ab\n" fits, newline included
        syscall
        li $v0, 8
        la $a0, buf3
        li $a1, 1                   # room for the NUL only
        syscall
        "#,
        &[
            ("byte:buf1", b'h' as i64),
            ("byte:buf1+6", b'w' as i64),
            ("byte:buf1+7", 0),
            ("byte:buf1+8", b'Q' as i64),
            ("byte:buf2", b'a' as i64),
            ("byte:buf2+2", b'\n' as i64),
            ("byte:buf2+3", 0),
            ("byte:buf3", 0),
            ("byte:buf3+1", b'Q' as i64),
        ],
    );
    assert!(m.input.is_empty(), "each read consumes a whole line");
}

#[test]
fn reading_characters_and_floats() {
    check_with(
        &Setup::default().with_input("Z\n3.5\n-0.25\n"),
        r#"
        li $v0, 12                  # read_char
        syscall
        move $s0, $v0
        li $v0, 12                  # the newline is the next character
        syscall
        move $s1, $v0
        li $v0, 6                   # read_float -> $f0
        syscall
        mfc1 $s2, $f0
        li $v0, 7                   # read_double -> $f0/$f1
        syscall
        mfc1 $s3, $f0
        mfc1 $s4, $f1
        "#,
        &[("$s0", b'Z' as i64), ("$s1", 10), ("$s2", 0x4060_0000), ("$s3", 0), ("$s4", 0xbfd0_0000)],
    );
}

#[test]
fn a_read_without_input_blocks_without_changing_anything() {
    let mut m = load_program(&Setup::default(), "li $v0, 5\nsyscall\nmove $s0, $v0\n");
    assert_eq!(m.run(100), RunOutcome::NeedsInput);
    assert_eq!(m.status, Status::WaitingForInput(IoRequest::ReadInt));
    assert_eq!(m.pending_request(), Some(&IoRequest::ReadInt));
    assert_eq!(m.cpu.pc, 0x0040_0004, "still at the syscall");
    assert_eq!(common::reg(&m, "$v0"), 5, "registers untouched");
    assert_eq!(m.stats.instructions, 1, "the blocked syscall did not count");
    assert_eq!(m.step(), StepOutcome::NotRunnable, "still waiting");

    m.push_input("12");
    assert_eq!(m.run(100), RunOutcome::NeedsInput, "a partial line does not satisfy read_int");
    assert_eq!(m.stats.instructions, 1);
    m.push_input("3\n");
    assert!(m.is_runnable());
    assert_eq!(run_to_end(&mut m, 100), End::Halted(Halt::DroppedOff { pc: 0x0040_000c }));
    assert_eq!(common::reg(&m, "$s0"), 123);
}

#[test]
fn invalid_integer_input_is_a_runtime_error() {
    let (_, err) = expect_runtime_error(&Setup::default().with_input("12abc\n"), "li $v0, 5\nsyscall\n");
    assert!(err.message.contains("invalid integer input"), "{err}");
}

#[test]
fn sbrk_returns_word_aligned_blocks() {
    check(
        r#"
        li $a0, 5
        li $v0, 9
        syscall
        move $s0, $v0
        li $a0, 4
        li $v0, 9
        syscall
        move $s1, $v0
        li $a0, 0
        li $v0, 9
        syscall
        move $s2, $v0
        li $t0, 77
        sw $t0, 0($s1)              # heap memory is usable
        lw $s3, 0($s1)
        "#,
        &[("$s0", 0x1004_0000), ("$s1", 0x1004_0008), ("$s2", 0x1004_000c), ("$s3", 77)],
    );
}

#[test]
fn sbrk_rejects_negative_sizes() {
    expect_runtime_error(&Setup::default(), "li $a0, -4\nli $v0, 9\nsyscall\n");
}

#[test]
fn exit_codes() {
    let mut m = load_program(&Setup::default(), "li $v0, 10\nsyscall\nli $t0, 1\n");
    assert_eq!(run_to_end(&mut m, 100), End::Halted(Halt::Exited { code: 0 }));
    assert_eq!(common::reg(&m, "$t0"), 0, "nothing runs after exit");

    let mut m = load_program(&Setup::default(), "li $a0, 42\nli $v0, 17\nsyscall\n");
    assert_eq!(run_to_end(&mut m, 100), End::Halted(Halt::Exited { code: 42 }));

    let mut m = load_program(&Setup::default(), "li $a0, -3\nli $v0, 17\nsyscall\n");
    assert_eq!(run_to_end(&mut m, 100), End::Halted(Halt::Exited { code: -3 }));
}

#[test]
fn sleep_asks_the_runner_to_pause() {
    let mut m = load_program(&Setup::default(), "li $a0, 250\nli $v0, 32\nsyscall\nli $t0, 1\n");
    assert_eq!(m.run(100), RunOutcome::Sleep(250));
    assert!(m.is_runnable(), "the program continues after the pause");
    assert_eq!(run_to_end(&mut m, 100), End::Halted(Halt::DroppedOff { pc: 0x0040_0010 }));

    let mut m = load_program(&Setup::default(), "li $a1, 40\nli $v0, 33\nsyscall\nli $v0, 31\nsyscall\n");
    assert_eq!(m.run(100), RunOutcome::Sleep(40), "midi out sync waits for the note duration");
    assert_eq!(run_to_end(&mut m, 100), End::Halted(Halt::DroppedOff { pc: 0x0040_0014 }), "31 does not wait");
}

#[test]
fn time_is_milliseconds_since_the_epoch() {
    let m = run_program(&Setup::default(), "li $v0, 30\nsyscall\n");
    let ms = ((common::reg(&m, "$a1") as u64) << 32) | common::reg(&m, "$a0") as u64;
    assert!(ms > 1_600_000_000_000, "{ms} ms is before September 2020");
}

#[test]
fn random_numbers_are_repeatable_with_a_seed() {
    let src = r#"
        li $v0, 40
        li $a0, 1
        li $a1, 99                  # seed generator 1
        syscall
        li $v0, 42
        li $a0, 1
        li $a1, 10
        syscall
        move $s0, $a0
        li $v0, 42
        li $a0, 1
        li $a1, 10
        syscall
        move $s1, $a0
        li $v0, 41
        li $a0, 1
        syscall
        move $s2, $a0
        li $v0, 43
        li $a0, 1
        syscall
        mfc1 $s3, $f0
        li $v0, 44
        li $a0, 1
        syscall
        "#;
    let a = run_program(&Setup::default(), src);
    let b = run_program(&Setup::default(), src);
    for r in ["$s0", "$s1", "$s2", "$s3"] {
        assert_eq!(common::reg(&a, r), common::reg(&b, r), "{r} differs between identical runs");
    }
    assert!(common::reg(&a, "$s0") < 10 && common::reg(&a, "$s1") < 10);
    let f = f32::from_bits(common::reg(&a, "$s3"));
    assert!((0.0..1.0).contains(&f), "random float {f}");
    let d = a.cpu.f64(0);
    assert!((0.0..1.0).contains(&d), "random double {d}");
}

#[test]
fn random_generators_are_seeded_from_the_config() {
    let src = "li $v0, 41\nli $a0, 0\nsyscall\nmove $s0, $a0\nli $v0, 41\nli $a0, 5\nsyscall\nmove $s1, $a0\n";
    let mut setup = Setup::default();
    setup.config.random_seed = Some(2024);
    let a = run_program(&setup, src);
    let b = run_program(&setup, src);
    assert_eq!(common::reg(&a, "$s0"), common::reg(&b, "$s0"));
    assert_eq!(common::reg(&a, "$s1"), common::reg(&b, "$s1"));
}

#[test]
fn random_range_needs_a_positive_bound() {
    expect_runtime_error(&Setup::default(), "li $v0, 42\nli $a0, 0\nli $a1, 0\nsyscall\n");
}

#[test]
fn file_syscalls_can_be_disabled() {
    let mut setup = Setup::default();
    setup.config.file_io = false;
    check_with(
        &setup,
        r#"
        .data
name:   .asciiz "should_not_exist.txt"
        .text
        li $v0, 13
        la $a0, name
        li $a1, 1
        li $a2, 0
        syscall
        move $s0, $v0
        "#,
        &[("$s0", -1)],
    );
}

#[test]
fn file_syscalls_write_and_read_relative_to_the_working_dir() {
    let dir = std::env::temp_dir().join(format!("mips-core-syscall-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut setup = Setup::default();
    setup.config.working_dir = Some(dir.clone());
    check_with(
        &setup,
        r#"
        .data
name:   .asciiz "data.bin"
text:   .ascii  "MIPS"
buf:    .space  8
        .text
        li $v0, 13                  # open for writing
        la $a0, name
        li $a1, 1
        li $a2, 0
        syscall
        move $s0, $v0
        li $v0, 15                  # write 4 bytes
        move $a0, $s0
        la $a1, text
        li $a2, 4
        syscall
        move $s1, $v0
        li $v0, 16                  # close
        move $a0, $s0
        syscall
        li $v0, 13                  # open for reading
        la $a0, name
        li $a1, 0
        li $a2, 0
        syscall
        move $s2, $v0
        li $v0, 14                  # read up to 8 bytes: only 4 exist
        move $a0, $s2
        la $a1, buf
        li $a2, 8
        syscall
        move $s3, $v0
        li $v0, 14                  # at the end of the file: 0
        move $a0, $s2
        la $a1, buf
        li $a2, 8
        syscall
        move $s4, $v0
        li $v0, 16
        move $a0, $s2
        syscall
        li $v0, 14                  # reading a closed descriptor fails
        move $a0, $s2
        la $a1, buf
        li $a2, 8
        syscall
        move $s5, $v0
        sltiu $s6, $s0, 3           # descriptors are >= 3: expect 0
        "#,
        &[("$s1", 4), ("$s3", 4), ("$s4", 0), ("$s5", -1), ("$s6", 0), ("word:buf", 0x5350_494d)],
    );
    assert_eq!(std::fs::read(dir.join("data.bin")).unwrap(), b"MIPS");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unknown_services_stop_the_program() {
    let (_, err) = expect_runtime_error(&Setup::default(), "li $v0, 99\nsyscall\n");
    assert!(err.message.contains("invalid or unimplemented syscall service 99"), "{err}");
    assert_eq!(err.pc, 0x0040_0004);
}

#[test]
fn syscall_errors_are_never_sent_to_the_exception_handler() {
    let src = r#"
        li $v0, 99
        syscall
        .ktext 0x80000180
        li $s0, 1
        eret
        "#;
    let (m, err) = expect_runtime_error(&Setup::default(), src);
    assert!(err.message.contains("99"), "{err}");
    assert_eq!(common::reg(&m, "$s0"), 0, "the handler did not run");
}

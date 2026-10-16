//! End-to-end tests of the `mips-cli` binary: arguments, exit codes, console
//! I/O, dialogs, traces, reports and the `asm` formats.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct Output {
    code: i32,
    stdout: String,
    stderr: String,
}

impl std::fmt::Debug for Output {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "exit code {}\n--- stdout ---\n{}\n--- stderr ---\n{}", self.code, self.stdout, self.stderr)
    }
}

/// Run the binary with `args` and `stdin` as its standard input.
fn cli_with_stdin(args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_mips-cli"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start mips-cli");
    // The program may exit without reading everything; ignore a broken pipe.
    let _ = child.stdin.take().expect("stdin").write_all(stdin.as_bytes());
    let out = child.wait_with_output().expect("wait for mips-cli");
    Output {
        code: out.status.code().expect("exit code"),
        stdout: String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        stderr: String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    }
}

fn cli(args: &[&str]) -> Output {
    cli_with_stdin(args, "")
}

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

fn example(name: &str) -> String {
    examples().join(format!("{name}.asm")).to_string_lossy().into_owned()
}

fn expected_output(name: &str) -> String {
    std::fs::read_to_string(examples().join(format!("expected/{name}.out"))).unwrap().replace("\r\n", "\n")
}

/// Write `source` to a fresh temporary .asm file and return its path.
fn temp_program(name: &str, source: &str) -> String {
    let dir = std::env::temp_dir().join(format!("mips-cli-tests-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.asm"));
    std::fs::write(&path, source).unwrap();
    path.to_string_lossy().into_owned()
}

// ---------------------------------------------------------------- arguments

#[test]
fn help_and_version() {
    let out = cli(&["--help"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert!(out.stdout.contains("USAGE:") && out.stdout.contains("EXIT STATUS:"), "{out:?}");
    let out = cli(&["help", "asm"]);
    assert!(out.stdout.contains("--format"), "{out:?}");
    let out = cli(&["--version"]);
    assert_eq!(out.code, 0);
    assert!(out.stdout.starts_with("mips-cli "), "{out:?}");
}

#[test]
fn bad_command_lines_exit_with_64() {
    let out = cli(&[]);
    assert_eq!(out.code, 64, "{out:?}");
    assert!(out.stderr.contains("no command given") && out.stderr.contains("--help"), "{out:?}");
    let out = cli(&["run", "x.asm", "--tarce"]);
    assert_eq!(out.code, 64, "{out:?}");
    assert!(out.stderr.contains("did you mean `--trace`?"), "{out:?}");
}

#[test]
fn a_missing_file_exits_with_66() {
    let out = cli(&["run", "definitely_not_here.asm"]);
    assert_eq!(out.code, 66, "{out:?}");
    assert!(out.stderr.contains("cannot read `definitely_not_here.asm`"), "{out:?}");
    assert_eq!(cli(&["asm", "definitely_not_here.asm"]).code, 66);
}

// ---------------------------------------------------------------- running

#[test]
fn runs_hello_world() {
    let out = cli(&["run", &example("hello")]);
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "Hello, World!\n");
    assert!(out.stderr.contains("-- program finished (exit code 0) --"), "{out:?}");

    let quiet = cli(&[&example("hello"), "--quiet"]);
    assert_eq!(quiet.stdout, "Hello, World!\n");
    assert_eq!(quiet.stderr, "", "--quiet prints nothing else");
}

#[test]
fn assembly_errors_exit_with_2_and_show_the_line() {
    let path = temp_program("bad", "main:\n        lii   $t0, 5\n        add   $t0, $t1\n");
    let out = cli(&["run", &path]);
    assert_eq!(out.code, 2, "{out:?}");
    assert!(out.stderr.contains("bad.asm:2"), "{out:?}");
    assert!(out.stderr.contains("bad.asm:3"), "every error is reported: {out:?}");
    assert!(out.stderr.contains("lii   $t0, 5"), "the source line is shown: {out:?}");
    assert_eq!(out.stdout, "");
    assert_eq!(cli(&["asm", &path]).code, 2);
}

#[test]
fn runtime_errors_exit_with_3() {
    let path = temp_program("overflow", "main:   li $t0, 0x7fffffff\n        add $t1, $t0, $t0\n");
    let out = cli(&["run", &path]);
    assert_eq!(out.code, 3, "{out:?}");
    assert!(out.stderr.contains("0x00400008"), "{out:?}");
    assert!(out.stderr.contains("at line 2: add $t1, $t0, $t0"), "{out:?}");
}

#[test]
fn the_step_limit_exits_with_4() {
    let path = temp_program("forever", "main:   j main\n");
    let out = cli(&["run", &path, "--max-steps", "1000"]);
    assert_eq!(out.code, 4, "{out:?}");
    assert!(out.stderr.contains("stopped after 1000 instructions"), "{out:?}");
}

#[test]
fn the_program_exit_code_is_passed_on() {
    let path = temp_program("exit7", "main:   li $a0, 7\n        li $v0, 17\n        syscall\n");
    assert_eq!(cli(&["run", &path]).code, 7);
    let path = temp_program("dropoff", "main:   li $t0, 1\n");
    let out = cli(&["run", &path]);
    assert_eq!(out.code, 0, "{out:?}");
    assert!(out.stderr.contains("ran past the last instruction"), "{out:?}");
}

#[test]
fn console_input_from_the_command_line() {
    let out = cli(&["run", &example("read_input"), "--input", "Ada Lovelace\\n36"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, expected_output("read_input"), "input is echoed into the transcript");

    let input_file = examples().join("expected/read_input.in").to_string_lossy().into_owned();
    let out = cli(&["run", &example("read_input"), "--input-file", &input_file]);
    assert_eq!(out.stdout, expected_output("read_input"), "{out:?}");
}

#[test]
fn console_input_from_a_pipe() {
    let out = cli_with_stdin(&["run", &example("read_input")], "Ada Lovelace\r\n36\r\n");
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, expected_output("read_input"));

    // A final line without a newline is still a line.
    let out = cli_with_stdin(&["run", &example("read_input")], "Ada Lovelace\n36");
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, expected_output("read_input"));
}

#[test]
fn reading_past_the_end_of_the_input_is_a_runtime_error() {
    let out = cli(&["run", &example("read_input"), "--input", "Ada"]);
    assert_eq!(out.code, 3, "{out:?}");
    assert!(out.stdout.starts_with("What is your name? Ada\nHow old are you? "), "{out:?}");
    assert!(out.stderr.contains("read_int: end of input reached"), "{out:?}");
    assert!(out.stderr.contains("at line 65: syscall"), "the error points at the read: {out:?}");
    let out = cli_with_stdin(&["run", &example("read_input")], "");
    assert_eq!(out.code, 3, "{out:?}");
    assert!(out.stderr.contains("end of input reached"), "{out:?}");
}

/// Reads standard input with syscall 14 until it returns 0, then prints the
/// byte count; then reads a string twice and prints each one in brackets.
const READ_UNTIL_EOF: &str = "\
        .data
buf:    .space 64
str:    .space 16
        .text
main:   li   $s0, 0
loop:   li   $v0, 14
        li   $a0, 0
        la   $a1, buf
        li   $a2, 64
        syscall
        beqz $v0, done
        addu $s0, $s0, $v0
        j    loop
done:   li   $v0, 1
        move $a0, $s0
        syscall
        jal  bracket
        jal  bracket
        li   $v0, 10
        syscall
bracket: li  $v0, 11
        li   $a0, '['
        syscall
        li   $v0, 8
        la   $a0, str
        li   $a1, 16
        syscall
        li   $v0, 4
        syscall
        li   $v0, 11
        li   $a0, ']'
        syscall
        jr   $ra
";

#[test]
fn reads_see_the_end_of_the_input_instead_of_failing() {
    let path = temp_program("read_until_eof", READ_UNTIL_EOF);
    // Piped input: `read` returns 0 at the end; read_string then stores "".
    let out = cli_with_stdin(&["run", &path, "-q"], "ab\ncd");
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "ab\ncd\n6[][]", "{out:?}");

    // Scripted input behaves the same.
    let out = cli(&["run", &path, "-q", "--input", "abc\\n"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "abc\n4[][]", "{out:?}");
    let out = cli(&["run", &path, "-q", "--input", ""]);
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "0[][]", "{out:?}");
}

#[test]
fn golden_examples_match_through_the_cli() {
    for name in ["arithmetic", "loops", "factorial", "floating_point", "macros", "bit_ops"] {
        let out = cli(&["run", &example(name), "--quiet"]);
        assert_eq!(out.code, 0, "{name}: {out:?}");
        assert_eq!(out.stdout, expected_output(name), "{name}");
    }
}

#[test]
fn delay_slots_flag() {
    let out = cli(&["run", &example("delay_slots"), "--delay-slots", "-q"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, expected_output("delay_slots"));
    let out = cli(&["run", &example("delay_slots"), "-q"]);
    assert_eq!(out.code, 1, "without the flag the example refuses to run: {out:?}");
}

#[test]
fn handled_exceptions_are_noted_on_stderr() {
    let out = cli(&["run", &example("exception_handler")]);
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, expected_output("exception_handler"));
    assert!(out.stderr.contains("[exception] Ov at 0x0040001c"), "{out:?}");
    assert_eq!(out.stderr.matches("[exception]").count(), 5, "{out:?}");
}

#[test]
fn dialogs_are_answered_from_the_input() {
    let out = cli(&["run", &example("dialogs"), "--input", "Ada\\n36\\ny\\n100\\n2\\n"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "Dialog demo finished. Name: Ada, age: 36\n");
    for expected in [
        "[dialog] What is your name? Ada",
        "[message] Next year you will be 37",
        "[information] Great! Keep stepping through programs.",
        "[message] In Fahrenheit that is 212.0",
        "[message] In feet that is 6.56168",
        "[message] Goodbye, Ada",
    ] {
        assert!(out.stderr.contains(expected), "missing {expected:?}: {out:?}");
    }

    let out = cli(&["run", &example("dialogs"), "--input", "!cancel\\nabc\\nc\\n!cancel\\n!cancel\\n"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "Dialog demo finished. Name: stranger, age: 20\n");
    assert!(out.stderr.contains("[warning] That was not a whole number"), "{out:?}");
}

#[test]
fn random_numbers_repeat_with_a_seed() {
    let a = cli(&["run", &example("random"), "--seed", "5", "-q"]);
    let b = cli(&["run", &example("random"), "--seed", "5", "-q"]);
    assert_eq!(a.code, 0, "{a:?}");
    assert_eq!(a.stdout, b.stdout);
}

#[test]
fn trace_regs_and_stats() {
    let out = cli(&["run", &example("hello"), "--trace", "--regs", "--stats"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "Hello, World!\n", "reports never mix into standard output");
    assert!(out.stderr.contains("[trace] 0x00400000  24020004  addiu $v0, $zero, 4"), "{out:?}");
    assert!(out.stderr.contains("# line"), "{out:?}");
    assert_eq!(out.stderr.matches("[trace]").count(), 6, "one line per instruction: {out:?}");
    assert!(out.stderr.contains("$v0 = 0x0000000a"), "{out:?}");
    assert!(out.stderr.contains("instructions executed"), "{out:?}");
}

#[test]
fn no_pseudo_rejects_pseudo_instructions() {
    let out = cli(&["run", &example("hello"), "--no-pseudo"]);
    assert_eq!(out.code, 2, "{out:?}");
    assert!(out.stderr.contains("not allowed"), "{out:?}");
}

// ---------------------------------------------------------------- asm

#[test]
fn asm_prints_machine_code() {
    let hex = cli(&["asm", &example("hello")]);
    assert_eq!(hex.code, 0, "{hex:?}");
    let lines: Vec<&str> = hex.stdout.lines().collect();
    assert_eq!(lines.len(), 6, "{hex:?}");
    assert_eq!(lines[0], "24020004", "li $v0, 4 = addiu $v0, $zero, 4");
    assert_eq!(*lines.last().unwrap(), "0000000c", "syscall");

    let bin = cli(&["asm", &example("hello"), "--format", "bin"]);
    assert_eq!(bin.stdout.lines().next(), Some("00100100000000100000000000000100"));

    let listing = cli(&["asm", &example("hello"), "--format=listing"]);
    assert!(listing.stdout.contains("main:"), "{listing:?}");
    assert!(listing.stdout.contains("0x00400000  0x24020004  addiu $v0, $zero, 4"), "{listing:?}");
    assert!(listing.stdout.contains("Hello, World!"), "the data dump shows the string: {listing:?}");

    let kernel = cli(&["asm", &example("exception_handler")]);
    assert!(kernel.stderr.contains("not included"), "{kernel:?}");
}

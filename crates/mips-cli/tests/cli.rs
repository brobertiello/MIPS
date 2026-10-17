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
    cli_with_stdin_bytes(args, stdin.as_bytes())
}

/// Run the binary with `args` and the raw bytes `stdin` as its standard input.
fn cli_with_stdin_bytes(args: &[&str], stdin: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_mips-cli"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start mips-cli");
    // The program may exit without reading everything; ignore a broken pipe.
    let _ = child.stdin.take().expect("stdin").write_all(stdin);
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

/// A fresh, empty temporary folder for one test.
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mips-cli-tests-{}", std::process::id())).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Run the binary with standard output and standard error going to the same
/// file, as `2>&1` does: the result shows the order in which everything was
/// written. Returns the exit code and the text.
fn cli_combined(args: &[&str]) -> (i32, String) {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = temp_dir(&format!("combined-{}", N.fetch_add(1, Ordering::Relaxed)));
    let path = dir.join("out.txt");
    let file = std::fs::File::create(&path).unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_mips-cli"))
        .args(args)
        .stdin(Stdio::null())
        .stdout(file.try_clone().unwrap())
        .stderr(file)
        .status()
        .expect("run mips-cli");
    let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).replace("\r\n", "\n");
    (status.code().expect("exit code"), text)
}

/// Run the binary in the folder `dir` (for file syscalls with relative names).
fn cli_in(dir: &Path, args: &[&str]) -> Output {
    let out = Command::new(env!("CARGO_BIN_EXE_mips-cli"))
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .expect("run mips-cli");
    Output {
        code: out.status.code().expect("exit code"),
        stdout: String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        stderr: String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    }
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

/// Write several `(file name, source)` files into a fresh temporary folder
/// `name` and return the path of the first one.
fn temp_files(name: &str, files: &[(&str, &str)]) -> String {
    let dir = std::env::temp_dir().join(format!("mips-cli-tests-{}", std::process::id())).join(name);
    std::fs::create_dir_all(&dir).unwrap();
    for (file, source) in files {
        std::fs::write(dir.join(file), source).unwrap();
    }
    dir.join(files[0].0).to_string_lossy().into_owned()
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
fn errors_in_included_files_name_that_file() {
    let main = temp_files(
        "includes",
        &[
            ("main.asm", ".include \"inc.asm\"\nmain:   li $v0, 10\n        syscall\n"),
            ("inc.asm", "# helpers\n        lii $t0, 1\n"),
            ("twice.asm", ".include \"dup.asm\"\n.include \"dup.asm\"\n"),
            ("dup.asm", "lbl:    nop\n"),
        ],
    );
    let out = cli(&["asm", &main]);
    assert_eq!(out.code, 2, "{out:?}");
    assert!(out.stderr.contains("inc.asm:2:9: error: unknown instruction 'lii'"), "{out:?}");
    assert!(out.stderr.contains(" 2 |         lii $t0, 1\n   |         ^"), "the included line is quoted: {out:?}");
    assert!(!out.stderr.contains("included file #"), "{out:?}");
    assert!(out.stderr.contains("assembly of `main.asm` failed with 1 error"), "{out:?}");

    let twice = main.replace("main.asm", "twice.asm");
    let out = cli(&["asm", &twice]);
    assert_eq!(out.code, 2, "{out:?}");
    assert!(out.stderr.starts_with("dup.asm:1:1: error: label 'lbl' is already defined"), "{out:?}");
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

/// Reads an integer n, then a string into a buffer of size n, and prints it.
const READ_N_THEN_STRING: &str = "\
        .data
buf:    .space 64
        .text
main:   li   $v0, 5
        syscall
        move $a1, $v0
        li   $v0, 8
        la   $a0, buf
        syscall
        li   $v0, 4
        syscall
        li   $v0, 10
        syscall
";

#[test]
fn a_byte_order_mark_on_piped_input_is_ignored() {
    // Windows PowerShell puts a UTF-8 BOM in front of text piped to a program.
    let path = temp_program("read_n_then_string", READ_N_THEN_STRING);
    let out = cli_with_stdin(&["run", &path, "-q"], "\u{feff}8\nAda\n");
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "8\nAda\nAda\n", "{out:?}");
    // Only at the very start: later lines are passed on as they are. U+FEFF
    // has no Latin-1 byte, so the program stores '?' for it (the echo shows
    // what was typed).
    let out = cli_with_stdin(&["run", &path, "-q"], "8\n\u{feff}Ada\n");
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "8\n\u{feff}Ada\n?Ada\n", "{out:?}");
}

#[test]
fn piped_input_that_is_not_utf8_is_read_as_latin1() {
    let path = temp_program("read_n_then_string", READ_N_THEN_STRING);
    // "café" in Latin-1, as a legacy code page sends it: the program gets
    // exactly those bytes, and prints them as the same characters.
    let out = cli_with_stdin_bytes(&["run", &path, "-q"], b"16\ncaf\xe9\n");
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "16\ncafé\ncafé\n", "{out:?}");
    assert_eq!(
        out.stderr,
        "note: standard input is not valid UTF-8; lines that are not were read as Latin-1 (one character per byte)\n",
        "{out:?}"
    );
    // The note is given once, however many lines are affected.
    let cat = temp_program("cat", CAT);
    let out = cli_with_stdin_bytes(&["run", &cat, "-q", "--no-echo"], b"caf\xe9\nna\xefve\n");
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "café\nnaïve\n", "{out:?}");
    assert_eq!(out.stderr.matches("not valid UTF-8").count(), 1, "{out:?}");
}

#[test]
fn utf8_input_is_stored_one_latin1_byte_per_character() {
    // The getc loop: read(0, buf, 1), then write(1, buf, 1). Every character
    // arrives, as one byte; '€' has no Latin-1 byte and becomes '?'.
    let getc = temp_program(
        "getc",
        "        .data\nc:      .space 4\n        .text\nmain:   li $v0, 14\n        li $a0, 0\n        la $a1, c\n\
         \x20       li $a2, 1\n        syscall\n        blez $v0, done\n        li $v0, 15\n        li $a0, 1\n\
         \x20       la $a1, c\n        li $a2, 1\n        syscall\n        j main\ndone:   li $v0, 10\n        syscall\n",
    );
    let out = cli_with_stdin_bytes(&["run", &getc, "-q", "--no-echo"], "café €\n".as_bytes());
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "café ?\n", "{out:?}");
    assert_eq!(out.stderr, "", "{out:?}");
}

#[test]
fn piped_utf16_input_is_converted() {
    // `cmd /c "mips-cli run p.asm < in.txt"` with in.txt made by PowerShell 5.1's `>`.
    let path = temp_program("read_n_then_string", READ_N_THEN_STRING);
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend("8\r\nAda\r\n".encode_utf16().flat_map(u16::to_le_bytes));
    let out = cli_with_stdin_bytes(&["run", &path, "-q"], &bytes);
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "8\nAda\nAda\n", "{out:?}");
    assert!(out.stderr.contains("standard input is saved as UTF-16 (little-endian)"), "{out:?}");
    // The same for --input-file.
    let file = temp_program("utf16_input", "");
    std::fs::write(&file, &bytes).unwrap();
    let out = cli(&["run", &path, "-q", "--input-file", &file]);
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "8\nAda\nAda\n", "{out:?}");
    assert!(out.stderr.contains("is saved as UTF-16 (little-endian); it was converted"), "{out:?}");
}

#[test]
fn hexadecimal_float_input_is_accepted() {
    let path = temp_program(
        "read_floats",
        "main:   li $v0, 6\n        syscall\n        mov.s $f12, $f0\n        li $v0, 2\n        syscall\n\
         \x20       li $v0, 7\n        syscall\n        mov.d $f12, $f0\n        li $v0, 3\n        syscall\n",
    );
    let out = cli(&["run", &path, "-q", "--input", "0x1.8p1\\n-0X1P-2"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "0x1.8p1\n3.0-0X1P-2\n-0.25", "{out:?}");
}

#[test]
fn input_dialogs_follow_mars_for_odd_answers() {
    // Syscall 54 with a buffer size of 0x80000000 (negative): nothing is
    // stored and the status is -4, as for any size below 1.
    let path = temp_program(
        "dialog_negative_size",
        "        .data\nmsg:    .asciiz \"Name?\"\nbuf:    .space 16\n        .text\n\
         main:   la $a0, msg\n        la $a1, buf\n        li $a2, 0x80000000\n        li $v0, 54\n        syscall\n\
         \x20       move $a0, $a1\n        li $v0, 1\n        syscall\n",
    );
    let out = cli(&["run", &path, "-q", "--input", "Ada"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "-4", "{out:?}");
    // Syscall 51: blanks are not an empty answer (-3) but an unparsable one (-1).
    let path = temp_program(
        "dialog_blank_int",
        "        .data\nmsg:    .asciiz \"Int?\"\n        .text\nmain:   la $a0, msg\n        li $v0, 51\n\
         \x20       syscall\n        move $a0, $a1\n        li $v0, 1\n        syscall\n",
    );
    let out = cli(&["run", &path, "-q", "--input", "   "]);
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "-1", "{out:?}");
}

/// Copies standard input (fd 0) to standard output (fd 1).
const CAT: &str = "\
        .data
buf:    .space 64
        .text
main:   li   $v0, 14
        li   $a0, 0
        la   $a1, buf
        li   $a2, 64
        syscall
        blez $v0, done
        move $a2, $v0
        li   $v0, 15
        li   $a0, 1
        la   $a1, buf
        syscall
        j    main
done:   li   $v0, 10
        syscall
";

#[test]
fn no_echo_keeps_the_input_out_of_standard_output() {
    let path = temp_program("cat", CAT);
    let out = cli_with_stdin(&["run", &path, "-q"], "line one\nline two\n");
    assert_eq!(out.stdout, "line one\nline one\nline two\nline two\n", "echoed by default: {out:?}");
    let out = cli_with_stdin(&["run", &path, "-q", "--no-echo"], "line one\nline two\n");
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "line one\nline two\n", "{out:?}");
    let out = cli(&["run", &example("read_input"), "--input", "Ada Lovelace\\n36", "--no-echo", "-q"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert!(out.stdout.starts_with("What is your name? How old are you? "), "{out:?}");
    assert!(cli(&["help", "run"]).stdout.contains("--no-echo"));
}

#[test]
fn a_closed_standard_output_is_reported_once() {
    let path = temp_program(
        "spam",
        "main:   li $s0, 200000\nloop:   move $a0, $s0\n        li $v0, 1\n        syscall\n\
         \x20       li $v0, 11\n        li $a0, 10\n        syscall\n        addiu $s0, $s0, -1\n\
         \x20       bnez $s0, loop\n        li $v0, 10\n        syscall\n",
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_mips-cli"))
        .args(["run", &path, "-q"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start mips-cli");
    // Close the reading end at once, like `| head -1` that has seen enough.
    drop(child.stdout.take());
    let out = child.wait_with_output().expect("wait for mips-cli");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(74), "{stderr}");
    assert_eq!(stderr.matches("cannot write to standard output").count(), 1, "{stderr}");
    assert!(cli(&["--help"]).stdout.contains("\n    74 "), "--help lists exit status 74");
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
fn notes_appear_where_they_happen_in_the_output() {
    // Each exception note comes right after the instruction that raised it,
    // before the handler's own output about it.
    let (code, text) = cli_combined(&["run", &example("exception_handler")]);
    assert_eq!(code, 0, "{text}");
    let lines: Vec<&str> = text.lines().collect();
    let note = lines.iter().position(|l| l.starts_with("[exception] Ov at 0x0040001c")).expect(&text);
    assert!(lines[note - 1].starts_with("1) addi"), "{text}");
    assert!(lines[note + 1].contains("[kernel] exception 12"), "{text}");
    let last_note = lines.iter().rposition(|l| l.starts_with("[exception]")).unwrap();
    let summary = lines.iter().position(|l| l.starts_with("All five exceptions")).unwrap();
    assert!(last_note < summary, "{text}");

    // A failed open is explained before the -1 that the program prints.
    let path = temp_program(
        "openfail",
        "        .data\nname:   .asciiz \"no_such_dir/missing.txt\"\nmsg:    .asciiz \"result: \"\n        .text\n\
         main:   la $a0, name\n        li $a1, 0\n        li $v0, 13\n        syscall\n        move $s0, $v0\n\
         \x20       la $a0, msg\n        li $v0, 4\n        syscall\n        move $a0, $s0\n        li $v0, 1\n\
         \x20       syscall\n        li $v0, 10\n        syscall\n",
    );
    let (code, text) = cli_combined(&["run", &path]);
    assert_eq!(code, 0, "{text}");
    let info = text.find("[info] open: could not open").expect(&text);
    let result = text.find("result: -1").expect(&text);
    assert!(info < result, "{text}");
}

#[test]
fn a_handler_that_never_skips_the_faulting_instruction_is_summed_up() {
    // The classic mistake: eret without adding 4 to EPC, so the addi
    // overflows again and again until the step limit.
    let path = temp_program(
        "eret_no_epc",
        "        .text\nmain:   li   $t0, 0x7fffffff\nloop:   addi $t1, $t0, 1\n        j    loop\n\
         \x20       .ktext 0x80000180\n        eret\n",
    );
    let started = std::time::Instant::now();
    let out = cli(&["run", &path, "--max-steps", "200000"]);
    assert_eq!(out.code, 4, "{out:?}");
    let full = "[exception] Ov at 0x00400008: ";
    assert_eq!(out.stderr.matches(full).count(), 3, "the first few are shown: {out:?}");
    // 2 steps for li, then 99,999 times addi + eret.
    assert!(out.stderr.contains("[exception] Ov at 0x00400008 happened 99996 more times (not shown)\n"), "{out:?}");
    assert_eq!(out.stderr.matches("add 4 to EPC before eret").count(), 1, "the hint is given once: {out:?}");
    assert!(out.stderr.lines().count() < 12, "{out:?}");
    // The summary comes before the final error.
    let summary = out.stderr.find("happened 99996").unwrap();
    assert!(summary < out.stderr.find("error: stopped after 200000").unwrap(), "{out:?}");
    assert!(started.elapsed() < std::time::Duration::from_secs(20));

    // A loop that legitimately overflows each time round gets no hint.
    let path = temp_program(
        "handled_in_a_loop",
        "        .text\nmain:   li   $t0, 0x7fffffff\n        li   $s0, 200\nloop:   addi $t1, $t0, 1\n\
         \x20       addiu $s0, $s0, -1\n        bnez $s0, loop\n        li   $v0, 10\n        syscall\n\
         \x20       .ktext 0x80000180\n        mfc0 $k0, $14\n        addiu $k0, $k0, 4\n        mtc0 $k0, $14\n\
         \x20       eret\n",
    );
    let out = cli(&["run", &path]);
    assert_eq!(out.code, 0, "{out:?}");
    assert!(out.stderr.contains("happened 197 more times (not shown)"), "{out:?}");
    assert!(!out.stderr.contains("add 4 to EPC"), "{out:?}");
    // -q hides the notes and the summary.
    let out = cli(&["run", &path, "-q"]);
    assert_eq!(out.stderr, "", "{out:?}");
}

#[test]
fn mmio_display_output_goes_to_standard_output_in_order() {
    let path = temp_program(
        "mmio_display",
        "main:   li   $t0, 0xffff0000\n        li   $t1, 'A'\n        sw   $t1, 12($t0)\n        li   $v0, 11\n\
         \x20       li   $a0, '-'\n        syscall\n        li   $t1, 'B'\n        sw   $t1, 12($t0)\n\
         \x20       li   $t1, 0xe9\n        sw   $t1, 12($t0)\n        li   $v0, 10\n        syscall\n",
    );
    let out = cli(&["run", &path, "-q"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "A-Bé", "{out:?}");
}

#[test]
fn output_larger_than_the_console_keeps_reaches_standard_output_whole() {
    // 70,000 writes of a 64-byte line (4.48 MB in total, more than the 4 MiB a
    // console keeps), then one write of 5,000,000 bytes from the heap: zero
    // bytes between the markers '<' and '>'.
    let path = temp_program(
        "big_output",
        "        .data
line:   .ascii \"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcde\\n\"
        .text
main:   li   $s0, 70000
loop:   li   $v0, 15
        li   $a0, 1
        la   $a1, line
        li   $a2, 64
        syscall
        addiu $s0, $s0, -1
        bnez $s0, loop
        li   $v0, 9
        li   $a0, 5000000
        syscall
        move $s1, $v0
        li   $t1, '<'
        sb   $t1, 0($s1)
        li   $t1, '>'
        li   $t2, 4999999
        addu $t2, $s1, $t2
        sb   $t1, 0($t2)
        li   $v0, 15
        li   $a0, 1
        move $a1, $s1
        li   $a2, 5000000
        syscall
        li   $v0, 10
        syscall
",
    );
    let out = cli(&["run", &path, "-q"]);
    assert_eq!(out.code, 0, "exit code {}, stderr {}", out.code, out.stderr);
    assert_eq!(out.stderr, "", "nothing was lost, so there is no warning");
    let line = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcde\n";
    assert_eq!(out.stdout.len(), 70_000 * 64 + 5_000_000);
    let (lines, block) = out.stdout.split_at(70_000 * 64);
    assert!(lines == line.repeat(70_000), "the lines arrive complete and in order");
    assert!(block.starts_with('<') && block.ends_with('>'), "the 5 MB write arrives whole");
    assert!(block[1..block.len() - 1].bytes().all(|b| b == 0));
}

#[test]
fn keys_feed_the_mmio_keyboard() {
    let out = cli(&["run", &example("keyboard_echo"), "--keys", "hi\\nyo\\n\\n", "-q"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert!(out.stdout.ends_with("\nhi\nyo\n\nYou typed 4 characters on 2 lines.\n"), "{out:?}");
    assert!(out.stdout.starts_with("Keyboard echo: "), "{out:?}");

    // Without keys the program polls forever; the error says what to do.
    let out = cli(&["run", &example("keyboard_echo"), "--max-steps", "20000"]);
    assert_eq!(out.code, 4, "{out:?}");
    assert!(out.stderr.contains("keeps reading the MMIO keyboard (0xffff0000)"), "{out:?}");
    assert!(out.stderr.contains("give it keys with --keys TEXT"), "{out:?}");
    // Keys that run out before the program is done.
    let out = cli(&["run", &example("keyboard_echo"), "--max-steps", "20000", "--keys", "ab"]);
    assert_eq!(out.code, 4, "{out:?}");
    assert!(out.stdout.ends_with("ab"), "{out:?}");
    assert!(out.stderr.contains("it has read every key given with --keys"), "{out:?}");
    // A loop that does not poll the keyboard gets no such note.
    let out = cli(&["run", &temp_program("forever", "main:   j main\n"), "--max-steps", "1000"]);
    assert!(!out.stderr.contains("MMIO"), "{out:?}");
}

#[test]
fn keyboard_interrupts_work_with_keys() {
    let out = cli(&["run", &example("interrupts"), "--keys", "ok\\n", "-q"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert!(out.stdout.contains("ok\n"), "the handler echoes the keys: {out:?}");
    assert!(out.stdout.contains("The handler received 3 keys"), "{out:?}");
}

/// Prints argc, then each argument in brackets.
const PRINT_ARGS: &str = "\
main:   move $s0, $a0
        move $s1, $a1
        li   $v0, 1
        syscall
loop:   beqz $s0, done
        li   $v0, 11
        li   $a0, '['
        syscall
        lw   $a0, 0($s1)
        li   $v0, 4
        syscall
        li   $v0, 11
        li   $a0, ']'
        syscall
        addiu $s1, $s1, 4
        addiu $s0, $s0, -1
        j    loop
done:   li   $v0, 10
        syscall
";

#[test]
fn arguments_after_double_dash_reach_the_program() {
    let path = temp_program("print_args", PRINT_ARGS);
    let out = cli(&["run", &path, "-q", "--", "one", "two words", "-q"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "3[one][two words][-q]", "{out:?}");
    let out = cli(&["run", &path, "-q"]);
    assert_eq!(out.stdout, "0", "no arguments: argc = 0: {out:?}");
}

#[test]
fn dialog_integers_are_parsed_as_mars_does() {
    // InputDialogInt uses Java's Integer.parseInt: no blanks, no hex (-1).
    let path = temp_program(
        "dialog_int",
        "        .data\nmsg:    .asciiz \"Int?\"\n        .text\nmain:   la $a0, msg\n        li $v0, 51\n\
         \x20       syscall\n        move $s0, $a1\n        li $v0, 1\n        syscall\n        li $v0, 11\n\
         \x20       li $a0, ' '\n        syscall\n        move $a0, $s0\n        li $v0, 1\n        syscall\n",
    );
    for (answer, expected) in [(" 42 ", "0 -1"), ("0x1F", "0 -1"), ("42", "42 0"), ("-7", "-7 0")] {
        let out = cli(&["run", &path, "-q", "--input", answer]);
        assert_eq!(out.code, 0, "{out:?}");
        assert_eq!(out.stdout, expected, "answer {answer:?}: {out:?}");
    }
}

#[test]
fn opening_a_file_says_where_it_is() {
    let dir = temp_dir("open_notes");
    let path = temp_program(
        "open_write",
        "        .data\nname:   .asciiz \"made_by_mips.txt\"\n        .text\nmain:   la $a0, name\n        li $a1, 1\n\
         \x20       li $v0, 13\n        syscall\n        move $a0, $v0\n        li $v0, 16\n        syscall\n",
    );
    let out = cli_in(&dir, &["run", &path]);
    assert_eq!(out.code, 0, "{out:?}");
    let file = std::path::absolute(dir.join("made_by_mips.txt")).unwrap();
    assert!(file.exists());
    let expected = format!("[info] open: opened \"{}\" for writing (file descriptor 3)\n", file.display());
    assert!(out.stderr.starts_with(&expected), "{out:?}");
    // -q keeps standard error quiet.
    let out = cli_in(&dir, &["run", &path, "-q"]);
    assert_eq!(out.stderr, "", "{out:?}");
}

#[test]
fn utf16_source_files_are_converted() {
    // What `echo ... > prog.asm` writes in Windows PowerShell 5.1.
    let path = temp_program("utf16", "");
    let source =
        "main:   li $v0, 1\r\n        li $a0, 42\r\n        syscall\r\n        li $v0, 10\r\n        syscall\r\n";
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(source.encode_utf16().flat_map(u16::to_le_bytes));
    std::fs::write(&path, bytes).unwrap();
    let out = cli(&["run", &path, "-q"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, "42", "{out:?}");
    assert!(out.stderr.contains("is saved as UTF-16 (little-endian); it was converted (save it as UTF-8"), "{out:?}");
    assert!(!out.stderr.contains("error"), "{out:?}");
    // Without a byte-order mark: one clear error, no warning about replaced
    // bytes and no quoted line of garbage.
    let bytes: Vec<u8> = "main:   li $a0, '\u{e9}'\r\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
    std::fs::write(&path, bytes).unwrap();
    let out = cli(&["run", &path]);
    assert_eq!(out.code, 2, "{out:?}");
    assert!(out.stderr.contains("1: error: this file looks like UTF-16 text; save it as UTF-8 or ASCII\n"), "{out:?}");
    assert!(!out.stderr.contains("replaced") && !out.stderr.contains(" | "), "{out:?}");
}

#[test]
fn included_files_with_the_same_name_are_told_apart() {
    let dir = temp_dir("same_name_includes");
    std::fs::create_dir_all(dir.join("a")).unwrap();
    std::fs::create_dir_all(dir.join("b")).unwrap();
    std::fs::write(dir.join("main.asm"), ".include \"a/util.asm\"\n.include \"b/util.asm\"\nmain: li $v0, 10\n")
        .unwrap();
    std::fs::write(dir.join("a/util.asm"), "# a\n  addd $t0, $t1, $t2\n").unwrap();
    std::fs::write(dir.join("b/util.asm"), "# b\n\n  addd $t0, $t1, $t2\n").unwrap();
    let main = dir.join("main.asm").to_string_lossy().into_owned();
    let out = cli(&["asm", &main]);
    assert_eq!(out.code, 2, "{out:?}");
    assert!(out.stderr.contains("a/util.asm:2:3: error:"), "{out:?}");
    assert!(out.stderr.contains("b/util.asm:3:3: error:"), "{out:?}");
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
fn trace_shows_no_instruction_for_a_fetch_that_faulted() {
    // The handler skips to `done`; the jump to main+2 executes nothing.
    let path = temp_program(
        "fetch_fault",
        "        .ktext 0x80000180\n        la   $k0, done\n        mtc0 $k0, $14\n        eret\n        .text\n\
         main:   la   $t0, main\n        addi $t0, $t0, 2\n        jr   $t0\ndone:   li   $v0, 10\n        syscall\n",
    );
    let out = cli(&["run", &path, "--trace", "-q"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert!(
        out.stderr.contains(
            "[trace] fetch error (AdEL) at 0x00400002: nothing executed; jumping to the handler at 0x80000180\n"
        ),
        "{out:?}"
    );
    assert!(!out.stderr.contains("[trace] 0x00400002"), "no made-up instruction at the faulting address: {out:?}");
    assert_eq!(out.stderr.matches("[trace]").count(), 11, "{out:?}");
}

#[test]
fn no_pseudo_rejects_pseudo_instructions() {
    let out = cli(&["run", &example("hello"), "--no-pseudo"]);
    assert_eq!(out.code, 2, "{out:?}");
    assert!(out.stderr.contains("not allowed"), "{out:?}");
    // The CLI names its own switch rather than leaving only the app's settings.
    assert!(out.stderr.contains("note: --no-pseudo is on; remove it to allow pseudo-instructions"), "{out:?}");
    assert_eq!(out.stderr.matches("note:").count(), 1, "{out:?}");
    let out = cli(&["run", &temp_program("bad_real", "main:   lii $t0, 1\n"), "--no-pseudo"]);
    assert_eq!(out.code, 2, "{out:?}");
    assert!(!out.stderr.contains("note:"), "no note for other errors: {out:?}");
    // Every hint that pseudo-instructions would help gets the note, also for
    // an immediate that is too big for a real instruction.
    let out = cli(&["run", &temp_program("big_imm", "main:   addi $t0, $t1, 40000\n"), "--no-pseudo"]);
    assert_eq!(out.code, 2, "{out:?}");
    assert!(out.stderr.contains("turn on pseudo-instructions"), "{out:?}");
    assert!(out.stderr.contains("note: --no-pseudo is on; remove it to allow pseudo-instructions"), "{out:?}");
}

#[test]
fn a_jump_to_a_place_without_code_names_the_jump() {
    let path = temp_program("jump_to_data", "main:   la   $t0, d\n        jr   $t0\n        .data\nd:      .word 0\n");
    let out = cli(&["run", &path, "-q"]);
    assert_eq!(out.code, 3, "{out:?}");
    assert!(
        out.stderr.contains(
            "attempt to execute non-instruction at 0x10010000 (jumped here from 'jr $t0' at 0x00400008, line 2, \
             with $t0 = 0x10010000)"
        ),
        "{out:?}"
    );
    assert!(out.stderr.contains("\n  jumped here from line 2: jr $t0\n"), "{out:?}");
    // main ending with jr $ra (nothing called it): the classic mistake is named.
    let out = cli(&["run", &temp_program("main_returns", "main:   li $t0, 1\n        jr $ra\n"), "-q"]);
    assert_eq!(out.code, 3, "{out:?}");
    assert!(out.stderr.contains("did main return with jr $ra instead of calling exit (syscall 10)?"), "{out:?}");
    assert!(out.stderr.contains("\n  jumped here from line 2: jr $ra\n"), "{out:?}");
}

#[test]
fn runtime_hints_do_not_point_at_gui_settings() {
    let path = temp_program(
        "store_text",
        "main:   li $v0, 8\n        li $a0, 0x400000\n        li $a1, 10\n        syscall\n",
    );
    let out = cli(&["run", &path, "--input", "x"]);
    assert_eq!(out.code, 3, "{out:?}");
    assert!(out.stderr.contains("(put the buffer in .data, or turn on self-modifying code)"), "{out:?}");
    assert!(!out.stderr.contains("settings"), "{out:?}");
    assert!(out.stderr.contains("note: --self-modifying turns on self-modifying code"), "{out:?}");
    // With the switch on the store works.
    let out = cli(&["run", &path, "--input", "x", "--self-modifying", "-q"]);
    assert_eq!(out.code, 0, "{out:?}");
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

#[test]
fn asm_fills_gaps_in_the_text_segment() {
    let path = temp_program(
        "gap",
        "        .text\nmain:   nop\n        j far\n        .text 0x00400010\nfar:    li $v0, 10\n        syscall\n",
    );
    // Line i is the word at 0x00400000 + 4i, so `j far` lands on `li`.
    let hex = cli(&["asm", &path]);
    assert_eq!(hex.code, 0, "{hex:?}");
    assert_eq!(hex.stdout, "00000000\n08100004\n00000000\n00000000\n2402000a\n0000000c\n", "{hex:?}");
    assert!(hex.stderr.contains("0x00400008-0x0040000f"), "the gap is pointed out: {hex:?}");
    let bin = cli(&["asm", &path, "--format", "bin"]);
    assert_eq!(bin.stdout.lines().nth(2), Some("0".repeat(32).as_str()), "{bin:?}");
    assert_eq!(bin.stdout.lines().count(), 6, "{bin:?}");
    assert!(cli(&["asm", &example("hello")]).stderr.is_empty(), "no note without a gap");
}

#[test]
fn asm_images_start_at_the_text_segment_base() {
    let path = temp_program("late_start", "        .text 0x00400100\nmain:   li $v0, 10\n        syscall\n");
    let hex = cli(&["asm", &path]);
    assert_eq!(hex.code, 0, "{hex:?}");
    let lines: Vec<&str> = hex.stdout.lines().collect();
    assert_eq!(lines.len(), 66, "{hex:?}");
    assert!(lines[..64].iter().all(|l| *l == "00000000"), "{hex:?}");
    assert_eq!(&lines[64..], ["2402000a", "0000000c"]);
    assert!(
        hex.stderr.contains("note: the code starts at 0x00400100; zero words fill 0x00400000-0x004000ff"),
        "{hex:?}"
    );
}

#[test]
fn asm_warns_about_an_image_that_is_mostly_padding() {
    // Just over 1 MiB of zero fill: the image is streamed, with a warning.
    let path = temp_program(
        "big_gap",
        "        .text\nmain:   j far\n        nop\n        .text 0x00500010\nfar:    li $v0, 10\n        syscall\n",
    );
    let hex = cli(&["asm", &path]);
    assert_eq!(hex.code, 0, "{hex:?}");
    assert_eq!(hex.stdout.lines().count(), 2 + 262_146 + 2);
    assert!(hex.stderr.contains("warning: the image is mostly padding: 262146 zero words (1.0 MiB"), "{}", hex.stderr);
    assert!(hex.stderr.contains("--format listing"), "{}", hex.stderr);
    let small = temp_program("small_gap", "main:   nop\n        .text 0x00400100\n        nop\n");
    assert!(!cli(&["asm", &small]).stderr.contains("padding"));
}

//! The example programs in `examples/`: golden console-output tests (one
//! table-driven test, see [`GOLDEN`]) plus scripted tests for the examples
//! that need devices, dialogs or randomness.

mod common;

use common::{End, Setup, format_diagnostics, line_diff, load_program, run_to_end};
use mips_core::{
    AsmOptions, ConfirmChoice, DialogResponse, Halt, IoRequest, Machine, MachineConfig, MessageKind, assemble,
};
use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// One example whose console output is compared with `examples/expected/<name>.out`.
/// If `examples/expected/<name>.in` exists it is fed as console input up front.
struct Golden {
    name: &'static str,
    /// Assemble and run with branch delay slots.
    delay_slots: bool,
    /// Run in a fresh temporary directory (for the file syscalls).
    temp_dir: bool,
}

const fn golden(name: &'static str) -> Golden {
    Golden { name, delay_slots: false, temp_dir: false }
}

/// Every example with deterministic, input-independent (or fixed-input) output.
const GOLDEN: &[Golden] = &[
    golden("hello"),
    golden("arithmetic"),
    golden("read_input"),
    golden("loops"),
    golden("conditionals"),
    golden("bit_ops"),
    golden("arrays"),
    golden("strings"),
    golden("bubble_sort"),
    golden("heap"),
    golden("functions"),
    golden("factorial"),
    golden("fibonacci"),
    golden("floating_point"),
    golden("macros"),
    golden("exception_handler"),
    Golden { name: "delay_slots", delay_slots: true, temp_dir: false },
    golden("pipeline_hazards"),
    Golden { name: "file_io", delay_slots: false, temp_dir: true },
];

/// Examples deliberately not in [`GOLDEN`], each covered by its own test below.
const SCRIPTED: &[&str] = &["random", "dialogs", "bitmap_demo", "keyboard_echo", "interrupts"];

/// Instruction budget per example (the largest needs about 22 000).
const EXAMPLE_CAP: u64 = 5_000_000;

fn examples_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

fn read_text(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path)
        .map(|s| s.replace("\r\n", "\n"))
        .map_err(|e| format!("cannot read {}: {e}", path.display()))
}

fn example_source(name: &str) -> String {
    read_text(&examples_dir().join(format!("{name}.asm"))).unwrap_or_else(|e| panic!("{e}"))
}

fn asm_options(name: &str, delay_slots: bool) -> AsmOptions {
    AsmOptions { allow_pseudo: true, delay_slots, file_name: format!("{name}.asm"), base_dir: Some(examples_dir()) }
}

/// A fresh, empty temporary directory for one test.
fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mips-core-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

/// Load an example into a machine configured like the GUI would.
fn load_example(name: &str, delay_slots: bool, config: MachineConfig) -> Result<Machine, String> {
    let program = assemble(&example_source(name), &asm_options(name, delay_slots))
        .map_err(|d| format!("assembly failed:\n{}", format_diagnostics(&d)))?;
    let mut m = Machine::new(MachineConfig { delay_slots, ..config });
    m.load(Arc::new(program));
    Ok(m)
}

fn run_golden(case: &Golden) -> Result<(), String> {
    let dir = examples_dir();
    let expected = read_text(&dir.join(format!("expected/{}.out", case.name)))?;
    let input = read_text(&dir.join(format!("expected/{}.in", case.name))).ok();

    let work = case.temp_dir.then(|| temp_dir(case.name));
    let config = MachineConfig { random_seed: Some(1), working_dir: work.clone(), ..MachineConfig::default() };
    let mut m = load_example(case.name, case.delay_slots, config)?;
    if let Some(text) = &input {
        m.push_input(text);
    }
    let end = run_to_end(&mut m, EXAMPLE_CAP);
    if let Some(w) = &work {
        let _ = std::fs::remove_dir_all(w);
    }

    let actual = m.console.text().to_string();
    let mut problems = Vec::new();
    match &end {
        End::Halted(Halt::Exited { code: 0 }) => {}
        End::Blocked(req) => problems.push(format!(
            "the program is still waiting for input ({}): the .in file does not provide enough",
            req.prompt()
        )),
        other => problems.push(format!("expected a normal exit (code 0), got {other:?}")),
    }
    if actual != expected {
        problems.push(format!("console output differs:\n{}", line_diff(&expected, &actual)));
    }
    if problems.is_empty() { Ok(()) } else { Err(problems.join("\n")) }
}

#[test]
fn golden_examples_match_expected_output() {
    let mut failures = Vec::new();
    for case in GOLDEN {
        let result = catch_unwind(AssertUnwindSafe(|| run_golden(case)));
        let error = match result {
            Ok(Ok(())) => continue,
            Ok(Err(msg)) => msg,
            Err(panic) => {
                let msg = panic
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_else(|| "unknown panic".into());
                format!("panicked: {msg}")
            }
        };
        failures.push(format!("==== examples/{}.asm ====\n{error}", case.name));
    }
    if !failures.is_empty() {
        panic!("{} of {} golden examples failed:\n\n{}", failures.len(), GOLDEN.len(), failures.join("\n\n"));
    }
}

#[test]
fn every_example_is_tested() {
    let dir = examples_dir();
    let on_disk: BTreeSet<String> = std::fs::read_dir(&dir)
        .expect("examples directory")
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".asm").map(str::to_string))
        .collect();
    let covered: BTreeSet<String> =
        GOLDEN.iter().map(|g| g.name.to_string()).chain(SCRIPTED.iter().map(|s| s.to_string())).collect();
    assert_eq!(on_disk, covered, "each example must be in GOLDEN or SCRIPTED");

    let outputs: BTreeSet<String> = std::fs::read_dir(dir.join("expected"))
        .expect("examples/expected directory")
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".out").map(str::to_string))
        .collect();
    let golden: BTreeSet<String> = GOLDEN.iter().map(|g| g.name.to_string()).collect();
    assert_eq!(outputs, golden, "each GOLDEN entry needs exactly one expected/<name>.out");
}

#[test]
fn every_example_assembles() {
    let mut failures = Vec::new();
    for name in GOLDEN.iter().map(|g| g.name).chain(SCRIPTED.iter().copied()) {
        let delay_slots = name == "delay_slots";
        match assemble(&example_source(name), &asm_options(name, delay_slots)) {
            Ok(p) => {
                if p.text.is_empty() {
                    failures.push(format!("{name}: no instructions"));
                }
                if p.symbol("main").is_none() {
                    failures.push(format!("{name}: no main label"));
                }
            }
            Err(d) => failures.push(format!("{name}:\n{}", format_diagnostics(&d))),
        }
    }
    assert!(failures.is_empty(), "examples that do not assemble:\n{}", failures.join("\n"));
}

#[test]
fn line_diff_marks_changed_lines() {
    let d = line_diff("a\nb\nc\n", "a\nx\nc\n");
    assert!(d.contains("  - \"b\\n\""), "{d}");
    assert!(d.contains("  + \"x\\n\""), "{d}");
    assert!(d.contains("    \"a\\n\""), "{d}");
}

// ---------------------------------------------------------------------------
// Examples with interactive or device-dependent behaviour
// ---------------------------------------------------------------------------

#[test]
fn read_input_waits_for_the_console() {
    let mut m = load_example("read_input", false, MachineConfig::default()).unwrap();
    assert_eq!(run_to_end(&mut m, EXAMPLE_CAP), End::Blocked(IoRequest::ReadString { max_len: 32 }));
    assert_eq!(m.console.text(), "What is your name? ");
    m.push_input("Grace\n");
    assert_eq!(run_to_end(&mut m, EXAMPLE_CAP), End::Blocked(IoRequest::ReadInt));
    m.push_input("85\n");
    assert_eq!(run_to_end(&mut m, EXAMPLE_CAP), End::Halted(Halt::Exited { code: 0 }));
    assert_eq!(
        m.console.text(),
        "What is your name? Grace\nHow old are you? 85\nHello, Grace!\nNext year you will be 86.\n"
    );
}

#[test]
fn delay_slots_example_explains_when_the_setting_is_off() {
    let mut m = load_example("delay_slots", false, MachineConfig::default()).unwrap();
    assert_eq!(run_to_end(&mut m, EXAMPLE_CAP), End::Halted(Halt::Exited { code: 1 }));
    assert!(m.console.text().starts_with("Delay slots are OFF."), "{}", m.console.text());
}

#[test]
fn bitmap_demo_draws_the_picture() {
    let mut m = load_example("bitmap_demo", false, MachineConfig::default()).unwrap();
    assert_eq!(run_to_end(&mut m, EXAMPLE_CAP), End::Halted(Halt::Exited { code: 0 }));
    assert!(m.console.text().starts_with("Bitmap demo finished"));
    let base = mips_core::layout::DATA_BASE;
    let pixel = |x: u32, y: u32| m.mem.peek_u32(base + (y * 32 + x) * 4);
    let (white, blue, red, green, yellow) = (0x00ff_ffff, 0x0020_3050, 0x00ff_0000, 0x0000_ff00, 0x00ff_ff00);
    assert_eq!(pixel(0, 0), white, "top-left corner (border)");
    assert_eq!(pixel(31, 31), white, "bottom-right corner (border)");
    assert_eq!(pixel(17, 0), white, "top border");
    assert_eq!(pixel(0, 9), white, "left border");
    assert_eq!(pixel(3, 10), blue, "background");
    assert_eq!(pixel(5, 5), red, "main diagonal");
    assert_eq!(pixel(11, 11), red, "main diagonal just outside the square");
    assert_eq!(pixel(5, 26), green, "anti-diagonal");
    assert_eq!(pixel(12, 12), yellow, "square top-left");
    assert_eq!(pixel(15, 15), yellow, "square covers the diagonals");
    assert_eq!(pixel(19, 19), yellow, "square bottom-right");
    assert_eq!(pixel(20, 20), red, "diagonal continues after the square");
}

#[test]
fn keyboard_echo_copies_keys_to_the_display() {
    let mut m = load_example("keyboard_echo", false, MachineConfig::default()).unwrap();
    for b in b"Hi\nMIPS\n\n" {
        m.mem.devices.push_key(*b);
    }
    assert_eq!(run_to_end(&mut m, EXAMPLE_CAP), End::Halted(Halt::Exited { code: 0 }));
    assert_eq!(m.mem.devices.display_text(), "Hi\nMIPS\n\n");
    assert!(m.console.text().ends_with("You typed 6 characters on 2 lines.\n"), "{}", m.console.text());
    assert_eq!(m.mem.devices.pending_keys(), 0);
}

#[test]
fn keyboard_echo_keeps_polling_without_keys() {
    let mut m = load_example("keyboard_echo", false, MachineConfig::default()).unwrap();
    assert_eq!(run_to_end(&mut m, 20_000), End::StepCap, "no key was typed, so the program must still be polling");
    assert!(m.is_runnable());
    m.mem.devices.push_key(b'\n');
    assert_eq!(run_to_end(&mut m, EXAMPLE_CAP), End::Halted(Halt::Exited { code: 0 }));
    assert!(m.console.text().ends_with("You typed 0 characters on 0 lines.\n"));
}

#[test]
fn interrupts_example_handles_every_key() {
    let mut m = load_example("interrupts", false, MachineConfig::default()).unwrap();
    for b in b"MIPS!\n" {
        m.mem.devices.push_key(*b);
    }
    assert_eq!(run_to_end(&mut m, EXAMPLE_CAP), End::Halted(Halt::Exited { code: 0 }));
    assert_eq!(
        m.console.text(),
        "Interrupt demo: type in the Keyboard & Display tab and press Enter to stop.\n\
         Echoed by the interrupt handler: MIPS!\n\
         The handler received 6 keys (Enter included) while main was busy counting.\n"
    );
    assert_eq!(m.stats.interrupts, 6, "one interrupt per key");
    assert_eq!(m.mem.peek_u32(common::sym(&m, "key_count")), 6);
}

/// Parse "Rolling ...:\n<20 numbers>\n  1: ##\n ... \n" and return the rolls.
fn parse_dice(console: &str) -> (Vec<u32>, Vec<usize>) {
    let mut lines = console.lines();
    assert_eq!(lines.next(), Some("Rolling a six-sided die 20 times:"));
    let rolls: Vec<u32> =
        lines.next().unwrap().split_whitespace().map(|n| n.parse().expect("a roll is a number")).collect();
    let mut hist = Vec::new();
    for face in 1..=6 {
        let line = lines.next().unwrap();
        let (label, bars) = line.split_once(": ").unwrap_or((line.trim_end_matches(':'), ""));
        assert_eq!(label.trim(), face.to_string());
        assert!(bars.chars().all(|c| c == '#'));
        hist.push(bars.len());
    }
    (rolls, hist)
}

#[test]
fn random_example_is_repeatable_and_in_range() {
    let run_once = || {
        let mut m = load_example("random", false, MachineConfig::default()).unwrap();
        assert_eq!(run_to_end(&mut m, EXAMPLE_CAP), End::Halted(Halt::Exited { code: 0 }));
        m.console.text().to_string()
    };
    let first = run_once();
    assert_eq!(first, run_once(), "syscall 40 seeds the generator, so runs must be identical");

    let (rolls, hist) = parse_dice(&first);
    assert_eq!(rolls.len(), 20);
    assert!(rolls.iter().all(|r| (1..=6).contains(r)), "rolls out of range: {rolls:?}");
    for face in 1..=6u32 {
        assert_eq!(hist[face as usize - 1], rolls.iter().filter(|&&r| r == face).count(), "histogram of {face}");
    }
    let int_line = first.lines().find(|l| l.starts_with("A random 32-bit integer: 0x")).expect("random int line");
    assert_eq!(int_line.len(), "A random 32-bit integer: 0x".len() + 8);
    let float_line = first.lines().find_map(|l| l.strip_prefix("A random float in [0, 1): ")).expect("float line");
    let f: f32 = float_line.parse().expect("a float");
    assert!((0.0..1.0).contains(&f), "{f} is not in [0, 1)");
}

/// Drive the dialogs example: answer each request with the next scripted
/// response and record every request seen.
fn run_dialogs(answers: Vec<DialogResponse>) -> (Machine, Vec<IoRequest>) {
    let mut m = load_example("dialogs", false, MachineConfig::default()).unwrap();
    let mut answers = answers.into_iter();
    let mut seen = Vec::new();
    loop {
        match run_to_end(&mut m, EXAMPLE_CAP) {
            End::Blocked(req) => {
                assert!(!req.is_console(), "the dialogs example never reads the console, got {req:?}");
                let answer = match &req {
                    IoRequest::Message { .. } | IoRequest::MessageValue { .. } => DialogResponse::Ack,
                    _ => answers.next().unwrap_or_else(|| panic!("no scripted answer left for {req:?}")),
                };
                seen.push(req);
                m.respond_dialog(answer);
            }
            End::Halted(Halt::Exited { code: 0 }) => break,
            other => panic!("unexpected end {other:?}\n{}", common::describe(&m)),
        }
    }
    assert!(answers.next().is_none(), "not every scripted answer was used");
    (m, seen)
}

fn input(s: &str) -> DialogResponse {
    DialogResponse::Input(Some(s.to_string()))
}

fn value(message: &str, value: &str) -> IoRequest {
    IoRequest::MessageValue { message: message.into(), value: value.into() }
}

#[test]
fn dialogs_example_happy_path() {
    let (m, seen) = run_dialogs(vec![
        input("Ada"),
        input("36"),
        DialogResponse::Confirm(ConfirmChoice::Yes),
        input("100"),
        input("2"),
    ]);
    assert_eq!(
        seen,
        vec![
            IoRequest::InputString { message: "What is your name?".into(), max_len: 32 },
            IoRequest::InputInt { message: "How old are you?".into() },
            value("Next year you will be ", "37"),
            IoRequest::Confirm { message: "Do you enjoy assembly programming?".into() },
            IoRequest::Message {
                message: "Great! Keep stepping through programs.".into(),
                kind: MessageKind::Information
            },
            IoRequest::InputFloat { message: "Enter a temperature in degrees Celsius:".into() },
            value("In Fahrenheit that is ", "212.0"),
            IoRequest::InputDouble { message: "How tall are you, in meters?".into() },
            value("In feet that is ", "6.56168"),
            value("Goodbye, ", "Ada"),
        ]
    );
    assert_eq!(m.console.text(), "Dialog demo finished. Name: Ada, age: 36\n");
}

#[test]
fn dialogs_example_handles_cancel_and_bad_input() {
    let (m, seen) = run_dialogs(vec![
        DialogResponse::Input(None),
        input("abc"),
        DialogResponse::Confirm(ConfirmChoice::Cancel),
        DialogResponse::Input(None),
        DialogResponse::Input(None),
    ]);
    assert_eq!(
        seen,
        vec![
            IoRequest::InputString { message: "What is your name?".into(), max_len: 32 },
            IoRequest::InputInt { message: "How old are you?".into() },
            IoRequest::Message {
                message: "That was not a whole number, so I will assume you are 20.".into(),
                kind: MessageKind::Warning
            },
            value("Next year you will be ", "21"),
            IoRequest::Confirm { message: "Do you enjoy assembly programming?".into() },
            IoRequest::Message { message: "No answer is an answer too.".into(), kind: MessageKind::Plain },
            IoRequest::InputFloat { message: "Enter a temperature in degrees Celsius:".into() },
            IoRequest::InputDouble { message: "How tall are you, in meters?".into() },
            value("Goodbye, ", "stranger"),
        ]
    );
    assert_eq!(m.console.text(), "Dialog demo finished. Name: stranger, age: 20\n");
}

#[test]
fn dialogs_example_truncates_long_names() {
    let (m, seen) = run_dialogs(vec![
        input("Ada Lovelace the First Countess of"),
        input(""),
        DialogResponse::Confirm(ConfirmChoice::No),
        input("-40"),
        input("1.75"),
    ]);
    assert!(seen.contains(&value("In Fahrenheit that is ", "-40.0")), "{seen:?}");
    assert!(seen.contains(&value("In feet that is ", "5.74147")), "{seen:?}");
    assert!(seen.contains(&IoRequest::Message {
        message: "Give it time: it grows on you.".into(),
        kind: MessageKind::Warning
    }));
    assert_eq!(seen.last(), Some(&value("Goodbye, ", "Ada Lovelace the First Countess")));
    assert_eq!(m.console.text(), "Dialog demo finished. Name: Ada Lovelace the First Countess, age: 20\n");
}

#[test]
fn file_io_example_leaves_the_file_behind() {
    let dir = temp_dir("file-io-contents");
    let config = MachineConfig { working_dir: Some(dir.clone()), ..MachineConfig::default() };
    let mut m = load_example("file_io", false, config).unwrap();
    assert_eq!(run_to_end(&mut m, EXAMPLE_CAP), End::Halted(Halt::Exited { code: 0 }));
    let written = std::fs::read_to_string(dir.join("mips_file_demo.txt")).expect("the example creates the file");
    assert_eq!(written, "Line 1: written by MIPS\nLine 2: syscalls 13-16\nLine 3: appended\n");
    assert_eq!(m.files.open_count(), 0, "the example closes every file it opens");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn file_io_example_reports_disabled_file_access() {
    let setup = Setup::default();
    let config = MachineConfig { file_io: false, ..setup.config };
    let mut m = load_example("file_io", false, config).unwrap();
    assert_eq!(run_to_end(&mut m, EXAMPLE_CAP), End::Halted(Halt::Exited { code: 1 }));
    assert_eq!(m.console.text(), "Could not open mips_file_demo.txt (is file I/O enabled?)\n");
}

#[test]
fn exception_handler_example_vectors_every_exception() {
    let mut m = load_example("exception_handler", false, MachineConfig::default()).unwrap();
    assert_eq!(run_to_end(&mut m, EXAMPLE_CAP), End::Halted(Halt::Exited { code: 0 }));
    assert_eq!(m.stats.exceptions, 5);
    let vectored =
        m.drain_events().into_iter().filter(|e| matches!(e, mips_core::MachineEvent::ExceptionVectored { .. })).count();
    assert_eq!(vectored, 5, "one ExceptionVectored event per handled exception");
}

#[test]
fn examples_without_a_handler_stop_at_the_first_exception() {
    // Cut the kernel part off the exception example: the overflow now halts.
    let src = example_source("exception_handler");
    let user_only = &src[..src.find("        .kdata").expect("the example has a .kdata section")];
    let mut m = load_program(&Setup::default(), user_only);
    match run_to_end(&mut m, EXAMPLE_CAP) {
        End::Halted(Halt::Error(e)) => {
            assert_eq!(e.cause, Some(mips_core::ExceptionCause::Overflow));
            assert_eq!(e.pc, 0x0040_001c, "the addi that overflows");
        }
        other => panic!("expected an overflow error, got {other:?}"),
    }
    assert_eq!(m.cpu.reg(10), 99, "$t2 keeps its value");
}

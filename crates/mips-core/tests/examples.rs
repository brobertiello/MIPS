//! The example programs in `examples/`: golden console-output tests (one
//! table-driven test, see [`GOLDEN`]) plus scripted tests for the examples
//! that need devices, dialogs or randomness, and checks that the hints in
//! the example headers match what the simulator really does.

mod common;

use common::{End, Setup, format_diagnostics, line_diff, load_program, run_to_end};
use mips_core::assembler::pseudo_mnemonics;
use mips_core::{
    AsmOptions, ConfirmChoice, DialogResponse, ExceptionCause, Goal, Halt, IoRequest, Machine, MachineConfig,
    MachineEvent, MessageKind, Op, RunOutcome, SourceLoc, Status, StepOutcome, assemble,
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

/// A fresh, empty temporary directory for one test. Each call gets its own
/// directory: tests run in parallel, and two of them run the file_io golden
/// case (`golden_examples_match_expected_output` and
/// `examples_follow_the_calling_convention`), so a shared name would let one
/// delete the other's file mid-run.
fn temp_dir(tag: &str) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("mips-core-{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

/// Load an example into a machine configured like the GUI would.
fn load_example(name: &str, delay_slots: bool, config: MachineConfig) -> Result<Machine, String> {
    load_source(name, &example_source(name), delay_slots, config)
}

/// Like [`load_example`], with `src` (a modified copy of the example) as the source.
fn load_source(name: &str, src: &str, delay_slots: bool, config: MachineConfig) -> Result<Machine, String> {
    let program = assemble(src, &asm_options(name, delay_slots))
        .map_err(|d| format!("assembly failed:\n{}", format_diagnostics(&d)))?;
    let mut m = Machine::new(MachineConfig { delay_slots, ..config });
    m.load(Arc::new(program));
    Ok(m)
}

/// Every example, in [`GOLDEN`] then [`SCRIPTED`] order.
fn all_examples() -> impl Iterator<Item = &'static str> {
    GOLDEN.iter().map(|g| g.name).chain(SCRIPTED.iter().copied())
}

fn run_golden(case: &Golden) -> Result<(), String> {
    run_golden_source(case, &example_source(case.name))
}

/// Run `src` (the example or a modified copy) as the golden test `case`.
fn run_golden_source(case: &Golden, src: &str) -> Result<(), String> {
    let dir = examples_dir();
    let expected = read_text(&dir.join(format!("expected/{}.out", case.name)))?;
    let input = read_text(&dir.join(format!("expected/{}.in", case.name))).ok();

    let work = case.temp_dir.then(|| temp_dir(case.name));
    let config = MachineConfig { random_seed: Some(1), working_dir: work.clone(), ..MachineConfig::default() };
    let mut m = load_source(case.name, src, case.delay_slots, config)?;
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
    for name in all_examples() {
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
            info("You pressed Cancel, so I will skip this question."),
            IoRequest::InputDouble { message: "How tall are you, in meters?".into() },
            info("You pressed Cancel, so I will skip this question."),
            value("Goodbye, ", "stranger"),
        ]
    );
    assert_eq!(m.console.text(), "Dialog demo finished. Name: stranger, age: 20\n");
}

fn info(message: &str) -> IoRequest {
    IoRequest::Message { message: message.into(), kind: MessageKind::Information }
}

fn warning(message: &str) -> IoRequest {
    IoRequest::Message { message: message.into(), kind: MessageKind::Warning }
}

/// The header promises a different message for each status of the number
/// dialogs: -1 (not a number), -2 (Cancel) and -3 (empty field).
#[test]
fn dialogs_example_answers_each_status_with_its_own_message() {
    let statuses = [
        (input("twenty"), "That was not a whole number", "That was not a number"),
        (DialogResponse::Input(None), "You pressed Cancel", "You pressed Cancel"),
        (input(""), "You left the field empty", "You left the field empty"),
    ];
    for (answer, age_reason, skip_reason) in statuses {
        let (m, seen) = run_dialogs(vec![
            input("Ada"),
            answer.clone(),
            DialogResponse::Confirm(ConfirmChoice::Yes),
            answer.clone(),
            answer,
        ]);
        let age = warning(&format!("{age_reason}, so I will assume you are 20."));
        let skip = info(&format!("{skip_reason}, so I will skip this question."));
        let at = |req: &IoRequest| seen.iter().position(|r| r == req);
        let (int_dialog, float_dialog, double_dialog) = (
            at(&IoRequest::InputInt { message: "How old are you?".into() }).unwrap(),
            at(&IoRequest::InputFloat { message: "Enter a temperature in degrees Celsius:".into() }).unwrap(),
            at(&IoRequest::InputDouble { message: "How tall are you, in meters?".into() }).unwrap(),
        );
        assert_eq!(seen[int_dialog + 1], age, "{seen:?}");
        assert_eq!(seen[float_dialog + 1], skip, "{seen:?}");
        assert_eq!(seen[double_dialog + 1], skip, "{seen:?}");
        assert_eq!(seen.iter().filter(|r| **r == skip).count(), 2, "{seen:?}");
        assert!(
            !seen.iter().any(|r| matches!(r, IoRequest::MessageValue { message, .. } if message.starts_with("In ")))
        );
        assert_eq!(m.console.text(), "Dialog demo finished. Name: Ada, age: 20\n");
    }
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

// ---------------------------------------------------------------------------
// The hints in the example headers must match what the simulator does
// ---------------------------------------------------------------------------

/// The header comment of an example (its leading `#` lines) as one line of
/// text: `#` and indentation removed, words joined by single spaces, so a
/// phrase that wraps onto the next comment line can still be found.
fn header_text(src: &str) -> String {
    let words: Vec<&str> = src
        .lines()
        .take_while(|line| line.trim_start().starts_with('#'))
        .flat_map(|line| line.trim_start().trim_start_matches('#').split_whitespace())
        .collect();
    words.join(" ")
}

/// The statement part of a source line: the comment (a `#` outside string
/// and character literals) removed and whitespace collapsed.
fn code_of(line: &str) -> String {
    let mut end = line.len();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
        } else if c == '"' || c == '\'' {
            quote = Some(c);
        } else if c == '#' {
            end = i;
            break;
        }
    }
    line[..end].split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Split the leading `label:` definitions off a statement (see [`code_of`]).
fn split_labels(code: &str) -> (Vec<&str>, &str) {
    let mut labels = Vec::new();
    let mut rest = code;
    while let Some((label, after)) = rest.split_once(':') {
        let is_label = !label.is_empty() && label.chars().all(|c| c.is_ascii_alphanumeric() || "_.$".contains(c));
        if !is_label {
            break;
        }
        labels.push(label);
        rest = after.trim_start();
    }
    (labels, rest)
}

/// 1-based numbers of the source lines whose statement contains `text`.
fn lines_containing(src: &str, text: &str) -> Vec<u32> {
    src.lines().zip(1..).filter(|(line, _)| code_of(line).contains(text)).map(|(_, n)| n).collect()
}

/// The text from the end of `open` up to the next `"`, and what follows that quote.
fn quoted_after<'a>(text: &'a str, open: &str) -> Option<(&'a str, &'a str)> {
    let start = text.find(open)? + open.len();
    let len = text[start..].find('"')?;
    Some((&text[start..start + len], &text[start + len + 1..]))
}

/// `src` with the first `from` replaced by `to`; panics if `from` is missing.
fn replace_once(src: &str, from: &str, to: &str) -> String {
    assert!(src.contains(from), "the example no longer contains {from:?}");
    src.replacen(from, to, 1)
}

/// The mnemonics of the real instructions assembled from line `line` of the main file.
fn real_instructions_of_line(program: &mips_core::Program, line: u32) -> Vec<&'static str> {
    program
        .text
        .iter()
        .filter(|e| e.loc == SourceLoc::new(0, line))
        .map(|e| mips_core::isa::decode(e.word).expect("assembled words decode").op.mnemonic())
        .collect()
}

/// loops.asm asks the student to compare a pseudo branch with the real
/// instructions it became: the number and the list it gives must match.
#[test]
fn loops_hint_describes_the_expansion_of_bgt() {
    let src = example_source("loops");
    let header = header_text(&src);
    let (statement, rest) = quoted_after(&header, "Compare the source line \"").expect("the hint quotes a source line");
    let rest = rest.strip_prefix(" with the ").expect("\"... with the <number> real instructions ...\"");
    let (number, rest) = rest.split_once(' ').unwrap();
    let count = ["one", "two", "three", "four", "five", "six"]
        .iter()
        .position(|w| *w == number)
        .map(|i| i + 1)
        .unwrap_or_else(|| panic!("{number:?} is not a number word"));
    let listed: Vec<&str> = rest
        .split_once('(')
        .and_then(|(_, r)| r.split_once(')'))
        .map(|(list, _)| list.split(", ").collect())
        .expect("the hint lists the real instructions in parentheses");

    let program = assemble(&src, &asm_options("loops", false)).unwrap();
    let lines = lines_containing(&src, statement);
    assert_eq!(lines.len(), 1, "\"{statement}\" should be on exactly one line");
    let real = real_instructions_of_line(&program, lines[0]);
    assert_eq!(real.len(), count, "\"{statement}\" became {real:?}, but the hint says {number}");
    assert_eq!(listed, real, "the real instructions the hint lists");
}

/// A hint "set a breakpoint on "<statement>"" must name a line the editor
/// accepts a breakpoint on: one holding an instruction, not only a label.
#[test]
fn breakpoint_hints_name_lines_with_instructions() {
    let mut failures = Vec::new();
    let mut hints = 0;
    for name in all_examples() {
        let src = example_source(name);
        let program = assemble(&src, &asm_options(name, name == "delay_slots")).unwrap();
        let header = header_text(&src);
        for (at, _) in header.match_indices("breakpoint") {
            // The quoted statement of this hint, unless the sentence moves on first.
            let after = &header[at..];
            let Some(open) = after.find('"') else { continue };
            if after[..open].contains(['.', ':']) {
                continue;
            }
            let Some((wanted, _)) = quoted_after(after, "\"") else { continue };
            hints += 1;
            let lines = lines_containing(&src, wanted);
            if !lines.iter().any(|&line| program.first_address_for_line(SourceLoc::new(0, line)).is_some()) {
                failures
                    .push(format!("{name}: no line containing \"{wanted}\" holds an instruction (lines {lines:?})"));
            }
        }
    }
    assert!(hints >= 6, "found only {hints} breakpoint hints; is the parser still right?");
    assert!(failures.is_empty(), "breakpoint hints the editor would refuse:\n{}", failures.join("\n"));
}

/// factorial.asm: a breakpoint on the recursive "jal fact" stops once per
/// level of each fact(n) that main computes, one frame deeper every time, and
/// the next n starts again from the top, as the header says.
#[test]
fn factorial_breakpoint_hint_matches_the_stack() {
    let mut m = load_example("factorial", false, MachineConfig::default()).unwrap();
    let program = Arc::clone(m.program.as_ref().unwrap());
    let recurse = common::sym(&m, "fact_recurse");
    let jal = program.text.iter().find(|e| e.addr > recurse && e.source == "jal fact").expect("the recursive jal").addr;
    m.breakpoints.insert(jal);
    let mut stops = Vec::new(); // (the n main is computing, $sp) at each stop
    loop {
        match m.run(EXAMPLE_CAP) {
            RunOutcome::Breakpoint(pc) => {
                assert_eq!(pc, jal);
                stops.push((common::reg(&m, "$s0"), common::reg(&m, "$sp")));
            }
            RunOutcome::Halted => break,
            other => panic!("unexpected {other:?}\n{}", common::describe(&m)),
        }
    }
    assert_eq!(m.status, Status::Halted(Halt::Exited { code: 0 }));
    // fact(n) stops in fact(n), fact(n-1), ..., fact(2), 8 bytes deeper each time.
    let first_frame = mips_core::layout::SP_INIT - 8;
    for n in 0..=12u32 {
        let sps: Vec<u32> = stops.iter().filter(|s| s.0 == n).map(|s| s.1).collect();
        let expected: Vec<u32> = (0..n.saturating_sub(1)).map(|k| first_frame - 8 * k).collect();
        assert_eq!(sps, expected, "stops while main computes {n}!");
    }
    let last = stops.iter().filter(|s| s.0 == 12).count();
    let header = header_text(&example_source("factorial"));
    for claim in [
        "each stop is one level deeper: $sp goes down by 8".to_string(),
        "the recursion starts again from the top".to_string(),
        format!("fact(12), the last call, stops {last} times"),
    ] {
        assert!(header.contains(&claim), "the breakpoint hint should say {claim:?}:\n{header}");
    }
}

/// file_io.asm: an example opened from File > Examples has never been saved,
/// so it has no folder (`working_dir` is None) and a relative file name
/// resolves against the simulator's working directory. The hint must say so.
#[test]
fn file_io_hint_covers_programs_that_were_never_saved() {
    let header = header_text(&example_source("file_io"));
    for claim in ["next to this program", "File > Save As", "working directory"] {
        assert!(header.contains(claim), "the hint should mention {claim:?}:\n{header}");
    }
}

/// bit_ops.asm's bit tricks (population count, power-of-two test) must work
/// for every 32-bit pattern, also those with bit 31 set.
#[test]
fn bit_ops_tricks_work_when_bit_31_is_set() {
    let value = 0x8765_4321u32;
    let src =
        replace_once(&example_source("bit_ops"), "li      $s0, 0x12345678", &format!("li      $s0, 0x{value:08x}"));
    let src = replace_once(&src, "li      $a1, 96", "li      $a1, 0x80000000");
    let mut m = load_source("bit_ops", &src, false, MachineConfig::default()).unwrap();
    assert_eq!(run_to_end(&mut m, EXAMPLE_CAP), End::Halted(Halt::Exited { code: 0 }), "{}", common::describe(&m));
    let console = m.console.text();
    assert!(console.contains(&format!("number of 1 bits   = {}\n", value.count_ones())), "{console}");
    // The label still says 96, but the value tested is 0x80000000: a power of two.
    assert!(console.contains("96 is a power of two? yes\n"), "{console}");
}

/// interrupts.asm's busy counter must wrap around instead of trapping:
/// started just below 2^31, it runs past 0x7fffffff without an exception.
#[test]
fn interrupts_counter_wraps_around_without_trapping() {
    let src =
        replace_once(&example_source("interrupts"), "        li      $s0, 0\n", "        li      $s0, 0x7ffffff0\n");
    let mut m = load_source("interrupts", &src, false, MachineConfig::default()).unwrap();
    assert_eq!(run_to_end(&mut m, 1_000), End::StepCap, "no key typed yet: main keeps counting");
    let count = common::reg(&m, "$s0");
    assert!((0x8000_0000..0x8000_1000).contains(&count), "the counter should have wrapped, it is 0x{count:08x}");
    m.mem.devices.push_key(b'\n');
    assert_eq!(run_to_end(&mut m, EXAMPLE_CAP), End::Halted(Halt::Exited { code: 0 }));
    assert_eq!(m.stats.exceptions, 0, "counting must never raise an exception");
    assert_eq!(m.stats.interrupts, 1, "one interrupt, for the Enter key");
    let overflows = m
        .drain_events()
        .into_iter()
        .filter(|e| matches!(e, MachineEvent::ExceptionVectored { cause: ExceptionCause::Overflow, .. }))
        .count();
    assert_eq!(overflows, 0);
}

/// Code that puts garbage into HI, LO, the FP registers `fprs` and the
/// general registers `gprs` (`$at` is used too).
fn clobber_code(gprs: &[&str], fprs: impl Iterator<Item = u32>) -> String {
    let mut code = String::from("        li      $t0, 0x7fc0dead\n        mthi    $t0\n        mtlo    $t0\n");
    for f in fprs {
        code += &format!("        mtc1    $t0, $f{f}\n");
    }
    for (i, r) in gprs.iter().enumerate() {
        code += &format!("        li      {r}, 0x0badf{i:03x}\n");
    }
    code
}

/// `src` with garbage put into every register a caller may not rely on
/// across a call, as functions.asm teaches: at the start of each function
/// called with `jal` ($v0, $v1, $t0..$t9, HI, LO, $f0..$f11, $f16..$f19, but
/// not the arguments) and again before each `jr $ra` (also $a0..$a3 and
/// $f12..$f15, but not the results $v0, $v1, $f0..$f3). A program that
/// follows the convention behaves exactly the same.
fn with_clobbered_calls(src: &str) -> String {
    const TEMPS: [&str; 10] = ["$t0", "$t1", "$t2", "$t3", "$t4", "$t5", "$t6", "$t7", "$t8", "$t9"];
    let entry_regs: Vec<&str> = ["$v0", "$v1"].into_iter().chain(TEMPS).collect();
    let return_regs: Vec<&str> = ["$a0", "$a1", "$a2", "$a3"].into_iter().chain(TEMPS).collect();
    let at_entry = clobber_code(&entry_regs, (0..12).chain(16..20));
    let at_return = clobber_code(&return_regs, 4..20);
    let functions: BTreeSet<String> = src
        .lines()
        .filter_map(|line| split_labels(&code_of(line)).1.strip_prefix("jal ").map(str::to_string))
        .collect();
    let mut out = String::new();
    for line in src.lines() {
        let code = code_of(line);
        let (labels, statement) = split_labels(&code);
        let entry = labels.iter().any(|l| functions.contains(*l));
        let ret = statement == "jr $ra";
        if !entry && !ret {
            out += line;
            out.push('\n');
            continue;
        }
        for label in &labels {
            out += &format!("{label}:\n");
        }
        if entry {
            out += &at_entry;
        }
        if ret {
            out += &at_return;
        }
        if !statement.is_empty() {
            out += &format!("        {statement}\n");
        }
    }
    out
}

/// The examples keep what they need after a call in $s registers (or
/// $f20..$f31) and copy HI/LO out first, as functions.asm teaches, instead of
/// relying on a helper happening not to touch $t, $a, $f0..$f19 or HI/LO.
#[test]
fn examples_follow_the_calling_convention() {
    let mut failures = Vec::new();
    // delay_slots.asm deliberately computes in the delay slot of "jr $ra".
    for case in GOLDEN.iter().filter(|g| !g.delay_slots) {
        let src = with_clobbered_calls(&example_source(case.name));
        if let Err(e) = run_golden_source(case, &src) {
            failures.push(format!("==== examples/{}.asm ====\n{e}", case.name));
        }
    }
    assert!(
        failures.is_empty(),
        "examples that rely on caller-saved registers or HI/LO surviving a call:\n\n{}",
        failures.join("\n\n")
    );
}

#[test]
fn clobbering_breaks_a_program_that_relies_on_temporaries() {
    let src = "main: li $t0, 5\n jal f\n move $a0, $t0\n li $v0, 1\n syscall\n li $v0, 10\n syscall\nf: jr $ra\n";
    let print = |src: &str| {
        let mut m = load_program(&Setup::default(), src);
        assert_eq!(run_to_end(&mut m, 10_000), End::Halted(Halt::Exited { code: 0 }));
        m.console.text().to_string()
    };
    assert_eq!(print(src), "5");
    assert_ne!(print(&with_clobbered_calls(src)), "5");
}

/// Every coprocessor instruction an example's "What this teaches" section
/// names (mnemonics with a '.' or a digit, such as li.s, cvt.d.s or bc1t) is
/// used by the program, so a student can find it in the Text Segment.
#[test]
fn instructions_named_in_headers_are_used() {
    let pseudo = pseudo_mnemonics();
    let mut failures = Vec::new();
    let mut named = 0;
    for name in all_examples() {
        let src = example_source(name);
        let header = header_text(&src);
        let teaches = header.split_once("What this teaches").map_or("", |(_, rest)| rest);
        let teaches = teaches.split_once("Try this in the simulator").map_or(teaches, |(t, _)| t);
        let program = assemble(&src, &asm_options(name, name == "delay_slots")).unwrap();
        let used: BTreeSet<String> = program
            .text
            .iter()
            .flat_map(|e| {
                let written = e.source.split_whitespace().next().unwrap_or_default().to_ascii_lowercase();
                let real = mips_core::isa::decode(e.word).map(|i| i.op.mnemonic().to_string()).unwrap_or_default();
                [written, real]
            })
            .collect();
        for word in teaches.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_')) {
            let word = word.trim_matches('.');
            let coprocessor = word.contains(|c: char| c == '.' || c.is_ascii_digit());
            if coprocessor && (Op::from_mnemonic(word).is_some() || pseudo.contains(&word)) {
                named += 1;
                if !used.contains(word) {
                    failures.push(format!("{name}: the header names {word}, but the program never uses it"));
                }
            }
        }
    }
    assert!(named >= 10, "found only {named} instruction names; is the parser still right?");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Renamed macro labels (`name_M<n>`) that an example header names exist in
/// the assembled program, so a student finds them in the Labels & Variables tab.
#[test]
fn renamed_macro_labels_named_in_headers_exist() {
    let mut named = 0;
    let mut failures = Vec::new();
    for name in all_examples() {
        let src = example_source(name);
        let header = header_text(&src);
        let program = assemble(&src, &asm_options(name, name == "delay_slots")).unwrap();
        for word in header.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
            let Some((base, n)) = word.rsplit_once("_M") else { continue };
            if base.is_empty() || n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            named += 1;
            if program.symbol(word).is_none() {
                let renamed: Vec<&str> =
                    program.symbols.iter().map(|s| s.name.as_str()).filter(|s| s.contains("_M")).collect();
                failures.push(format!("{name}: the header names {word}, but the labels are {renamed:?}"));
            }
        }
    }
    assert!(named >= 4, "found only {named} renamed labels; is the parser still right?");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Check `goal` before every instruction, as the GUI's Step Over (F10) and
/// Step Out (F11) do, and execute until it is reached.
fn run_to_goal(m: &mut Machine, mut goal: Goal) {
    let mut executed = 0;
    while !m.goal_reached(&mut goal) {
        let outcome = m.step();
        assert!(matches!(outcome, StepOutcome::Executed), "{outcome:?}\n{}", common::describe(m));
        executed += 1;
        assert!(executed < EXAMPLE_CAP, "the goal was never reached");
    }
}

/// Step until the next instruction is the `index`-th (0-based) one assembled from `source`.
fn step_to_source(m: &mut Machine, source: &str, index: usize) -> u32 {
    let program = Arc::clone(m.program.as_ref().unwrap());
    let addr = program.text.iter().filter(|e| e.source == source).nth(index).expect("the statement exists").addr;
    for _ in 0..EXAMPLE_CAP {
        if m.cpu.pc == addr {
            return addr;
        }
        assert!(matches!(m.step(), StepOutcome::Executed), "{}", common::describe(m));
    }
    panic!("never reached {source:?}");
}

/// factorial.asm: Step Over on main's "jal fact" computes a whole factorial
/// in one command; Step Out inside fact stops one level up, just after the
/// recursive "jal fact", with $sp back at that level's frame.
#[test]
fn factorial_step_over_and_step_out_hints_match() {
    let header = header_text(&example_source("factorial"));
    for claim in ["Step Over (F10) on the \"jal fact\" in main", "Step Out (F11) finishes only the current level"] {
        assert!(header.contains(claim), "the header should say {claim:?}:\n{header}");
    }
    let mut m = load_example("factorial", false, MachineConfig::default()).unwrap();
    // main's jal fact (the first one assembled), with n = 0, 1, 2, ...: step over it for n = 5.
    for n in 0..=5u32 {
        let call = step_to_source(&mut m, "jal fact", 0);
        assert_eq!(common::reg(&m, "$a0"), n);
        let sp = common::reg(&m, "$sp");
        let goal = m.step_over_goal().expect("jal is a call");
        run_to_goal(&mut m, goal);
        assert_eq!(m.cpu.pc, call + 4, "stopped on the instruction after the call");
        assert_eq!(common::reg(&m, "$v0"), (1..=n).product::<u32>(), "{n}! computed in one Step Over");
        assert_eq!(common::reg(&m, "$sp"), sp);
    }
    // Into fact(6): go down to the recursive call that computes 3!, enter it, then step out.
    let recursive = step_to_source(&mut m, "jal fact", 1);
    while common::reg(&m, "$a0") != 3 {
        m.step();
        step_to_source(&mut m, "jal fact", 1);
    }
    let caller_sp = common::reg(&m, "$sp");
    m.step(); // the jal: now inside fact(3)
    m.step(); // its prologue pushes a frame
    assert_eq!(common::reg(&m, "$sp"), caller_sp - 8);
    let goal = m.step_out_goal();
    run_to_goal(&mut m, goal);
    assert_eq!(m.cpu.pc, recursive + 4, "stopped just after the recursive jal fact");
    assert_eq!(common::reg(&m, "$sp"), caller_sp, "back at the frame of the level that called it");
    assert_eq!(common::reg(&m, "$v0"), 6, "3! returned to the level computing 4!");
}

/// functions.asm: Step Over on a jal in main stops on main's next line, and
/// Step Out from inside a function stops in its caller just after the jal.
#[test]
fn functions_step_over_and_step_out_hints_match() {
    let header = header_text(&example_source("functions"));
    assert!(header.contains("Step Over (F10) on a \"jal\" in main"), "{header}");
    assert!(header.contains("Step Out (F11) inside a function"), "{header}");
    let mut m = load_example("functions", false, MachineConfig::default()).unwrap();
    let call = step_to_source(&mut m, "jal sum_of_squares", 0);
    let goal = m.step_over_goal().expect("jal is a call");
    run_to_goal(&mut m, goal);
    assert_eq!(m.cpu.pc, call + 4);
    assert_eq!(common::reg(&m, "$v0"), 25, "sum_of_squares(3, 4) ran to the end");
    // Inside sum_of_squares at its second "jal square": step into square, then out of it.
    let mut m = load_example("functions", false, MachineConfig::default()).unwrap();
    let inner = step_to_source(&mut m, "jal square", 2);
    m.step();
    let goal = m.step_out_goal();
    run_to_goal(&mut m, goal);
    assert_eq!(m.cpu.pc, inner + 4, "back in sum_of_squares, just after the jal");
}

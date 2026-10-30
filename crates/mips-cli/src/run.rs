//! `mips-cli run`: assemble a program and execute it with its console on the
//! terminal, dialogs on stdin/stderr, and optional trace and reports.
//!
//! The runner steps the machine itself rather than calling `Machine::run`,
//! so that after every instruction it can move new console text and new
//! Keyboard & Display MMIO text to standard output, and print notes about
//! events (handled exceptions, file operations) exactly where they happened
//! in the program's output. Notes that repeat are coalesced.

use crate::args::{InputArg, RunArgs};
use crate::input::{self, LineSource};
use crate::{EXIT_IO, EXIT_NO_INPUT, EXIT_RUNTIME, EXIT_STEP_LIMIT, listing, report, source};
use mips_core::isa::registers::CP0_EPC;
use mips_core::layout::{EXCEPTION_HANDLER, KTEXT_BASE, RECEIVER_CONTROL, TRANSMITTER_CONTROL};
use mips_core::machine::ControlTransfer;
use mips_core::syscalls::text_to_bytes;
use mips_core::{
    ConfirmChoice, DialogResponse, ExceptionCause, Halt, IoRequest, Machine, MachineConfig, MachineEvent, MessageKind,
    Program, Status, StepOutcome,
};
use std::io::{IsTerminal, Write as _};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Instructions between two writes of the buffered output to standard output
/// (unless the buffer fills up, a note is printed or the program waits).
const BURST: u64 = 1_000_000;

/// Buffered program output is written once it reaches this size.
const OUTPUT_CHUNK: usize = 64 * 1024;

/// How many times a repeated note is printed before the repeats are only counted.
const FULL_REPEATS: u64 = 3;

/// After this many immediate repeats of the same exception (the handler
/// returned straight to the faulting instruction), explain why.
const HINT_AFTER: u64 = 100;

/// What a dialog prompt shows so people know how to press Cancel.
const CANCEL_WORD: &str = "!cancel";

/// How the run ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Finish {
    Halted(Halt),
    /// `--max-steps` instructions executed without halting.
    StepLimit,
    /// The program still waits for console input after the simulator was told
    /// that the input has ended (a safety net: the read syscalls handle the
    /// end of input themselves, see `Machine::end_input`).
    InputEnded(IoRequest),
    /// The runner itself failed (writing output, reading input, ...).
    Failed(String),
}

/// The process exit code for a finished run (see `mips-cli --help`).
pub fn exit_code(finish: &Finish) -> i32 {
    match finish {
        Finish::Halted(Halt::Exited { code }) => *code,
        Finish::Halted(Halt::DroppedOff { .. }) => 0,
        Finish::Halted(Halt::Error(_)) | Finish::InputEnded(_) => EXIT_RUNTIME,
        Finish::StepLimit => EXIT_STEP_LIMIT,
        Finish::Failed(_) => EXIT_IO,
    }
}

/// Result of one burst of execution.
enum Progress {
    Continue,
    Sleep(u32),
    NeedsInput,
    Halted,
    Stuck(Status),
}

/// Interpret a yes/no/cancel answer; `None` if it is not one.
pub fn parse_confirm(answer: &str) -> Option<ConfirmChoice> {
    match answer.trim().to_ascii_lowercase().as_str() {
        "y" | "yes" => Some(ConfirmChoice::Yes),
        "n" | "no" => Some(ConfirmChoice::No),
        "c" | "cancel" | "" | CANCEL_WORD => Some(ConfirmChoice::Cancel),
        _ => None,
    }
}

/// The answer to an input dialog: the line without its newline, or Cancel.
pub fn input_response(line: Option<&str>) -> DialogResponse {
    match line.map(|l| l.strip_suffix('\n').unwrap_or(l)) {
        None => DialogResponse::Input(None),
        Some(text) if text.trim() == CANCEL_WORD => DialogResponse::Input(None),
        Some(text) => DialogResponse::Input(Some(text.to_string())),
    }
}

fn message_label(kind: MessageKind) -> &'static str {
    match kind {
        MessageKind::Error => "error",
        MessageKind::Information => "information",
        MessageKind::Warning => "warning",
        MessageKind::Question => "question",
        MessageKind::Plain => "message",
    }
}

/// "line 12: add $t1, $t0, $t0" (with the file name for an included file)
/// for an address that holds an instruction of the program.
fn source_line(program: &Program, addr: u32) -> Option<String> {
    let e = program.text_at(addr)?;
    let file = if e.loc.file == 0 {
        String::new()
    } else {
        program.files.get(e.loc.file as usize).map(|f| format!("{} ", f.name)).unwrap_or_default()
    };
    Some(format!("{file}line {}: {}", e.loc.line, e.source))
}

/// "  at line 12: add $t1, $t0, $t0" for an address in the program.
pub fn describe_address(program: &Program, pc: u32) -> String {
    match source_line(program, pc) {
        Some(line) => format!("  at {line}"),
        None => format!("  at address 0x{pc:08x} (not an instruction of the program)"),
    }
}

/// Like [`describe_address`], but for a `pc` that holds no instruction of the
/// program and was reached by a jump (`last`, `Machine::last_transfer`):
/// "  jumped here from line 3: jr $t0", the line to look at.
pub fn describe_arrival(program: &Program, pc: u32, last: Option<ControlTransfer>) -> String {
    if program.text_at(pc).is_none()
        && let Some(line) = last.filter(|t| t.target == pc).and_then(|t| source_line(program, t.from))
    {
        return format!("  jumped here from {line}");
    }
    describe_address(program, pc)
}

/// The machine configuration for `mips-cli run` with `args`; `interactive`:
/// a person types the input at a terminal.
pub fn machine_config(args: &RunArgs, interactive: bool) -> MachineConfig {
    MachineConfig {
        delay_slots: args.delay_slots,
        start_at_main: args.start_at_main,
        self_modifying_code: args.self_modifying,
        // Undo is a GUI feature; recording it would only slow the CLI down.
        // (It also lets the runner take the console text it has written.)
        history_limit: 0,
        // A terminal already shows what the user types; otherwise echo it so
        // the transcript on standard output is complete (unless --no-echo).
        echo_input: args.echo && !interactive,
        random_seed: args.seed,
        program_args: args.program_args.clone(),
        working_dir: std::env::current_dir().ok(),
        ..MachineConfig::default()
    }
}

/// Prepare a loaded machine for streaming its output to standard output
/// (after `load`, which resets the devices): the console keeps everything
/// until the runner has taken it ([`unlimited_console`]), and the display
/// records every character the program writes, for
/// [`ProgramOutput::take_display`].
fn stream_output(machine: &mut Machine) {
    unlimited_console(&mut machine.console);
    machine.mem.devices.capture_output(true);
}

/// Let `console` keep all text instead of its usual newest 4 MiB, so text is
/// never dropped before the runner takes it (one write syscall can print up
/// to 16 MiB). Memory stays bounded because the runner discards what it has
/// taken after every step.
fn unlimited_console(console: &mut mips_core::io::Console) {
    console.set_limit(usize::MAX);
}

/// The program's standard output (console text and MMIO display text),
/// buffered and written in the order the program produced it.
#[derive(Debug, Default)]
struct ProgramOutput {
    buf: Vec<u8>,
    /// `Console::len()` once the runner took the console's text.
    console_seen: usize,
    /// The last byte of program output was a newline (or there was none),
    /// or a line was printed on standard error since: on a terminal that
    /// shows both, the cursor is at the start of a line.
    fresh_line: bool,
    /// Bytes the console dropped before the runner could take them.
    lost: usize,
    /// The first failure to write standard output.
    error: Option<String>,
}

impl ProgramOutput {
    fn new() -> Self {
        Self { fresh_line: true, ..Self::default() }
    }

    fn push(&mut self, bytes: &[u8]) {
        if let Some(&last) = bytes.last() {
            self.buf.extend_from_slice(bytes);
            self.fresh_line = last == b'\n';
        }
    }

    /// Take the text `console` gained since the last call, by logical
    /// position (`Console::len` counts every byte ever printed, also the ones
    /// the console no longer keeps), then let the console drop it: the CLI
    /// keeps no undo history, so the text need not stay in memory however
    /// much the program prints. The runner makes the console keep everything
    /// it has not taken ([`unlimited_console`]), so nothing is lost even when
    /// one write syscall prints more than the console's usual 4 MiB; text the
    /// console did drop before it could be taken is counted in `lost`.
    fn take_console(&mut self, console: &mut mips_core::io::Console) {
        let len = console.len();
        if len == self.console_seen {
            return;
        }
        if len > self.console_seen {
            let dropped = console.dropped_bytes();
            if self.console_seen < dropped {
                self.lost += dropped - self.console_seen;
            }
            self.push(console.text_since(self.console_seen).as_bytes());
        }
        console.discard_before(len);
        self.console_seen = len;
    }

    /// Take the characters the program wrote to the MMIO display since the
    /// last call (captured by `Devices::capture_output`, in order; form feeds
    /// are passed on as the byte the program wrote). Each byte is a Latin-1
    /// character, written to standard output as UTF-8.
    fn take_display(&mut self, devices: &mut mips_core::mmio::Devices) {
        if devices.has_output() {
            let text: String = devices.take_output().into_iter().map(char::from).collect();
            self.push(text.as_bytes());
        }
    }

    /// Write the buffered output to standard output.
    fn flush(&mut self) -> Result<(), Finish> {
        if let Some(e) = &self.error {
            return Err(Finish::Failed(e.clone()));
        }
        if self.buf.is_empty() {
            return Ok(());
        }
        let mut out = std::io::stdout().lock();
        let result = out.write_all(&self.buf).and_then(|_| out.flush());
        self.buf.clear();
        result.map_err(|e| {
            let message = format!("cannot write to standard output: {e}");
            self.error = Some(message.clone());
            Finish::Failed(message)
        })
    }
}

/// A note about a runtime event, compared to coalesce repeats.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Note {
    /// A handled exception or interrupt (`MachineEvent::ExceptionVectored`).
    Exception { cause: ExceptionCause, pc: u32, message: String },
    /// `MachineEvent::Info`, e.g. about a file operation.
    Info(String),
}

impl Note {
    /// The note as printed.
    fn text(&self) -> String {
        match self {
            Note::Exception { cause, pc, message } => format!(
                "[{}] {} at 0x{pc:08x}: {message} (handled by the kernel handler at 0x{EXCEPTION_HANDLER:08x})",
                Self::tag(*cause),
                cause.mnemonic()
            ),
            Note::Info(text) => format!("[info] {text}"),
        }
    }

    /// The line that sums up `hidden` repeats that were not printed.
    fn summary(&self, hidden: u64) -> String {
        let times = format!("{hidden} more time{}", if hidden == 1 { "" } else { "s" });
        match self {
            Note::Exception { cause, pc, .. } => {
                format!("[{}] {} at 0x{pc:08x} happened {times} (not shown)", Self::tag(*cause), cause.mnemonic())
            }
            Note::Info(_) => format!("[info] the note above was repeated {times} (not shown)"),
        }
    }

    fn tag(cause: ExceptionCause) -> &'static str {
        if cause == ExceptionCause::Interrupt { "interrupt" } else { "exception" }
    }
}

/// Notes about runtime events on standard error. Consecutive identical notes
/// are printed [`FULL_REPEATS`] times; further repeats are counted and summed
/// up in one line when a different note arrives or the run ends.
#[derive(Debug, Default)]
struct Notes {
    /// The last note printed.
    last: Option<Note>,
    /// Occurrences of `last` so far.
    count: u64,
    /// Occurrences of `last` that were not printed.
    hidden: u64,
    /// Consecutive occurrences of `last` (an exception) with at most one
    /// step outside the kernel in between: the handler returned to the
    /// instruction that raised it, which raised it again.
    immediate: u64,
    /// The explanation for `immediate` repeats has been printed.
    hinted: bool,
}

/// The explanation for an exception that the handler keeps returning to.
fn repeat_hint(cause: ExceptionCause, pc: u32) -> String {
    if cause == ExceptionCause::Interrupt {
        "note: this interrupt is taken again as soon as the handler returns, because nothing acknowledges it: \
         the handler must read the key from the receiver data register (0xffff0004) for a keyboard interrupt, \
         or write the transmitter data or control register for a display interrupt"
            .to_string()
    } else {
        format!(
            "note: the handler returns to the instruction that caused the exception (EPC = 0x{pc:08x}), so it \
             happens again at once; add 4 to EPC before eret to continue with the next instruction \
             (mfc0 $k0, $14 / addiu $k0, $k0, 4 / mtc0 $k0, $14)"
        )
    }
}

struct Runner<'a> {
    machine: Machine,
    program: Arc<Program>,
    args: &'a RunArgs,
    input: LineSource,
    out: ProgramOutput,
    notes: Notes,
    /// Steps counted against `--max-steps`.
    steps: u64,
    /// Steps begun outside the kernel since the last exception note.
    user_steps: u64,
    /// Standard output and standard error are both terminals (presumably
    /// the same one), so a note must not start in the middle of a line.
    shared_terminal: bool,
}

impl Runner<'_> {
    fn execute(&mut self) -> Finish {
        loop {
            if self.steps >= self.args.max_steps {
                return Finish::StepLimit;
            }
            let progress = self.burst();
            if let Err(f) = self.out.flush() {
                return f;
            }
            match progress {
                Progress::Continue => {}
                Progress::Sleep(ms) => std::thread::sleep(Duration::from_millis(ms as u64)),
                Progress::NeedsInput => {
                    if let Err(f) = self.answer_request() {
                        return f;
                    }
                }
                Progress::Halted => {
                    return match &self.machine.status {
                        Status::Halted(h) => Finish::Halted(h.clone()),
                        other => Finish::Failed(format!("the simulator reported a halt but its status is {other:?}")),
                    };
                }
                Progress::Stuck(Status::Halted(h)) => return Finish::Halted(h),
                Progress::Stuck(Status::WaitingForInput(_)) => {
                    if let Err(f) = self.answer_request() {
                        return f;
                    }
                }
                Progress::Stuck(other) => return Finish::Failed(format!("the program cannot run (status {other:?})")),
            }
        }
    }

    /// Run up to [`BURST`] steps (within `--max-steps`), handling the output
    /// and events of each step before the next one.
    fn burst(&mut self) -> Progress {
        let budget = (self.args.max_steps - self.steps).min(BURST);
        let mut ran = 0;
        while ran < budget {
            let pc = self.machine.cpu.pc;
            let word = if self.args.trace { self.machine.mem.peek_u32(pc) } else { 0 };
            let before = self.machine.stats.instructions;
            let outcome = self.machine.step();
            let executed = self.machine.stats.instructions > before;
            if executed || matches!(outcome, StepOutcome::ExceptionTaken(_)) {
                ran += 1;
                self.steps += 1;
                if pc < KTEXT_BASE {
                    self.user_steps += 1;
                }
                if self.args.trace {
                    self.trace_step(&outcome, executed, pc, word);
                }
            }
            // Cheap checks first: most steps print nothing.
            if self.machine.console.len() != self.out.console_seen {
                self.out.take_console(&mut self.machine.console);
                if self.out.lost > 0 {
                    let lost = std::mem::take(&mut self.out.lost);
                    self.stderr_line(&format!(
                        "warning: {lost} bytes of the program's output were lost (a single syscall printed \
                         more than the console keeps)"
                    ));
                }
            }
            // One step changes the console or the display, never both, so
            // taking both after every step keeps them in order.
            if self.machine.mem.devices.has_output() {
                self.out.take_display(&mut self.machine.mem.devices);
            }
            if !self.machine.events.is_empty() {
                self.report_events();
            }
            if (self.out.buf.len() >= OUTPUT_CHUNK || self.out.error.is_some()) && self.out.flush().is_err() {
                // `execute` reports the failure.
                return Progress::Continue;
            }
            match outcome {
                StepOutcome::Executed | StepOutcome::ExceptionTaken(_) => {}
                StepOutcome::Sleep(ms) => return Progress::Sleep(ms),
                StepOutcome::NeedsInput => return Progress::NeedsInput,
                StepOutcome::Halted => return Progress::Halted,
                StepOutcome::NotRunnable => return Progress::Stuck(self.machine.status.clone()),
            }
        }
        Progress::Continue
    }

    /// The `--trace` line for the step at `pc` that ended with `outcome`.
    fn trace_step(&mut self, outcome: &StepOutcome, executed: bool, pc: u32, word: u32) {
        let line = match *outcome {
            // Nothing ran: the step took an interrupt instead, or the fetch at
            // `pc` itself failed (a misaligned or reserved PC), so the word
            // there is no instruction worth showing.
            StepOutcome::ExceptionTaken(cause) if !executed => {
                let handler = format!("jumping to the handler at 0x{EXCEPTION_HANDLER:08x}");
                if cause == ExceptionCause::Interrupt {
                    let epc = self.machine.cpu.cp0[CP0_EPC];
                    format!("[trace] interrupt: {handler} (EPC = 0x{epc:08x})")
                } else {
                    format!("[trace] fetch error ({}) at 0x{pc:08x}: nothing executed; {handler}", cause.mnemonic())
                }
            }
            _ => listing::trace_line(&self.program, pc, word),
        };
        // Earlier output first, so the trace interleaves correctly.
        self.stderr_line(&line);
    }

    /// Prepare to print on standard error: write the program's output so far
    /// (so a terminal shows both in order) and, on a shared terminal, end
    /// the program's unfinished line.
    fn begin_stderr(&mut self) {
        // A failure is reported when the run stops.
        let _ = self.out.flush();
        if self.shared_terminal && !self.out.fresh_line {
            eprintln!();
        }
    }

    /// Print one line on standard error, in order with the program's output.
    fn stderr_line(&mut self, text: &str) {
        self.begin_stderr();
        eprintln!("{text}");
        self.out.fresh_line = true;
    }

    fn report_events(&mut self) {
        for event in self.machine.drain_events() {
            let (note, immediate) = match event {
                MachineEvent::ExceptionVectored { cause, pc, message } => {
                    // At most the faulting instruction itself ran outside the
                    // kernel since the last exception.
                    let immediate = std::mem::take(&mut self.user_steps) <= 1;
                    (Note::Exception { cause, pc, message }, immediate)
                }
                MachineEvent::Info(text) => (Note::Info(text), false),
                // The final status is reported once, after the run.
                MachineEvent::Halted(_) => continue,
                // Division by zero is silent in MARS, so the CLI says nothing either.
                MachineEvent::DivByZero { .. } => continue,
            };
            if !self.args.quiet {
                self.note(note, immediate);
            }
        }
    }

    /// Print (or count) one note; see [`Notes`].
    fn note(&mut self, note: Note, immediate: bool) {
        if self.notes.last.as_ref() != Some(&note) {
            self.finish_repeats();
            self.stderr_line(&note.text());
            self.notes = Notes { last: Some(note), count: 1, ..Notes::default() };
            return;
        }
        self.notes.count += 1;
        if self.notes.count <= FULL_REPEATS {
            self.stderr_line(&note.text());
        } else {
            self.notes.hidden += 1;
        }
        if let Note::Exception { cause, pc, .. } = note {
            self.notes.immediate = if immediate { self.notes.immediate + 1 } else { 0 };
            if self.notes.immediate >= HINT_AFTER && !self.notes.hinted {
                self.notes.hinted = true;
                self.stderr_line(&repeat_hint(cause, pc));
            }
        }
    }

    /// Print the summary of the repeats of the last note that were not shown.
    fn finish_repeats(&mut self) {
        let hidden = std::mem::take(&mut self.notes.hidden);
        if let Some(note) = &self.notes.last
            && hidden > 0
        {
            let line = note.summary(hidden);
            self.stderr_line(&line);
        }
    }

    fn next_line(&mut self) -> Result<Option<String>, Finish> {
        self.out.flush()?;
        let line =
            self.input.next_line().map_err(|e| Finish::Failed(format!("cannot read {}: {e}", self.input.origin())))?;
        if self.input.is_interactive() {
            // The person pressed Enter.
            self.out.fresh_line = true;
        }
        Ok(line)
    }

    /// Show the scripted answer after its prompt (a typed one is already visible).
    fn echo_answer(&mut self, line: Option<&str>) {
        if !self.input.is_interactive() {
            match line {
                Some(l) => eprint!("{l}"),
                None => eprintln!("(end of input: Cancel)"),
            }
        }
        self.out.fresh_line = true;
    }

    fn answer_request(&mut self) -> Result<(), Finish> {
        let Some(request) = self.machine.pending_request().cloned() else {
            return Ok(());
        };
        if request.is_console() {
            return match self.next_line()? {
                Some(line) => {
                    self.machine.push_input(&line);
                    Ok(())
                }
                // The input source is exhausted and can never deliver more
                // (scripted text, a pipe or a file, or end-of-file typed at a
                // terminal): tell the simulator, so the read runs again and
                // sees the end of input. `read` on fd 0 then returns 0,
                // read_string stores "", and the other reads stop the program
                // with an "end of input" runtime error instead of blocking.
                None if !self.machine.files.stdin_eof() => {
                    self.machine.end_input();
                    Ok(())
                }
                // Already at end of input and still asked: give up.
                None => Err(Finish::InputEnded(request)),
            };
        }
        let response = self.dialog(&request)?;
        self.machine.respond_dialog(response);
        Ok(())
    }

    fn dialog(&mut self, request: &IoRequest) -> Result<DialogResponse, Finish> {
        let hint = if self.input.is_interactive() { format!(" ({CANCEL_WORD} = Cancel)") } else { String::new() };
        match request {
            IoRequest::Confirm { message } => loop {
                self.begin_stderr();
                eprint!("[dialog] {message} [y]es / [n]o / [c]ancel: ");
                let line = self.next_line()?;
                self.echo_answer(line.as_deref());
                let Some(line) = line else {
                    return Ok(DialogResponse::Confirm(ConfirmChoice::Cancel));
                };
                match parse_confirm(&line) {
                    Some(choice) => return Ok(DialogResponse::Confirm(choice)),
                    None if self.input.is_interactive() => eprintln!("Please answer y, n or c."),
                    None => {
                        eprintln!("[dialog] `{}` is not y, n or c: treated as Cancel", line.trim());
                        return Ok(DialogResponse::Confirm(ConfirmChoice::Cancel));
                    }
                }
            },
            IoRequest::InputInt { message }
            | IoRequest::InputFloat { message }
            | IoRequest::InputDouble { message }
            | IoRequest::InputString { message, .. } => {
                self.begin_stderr();
                eprint!("[dialog] {message}{hint} ");
                let line = self.next_line()?;
                self.echo_answer(line.as_deref());
                Ok(input_response(line.as_deref()))
            }
            IoRequest::Message { message, kind } => {
                self.stderr_line(&format!("[{}] {message}", message_label(*kind)));
                Ok(DialogResponse::Ack)
            }
            IoRequest::MessageValue { message, value } => {
                self.stderr_line(&format!("[message] {message}{value}"));
                Ok(DialogResponse::Ack)
            }
            console => Err(Finish::Failed(format!("unexpected console request {console:?} in a dialog"))),
        }
    }

    /// Print a line on standard error, starting on a fresh line if the
    /// program's output (on the same terminal) did not end with a newline.
    fn status_line(&mut self, text: &str) {
        self.stderr_line(text);
    }

    /// Why a program that hit the step limit may be waiting forever: it keeps
    /// polling the MMIO keyboard and no key is left to give it.
    fn keyboard_note(&self) -> Option<String> {
        let polls = self
            .machine
            .trace
            .iter()
            .any(|r| r.mem.is_some_and(|a| !a.store && (RECEIVER_CONTROL..TRANSMITTER_CONTROL).contains(&a.addr)));
        if !polls || self.machine.mem.devices.pending_keys() > 0 {
            return None;
        }
        Some(if self.args.keys.is_some() {
            "note: the program keeps reading the MMIO keyboard (0xffff0000) for another key, and it has read \
             every key given with --keys; give it more keys with --keys TEXT"
                .to_string()
        } else {
            "note: the program keeps reading the MMIO keyboard (0xffff0000) for a key; give it keys with \
             --keys TEXT, e.g. --keys \"hello\\n\" (\\n is Enter)"
                .to_string()
        })
    }

    fn report(&mut self, finish: &Finish, elapsed: Duration) {
        let pc = self.machine.cpu.pc;
        match finish {
            Finish::Halted(Halt::Exited { code }) => {
                if !self.args.quiet {
                    self.status_line(&format!("-- program finished (exit code {code}) --"));
                }
            }
            Finish::Halted(Halt::DroppedOff { pc }) => {
                if !self.args.quiet {
                    self.status_line(&format!(
                        "-- program finished: execution ran past the last instruction (0x{pc:08x}); \
                         end with syscall 10 to exit cleanly --"
                    ));
                }
            }
            Finish::Halted(Halt::Error(e)) => {
                self.status_line(&format!("error: {e}"));
                eprintln!("{}", describe_arrival(&self.program, e.pc, self.machine.last_transfer()));
                // The simulator's hint is front-end neutral; name the switch.
                if !self.args.self_modifying && e.message.contains("self-modifying code") {
                    eprintln!("note: --self-modifying turns on self-modifying code");
                }
            }
            Finish::StepLimit => {
                self.status_line(&format!(
                    "error: stopped after {} instructions (the --max-steps limit); the program may be stuck in a loop",
                    self.args.max_steps
                ));
                eprintln!("{}", describe_arrival(&self.program, pc, self.machine.last_transfer()));
                if let Some(note) = self.keyboard_note() {
                    eprintln!("{note}");
                }
            }
            Finish::InputEnded(request) => {
                let text = format!(
                    "error: the program is waiting for input ({}), but {} has no more",
                    request.prompt().to_lowercase(),
                    self.input.origin()
                );
                self.status_line(&text);
            }
            Finish::Failed(message) => self.status_line(&format!("error: {message}")),
        }
        if self.args.regs {
            eprint!("{}", report::registers(&self.machine.cpu));
        }
        if self.args.stats {
            eprint!("{}", report::statistics(&self.machine.stats, elapsed));
        }
    }
}

/// Run `mips-cli run` and return the process exit code.
pub fn run(args: &RunArgs) -> i32 {
    let program = match source::assemble_file(&args.file, args.delay_slots, args.allow_pseudo, !args.quiet) {
        Ok(p) => Arc::new(p),
        Err(code) => return code,
    };
    let input = match &args.input {
        Some(InputArg::Text(text)) => LineSource::from_text(&input::unescape(text), "--input"),
        Some(InputArg::File(path)) => match input::read_input_file(path) {
            Ok(text) => LineSource::from_text(&input::file_text(&text), "the input file"),
            Err(msg) => {
                eprintln!("error: {msg}");
                return EXIT_NO_INPUT;
            }
        },
        None => LineSource::stdin(),
    };
    let mut machine = Machine::new(machine_config(args, input.is_interactive()));
    machine.load(Arc::clone(&program));
    stream_output(&mut machine);
    // Keys for the MMIO keyboard, one Latin-1 byte per character; they
    // reach the receiver one at a time as the program reads them.
    if let Some(keys) = &args.keys {
        for key in text_to_bytes(&input::unescape(keys)) {
            machine.mem.devices.push_key(key);
        }
    }

    let mut runner = Runner {
        machine,
        program,
        args,
        input,
        out: ProgramOutput::new(),
        notes: Notes::default(),
        steps: 0,
        user_steps: 0,
        shared_terminal: std::io::stdout().is_terminal() && std::io::stderr().is_terminal(),
    };
    let started = Instant::now();
    let finish = runner.execute();
    let elapsed = started.elapsed();
    // `execute` flushes after every burst, so this only matters as a safety
    // net. After a failure (typically a failed write to standard output,
    // which `report` prints) another attempt would only add a second error.
    if !matches!(finish, Finish::Failed(_))
        && let Err(Finish::Failed(msg)) = runner.out.flush()
    {
        eprintln!("error: {msg}");
    }
    if !matches!(finish, Finish::Failed(_)) {
        runner.finish_repeats();
    }
    runner.report(&finish, elapsed);
    exit_code(&finish)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::RuntimeError;
    use mips_core::SourceLoc;
    use mips_core::io::Console;
    use mips_core::layout::TRANSMITTER_DATA;
    use mips_core::mmio::{Devices, FORM_FEED};
    use mips_core::program::TextEntry;
    use std::path::PathBuf;

    #[test]
    fn exit_codes_follow_the_documented_table() {
        assert_eq!(exit_code(&Finish::Halted(Halt::Exited { code: 0 })), 0);
        assert_eq!(exit_code(&Finish::Halted(Halt::Exited { code: 42 })), 42);
        assert_eq!(exit_code(&Finish::Halted(Halt::DroppedOff { pc: 0x0040_0010 })), 0);
        let err = RuntimeError { pc: 0, cause: None, bad_addr: None, message: "x".into() };
        assert_eq!(exit_code(&Finish::Halted(Halt::Error(err))), EXIT_RUNTIME);
        assert_eq!(exit_code(&Finish::InputEnded(IoRequest::ReadInt)), EXIT_RUNTIME);
        assert_eq!(exit_code(&Finish::StepLimit), EXIT_STEP_LIMIT);
        assert_eq!(exit_code(&Finish::Failed("x".into())), EXIT_IO);
    }

    #[test]
    fn confirm_answers() {
        assert_eq!(parse_confirm("y\n"), Some(ConfirmChoice::Yes));
        assert_eq!(parse_confirm(" YES "), Some(ConfirmChoice::Yes));
        assert_eq!(parse_confirm("n"), Some(ConfirmChoice::No));
        assert_eq!(parse_confirm("c"), Some(ConfirmChoice::Cancel));
        assert_eq!(parse_confirm("\n"), Some(ConfirmChoice::Cancel));
        assert_eq!(parse_confirm("!cancel"), Some(ConfirmChoice::Cancel));
        assert_eq!(parse_confirm("maybe"), None);
    }

    #[test]
    fn input_dialog_answers() {
        assert_eq!(input_response(Some("Ada\n")), DialogResponse::Input(Some("Ada".into())));
        assert_eq!(input_response(Some("\n")), DialogResponse::Input(Some(String::new())));
        assert_eq!(input_response(Some(" !cancel \n")), DialogResponse::Input(None));
        assert_eq!(input_response(None), DialogResponse::Input(None));
        assert_eq!(input_response(Some("  12 ")), DialogResponse::Input(Some("  12 ".into())));
    }

    #[test]
    fn addresses_are_described_by_source_line() {
        let program = Program {
            text: vec![TextEntry {
                addr: 0x0040_0000,
                word: 0,
                loc: SourceLoc::new(0, 7),
                source: "nop".into(),
                expansion_index: 0,
                expansion_len: 1,
            }],
            ..Program::default()
        };
        assert_eq!(describe_address(&program, 0x0040_0000), "  at line 7: nop");
        assert!(describe_address(&program, 0x1001_0000).contains("0x10010000"));
        // A jump to a place without an instruction: the line of the jump.
        let jump = ControlTransfer { from: 0x0040_0000, word: 0, target: 0x1001_0000 };
        assert_eq!(describe_arrival(&program, 0x1001_0000, Some(jump)), "  jumped here from line 7: nop");
        assert!(describe_arrival(&program, 0x1001_0004, Some(jump)).contains("0x10010004"), "another target");
        assert_eq!(describe_arrival(&program, 0x0040_0000, Some(jump)), "  at line 7: nop");
        assert!(describe_arrival(&program, 0x1001_0000, None).contains("not an instruction"));
    }

    #[test]
    fn message_labels() {
        assert_eq!(message_label(MessageKind::Warning), "warning");
        assert_eq!(message_label(MessageKind::Plain), "message");
    }

    #[test]
    fn the_configuration_carries_the_program_arguments() {
        let mut args = match crate::args::parse(&["run".to_string(), "p.asm".to_string()]) {
            Ok(crate::args::Command::Run(r)) => r,
            other => panic!("{other:?}"),
        };
        args.program_args = vec!["one".into(), "two words".into()];
        let config = machine_config(&args, false);
        assert_eq!(config.program_args, ["one", "two words"]);
        assert_eq!(config.history_limit, 0, "the runner relies on having no undo history");
        assert!(config.echo_input);
        assert!(!machine_config(&args, true).echo_input, "a terminal already shows the typing");
        assert_eq!(args.file, PathBuf::from("p.asm"));
    }

    #[test]
    fn console_text_is_taken_once_and_not_kept() {
        let mut out = ProgramOutput::new();
        let mut console = Console::default();
        unlimited_console(&mut console);
        console.print("Hello");
        out.take_console(&mut console);
        assert_eq!(out.buf, b"Hello");
        assert!(!out.fresh_line);
        assert_eq!(console.text(), "", "the console does not keep text that was written out");
        assert_eq!(console.len(), 5, "positions stay logical");
        out.take_console(&mut console);
        assert_eq!(out.buf, b"Hello", "nothing new");
        console.print(", world\n");
        out.take_console(&mut console);
        assert_eq!(out.buf, b"Hello, world\n");
        assert!(out.fresh_line);
        assert_eq!(out.lost, 0);
    }

    #[test]
    fn one_print_larger_than_the_usual_console_limit_is_taken_whole() {
        // One write syscall can print up to 16 MiB; the console normally keeps 4 MiB.
        let mut out = ProgramOutput::new();
        let mut console = Console::default();
        unlimited_console(&mut console);
        console.print("start\n");
        out.take_console(&mut console);
        let big = "0123456789abcdef".repeat(400_000); // 6.4 MB
        console.print(&big);
        out.take_console(&mut console);
        assert_eq!(out.lost, 0);
        assert_eq!(out.buf.len(), 6 + big.len());
        assert!(out.buf.ends_with(big.as_bytes()));
        assert_eq!(console.text(), "", "and then dropped from memory");
        assert_eq!(console.len(), 6 + big.len());
        // Without the runner's setting the console keeps only its newest text:
        // what it dropped before it was taken is counted as lost.
        let mut out = ProgramOutput::new();
        let mut console = Console::default();
        console.print(&big);
        out.take_console(&mut console);
        assert!(out.lost > 0 && out.lost + out.buf.len() == big.len(), "{} + {}", out.lost, out.buf.len());
    }

    #[test]
    fn display_text_is_taken_with_form_feeds() {
        let mut out = ProgramOutput::new();
        let mut devices = Devices::default();
        devices.capture_output(true);
        devices.write(TRANSMITTER_DATA, u32::from(b'H'));
        out.take_display(&mut devices);
        assert_eq!(out.buf, b"H");
        // A form feed clears the display; the stream gets the byte itself.
        devices.tick();
        devices.write(TRANSMITTER_DATA, u32::from(FORM_FEED));
        out.take_display(&mut devices);
        assert_eq!(out.buf, b"H\x0c");
        // Nothing new was written: nothing more is taken.
        devices.tick();
        out.take_display(&mut devices);
        assert_eq!(out.buf, b"H\x0c");
        // Latin-1 bytes show as their characters (UTF-8 on standard output).
        devices.write(TRANSMITTER_DATA, 0xE9);
        out.take_display(&mut devices);
        assert!(out.buf.ends_with("é".as_bytes()));
        // More than the display keeps (64 KiB) between two takes is not lost either.
        for _ in 0..100_000 {
            devices.write(TRANSMITTER_DATA, u32::from(b'x'));
        }
        out.take_display(&mut devices);
        assert!(out.buf.ends_with(&[b'x'; 100_000]));
    }

    #[test]
    fn notes_and_their_repeat_summaries() {
        let ov = Note::Exception { cause: ExceptionCause::Overflow, pc: 0x0040_0008, message: "overflow".into() };
        assert_eq!(ov.text(), "[exception] Ov at 0x00400008: overflow (handled by the kernel handler at 0x80000180)");
        assert_eq!(ov.summary(1), "[exception] Ov at 0x00400008 happened 1 more time (not shown)");
        let int = Note::Exception { cause: ExceptionCause::Interrupt, pc: 0x0040_0010, message: "key".into() };
        assert!(int.text().starts_with("[interrupt] "), "{}", int.text());
        let info = Note::Info("open: opened \"x\"".into());
        assert_eq!(info.text(), "[info] open: opened \"x\"");
        assert_eq!(info.summary(12), "[info] the note above was repeated 12 more times (not shown)");
        assert_ne!(
            ov,
            Note::Exception { cause: ExceptionCause::Overflow, pc: 0x0040_000c, message: "overflow".into() }
        );
        assert!(repeat_hint(ExceptionCause::Overflow, 0x0040_0008).contains("add 4 to EPC"));
        assert!(repeat_hint(ExceptionCause::Overflow, 0x0040_0008).contains("0x00400008"));
        assert!(repeat_hint(ExceptionCause::Interrupt, 0).contains("0xffff0004"));
    }
}

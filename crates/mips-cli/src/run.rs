//! `mips-cli run`: assemble a program and execute it with its console on the
//! terminal, dialogs on stdin/stderr, and optional trace and reports.

use crate::args::{InputArg, RunArgs};
use crate::input::{self, LineSource};
use crate::{EXIT_IO, EXIT_NO_INPUT, EXIT_RUNTIME, EXIT_STEP_LIMIT, listing, report, source};
use mips_core::isa::registers::CP0_EPC;
use mips_core::layout::EXCEPTION_HANDLER;
use mips_core::{
    ConfirmChoice, DialogResponse, ExceptionCause, Halt, IoRequest, Machine, MachineConfig, MachineEvent, MessageKind,
    Program, RunOutcome, Status, StepOutcome,
};
use std::io::{IsTerminal, Write as _};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Instructions per `Machine::run` call when not tracing.
const BURST: u64 = 1_000_000;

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

/// "  at line 12: add $t1, $t0, $t0" for an address in the program.
pub fn describe_address(program: &Program, pc: u32) -> String {
    match program.text_at(pc) {
        Some(e) => {
            let file = if e.loc.file == 0 {
                String::new()
            } else {
                program.files.get(e.loc.file as usize).map(|f| format!("{} ", f.name)).unwrap_or_default()
            };
            format!("  at {file}line {}: {}", e.loc.line, e.source)
        }
        None => format!("  at address 0x{pc:08x} (not an instruction of the program)"),
    }
}

struct Runner<'a> {
    machine: Machine,
    program: Arc<Program>,
    args: &'a RunArgs,
    input: LineSource,
    /// Bytes of the console already written to standard output.
    printed: usize,
    /// Steps counted against `--max-steps`.
    steps: u64,
    stdout_is_terminal: bool,
}

impl Runner<'_> {
    fn execute(&mut self) -> Finish {
        loop {
            if self.steps >= self.args.max_steps {
                return Finish::StepLimit;
            }
            let progress = if self.args.trace { self.traced_step() } else { self.burst() };
            if let Err(f) = self.flush_console() {
                return f;
            }
            self.report_events();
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

    fn burst(&mut self) -> Progress {
        let budget = (self.args.max_steps - self.steps).min(BURST);
        let before = self.machine.stats.instructions;
        let outcome = self.machine.run(budget);
        self.steps += match outcome {
            RunOutcome::Budget => budget,
            _ => self.machine.stats.instructions - before,
        };
        match outcome {
            RunOutcome::Budget | RunOutcome::Breakpoint(_) => Progress::Continue,
            RunOutcome::Sleep(ms) => Progress::Sleep(ms),
            RunOutcome::NeedsInput => Progress::NeedsInput,
            RunOutcome::Halted => Progress::Halted,
            RunOutcome::NotRunnable => Progress::Stuck(self.machine.status.clone()),
        }
    }

    fn traced_step(&mut self) -> Progress {
        let pc = self.machine.cpu.pc;
        let word = self.machine.mem.peek_u32(pc);
        let before = self.machine.stats.instructions;
        let outcome = self.machine.step();
        let executed = self.machine.stats.instructions > before;
        if executed || matches!(outcome, StepOutcome::ExceptionTaken(_)) {
            self.steps += 1;
            // Earlier output first, so the trace interleaves correctly.
            let _ = std::io::stdout().flush();
            match outcome {
                // Nothing ran: the step took an interrupt instead, or the
                // fetch at `pc` itself failed (a misaligned or reserved PC),
                // so the word there is no instruction worth showing.
                StepOutcome::ExceptionTaken(cause) if !executed => {
                    let handler = format!("jumping to the handler at 0x{EXCEPTION_HANDLER:08x}");
                    if cause == ExceptionCause::Interrupt {
                        let epc = self.machine.cpu.cp0[CP0_EPC];
                        eprintln!("[trace] interrupt: {handler} (EPC = 0x{epc:08x})");
                    } else {
                        eprintln!(
                            "[trace] fetch error ({}) at 0x{pc:08x}: nothing executed; {handler}",
                            cause.mnemonic()
                        );
                    }
                }
                _ => eprintln!("{}", listing::trace_line(&self.program, pc, word)),
            }
        }
        match outcome {
            StepOutcome::Executed | StepOutcome::ExceptionTaken(_) => Progress::Continue,
            StepOutcome::Sleep(ms) => Progress::Sleep(ms),
            StepOutcome::NeedsInput => Progress::NeedsInput,
            StepOutcome::Halted => Progress::Halted,
            StepOutcome::NotRunnable => Progress::Stuck(self.machine.status.clone()),
        }
    }

    /// Write any new console text to standard output.
    fn flush_console(&mut self) -> Result<(), Finish> {
        let text = self.machine.console.text();
        if text.len() <= self.printed {
            return Ok(());
        }
        let mut out = std::io::stdout().lock();
        out.write_all(&text.as_bytes()[self.printed..])
            .and_then(|_| out.flush())
            .map_err(|e| Finish::Failed(format!("cannot write to standard output: {e}")))?;
        self.printed = text.len();
        Ok(())
    }

    fn report_events(&mut self) {
        for event in self.machine.drain_events() {
            if self.args.quiet {
                continue;
            }
            match event {
                MachineEvent::ExceptionVectored { cause, pc, message } => {
                    let what = if cause == ExceptionCause::Interrupt { "interrupt" } else { "exception" };
                    eprintln!(
                        "[{what}] {} at 0x{pc:08x}: {message} (handled by the kernel handler at 0x{EXCEPTION_HANDLER:08x})",
                        cause.mnemonic()
                    );
                }
                MachineEvent::Info(text) => eprintln!("[info] {text}"),
                // The final status is reported once, after the run.
                MachineEvent::Halted(_) => {}
            }
        }
    }

    fn next_line(&mut self) -> Result<Option<String>, Finish> {
        let _ = std::io::stdout().flush();
        self.input.next_line().map_err(|e| Finish::Failed(format!("cannot read {}: {e}", self.input.origin())))
    }

    /// Show the scripted answer after its prompt (a typed one is already visible).
    fn echo_answer(&self, line: Option<&str>) {
        if !self.input.is_interactive() {
            match line {
                Some(l) => eprint!("{l}"),
                None => eprintln!("(end of input: Cancel)"),
            }
        }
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
                eprint!("[dialog] {message}{hint} ");
                let line = self.next_line()?;
                self.echo_answer(line.as_deref());
                Ok(input_response(line.as_deref()))
            }
            IoRequest::Message { message, kind } => {
                eprintln!("[{}] {message}", message_label(*kind));
                Ok(DialogResponse::Ack)
            }
            IoRequest::MessageValue { message, value } => {
                eprintln!("[message] {message}{value}");
                Ok(DialogResponse::Ack)
            }
            console => Err(Finish::Failed(format!("unexpected console request {console:?} in a dialog"))),
        }
    }

    /// Print a line on standard error, starting on a fresh line if the
    /// program's output (on the same terminal) did not end with a newline.
    fn status_line(&self, text: &str) {
        let console = self.machine.console.text();
        if self.stdout_is_terminal && !console.is_empty() && !console.ends_with('\n') {
            eprintln!();
        }
        eprintln!("{text}");
    }

    fn report(&self, finish: &Finish, elapsed: Duration) {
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
                eprintln!("{}", describe_address(&self.program, e.pc));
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
                eprintln!("{}", describe_address(&self.program, pc));
            }
            Finish::InputEnded(request) => {
                self.status_line(&format!(
                    "error: the program is waiting for input ({}), but {} has no more",
                    request.prompt().to_lowercase(),
                    self.input.origin()
                ));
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
        Some(InputArg::File(path)) => match source::read_text_file(path) {
            Ok(text) => LineSource::from_text(&input::file_text(&text), "the input file"),
            Err(msg) => {
                eprintln!("error: {msg}");
                return EXIT_NO_INPUT;
            }
        },
        None => LineSource::stdin(),
    };
    let config = MachineConfig {
        delay_slots: args.delay_slots,
        start_at_main: args.start_at_main,
        self_modifying_code: args.self_modifying,
        // Undo is a GUI feature; recording it would only slow the CLI down.
        history_limit: 0,
        // A terminal already shows what the user types; otherwise echo it so
        // the transcript on standard output is complete (unless --no-echo).
        echo_input: args.echo && !input.is_interactive(),
        random_seed: args.seed,
        working_dir: std::env::current_dir().ok(),
        ..MachineConfig::default()
    };
    let mut machine = Machine::new(config);
    machine.load(Arc::clone(&program));

    let mut runner = Runner {
        machine,
        program,
        args,
        input,
        printed: 0,
        steps: 0,
        stdout_is_terminal: std::io::stdout().is_terminal(),
    };
    let started = Instant::now();
    let finish = runner.execute();
    let elapsed = started.elapsed();
    // `execute` flushes after every burst, so this only matters as a safety
    // net. After a failure (typically a failed write to standard output,
    // which `report` prints) another attempt would only add a second error.
    if !matches!(finish, Finish::Failed(_))
        && let Err(Finish::Failed(msg)) = runner.flush_console()
    {
        eprintln!("error: {msg}");
    }
    runner.report(&finish, elapsed);
    exit_code(&finish)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::RuntimeError;
    use mips_core::SourceLoc;
    use mips_core::program::TextEntry;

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
    }

    #[test]
    fn message_labels() {
        assert_eq!(message_label(MessageKind::Warning), "warning");
        assert_eq!(message_label(MessageKind::Plain), "message");
    }
}

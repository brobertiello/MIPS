//! Wording of the messages the shell writes to the Messages panel and the
//! status bar. Kept separate (and pure) so the phrasing is tested and
//! consistent: messages must be specific and friendly for beginners.

use crate::panels::LogKind;
use crate::run_loop::group_thousands;
use mips_core::exceptions::ExceptionCause;
use mips_core::{Diagnostic, Halt, IoRequest, Program, SourceLoc};

/// Name of source file `index` given the known file names (index 0 = main file).
pub fn file_name(names: &[String], index: u16) -> String {
    names.get(index as usize).cloned().unwrap_or_else(|| format!("included file #{index}"))
}

/// `hello.asm:12:5: message` (column omitted when unknown).
pub fn format_diagnostic(d: &Diagnostic, names: &[String]) -> String {
    let file = file_name(names, d.loc.file);
    match d.column {
        Some(col) => format!("{file}:{}:{col}: {}", d.loc.line, d.message),
        None => format!("{file}:{}: {}", d.loc.line, d.message),
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", group_thousands(n as u64), if n == 1 { one } else { many })
}

/// Log line after a successful assembly.
#[cfg(test)]
pub fn assemble_success(program: &Program, name: &str) -> String {
    assemble_success_with(program, name, program.diagnostics.len())
}

/// [`assemble_success`] naming `warnings` warnings: the Report's count (the
/// assembler's plus the unused-label lints, WA §2.4), so the log line agrees
/// with the Report, the listing strip and the status bar (R89).
pub fn assemble_success_with(program: &Program, name: &str, warnings: usize) -> String {
    let words = program.instruction_count();
    let mut text = format!(
        "Assembled {name}: {} ({} bytes) and {} of data",
        plural(words, "instruction word", "instruction words"),
        group_thousands(words as u64 * 4),
        plural(program.data_size(), "byte", "bytes"),
    );
    if warnings > 0 {
        text.push_str(&format!(", with {}", plural(warnings, "warning", "warnings")));
    }
    text.push_str(". Press F5 to run or F7 to step.");
    text
}

/// Log line when assembly fails.
pub fn assemble_failure(name: &str, errors: usize, warnings: usize) -> String {
    let mut text = format!("Assembly of {name} failed with {}", plural(errors.max(1), "error", "errors"));
    if warnings > 0 {
        text.push_str(&format!(" and {}", plural(warnings, "warning", "warnings")));
    }
    text.push_str(". Click a message to jump to its line.");
    text
}

/// `0x00400010 (line 12: add $t0, $t1, $t2)`, or just the address when it
/// is not an assembled instruction.
pub fn describe_addr(program: Option<&Program>, addr: u32) -> String {
    match program.and_then(|p| p.text_at(addr).map(|e| (p, e))) {
        Some((p, e)) => {
            let line = if e.loc.file == 0 {
                format!("line {}", e.loc.line)
            } else {
                let names: Vec<String> = p.files.iter().map(|f| f.name.clone()).collect();
                format!("{} line {}", file_name(&names, e.loc.file), e.loc.line)
            };
            if e.source.is_empty() {
                format!("0x{addr:08x} ({line})")
            } else {
                format!("0x{addr:08x} ({line}: {})", e.source)
            }
        }
        None => format!("0x{addr:08x}"),
    }
}

/// Message for an exception that was handled by the program's kernel handler.
pub fn exception_message(cause: ExceptionCause, pc: u32, message: &str) -> String {
    format!(
        "Exception at 0x{pc:08x}: {message} [{} - {}]. Execution continues in the exception handler at 0x80000180.",
        cause.mnemonic(),
        cause.description()
    )
}

/// Kind and text of the log line for a halt.
pub fn halt_message(halt: &Halt) -> (LogKind, String) {
    match halt {
        Halt::Exited { code: 0 } => (LogKind::Success, "Program finished normally (exit code 0).".to_string()),
        Halt::Exited { code } => (LogKind::Warning, format!("Program finished with exit code {code}.")),
        Halt::DroppedOff { pc } => (
            LogKind::Success,
            format!(
                "Program finished: execution ran past the last instruction (PC = 0x{pc:08x}). Tip: end your \
                 program with syscall 10 (exit) instead."
            ),
        ),
        Halt::Error(e) => (LogKind::Error, e.to_string()),
    }
}

/// Source location to attach to a halt message (the faulting instruction).
pub fn halt_location(halt: &Halt, program: Option<&Program>) -> Option<SourceLoc> {
    match halt {
        Halt::Error(e) => program?.text_at(e.pc).map(|t| t.loc),
        _ => None,
    }
}

/// Status-bar note when the program starts waiting for console input.
pub fn input_wait_note(req: &IoRequest) -> String {
    match req {
        // read_char takes the first key typed; an Enter would be the next read's input.
        IoRequest::ReadChar => "Waiting for input: press a key in the Console (it is sent immediately).".to_string(),
        _ => format!("Waiting for input: {} in the Console, then press Enter.", req.prompt().to_lowercase()),
    }
}

/// Warning when an export uses a loaded program whose source has changed
/// since (exports never reassemble: that would reset the program).
/// `machine_state`: the export shows memory or registers.
pub fn stale_export_warning(machine_state: bool) -> &'static str {
    if machine_state {
        "The source changed since it was last assembled: the export shows the loaded (previously assembled) \
         program as it is now. Press F3 to assemble your changes (that resets the program)."
    } else {
        "The source changed since it was last assembled: the export uses the loaded (previously assembled) \
         program. Press F3 first if your changes should be in it."
    }
}

/// Message when a source line has no instruction to break on.
pub fn no_code_on_line(line: u32) -> String {
    format!("Line {line} has no instruction - breakpoints go on instructions, not labels, comments or directives.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::RuntimeError;
    use mips_core::layout::TEXT_BASE;
    use mips_core::program::{SourceFile, TextEntry};

    fn names() -> Vec<String> {
        vec!["main.asm".into(), "lib.asm".into()]
    }

    fn program() -> Program {
        Program {
            files: vec![
                SourceFile { name: "main.asm".into(), path: None },
                SourceFile { name: "lib.asm".into(), path: None },
            ],
            text: vec![
                TextEntry {
                    addr: TEXT_BASE,
                    word: 0,
                    loc: SourceLoc::new(0, 12),
                    source: "add $t0, $t1, $t2".into(),
                    expansion_index: 0,
                    expansion_len: 1,
                },
                TextEntry {
                    addr: TEXT_BASE + 4,
                    word: 0,
                    loc: SourceLoc::new(1, 3),
                    source: "nop".into(),
                    expansion_index: 0,
                    expansion_len: 1,
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn diagnostics_name_file_line_and_column() {
        let d = Diagnostic::error(SourceLoc::new(0, 12), "unknown instruction 'ad'").at_column(9);
        assert_eq!(format_diagnostic(&d, &names()), "main.asm:12:9: unknown instruction 'ad'");
        let d = Diagnostic::warning(SourceLoc::new(1, 3), "label never used");
        assert_eq!(format_diagnostic(&d, &names()), "lib.asm:3: label never used");
        let d = Diagnostic::error(SourceLoc::new(5, 1), "x");
        assert_eq!(format_diagnostic(&d, &names()), "included file #5:1: x");
    }

    #[test]
    fn assembly_summaries() {
        let mut p = program();
        p.data.push(mips_core::program::DataChunk { addr: 0x1001_0000, bytes: vec![0; 15] });
        assert_eq!(
            assemble_success(&p, "main.asm"),
            "Assembled main.asm: 2 instruction words (8 bytes) and 15 bytes of data. Press F5 to run or F7 to step."
        );
        p.diagnostics.push(Diagnostic::warning(SourceLoc::new(0, 1), "w"));
        assert!(assemble_success(&p, "m").contains("with 1 warning."));
        assert_eq!(
            assemble_failure("main.asm", 1, 0),
            "Assembly of main.asm failed with 1 error. Click a message to jump to its line."
        );
        assert!(assemble_failure("m", 3, 2).contains("3 errors and 2 warnings"));
    }

    #[test]
    fn addresses_with_source() {
        let p = program();
        assert_eq!(describe_addr(Some(&p), TEXT_BASE), "0x00400000 (line 12: add $t0, $t1, $t2)");
        assert_eq!(describe_addr(Some(&p), TEXT_BASE + 4), "0x00400004 (lib.asm line 3: nop)");
        assert_eq!(describe_addr(Some(&p), 0x1234), "0x00001234");
        assert_eq!(describe_addr(None, TEXT_BASE), "0x00400000");
    }

    #[test]
    fn halts_and_exceptions() {
        assert_eq!(halt_message(&Halt::Exited { code: 0 }).0, LogKind::Success);
        let (kind, text) = halt_message(&Halt::Exited { code: 2 });
        assert_eq!(kind, LogKind::Warning);
        assert!(text.contains("exit code 2"));
        assert!(halt_message(&Halt::DroppedOff { pc: 0x0040_0008 }).1.contains("0x00400008"));
        let err = RuntimeError {
            pc: TEXT_BASE,
            cause: Some(ExceptionCause::Overflow),
            bad_addr: None,
            message: "arithmetic overflow".into(),
        };
        let halt = Halt::Error(err);
        let (kind, text) = halt_message(&halt);
        assert_eq!(kind, LogKind::Error);
        assert!(text.contains("arithmetic overflow"), "{text}");
        assert_eq!(halt_location(&halt, Some(&program())), Some(SourceLoc::new(0, 12)));
        assert_eq!(halt_location(&Halt::Exited { code: 0 }, Some(&program())), None);
        let ex = exception_message(ExceptionCause::AddressLoad, 0x0040_0010, "address 0x1 is not aligned");
        assert!(ex.contains("0x00400010") && ex.contains("AdEL") && ex.contains("0x80000180"), "{ex}");
    }

    #[test]
    fn notes() {
        assert_eq!(
            input_wait_note(&IoRequest::ReadInt),
            "Waiting for input: enter an integer in the Console, then press Enter."
        );
        let char_note = input_wait_note(&IoRequest::ReadChar);
        assert_eq!(char_note, "Waiting for input: press a key in the Console (it is sent immediately).");
        assert!(!char_note.contains("Enter"), "read_char takes the key itself: an Enter would be extra input");
        assert_eq!(
            no_code_on_line(7),
            "Line 7 has no instruction - breakpoints go on instructions, not labels, comments or directives."
        );
    }
}

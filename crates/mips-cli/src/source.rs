//! Reading and assembling a source file, and the `asm` command.

use crate::args::{AsmArgs, AsmFormat};
use crate::listing;
use crate::{EXIT_ASSEMBLY, EXIT_IO, EXIT_NO_INPUT};
use mips_core::assembler::assemble_report;
use mips_core::program::SourceFile;
use mips_core::{AsmOptions, Diagnostic, Program};
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Read a text file, tolerating a UTF-8 byte-order mark and invalid UTF-8.
pub fn read_text_file(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
    let text = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("warning: `{}` is not valid UTF-8; unreadable bytes were replaced", path.display());
            String::from_utf8_lossy(e.as_bytes()).into_owned()
        }
    };
    Ok(without_bom(text))
}

fn without_bom(text: String) -> String {
    text.strip_prefix('\u{feff}').map(str::to_string).unwrap_or(text)
}

/// The files of one assembly, to name and quote them in diagnostics: index =
/// `SourceLoc::file`, 0 being the main file.
struct SourceTexts<'a> {
    files: &'a [SourceFile],
    main_name: &'a str,
    /// Each file's text: the main one is known, `.include`d ones are read
    /// again when a diagnostic first needs them (`None` if unreadable).
    texts: Vec<Option<Option<String>>>,
}

impl<'a> SourceTexts<'a> {
    fn new(files: &'a [SourceFile], main_name: &'a str, main_text: &str) -> Self {
        let mut texts = vec![None; files.len().max(1)];
        texts[0] = Some(Some(main_text.to_string()));
        Self { files, main_name, texts }
    }

    /// The diagnostic in the "file:line:col: ..." form with its source line.
    fn format(&mut self, d: &Diagnostic) -> String {
        let index = d.loc.file as usize;
        let name = if index == 0 {
            self.main_name.to_string()
        } else {
            match self.files.get(index) {
                Some(file) => file.name.clone(),
                // Not expected: the assembler lists every file it read.
                None => format!("{} (included file #{index})", self.main_name),
            }
        };
        if index >= self.texts.len() {
            return listing::format_diagnostic(d, &name, None);
        }
        let files = self.files;
        let text = self.texts[index].get_or_insert_with(|| {
            let path = files.get(index)?.path.as_ref()?;
            let bytes = std::fs::read(path).ok()?;
            Some(without_bom(String::from_utf8_lossy(&bytes).into_owned()))
        });
        listing::format_diagnostic(d, &name, text.as_deref())
    }
}

/// Whether `d` is the assembler's "pseudo-instruction ... not allowed" error.
fn is_pseudo_not_allowed(d: &Diagnostic) -> bool {
    d.is_error() && d.message.starts_with("pseudo-instruction ") && d.message.contains(" not allowed")
}

/// Assembler options for `path`: its file name for messages and its folder
/// for `.include`.
pub fn asm_options(path: &Path, delay_slots: bool, allow_pseudo: bool) -> AsmOptions {
    let file_name =
        path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
    let base_dir = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    AsmOptions { allow_pseudo, delay_slots, file_name, base_dir: Some(base_dir) }
}

/// Read and assemble `path`, printing diagnostics to standard error.
/// On failure returns the process exit code to use.
pub fn assemble_file(path: &Path, delay_slots: bool, allow_pseudo: bool, show_warnings: bool) -> Result<Program, i32> {
    let source = read_text_file(path).map_err(|msg| {
        eprintln!("error: {msg}");
        EXIT_NO_INPUT
    })?;
    let opts = asm_options(path, delay_slots, allow_pseudo);
    // Unlike `assemble`, the report keeps the file list when assembly fails,
    // so errors in `.include`d files can name those files.
    let report = assemble_report(&source, &opts);
    let mut texts = SourceTexts::new(&report.files, &opts.file_name, &source);
    match report.program {
        Some(program) => {
            if show_warnings {
                for d in &program.diagnostics {
                    eprintln!("{}", texts.format(d));
                }
            }
            Ok(program)
        }
        None => {
            for d in &report.diagnostics {
                eprintln!("{}", texts.format(d));
            }
            if !allow_pseudo && report.diagnostics.iter().any(is_pseudo_not_allowed) {
                // The assembler's hint refers to the app's settings.
                eprintln!("note: --no-pseudo is on; remove it to allow pseudo-instructions");
            }
            let errors = report.diagnostics.iter().filter(|d| d.is_error()).count().max(1);
            let plural = if errors == 1 { "" } else { "s" };
            eprintln!("assembly of `{}` failed with {errors} error{plural}", opts.file_name);
            Err(EXIT_ASSEMBLY)
        }
    }
}

/// `mips-cli asm`: print the machine code in the requested format.
pub fn asm(args: &AsmArgs) -> i32 {
    let program = match assemble_file(&args.file, args.delay_slots, args.allow_pseudo, true) {
        Ok(p) => p,
        Err(code) => return code,
    };
    let text = match args.format {
        AsmFormat::Hex | AsmFormat::Bin => {
            if listing::has_kernel_text(&program) {
                eprintln!("note: kernel (.ktext) words are not included; use --format listing to see them");
            }
            for (first, last) in listing::text_gaps(&program) {
                eprintln!(
                    "note: .text has no code at 0x{first:08x}-0x{last:08x}; zero words fill the gap so that \
                     every word stays at its address"
                );
            }
            let lines =
                if args.format == AsmFormat::Hex { listing::hex_lines(&program) } else { listing::bin_lines(&program) };
            lines.iter().map(|l| format!("{l}\n")).collect::<String>()
        }
        AsmFormat::Listing => listing::listing(&program),
    };
    let mut stdout = std::io::stdout().lock();
    match stdout.write_all(text.as_bytes()).and_then(|_| stdout.flush()) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: cannot write to standard output: {e}");
            EXIT_IO
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_use_the_file_name_and_folder() {
        let opts = asm_options(Path::new("examples/hello.asm"), true, false);
        assert_eq!(opts.file_name, "hello.asm");
        assert_eq!(opts.base_dir, Some(PathBuf::from("examples")));
        assert!(opts.delay_slots && !opts.allow_pseudo);
        assert_eq!(asm_options(Path::new("x.asm"), false, true).base_dir, Some(PathBuf::from(".")));
    }

    #[test]
    fn reading_files() {
        let dir = std::env::temp_dir().join(format!("mips-cli-read-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bom = dir.join("bom.asm");
        std::fs::write(&bom, "\u{feff}main: nop\n").unwrap();
        assert_eq!(read_text_file(&bom).unwrap(), "main: nop\n");
        let latin1 = dir.join("latin1.asm");
        std::fs::write(&latin1, b"# caf\xe9\nnop\n").unwrap();
        assert!(read_text_file(&latin1).unwrap().ends_with("\nnop\n"));
        let missing = read_text_file(&dir.join("missing.asm")).unwrap_err();
        assert!(missing.starts_with("cannot read `"), "{missing}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

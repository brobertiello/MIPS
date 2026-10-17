//! Reading and assembling a source file, and the `asm` command.

use crate::args::{AsmArgs, AsmFormat};
use crate::listing;
use crate::{EXIT_ASSEMBLY, EXIT_IO, EXIT_NO_INPUT};
use mips_core::assembler::assemble_report;
use mips_core::layout::TEXT_BASE;
use mips_core::program::SourceFile;
use mips_core::syscalls::{TextEncoding, decode_text};
use mips_core::{AsmOptions, Diagnostic, Program};
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Zero fill (in words) above which `asm` warns that the image is mostly
/// padding: 1 MiB of memory.
const LARGE_FILL_WORDS: u64 = (1 << 20) / 4;

/// Read a text file, whatever editor saved it: UTF-8 with or without a
/// byte-order mark, UTF-16 with a byte-order mark (PowerShell 5.1's `>`,
/// Notepad's "Unicode"; converted, with a note), or bytes that are not UTF-8
/// (replaced, with a warning). See `mips_core::syscalls::decode_text`. Text
/// with NUL characters is UTF-16 without a byte-order mark: the assembler
/// reports that itself ("this file looks like UTF-16 text"), so there is no
/// warning about replaced bytes then.
pub fn read_text_file(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
    let decoded = decode_text(&bytes);
    if decoded.encoding != TextEncoding::Utf8 {
        eprintln!(
            "note: `{}` is saved as {}; it was converted (save it as UTF-8 to avoid this note)",
            path.display(),
            decoded.encoding.describe()
        );
    }
    if decoded.replaced && !decoded.text.contains('\0') {
        eprintln!(
            "warning: `{}` is not valid {}; unreadable bytes were replaced",
            path.display(),
            decoded.encoding.describe()
        );
    }
    Ok(decoded.text)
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
            Some(decode_text(&bytes).text)
        });
        listing::format_diagnostic(d, &name, text.as_deref())
    }
}

/// Whether `d` is an error that pseudo-instructions would avoid: every such
/// assembler message says "turn on pseudo-instructions".
fn is_pseudo_not_allowed(d: &Diagnostic) -> bool {
    d.is_error() && d.message.contains("turn on pseudo-instructions")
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
    // It names `.include`d files by their path relative to the main file's
    // folder (`a/util.asm`), so files with the same name are told apart.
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
                // Hints say "turn on pseudo-instructions"; on the CLI that means dropping --no-pseudo.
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
    let mut stdout = std::io::BufWriter::new(std::io::stdout().lock());
    let written = match args.format {
        AsmFormat::Hex | AsmFormat::Bin => {
            image_notes(&program);
            // Streamed: a far `.text` address makes a long image, but the
            // memory used stays small.
            listing::write_image(&mut stdout, &program, args.format == AsmFormat::Bin)
        }
        AsmFormat::Listing => stdout.write_all(listing::listing(&program).as_bytes()),
    };
    match written.and_then(|_| stdout.flush()) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: cannot write to standard output: {e}");
            EXIT_IO
        }
    }
}

/// The notes (on standard error) about what a hex/bin image leaves out or adds.
fn image_notes(program: &Program) {
    if listing::has_kernel_text(program) {
        eprintln!("note: kernel (.ktext) words are not included; use --format listing to see them");
    }
    for (first, last) in listing::text_gaps(program) {
        if first == TEXT_BASE {
            eprintln!(
                "note: the code starts at 0x{:08x}; zero words fill 0x{first:08x}-0x{last:08x} so that line i \
                 is the word at 0x{TEXT_BASE:08x} + 4*i",
                last.wrapping_add(1)
            );
        } else {
            eprintln!(
                "note: .text has no code at 0x{first:08x}-0x{last:08x}; zero words fill the gap so that \
                 every word stays at its address"
            );
        }
    }
    let fill = listing::fill_words(program);
    if fill > LARGE_FILL_WORDS {
        eprintln!(
            "warning: the image is mostly padding: {fill} zero words ({:.1} MiB of memory); --format listing \
             shows the code without it",
            fill as f64 * 4.0 / f64::from(1 << 20)
        );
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
        // Windows PowerShell 5.1 `echo ... > prog.asm` writes UTF-16 LE.
        let utf16 = dir.join("utf16.asm");
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend("main: li $v0, 10\r\n".encode_utf16().flat_map(u16::to_le_bytes));
        std::fs::write(&utf16, bytes).unwrap();
        assert_eq!(read_text_file(&utf16).unwrap(), "main: li $v0, 10\r\n");
        // Without the byte-order mark it is read as it is: the NULs make the
        // assembler report the UTF-16 text itself.
        let nuls = dir.join("utf16-no-bom.asm");
        std::fs::write(&nuls, "é\n".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>()).unwrap();
        assert!(read_text_file(&nuls).unwrap().contains('\0'));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hints_about_pseudo_instructions_are_recognised() {
        use mips_core::SourceLoc;
        for message in [
            "pseudo-instruction 'li' not allowed (turn on pseudo-instructions)",
            "offset 40000 does not fit in 16 bits (-32768 to 32767); turn on pseudo-instructions to use 32-bit \
             addresses",
        ] {
            assert!(is_pseudo_not_allowed(&Diagnostic::error(SourceLoc::new(0, 1), message)), "{message}");
        }
        assert!(!is_pseudo_not_allowed(&Diagnostic::error(SourceLoc::new(0, 1), "unknown instruction 'lii'")));
        let warning = Diagnostic::warning(SourceLoc::new(0, 1), "turn on pseudo-instructions");
        assert!(!is_pseudo_not_allowed(&warning), "only errors");
    }
}

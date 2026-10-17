//! Source-file handling: reading and writing assembly files (encoding and
//! line endings), file-dialog filters, the new-file template, and small text
//! helpers used by the shell.

use mips_core::IoRequest;
use mips_core::syscalls::{TextEncoding, decode_text};
use std::io;
use std::path::{Path, PathBuf};

/// File extensions offered in open/save dialogs.
pub const ASM_EXTENSIONS: [&str; 3] = ["asm", "s", "mips"];

/// Name of the file-type filter for assembly sources.
pub const ASM_FILTER_NAME: &str = "MIPS assembly (*.asm, *.s, *.mips)";

/// Contents of File ▸ New.
pub const NEW_FILE_TEMPLATE: &str = "\
# New MIPS program
#
# Write your program below, then press F3 to assemble,
# F5 to run or F7 to step one instruction at a time.

        .data
# Put your variables here, for example:
# msg:    .asciiz \"Hello!\\n\"

        .text
        .globl main
main:
        # Your code goes here.

        li      $v0, 10         # syscall 10: exit
        syscall
";

/// The line terminator a file used, so it can be written back the same way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LineEnding {
    /// `\n` (Unix, and how the editor stores text).
    #[default]
    Lf,
    /// `\r\n` (Windows).
    CrLf,
}

/// A decoded source file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceText {
    /// The text with `\n` line endings and no byte-order mark.
    pub text: String,
    /// Line ending to use when saving.
    pub line_ending: LineEnding,
    /// Some bytes were not valid characters and were replaced with `�`.
    pub lossy: bool,
    /// How the file was stored. Saving always writes UTF-8.
    pub encoding: TextEncoding,
}

impl SourceText {
    /// The warning to log when the file is opened, if any: it was converted
    /// from UTF-16, it looks like UTF-16 without a byte-order mark (the
    /// assembler reports that as an error), or bytes were replaced.
    pub fn open_warning(&self, name: &str) -> Option<String> {
        if self.encoding != TextEncoding::Utf8 {
            let replaced =
                if self.lossy { " Some characters could not be read and are shown as \u{FFFD}." } else { "" };
            Some(format!(
                "{name} was saved as {}; it was converted and will be saved as UTF-8.{replaced}",
                self.encoding.describe()
            ))
        } else if self.text.contains('\0') {
            Some(format!(
                "{name} looks like UTF-16 text (it contains NUL characters); save it as UTF-8 or ASCII, for \
                 example with Save As in a text editor."
            ))
        } else if self.lossy {
            Some(format!(
                "{name} contains bytes that are not valid UTF-8 text; they are shown as \u{FFFD}. Saving will \
                 write them that way."
            ))
        } else {
            None
        }
    }
}

/// Decode file bytes as editors save them (`mips_core::syscalls::decode_text`:
/// UTF-8 with or without a byte-order mark, or UTF-16 with one; invalid
/// sequences replaced), and normalise `\r\n` / lone `\r` to `\n`.
pub fn decode_source(bytes: &[u8]) -> SourceText {
    let decoded = decode_text(bytes);
    let raw = decoded.text;
    let crlf = raw.matches("\r\n").count();
    let lf = raw.matches('\n').count();
    let line_ending = if crlf > 0 && crlf * 2 >= lf { LineEnding::CrLf } else { LineEnding::Lf };
    let text = if raw.contains('\r') { raw.replace("\r\n", "\n").replace('\r', "\n") } else { raw };
    SourceText { text, line_ending, lossy: decoded.replaced, encoding: decoded.encoding }
}

/// Encode editor text for saving with the given line ending.
pub fn encode_source(text: &str, line_ending: LineEnding) -> Vec<u8> {
    match line_ending {
        LineEnding::Lf => text.as_bytes().to_vec(),
        LineEnding::CrLf => text.replace("\r\n", "\n").replace('\n', "\r\n").into_bytes(),
    }
}

/// Read and decode a source file.
pub fn read_source(path: &Path) -> io::Result<SourceText> {
    Ok(decode_source(&std::fs::read(path)?))
}

/// Write `bytes` to `path` safely: write a temporary file next to it, then
/// rename it over the original, so a failed save never truncates the file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let file_name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let mut tmp_name = file_name.to_os_string();
    tmp_name.push(".tmp-save");
    let tmp = path.with_file_name(tmp_name);
    std::fs::write(&tmp, bytes)?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(_) => {
            // Some file systems refuse to rename over an existing file; fall back to a direct write.
            let _ = std::fs::remove_file(&tmp);
            std::fs::write(path, bytes)
        }
    }
}

/// Write editor text to a source file.
pub fn write_source(path: &Path, text: &str, line_ending: LineEnding) -> io::Result<()> {
    write_atomic(path, &encode_source(text, line_ending))
}

/// Add `.asm` when the user typed a file name without an extension.
pub fn with_default_extension(path: PathBuf, default_ext: &str) -> PathBuf {
    if path.extension().is_some() { path } else { path.with_extension(default_ext) }
}

/// Whether a path looks like an assembly source file (for drag and drop).
pub fn is_asm_path(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| ASM_EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// File name of a path for display, e.g. `hello.asm`.
pub fn display_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

/// File stem used for suggested export names (`hello` for `hello.asm`).
pub fn stem(name: &str) -> String {
    let s = Path::new(name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if s.is_empty() { "program".to_string() } else { s }
}

/// Friendly description of an I/O error.
pub fn describe_io_error(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => "the file does not exist (it may have been moved or deleted)".to_string(),
        io::ErrorKind::PermissionDenied => "permission denied (the file may be read-only or in use)".to_string(),
        _ => e.to_string(),
    }
}

/// What to append to the input buffer for text submitted in the console.
///
/// A line read gets its newline. When the program is waiting for a single
/// character (syscall 12) the text is delivered exactly as given: the console
/// sends each typed key on its own (and `"\n"` for Enter), so no newline is
/// left behind for the next read.
pub fn input_for_request(request: Option<&IoRequest>, text: &str) -> String {
    match request {
        Some(IoRequest::ReadChar) => text.to_string(),
        _ => format!("{text}\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_bom_crlf_and_invalid_utf8() {
        let s = decode_source(b"\xEF\xBB\xBFli $t0, 1\r\nsyscall\r\n");
        assert_eq!(s.text, "li $t0, 1\nsyscall\n");
        assert_eq!(s.line_ending, LineEnding::CrLf);
        assert!(!s.lossy);
        let s = decode_source(b"a\nb\n");
        assert_eq!(s.line_ending, LineEnding::Lf);
        let s = decode_source(b"a\rb");
        assert_eq!(s.text, "a\nb");
        let s = decode_source(b"# caf\xe9\n");
        assert!(s.lossy);
        assert!(s.text.starts_with("# caf"));
        assert!(s.open_warning("x.asm").unwrap().contains("not valid UTF-8"));
        assert_eq!(decode_source(b"nop\n").open_warning("x.asm"), None);
    }

    #[test]
    fn decodes_utf16_with_a_byte_order_mark() {
        // What Windows PowerShell 5.1's `echo ... > prog.asm` writes.
        let source = "main:   li $v0, 10\r\n        syscall # café\r\n";
        let mut le = vec![0xFF, 0xFE];
        le.extend(source.encode_utf16().flat_map(u16::to_le_bytes));
        let s = decode_source(&le);
        assert_eq!(s.text, "main:   li $v0, 10\n        syscall # café\n");
        assert_eq!((s.encoding, s.line_ending, s.lossy), (TextEncoding::Utf16Le, LineEnding::CrLf, false));
        let warning = s.open_warning("prog.asm").unwrap();
        assert!(warning.contains("prog.asm was saved as UTF-16 (little-endian)"), "{warning}");
        assert!(warning.contains("will be saved as UTF-8"), "{warning}");
        let mut be = vec![0xFE, 0xFF];
        be.extend(source.encode_utf16().flat_map(u16::to_be_bytes));
        assert_eq!(decode_source(&be).text, s.text);
        // Saving writes UTF-8.
        assert_eq!(encode_source(&s.text, s.line_ending), source.as_bytes());
        // Without the mark it stays as read (the assembler reports UTF-16 text).
        let s = decode_source(&le[2..]);
        assert_eq!(s.encoding, TextEncoding::Utf8);
        assert!(s.open_warning("w.asm").unwrap().contains("looks like UTF-16 text"));
    }

    #[test]
    fn encodes_line_endings() {
        assert_eq!(encode_source("a\nb\n", LineEnding::Lf), b"a\nb\n");
        assert_eq!(encode_source("a\nb\n", LineEnding::CrLf), b"a\r\nb\r\n");
        // Never doubles carriage returns.
        assert_eq!(encode_source("a\r\nb", LineEnding::CrLf), b"a\r\nb");
        let round = decode_source(&encode_source("x\ny\n", LineEnding::CrLf));
        assert_eq!(round.text, "x\ny\n");
        assert_eq!(round.line_ending, LineEnding::CrLf);
    }

    #[test]
    fn writes_and_reads_files() {
        let dir = std::env::temp_dir().join(format!("mips-gui-files-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prog.asm");
        write_source(&path, "li $v0, 10\nsyscall\n", LineEnding::CrLf).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"li $v0, 10\r\nsyscall\r\n");
        // Overwriting works and leaves no temporary file behind.
        write_source(&path, "nop\n", LineEnding::Lf).unwrap();
        let back = read_source(&path).unwrap();
        assert_eq!(back.text, "nop\n");
        assert!(!dir.join("prog.asm.tmp-save").exists());
        let missing = read_source(&dir.join("missing.asm")).unwrap_err();
        assert!(describe_io_error(&missing).contains("does not exist"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn path_helpers() {
        assert_eq!(with_default_extension(PathBuf::from("a/prog"), "asm"), PathBuf::from("a/prog.asm"));
        assert_eq!(with_default_extension(PathBuf::from("prog.s"), "asm"), PathBuf::from("prog.s"));
        assert!(is_asm_path(Path::new("x/Hello.ASM")));
        assert!(is_asm_path(Path::new("x.mips")));
        assert!(!is_asm_path(Path::new("notes.txt")));
        assert!(!is_asm_path(Path::new("asm")));
        assert_eq!(display_name(Path::new("dir/hello.asm")), "hello.asm");
        assert_eq!(stem("hello.asm"), "hello");
        assert_eq!(stem(""), "program");
    }

    #[test]
    fn console_input_for_requests() {
        assert_eq!(input_for_request(Some(&IoRequest::ReadInt), "42"), "42\n");
        assert_eq!(input_for_request(None, "typed ahead"), "typed ahead\n");
        // read_char: exactly what was typed, never an extra newline.
        assert_eq!(input_for_request(Some(&IoRequest::ReadChar), "x"), "x");
        assert_eq!(input_for_request(Some(&IoRequest::ReadChar), "\n"), "\n");
        assert_eq!(input_for_request(Some(&IoRequest::ReadChar), "ab"), "ab");
        assert_eq!(input_for_request(Some(&IoRequest::ReadChar), ""), "");
        assert_eq!(input_for_request(Some(&IoRequest::ReadString { max_len: 8 }), ""), "\n");
        assert_eq!(input_for_request(Some(&IoRequest::ReadFile), "data"), "data\n");
    }

    #[test]
    fn template_is_a_complete_program() {
        assert!(NEW_FILE_TEMPLATE.contains(".text"));
        assert!(NEW_FILE_TEMPLATE.contains("main:"));
        assert!(NEW_FILE_TEMPLATE.contains("syscall"));
    }
}

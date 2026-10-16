//! Source-file handling: reading and writing assembly files (encoding and
//! line endings), file-dialog filters, the new-file template, and small text
//! helpers used by the shell.

use mips_core::IoRequest;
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
    /// Some bytes were not valid UTF-8 and were replaced with `�`.
    pub lossy: bool,
}

/// Decode file bytes: strip a UTF-8 byte-order mark, decode UTF-8 (replacing
/// invalid sequences), and normalise `\r\n` / lone `\r` to `\n`.
pub fn decode_source(bytes: &[u8]) -> SourceText {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let (raw, lossy) = match std::str::from_utf8(bytes) {
        Ok(s) => (s.to_string(), false),
        Err(_) => (String::from_utf8_lossy(bytes).into_owned(), true),
    };
    let crlf = raw.matches("\r\n").count();
    let lf = raw.matches('\n').count();
    let line_ending = if crlf > 0 && crlf * 2 >= lf { LineEnding::CrLf } else { LineEnding::Lf };
    let text = if raw.contains('\r') { raw.replace("\r\n", "\n").replace('\r', "\n") } else { raw };
    SourceText { text, line_ending, lossy }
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

/// Best-effort reconstruction of `Program::files` names when assembly fails
/// (the error list carries only file indices): the main file followed by
/// every `.include`d file in the order it is first encountered, depth first.
/// `read` loads an included file's text (relative paths resolve against the
/// including file's directory, or `base_dir` for the main file).
pub fn include_file_names(
    main_name: &str,
    source: &str,
    base_dir: Option<&Path>,
    read: &dyn Fn(&Path) -> Option<String>,
) -> Vec<String> {
    fn walk(
        source: &str,
        dir: Option<&Path>,
        read: &dyn Fn(&Path) -> Option<String>,
        out: &mut Vec<String>,
        stack: &mut Vec<PathBuf>,
    ) {
        for line in source.lines() {
            let Some(target) = include_target(line) else { continue };
            let path = match dir {
                Some(d) if Path::new(&target).is_relative() => d.join(&target),
                _ => PathBuf::from(&target),
            };
            out.push(display_name(Path::new(&target)));
            if stack.len() >= 16 || stack.contains(&path) || out.len() > 256 {
                continue;
            }
            if let Some(text) = read(&path) {
                stack.push(path.clone());
                walk(&text, path.parent(), read, out, stack);
                stack.pop();
            }
        }
    }
    let mut out = vec![main_name.to_string()];
    walk(source, base_dir, read, &mut out, &mut Vec::new());
    out
}

/// The quoted file name of an `.include "file"` statement on this line.
pub fn include_target(line: &str) -> Option<String> {
    let code = strip_comment(line);
    let mut rest = code.trim_start();
    // Skip any labels before the directive.
    loop {
        let word_end = rest.find(|c: char| c.is_whitespace() || c == ':' || c == '"').unwrap_or(rest.len());
        if rest[word_end..].starts_with(':') && word_end > 0 && !rest.starts_with('.') {
            rest = rest[word_end + 1..].trim_start();
        } else {
            break;
        }
    }
    let lower = rest.get(..8)?.to_ascii_lowercase();
    if lower != ".include" {
        return None;
    }
    let after = rest[8..].trim_start();
    let inner = after.strip_prefix('"')?;
    let end = inner.find('"')?;
    let name = &inner[..end];
    (!name.is_empty()).then(|| name.to_string())
}

/// Remove a `#` comment, ignoring `#` inside string and character literals.
fn strip_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut in_char = false;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if in_str || in_char => escaped = true,
            '"' if !in_char => in_str = !in_str,
            '\'' if !in_str => in_char = !in_char,
            '#' if !in_str && !in_char => return &line[..i],
            _ => {}
        }
    }
    line
}

/// 1-based line and column of the character at `char_index` in `text`
/// (columns count characters). Indices past the end map to the end.
pub fn line_col_at_char(text: &str, char_index: usize) -> (u32, u32) {
    let mut line = 1u32;
    let mut col = 1u32;
    for (i, c) in text.chars().enumerate() {
        if i >= char_index {
            break;
        }
        if c == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

/// What to append to the input buffer for text submitted in the console.
///
/// A line read gets its newline. When the program is waiting for a single
/// character (syscall 12) a typed character is delivered on its own, so the
/// newline is not left behind for the next read; an empty submission means
/// the user pressed Enter, which delivers `'\n'`.
pub fn input_for_request(request: Option<&IoRequest>, text: &str) -> String {
    match request {
        Some(IoRequest::ReadChar) if !text.is_empty() => text.to_string(),
        _ => format!("{text}\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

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
    fn include_targets() {
        assert_eq!(include_target(".include \"macros.asm\"").as_deref(), Some("macros.asm"));
        assert_eq!(include_target("   .INCLUDE   \"lib/io.s\"   # helpers").as_deref(), Some("lib/io.s"));
        assert_eq!(include_target("start: .include \"a.asm\"").as_deref(), Some("a.asm"));
        assert_eq!(include_target("# .include \"no.asm\""), None);
        assert_eq!(include_target(".asciiz \"# .include \\\"x\\\"\""), None);
        assert_eq!(include_target(".include"), None);
        assert_eq!(include_target(".include \"\""), None);
        assert_eq!(include_target("li $t0, '#'  # .include \"x\""), None);
    }

    #[test]
    fn include_names_depth_first() {
        let files: HashMap<PathBuf, &str> = [
            (PathBuf::from("base/a.asm"), ".include \"inner/b.asm\"\nnop\n"),
            (PathBuf::from("base/inner/b.asm"), "nop\n"),
            (PathBuf::from("base/c.asm"), ".include \"c.asm\"\n"), // self-include does not loop
        ]
        .into_iter()
        .collect();
        let read = |p: &Path| files.get(p).map(|s| s.to_string());
        let src = ".include \"a.asm\"\n.include \"c.asm\"\n.include \"missing.asm\"\n";
        let names = include_file_names("main.asm", src, Some(Path::new("base")), &read);
        assert_eq!(names, vec!["main.asm", "a.asm", "b.asm", "c.asm", "c.asm", "missing.asm"]);
        let names = include_file_names("main.asm", "nop\n", None, &read);
        assert_eq!(names, vec!["main.asm"]);
    }

    #[test]
    fn line_and_column() {
        let t = "ab\ncde\n\nf";
        assert_eq!(line_col_at_char(t, 0), (1, 1));
        assert_eq!(line_col_at_char(t, 2), (1, 3));
        assert_eq!(line_col_at_char(t, 3), (2, 1));
        assert_eq!(line_col_at_char(t, 5), (2, 3));
        assert_eq!(line_col_at_char(t, 7), (3, 1));
        assert_eq!(line_col_at_char(t, 8), (4, 1));
        assert_eq!(line_col_at_char(t, 100), (4, 2));
        assert_eq!(line_col_at_char("é\nx", 2), (2, 1));
    }

    #[test]
    fn console_input_for_requests() {
        assert_eq!(input_for_request(Some(&IoRequest::ReadInt), "42"), "42\n");
        assert_eq!(input_for_request(None, "typed ahead"), "typed ahead\n");
        assert_eq!(input_for_request(Some(&IoRequest::ReadChar), "x"), "x");
        assert_eq!(input_for_request(Some(&IoRequest::ReadChar), ""), "\n");
        assert_eq!(input_for_request(Some(&IoRequest::ReadString { max_len: 8 }), ""), "\n");
    }

    #[test]
    fn template_is_a_complete_program() {
        assert!(NEW_FILE_TEMPLATE.contains(".text"));
        assert!(NEW_FILE_TEMPLATE.contains("main:"));
        assert!(NEW_FILE_TEMPLATE.contains("syscall"));
    }
}

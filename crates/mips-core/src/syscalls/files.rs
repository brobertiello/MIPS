//! File services 13–16 (`open`, `read`, `write`, `close`) and the table of
//! open files.
//!
//! As in MARS, file descriptors 0, 1 and 2 are the console: reading fd 0
//! reads console input, writing fd 1 or 2 prints to the console. Real files
//! get descriptors from 3 upward; relative paths are resolved against
//! `config.working_dir` (normally the source file's directory). When
//! `config.file_io` is off, `open` always fails with -1. Failures return -1
//! to the program (as MARS does) and add an explanatory
//! [`MachineEvent::Info`] to the message log, so students can see *why*.
//! A successful `open` also adds one, naming the absolute path of the file,
//! so students can find the files their programs create.
//!
//! The console descriptors move text one Latin-1 byte per character (see the
//! module documentation of `syscalls`): writes to fd 1 and 2 print each byte
//! as one character, and `read` on fd 0 stores one byte per character typed.
//! File descriptors from 3 up transfer bytes unchanged.
//!
//! File effects are not undoable: stepping back over a `write` does not
//! remove the bytes from the file.

use super::console::echo;
use super::memio::{self, check_store, read_bytes, store_error};
use super::text::{bytes_to_text, text_to_bytes};
use super::{A0, A1, A2, SysResult, SyscallOutcome, V0, emit};
use crate::exceptions::{Exception, ExceptionCause};
use crate::history::StepRecord;
use crate::io::IoRequest;
use crate::machine::{Machine, MachineEvent};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// First descriptor handed out for real files (0–2 are the console).
pub const FIRST_FILE_FD: u32 = 3;
/// Descriptors are below this limit (as in MARS: at most 29 files open at once).
pub const MAX_FDS: u32 = 32;
/// Largest number of bytes a single `write` syscall may transfer (16 MiB).
pub const MAX_WRITE_LEN: usize = 16 << 20;

/// How a file was opened (syscall 13 `$a1` flags).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileMode {
    /// Flags 0: read only.
    Read,
    /// Flags 1: write only; created if missing, truncated if it exists.
    Write,
    /// Flags 9: write only, appending; created if missing.
    Append,
}

impl FileMode {
    /// The mode for MARS open flags, or `None` for unsupported flags.
    pub fn from_flags(flags: i32) -> Option<Self> {
        match flags {
            0 => Some(FileMode::Read),
            1 => Some(FileMode::Write),
            9 => Some(FileMode::Append),
            _ => None,
        }
    }

    /// The open flags value for this mode.
    pub fn flags(self) -> i32 {
        match self {
            FileMode::Read => 0,
            FileMode::Write => 1,
            FileMode::Append => 9,
        }
    }

    /// Lower-case description, e.g. `"reading"`.
    pub fn describe(self) -> &'static str {
        match self {
            FileMode::Read => "reading",
            FileMode::Write => "writing",
            FileMode::Append => "appending",
        }
    }

    fn can_read(self) -> bool {
        self == FileMode::Read
    }

    fn can_write(self) -> bool {
        self != FileMode::Read
    }
}

#[derive(Debug)]
struct OpenFile {
    file: File,
    path: PathBuf,
    mode: FileMode,
}

/// Description of one open file (for display in the GUI).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenFileInfo {
    pub fd: u32,
    pub path: PathBuf,
    pub mode: FileMode,
}

/// Open files for syscalls 13–16. File effects are not undoable.
#[derive(Debug, Default)]
pub struct FileTable {
    files: BTreeMap<u32, OpenFile>,
    stdin_eof: bool,
}

impl FileTable {
    pub fn new() -> Self {
        Self::default()
    }

    /// Close every open file (on reset / reload). The end-of-input flag
    /// ([`FileTable::set_stdin_eof`]) is left as it is.
    pub fn close_all(&mut self) {
        self.files.clear();
    }

    /// Number of currently open files (excluding stdin/stdout/stderr).
    pub fn open_count(&self) -> usize {
        self.files.len()
    }

    /// Whether `fd` is an open file (stdin/stdout/stderr excluded).
    pub fn is_open(&self, fd: u32) -> bool {
        self.files.contains_key(&fd)
    }

    /// The open files, by descriptor.
    pub fn open_files(&self) -> Vec<OpenFileInfo> {
        self.files.iter().map(|(&fd, f)| OpenFileInfo { fd, path: f.path.clone(), mode: f.mode }).collect()
    }

    /// Whether console input has reached end-of-file (see [`FileTable::set_stdin_eof`]).
    pub fn stdin_eof(&self) -> bool {
        self.stdin_eof
    }

    /// Declare that no more console input will ever arrive (for batch front
    /// ends such as the CLI reading piped input). Then, instead of waiting for
    /// input, console reads use whatever is left: a final line without `'\n'`
    /// counts as a line, `read` on fd 0 returns 0 (EOF), `read_string` stores
    /// an empty string, and `read_int`/`read_float`/`read_double`/`read_char`
    /// report "end of input" errors. The interactive GUI never sets this.
    pub fn set_stdin_eof(&mut self, eof: bool) {
        self.stdin_eof = eof;
    }

    /// Open `path`; returns the new descriptor or an explanation.
    fn open(&mut self, path: PathBuf, mode: FileMode) -> Result<u32, String> {
        let fd = (FIRST_FILE_FD..MAX_FDS).find(|fd| !self.files.contains_key(fd)).ok_or_else(|| {
            format!("too many open files (at most {}); close files you no longer need", MAX_FDS - FIRST_FILE_FD)
        })?;
        let result = match mode {
            FileMode::Read => File::open(&path),
            FileMode::Write => OpenOptions::new().write(true).create(true).truncate(true).open(&path),
            FileMode::Append => OpenOptions::new().append(true).create(true).open(&path),
        };
        let file = result.map_err(|e| e.to_string())?;
        if file.metadata().is_ok_and(|md| md.is_dir()) {
            return Err("it is a directory, not a file".into());
        }
        self.files.insert(fd, OpenFile { file, path, mode });
        Ok(fd)
    }

    /// Read up to `max` bytes from `fd` (empty at end of file).
    fn read(&mut self, fd: u32, max: usize) -> Result<Vec<u8>, String> {
        let f = self.readable(fd)?;
        let mut data = Vec::new();
        (&f.file).take(max as u64).read_to_end(&mut data).map_err(|e| e.to_string())?;
        Ok(data)
    }

    fn readable(&mut self, fd: u32) -> Result<&mut OpenFile, String> {
        match self.files.get_mut(&fd) {
            Some(f) if f.mode.can_read() => Ok(f),
            Some(f) => Err(format!("file descriptor {fd} was opened for {}, not reading", f.mode.describe())),
            None => Err(format!("file descriptor {fd} is not open")),
        }
    }

    fn writable(&mut self, fd: u32) -> Result<&mut OpenFile, String> {
        match self.files.get_mut(&fd) {
            Some(f) if f.mode.can_write() => Ok(f),
            Some(_) => Err(format!("file descriptor {fd} was opened for reading, not writing")),
            None => Err(format!("file descriptor {fd} is not open")),
        }
    }

    /// Write all of `bytes` to `fd`.
    fn write(&mut self, fd: u32, bytes: &[u8]) -> Result<(), String> {
        let f = self.writable(fd)?;
        f.file.write_all(bytes).and_then(|_| f.file.flush()).map_err(|e| e.to_string())
    }

    /// Close `fd`; returns false if it was not open.
    fn close(&mut self, fd: u32) -> bool {
        self.files.remove(&fd).is_some()
    }
}

/// Adds an explanation to the message log.
fn info(m: &mut Machine, message: String) {
    m.events.push(MachineEvent::Info(message));
}

/// Resolve a path from the program against the working directory.
fn resolve(m: &Machine, name: &str) -> PathBuf {
    let path = Path::new(name);
    match &m.config.working_dir {
        Some(dir) if path.is_relative() => dir.join(path),
        _ => path.to_path_buf(),
    }
}

/// Syscall 13: open the file named by the string at `$a0` with flags `$a1`
/// (0 read, 1 write/create/truncate, 9 append/create); `$v0` = descriptor or -1.
pub fn open(m: &mut Machine, _rec: &mut StepRecord) -> SysResult {
    let name_addr = m.cpu.reg(A0);
    let flags = m.cpu.reg(A1) as i32;
    let name =
        memio::read_cstring(m, name_addr).map_err(|e| memio::string_error("open", "file name", "$a0", name_addr, e))?;
    let name = bytes_to_text(&name);
    let fd: i32 = if !m.config.file_io {
        info(m, format!("open: file I/O is turned off, so opening \"{name}\" returned -1"));
        -1
    } else if name.is_empty() {
        info(m, "open: the file name is empty, so open returned -1".into());
        -1
    } else {
        match FileMode::from_flags(flags) {
            None => {
                info(
                    m,
                    format!(
                        "open: unsupported flags {flags} in $a1 for \"{name}\" (use 0 to read, 1 to write, \
                         9 to append); open returned -1"
                    ),
                );
                -1
            }
            Some(mode) => {
                let path = resolve(m, &name);
                match m.files.open(path.clone(), mode) {
                    Ok(fd) => {
                        // Say where the file is: a relative name resolves
                        // against a directory the student may not know (the
                        // process's current one, for a program never saved).
                        let shown = std::path::absolute(&path).unwrap_or(path);
                        info(
                            m,
                            format!(
                                "open: opened \"{}\" for {} (file descriptor {fd})",
                                shown.display(),
                                mode.describe()
                            ),
                        );
                        fd as i32
                    }
                    Err(why) => {
                        info(
                            m,
                            format!(
                                "open: could not open \"{}\" for {}: {why}; open returned -1",
                                path.display(),
                                mode.describe()
                            ),
                        );
                        -1
                    }
                }
            }
        }
    };
    m.cpu.set_reg(V0, fd as u32);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 14: read up to `$a2` bytes from descriptor `$a0` into the buffer at
/// `$a1`; `$v0` = bytes read, 0 at end of file, -1 on error. Descriptor 0
/// reads a line of console input (waiting for it if necessary).
pub fn read(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let fd = m.cpu.reg(A0) as i32;
    let buf = m.cpu.reg(A1);
    let max = m.cpu.reg(A2) as i32;
    if fd == 0 {
        return read_console(m, rec, buf, max);
    }
    let result: i32 = if fd < FIRST_FILE_FD as i32 {
        info(
            m,
            format!(
                "read: file descriptor {fd} cannot be read (use 0 for console input, or a descriptor from \
                 open); read returned -1"
            ),
        );
        -1
    } else if max < 0 {
        info(m, format!("read: the byte count in $a2 is negative ({max}); read returned -1"));
        -1
    } else if let Err(why) = m.files.readable(fd as u32) {
        info(m, format!("read: {why}; read returned -1"));
        -1
    } else {
        if max > 0 {
            check_store(m, buf).map_err(|e| store_error("read", e))?;
        }
        match m.files.read(fd as u32, max as usize) {
            Ok(data) => {
                memio::write_bytes(m, "read", buf, &data)?;
                data.len() as i32
            }
            Err(why) => {
                info(m, format!("read: reading file descriptor {fd} failed: {why}; read returned -1"));
                -1
            }
        }
    };
    m.cpu.set_reg(V0, result as u32);
    Ok(SyscallOutcome::Continue)
}

/// `read` on descriptor 0: up to `max` bytes of console input, ending after a
/// newline. Waits until a full line (or `max` characters) is available. Each
/// character is one byte (Latin-1, `'?'` above U+00FF), so a small buffer
/// never splits a character: `read(0, buf, 1)` returns the input one
/// character at a time and nothing is lost.
fn read_console(m: &mut Machine, rec: &mut StepRecord, buf: u32, max: i32) -> SysResult {
    if max < 0 {
        info(m, format!("read: the byte count in $a2 is negative ({max}); read returned -1"));
        m.cpu.set_reg(V0, -1i32 as u32);
        return Ok(SyscallOutcome::Continue);
    }
    if max == 0 {
        m.cpu.set_reg(V0, 0);
        return Ok(SyscallOutcome::Continue);
    }
    let max = max as usize;
    check_store(m, buf).map_err(|e| store_error("read", e))?;
    // Take up to and including a newline, or `max` characters.
    let take = if m.input.has_line() || m.input.len() >= max {
        max
    } else if m.files.stdin_eof() {
        // End of input: what is left (the final line without '\n'), then 0.
        m.input.len()
    } else {
        // Partial line and room for more: wait for the rest (nothing changed yet).
        return Ok(SyscallOutcome::NeedsInput(IoRequest::ReadFile));
    };
    if take == 0 {
        m.cpu.set_reg(V0, 0);
        return Ok(SyscallOutcome::Continue);
    }
    let text = m.input.take_upto(take).unwrap_or_default();
    rec.note_input(&text);
    echo(m, rec, &text);
    let data = text_to_bytes(&text);
    memio::write_bytes(m, "read", buf, &data)?;
    m.cpu.set_reg(V0, data.len() as u32);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 15: write `$a2` bytes from the buffer at `$a1` to descriptor `$a0`;
/// `$v0` = bytes written or -1. Descriptors 1 and 2 print to the console.
pub fn write(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let fd = m.cpu.reg(A0) as i32;
    let buf = m.cpu.reg(A1);
    let len = m.cpu.reg(A2) as i32;
    let target_ok = match fd {
        1 | 2 => Ok(()),
        0 => Err("file descriptor 0 is console input and cannot be written".to_string()),
        fd if fd >= FIRST_FILE_FD as i32 => m.files.writable(fd as u32).map(|_| ()),
        fd => Err(format!("file descriptor {fd} is not valid")),
    };
    if let Err(why) = target_ok {
        info(m, format!("write: {why}; write returned -1"));
        m.cpu.set_reg(V0, -1i32 as u32);
        return Ok(SyscallOutcome::Continue);
    }
    if len < 0 {
        info(m, format!("write: the byte count in $a2 is negative ({len}); write returned -1"));
        m.cpu.set_reg(V0, -1i32 as u32);
        return Ok(SyscallOutcome::Continue);
    }
    let len = len as usize;
    if len > MAX_WRITE_LEN {
        return Err(Exception::new(
            ExceptionCause::Syscall,
            format!(
                "write: the byte count {len} in $a2 is too large (at most {MAX_WRITE_LEN} bytes per call); \
                 $a2 should hold the number of bytes to write"
            ),
        ));
    }
    let data = read_bytes(m, buf, len).map_err(|bad| memio::buffer_read_error("write", "$a1", buf, bad))?;
    let result = if fd == 1 || fd == 2 {
        emit(m, rec, &bytes_to_text(&data));
        len as i32
    } else {
        match m.files.write(fd as u32, &data) {
            Ok(()) => len as i32,
            Err(why) => {
                info(m, format!("write: writing file descriptor {fd} failed: {why}; write returned -1"));
                -1
            }
        }
    };
    m.cpu.set_reg(V0, result as u32);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 16: close descriptor `$a0`. Closing the console descriptors 0–2 or
/// a descriptor that is not open does nothing.
pub fn close(m: &mut Machine, _rec: &mut StepRecord) -> SysResult {
    let fd = m.cpu.reg(A0);
    if fd >= FIRST_FILE_FD && !m.files.close(fd) {
        info(m, format!("close: file descriptor {} is not open", fd as i32));
    }
    Ok(SyscallOutcome::Continue)
}

//! MARS-compatible syscall services (DESIGN.md §6).
//!
//! The `syscall` instruction calls [`handle`], which dispatches on the service
//! number in `$v0`. Services read their arguments from the registers and
//! memory of the [`Machine`] and write results back to it directly.
//!
//! **Undo contract.** Every change a service makes is recorded in the step's
//! [`StepRecord`] so step-back can undo it: console output via
//! [`StepRecord::note_console`] (before the first print), consumed console
//! input via [`StepRecord::note_input`], and syscall state ([`SysState`]: heap
//! pointer, random generators) via [`StepRecord::note_sys`] (before the first
//! change). Memory writes go through journaled stores. A service that has to
//! wait for the user returns [`SyscallOutcome::NeedsInput`] **before changing
//! anything**, so the machine can simply execute it again later. File effects
//! (syscalls 13–16) are the only ones that cannot be undone.
//!
//! **Errors** are returned as [`Exception`]s with a message that explains the
//! problem in terms of the program (which register holds what); the machine
//! halts on them.
//!
//! **Characters are bytes in Latin-1**, as in MARS: strings in memory are
//! printed one character per byte (print_string, print_char, writes to fd 1
//! and 2, dialog messages, file names), and console input or dialog text is
//! stored one byte per character, a character above U+00FF becoming `'?'`
//! (read_string, read_char, read on fd 0, InputDialogString). See
//! [`bytes_to_text`] and [`text_to_bytes`].
//!
//! | Module | Services |
//! |---|---|
//! | `console` | 1–8, 11, 12, 34–36 |
//! | `system` | 9, 10, 17, 30–33 |
//! | `files` | 13–16 |
//! | `random` | 40–44 |
//! | `dialogs` | 50–59 |

mod console;
mod dialogs;
mod files;
mod memio;
mod random;
mod system;
mod text;

#[cfg(test)]
mod tests;

pub use dialogs::status as dialog_status;
pub use files::{FIRST_FILE_FD, FileMode, FileTable, MAX_FDS, MAX_WRITE_LEN, OpenFileInfo};
pub use memio::MAX_STRING_LEN;
pub use random::JavaRandom;
pub use system::HEAP_LIMIT;
pub use text::{
    DecodedText, TextEncoding, bytes_to_text, char_to_byte, decode_text, java_double_string, java_float_string,
    parse_dialog_int, parse_f32, parse_f64, parse_int, text_to_bytes,
};

use crate::exceptions::{Exception, ExceptionCause};
use crate::history::StepRecord;
use crate::io::IoRequest;
use crate::isa::registers::{A0, A1, A2, V0};
use crate::layout::HEAP_BASE;
use crate::machine::Machine;
use std::collections::BTreeMap;

/// Mutable state owned by syscall services that must be undoable
/// (snapshotted with [`StepRecord::note_sys`] before the first change in a step).
#[derive(Clone, Debug)]
pub struct SysState {
    /// Next address `sbrk` (syscall 9) will hand out.
    pub heap_ptr: u32,
    /// Random generators (syscalls 40–44) by id, created on first use.
    rngs: BTreeMap<u32, JavaRandom>,
    /// Clock entropy for generators that are used without a seed when
    /// `config.random_seed` is not set. Captured once, so re-executing a
    /// random syscall after step-back yields the same number again.
    entropy: u64,
}

impl SysState {
    /// Fresh state: the heap starts at [`HEAP_BASE`] and no generator exists yet.
    pub fn new() -> Self {
        Self { heap_ptr: HEAP_BASE, rngs: BTreeMap::new(), entropy: random::clock_entropy() }
    }

    /// Bytes handed out by `sbrk` so far.
    pub fn heap_used(&self) -> u32 {
        self.heap_ptr - HEAP_BASE
    }

    /// Ids of the random generators that have been seeded or used.
    pub fn generator_ids(&self) -> Vec<u32> {
        self.rngs.keys().copied().collect()
    }

    /// The generator `id`, creating it on first use: seeded from `seed`
    /// (`config.random_seed`) mixed with the id, or else from clock entropy.
    fn generator(&mut self, id: u32, seed: Option<u64>) -> &mut JavaRandom {
        let base = seed.unwrap_or(self.entropy);
        self.rngs.entry(id).or_insert_with(|| JavaRandom::new(random::derive_seed(base, id)))
    }

    /// Replace generator `id` (syscall 40).
    fn set_generator(&mut self, id: u32, rng: JavaRandom) {
        self.rngs.insert(id, rng);
    }
}

impl Default for SysState {
    fn default() -> Self {
        Self::new()
    }
}

impl PartialEq for SysState {
    /// Compares the heap pointer and the generators. The clock entropy is not
    /// compared, so two fresh states are equal.
    fn eq(&self, other: &Self) -> bool {
        self.heap_ptr == other.heap_ptr && self.rngs == other.rngs
    }
}

/// Result of a syscall that did not fail.
#[derive(Clone, Debug, PartialEq)]
pub enum SyscallOutcome {
    /// Done; continue with the next instruction.
    Continue,
    /// Needs user input first. The syscall made NO changes; the machine will
    /// re-execute it once input / a dialog response is available.
    NeedsInput(IoRequest),
    /// Terminate the program with this exit code (syscall 10 → 0, syscall 17 → `$a0`).
    Exit(i32),
    /// Done; the runner should pause for this many milliseconds (syscalls 32, 33).
    Sleep(u32),
}

/// What a service returns.
type SysResult = Result<SyscallOutcome, Exception>;

/// A service implementation.
type Service = fn(&mut Machine, &mut StepRecord) -> SysResult;

/// Every service: number, MARS name, implementation.
const SERVICES: &[(u32, &str, Service)] = &[
    (1, "print_int", console::print_int),
    (2, "print_float", console::print_float),
    (3, "print_double", console::print_double),
    (4, "print_string", console::print_string),
    (5, "read_int", console::read_int),
    (6, "read_float", console::read_float),
    (7, "read_double", console::read_double),
    (8, "read_string", console::read_string),
    (9, "sbrk", system::sbrk),
    (10, "exit", system::exit),
    (11, "print_char", console::print_char),
    (12, "read_char", console::read_char),
    (13, "open", files::open),
    (14, "read", files::read),
    (15, "write", files::write),
    (16, "close", files::close),
    (17, "exit2", system::exit2),
    (30, "time", system::time),
    (31, "midi_out", system::midi_out),
    (32, "sleep", system::sleep),
    (33, "midi_out_sync", system::midi_out_sync),
    (34, "print_hex", console::print_hex),
    (35, "print_binary", console::print_binary),
    (36, "print_unsigned", console::print_unsigned),
    (40, "set_seed", random::set_seed),
    (41, "random_int", random::random_int),
    (42, "random_int_range", random::random_int_range),
    (43, "random_float", random::random_float),
    (44, "random_double", random::random_double),
    (50, "ConfirmDialog", dialogs::confirm),
    (51, "InputDialogInt", dialogs::input_int),
    (52, "InputDialogFloat", dialogs::input_float),
    (53, "InputDialogDouble", dialogs::input_double),
    (54, "InputDialogString", dialogs::input_string),
    (55, "MessageDialog", dialogs::message_dialog),
    (56, "MessageDialogInt", dialogs::message_int),
    (57, "MessageDialogFloat", dialogs::message_float),
    (58, "MessageDialogDouble", dialogs::message_double),
    (59, "MessageDialogString", dialogs::message_string),
];

/// The service numbers that are implemented, ascending.
pub fn service_numbers() -> impl Iterator<Item = u32> {
    SERVICES.iter().map(|&(n, _, _)| n)
}

/// The MARS name of service `number` (e.g. `print_int`), if it exists.
pub fn service_name(number: u32) -> Option<&'static str> {
    SERVICES.iter().find(|&&(n, _, _)| n == number).map(|&(_, name, _)| name)
}

/// Execute the syscall selected by `$v0`. Errors halt the program (they are
/// never routed to a kernel exception handler).
pub fn handle(m: &mut Machine, rec: &mut StepRecord) -> Result<SyscallOutcome, Exception> {
    let number = m.cpu.reg(V0);
    match SERVICES.iter().find(|&&(n, _, _)| n == number) {
        Some(&(_, _, service)) => service(m, rec),
        None => Err(Exception::new(
            ExceptionCause::Syscall,
            format!(
                "invalid or unimplemented syscall service {} (load the service number into $v0 before \
                 syscall, e.g. li $v0, 1 to print an integer)",
                number as i32
            ),
        )),
    }
}

/// Print `text` to the console, recording the console length for undo first.
fn emit(m: &mut Machine, rec: &mut StepRecord, text: &str) {
    if text.is_empty() {
        return;
    }
    rec.note_console(m.console.len());
    m.console.print(text);
}

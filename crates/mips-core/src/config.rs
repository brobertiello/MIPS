//! Simulator configuration.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Options that change how programs execute.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MachineConfig {
    /// Model branch delay slots: the instruction after a branch/jump always
    /// executes, and `jal` links to PC+8. Off by default (as in MARS).
    pub delay_slots: bool,
    /// Begin execution at the `main` label if one exists in `.text`.
    pub start_at_main: bool,
    /// Allow stores into the text segments (self-modifying code).
    pub self_modifying_code: bool,
    /// Maximum number of steps remembered for step-back (0 disables undo).
    /// Each remembered step costs about 0.7 KB (see the default).
    pub history_limit: usize,
    /// Number of recent instructions kept for the pipeline view.
    pub trace_capacity: usize,
    /// Allow the file syscalls (13–16) to touch the real file system.
    pub file_io: bool,
    /// Copy text consumed by console-read syscalls into the console output, so
    /// the transcript shows what was typed (the GUI wants this; an interactive
    /// terminal, which already shows typing, does not).
    pub echo_input: bool,
    /// Seed for the random-number syscalls (40–44); `None` seeds from the clock.
    pub random_seed: Option<u64>,
    /// Program arguments (MARS "program arguments"): when non-empty, `load`
    /// stores the strings on the stack and passes `argc` in `$a0` and `argv`
    /// (an array of string pointers) in `$a1`.
    pub program_args: Vec<String>,
    /// Directory that relative paths in file syscalls resolve against
    /// (normally the directory of the source file). Not persisted.
    #[serde(skip)]
    pub working_dir: Option<PathBuf>,
}

impl Default for MachineConfig {
    fn default() -> Self {
        Self {
            delay_slots: false,
            start_at_main: true,
            self_modifying_code: false,
            // Measured (release build, a full history): each remembered step
            // costs about 670 bytes (the 624-byte record plus the trace entry
            // that step-back restores), up to about 730 bytes for steps that
            // touch the keyboard/display MMIO, so 50,000 steps use about 35 MB.
            // The history grows with use and never past the limit, so memory
            // is roughly 0.7 KB × history_limit.
            history_limit: 50_000,
            trace_capacity: 512,
            file_io: true,
            echo_input: true,
            random_seed: None,
            program_args: Vec::new(),
            working_dir: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The defaults documented in DESIGN.md (§4.7 and the MARS defaults).
    #[test]
    fn defaults() {
        let c = MachineConfig::default();
        assert!(!c.delay_slots && c.start_at_main && !c.self_modifying_code);
        assert_eq!(c.history_limit, 50_000);
        assert_eq!(c.trace_capacity, 512);
        assert!(c.file_io && c.echo_input);
        assert_eq!((c.random_seed, c.working_dir), (None, None));
    }
}

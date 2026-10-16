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
            // Each step costs ~620 bytes of undo data, so this is ~30 MB at most.
            history_limit: 50_000,
            trace_capacity: 512,
            file_io: true,
            echo_input: true,
            random_seed: None,
            working_dir: None,
        }
    }
}

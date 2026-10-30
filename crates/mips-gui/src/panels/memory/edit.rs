//! The memory edit card.

use crate::panels::PanelCtx;
use eframe::egui::Ui;
use mips_core::Machine;

/// The memory cell being edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemEditKey {
    Word(u32),
    Byte(u32),
    Double(u32),
}

/// A memory edit in progress.
#[derive(Clone, Debug)]
pub struct MemEdit {
    pub key: MemEditKey,
    pub text: String,
    pub error: Option<String>,
}

/// What a valid edit writes.
#[derive(Clone, Debug, PartialEq)]
pub struct MemEditPreview {
    pub bytes: Vec<u8>,
    pub text: String,
    pub log_line: String,
}

impl MemEdit {
    /// An edit of `key`, starting from its current value.
    pub fn new(key: MemEditKey, machine: &Machine) -> Self {
        // stub → B-MEMORY: the value in the memory format.
        let text = match key {
            MemEditKey::Byte(addr) => format!("0x{:02x}", machine.mem.peek_u8(addr)),
            MemEditKey::Word(addr) | MemEditKey::Double(addr) => format!("0x{:08x}", machine.mem.peek_u32(addr)),
        };
        Self { key, text, error: None }
    }

    /// Parse the text into the bytes to write.
    pub fn validate(&self) -> Result<MemEditPreview, String> {
        // stub → B-MEMORY
        Err("Editing here is not available yet.".to_string())
    }

    /// Write the edit (`edit_memory`, `mark_state_edited` and the log line).
    pub fn commit(&self, cx: &mut PanelCtx) -> Result<(), String> {
        // stub → B-MEMORY
        let _ = cx;
        self.validate().map(|_| ())
    }
}

/// What happened to the edit card this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditCardOutcome {
    Open,
    Saved,
    Cancelled,
}

/// Draw the edit card for `edit` (`where_text` names the cell).
pub fn edit_card(ui: &mut Ui, edit: &mut MemEdit, where_text: &str) -> EditCardOutcome {
    // stub → B-MEMORY
    let _ = (ui, edit, where_text);
    EditCardOutcome::Open
}

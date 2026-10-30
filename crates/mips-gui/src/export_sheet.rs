//! The export preview sheet (WN §14.2): format cards, a preview and the file name.
//!
//! Transitional (CONTRACTS): no sheet; opening it emits `Save` with the
//! default file name at once, which is today's flow (stub → EXPORT).

use crate::dialogs::WindowCtx;
use crate::export::ExportKind;
use crate::files;
use eframe::egui;

/// The sheet's state.
#[derive(Clone, Debug, Default)]
pub struct ExportSheet {
    /// The sheet is shown.
    pub open: bool,
    /// The format chosen.
    pub kind: Option<ExportKind>,
}

/// What the user did in the sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExportSheetEvent {
    Save {
        kind: ExportKind,
        file_name: String,
    },
    /// Pick a memory range first.
    ChooseRange,
    /// Assemble first (the build is stale or missing).
    Assemble,
    Cancel,
}

impl ExportSheet {
    /// Open the sheet, optionally on a format.
    pub fn open(&mut self, kind: Option<ExportKind>) {
        self.open = true;
        self.kind = kind;
    }

    /// Draw the sheet while open; returns what the user did.
    pub fn show(&mut self, ctx: &egui::Context, wcx: &mut WindowCtx) -> Option<ExportSheetEvent> {
        // stub → EXPORT: emits Save with the default file name at once.
        let _ = ctx;
        if !self.open {
            return None;
        }
        self.open = false;
        Some(match self.kind.take() {
            Some(kind) => {
                ExportSheetEvent::Save { kind, file_name: kind.default_file_name(&files::stem(wcx.file_label)) }
            }
            None => ExportSheetEvent::Cancel,
        })
    }
}

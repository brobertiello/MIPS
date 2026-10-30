//! Saving state across sessions through eframe's storage: settings, the
//! dock layout, and the open document (path, plus the text whenever it is
//! not safely on disk — untitled or with unsaved changes).

use crate::breakpoint_list::{BreakpointStore, SavedBreakpoint};
use crate::document::Document;
use crate::files::LineEnding;
use crate::panels::Tab;
use crate::settings::Settings;
use crate::workbench::{Stage, Workbench};
use egui_dock::DockState;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;

/// Storage key for [`Settings`].
pub const KEY_SETTINGS: &str = "mips.settings";
/// Storage key for the dock layout.
pub const KEY_DOCK: &str = "mips.dock";
/// Storage key for [`Session`].
pub const KEY_SESSION: &str = "mips.session";
/// Storage key for the breakpoints remembered per file ([`BreakpointStore`]).
pub const KEY_BREAKPOINTS: &str = "mips.breakpoints";

/// The document as it was when the app last saved its state.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    /// Path of the open file, if it has one.
    pub file: Option<PathBuf>,
    /// The editor text, stored when it is not on disk (untitled or unsaved changes).
    pub text: Option<String>,
    /// The stored text has unsaved changes.
    pub dirty: bool,
    /// Suggested file name of an example that was opened (untitled).
    pub example_name: Option<String>,
    /// Line ending used when saving the file.
    pub line_ending: LineEnding,
    /// The document's breakpoints, by source line (restored after the next assemble).
    pub breakpoints: Vec<SavedBreakpoint>,
}

impl Session {
    /// Capture the document. With `discard_changes` (the user chose "Don't
    /// save" when quitting) unsaved edits are not kept.
    pub fn capture(doc: &Document, example_name: Option<&str>, line_ending: LineEnding, discard_changes: bool) -> Self {
        let on_disk = doc.path.is_some() && !doc.dirty;
        let keep_text = !on_disk && !(discard_changes && doc.dirty);
        Self {
            file: doc.path.clone(),
            text: keep_text.then(|| doc.text.clone()),
            dirty: keep_text && doc.dirty,
            example_name: if doc.path.is_none() { example_name.map(str::to_string) } else { None },
            line_ending,
            breakpoints: Vec::new(),
        }
    }
}

/// Read a value from storage (RON), if present and decodable.
pub fn load<T: serde::de::DeserializeOwned>(storage: Option<&dyn eframe::Storage>, key: &str) -> Option<T> {
    storage.and_then(|s| eframe::get_value(s, key))
}

/// Settings from storage, with values clamped to sane ranges.
pub fn load_settings(storage: Option<&dyn eframe::Storage>) -> Settings {
    let mut settings: Settings = load(storage, KEY_SETTINGS).unwrap_or_default();
    sanitize_settings(&mut settings);
    settings
}

/// Repair values a hand-edited or old storage file might contain.
pub fn sanitize_settings(s: &mut Settings) {
    s.font_size = crate::appearance::clamp_font_size(s.font_size);
    s.code_font_size = crate::appearance::clamp_font_size(s.code_font_size);
    s.tab_width = s.tab_width.clamp(1, 16);
    s.recent_files.truncate(10);
    s.pipeline.rows = s.pipeline.rows.clamp(1, 256);
    // Older versions allowed 10,000,000 steps (about 7 GB of undo data).
    s.machine.history_limit = s.machine.history_limit.min(crate::settings_ui::MAX_HISTORY_LIMIT);
}

/// The stored dock layout, if it is valid.
pub fn load_dock(storage: Option<&dyn eframe::Storage>) -> Option<DockState<Tab>> {
    load::<DockState<Tab>>(storage, KEY_DOCK).filter(dock_is_valid)
}

/// A layout is usable when no tab appears twice (closed tabs are fine: the
/// View menu re-opens them).
pub fn dock_is_valid(dock: &DockState<Tab>) -> bool {
    let mut seen = HashSet::new();
    dock.iter_all_tabs().all(|(_, tab)| seen.insert(*tab))
}

/// Write the settings, the session and the remembered breakpoints to storage
/// (the layout goes through [`save_workbench`]).
pub fn save(storage: &mut dyn eframe::Storage, settings: &Settings, session: &Session, breakpoints: &BreakpointStore) {
    eframe::set_value(storage, KEY_SETTINGS, settings);
    eframe::set_value(storage, KEY_SESSION, session);
    eframe::set_value(storage, KEY_BREAKPOINTS, breakpoints);
}

/// Something the layout loader had to repair; the shell logs it.
#[derive(Clone, Debug, PartialEq)]
pub enum LayoutNote {
    /// This stage's layout could not be read and was reset.
    StageReset(Stage),
    /// An old single-dock layout was found and replaced by the defaults.
    LegacyReset,
}

/// The workbench as stored, with notes about what had to be reset.
/// Stub → WORKBENCH-BASE: today's `mips.dock` (a missing or invalid layout
/// silently gives the default), shown in every stage.
pub fn load_workbench(storage: Option<&dyn eframe::Storage>) -> (Workbench, Vec<LayoutNote>) {
    // stub → WORKBENCH-BASE
    let mut wb = Workbench::new();
    if let Some(dock) = load_dock(storage) {
        *wb.dock_mut() = dock;
    }
    (wb, Vec::new())
}

/// Store the workbench. Stub → WORKBENCH-BASE: today's `mips.dock`.
pub fn save_workbench(storage: &mut dyn eframe::Storage, wb: &Workbench) {
    // stub → WORKBENCH-BASE
    eframe::set_value(storage, KEY_DOCK, wb.dock());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct MemStorage(HashMap<String, String>);

    impl eframe::Storage for MemStorage {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }
        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.to_string(), value);
        }
        fn remove_string(&mut self, key: &str) {
            self.0.remove(key);
        }
        fn flush(&mut self) {}
    }

    #[test]
    fn round_trips_everything() {
        let mut storage = MemStorage::default();
        let mut settings = Settings { font_size: 17.0, ..Settings::default() };
        settings.machine.delay_slots = true;
        settings.add_recent(PathBuf::from("a.asm"));
        let mut wb = Workbench::new();
        let path = wb.dock().find_tab(&Tab::Pipeline).unwrap();
        wb.dock_mut().remove_tab(path);
        let bp = SavedBreakpoint { file: Some("lib.asm".into()), line: 4, word: 1 };
        let session = Session {
            file: Some("x.asm".into()),
            text: Some("nop".into()),
            dirty: true,
            breakpoints: vec![bp.clone()],
            ..Default::default()
        };
        let mut store = BreakpointStore::default();
        store.set(std::path::Path::new("y.asm"), vec![bp]);
        settings.machine.program_args = vec!["a b".into(), "c".into()];
        save(&mut storage, &settings, &session, &store);
        save_workbench(&mut storage, &wb);

        let st: Option<&dyn eframe::Storage> = Some(&storage);
        assert_eq!(load_settings(st), settings);
        let back = load_dock(st).expect("layout restored");
        assert!(back.find_tab(&Tab::Pipeline).is_none());
        assert!(back.find_tab(&Tab::Editor).is_some());
        let (loaded, notes) = load_workbench(st);
        assert!(notes.is_empty());
        assert!(!loaded.is_open(Tab::Pipeline) && loaded.is_open(Tab::Editor));
        assert_eq!(load::<Session>(st, KEY_SESSION), Some(session));
        assert_eq!(load::<BreakpointStore>(st, KEY_BREAKPOINTS), Some(store));
    }

    /// Sessions saved before breakpoints were remembered still load.
    #[test]
    fn old_sessions_load_without_breakpoints() {
        let mut storage = MemStorage::default();
        storage.0.insert(KEY_SESSION.into(), "(file: Some(\"a.asm\"), dirty: false)".into());
        let st: Option<&dyn eframe::Storage> = Some(&storage);
        let s = load::<Session>(st, KEY_SESSION).expect("decodes");
        assert_eq!(s.file, Some(PathBuf::from("a.asm")));
        assert!(s.breakpoints.is_empty());
    }

    #[test]
    fn missing_or_corrupt_storage_falls_back() {
        assert_eq!(load_settings(None), Settings::default());
        let mut storage = MemStorage::default();
        storage.0.insert(KEY_SETTINGS.into(), "this is not ron".into());
        storage.0.insert(KEY_DOCK.into(), "(nope".into());
        let st: Option<&dyn eframe::Storage> = Some(&storage);
        assert_eq!(load_settings(st), Settings::default());
        assert!(load_dock(st).is_none());
        assert!(load::<Session>(st, KEY_SESSION).is_none());
        let (wb, _) = load_workbench(st);
        assert!(wb.is_open(Tab::Memory), "the default layout");
    }

    #[test]
    fn sanitizes_settings() {
        let mut s = Settings { font_size: 1000.0, tab_width: 0, ..Settings::default() };
        s.pipeline.rows = 0;
        s.machine.history_limit = 10_000_000;
        sanitize_settings(&mut s);
        assert_eq!(s.font_size, crate::appearance::MAX_FONT_SIZE);
        assert_eq!(s.tab_width, 1);
        assert_eq!(s.pipeline.rows, 1);
        assert_eq!(s.machine.history_limit, crate::settings_ui::MAX_HISTORY_LIMIT);
        let mut s = Settings::default();
        sanitize_settings(&mut s);
        assert_eq!(s, Settings::default(), "sane values are kept");
    }

    #[test]
    fn duplicate_tabs_are_invalid() {
        assert!(dock_is_valid(&crate::workbench::layout::default_layout()));
        let mut dock = crate::workbench::layout::default_layout();
        dock.push_to_first_leaf(Tab::Memory);
        assert!(!dock_is_valid(&dock));
    }

    #[test]
    fn session_capture_rules() {
        // Saved file: only the path is kept.
        let mut doc = Document::new("nop\n".into(), Some(PathBuf::from("p.asm")));
        let s = Session::capture(&doc, None, LineEnding::CrLf, false);
        assert_eq!(s.file, Some(PathBuf::from("p.asm")));
        assert_eq!(s.text, None);
        assert!(!s.dirty);
        assert_eq!(s.line_ending, LineEnding::CrLf);

        // Unsaved edits are kept as a draft, unless the user discarded them.
        doc.mark_edited();
        let s = Session::capture(&doc, None, LineEnding::Lf, false);
        assert_eq!(s.text.as_deref(), Some("nop\n"));
        assert!(s.dirty);
        let s = Session::capture(&doc, None, LineEnding::Lf, true);
        assert_eq!(s.text, None);
        assert!(!s.dirty);

        // Untitled, unmodified example: the text is kept so it comes back.
        let doc = Document::new("li $v0, 10\n".into(), None);
        let s = Session::capture(&doc, Some("hello.asm"), LineEnding::Lf, true);
        assert_eq!(s.text.as_deref(), Some("li $v0, 10\n"));
        assert_eq!(s.example_name.as_deref(), Some("hello.asm"));
        assert!(!s.dirty);
    }
}

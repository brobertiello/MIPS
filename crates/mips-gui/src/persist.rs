//! Saving state across sessions through eframe's storage: settings, the
//! workbench layout of every stage, and the open document (path, plus the
//! text whenever it is not safely on disk — untitled or with unsaved changes).

use crate::breakpoint_list::{BreakpointStore, SavedBreakpoint};
use crate::document::Document;
use crate::files::LineEnding;
use crate::settings::Settings;
use crate::workbench::layout::{self, DockKind};
use crate::workbench::{LayoutMode, Stage, StageLayout, Workbench};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::SystemTime;

/// Storage key for [`Settings`].
pub const KEY_SETTINGS: &str = "mips.settings";
/// Storage key of the old single-dock layout: read only as a presence check
/// (SS §5.8), never written.
pub const KEY_DOCK: &str = "mips.dock";
/// Storage keys of the stage layouts ([`StageLayout`]).
pub const KEY_WB_WRITE: &str = "mips.wb.write";
pub const KEY_WB_ASSEMBLE: &str = "mips.wb.assemble";
pub const KEY_WB_RUN: &str = "mips.wb.run";
pub const KEY_WB_RUN_COMPACT: &str = "mips.wb.run_compact";
/// Storage key for [`WbMeta`].
pub const KEY_WB_META: &str = "mips.wb.meta";
/// The workbench layout format written by this build.
pub const WB_LAYOUT_VERSION: u32 = 1;

/// Each stage layout's key and dock.
const WB_KEYS: [(&str, DockKind); 4] = [
    (KEY_WB_WRITE, DockKind { stage: Stage::Write, compact: false }),
    (KEY_WB_ASSEMBLE, DockKind { stage: Stage::Assemble, compact: false }),
    (KEY_WB_RUN, DockKind { stage: Stage::Run, compact: false }),
    (KEY_WB_RUN_COMPACT, DockKind::RUN_COMPACT),
];

/// About the stored workbench layouts.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WbMeta {
    /// [`WB_LAYOUT_VERSION`] of the build that wrote the layouts.
    pub version: u32,
    /// An old `mips.dock` layout was found (and the one-time notice shown).
    pub legacy_layout_seen: bool,
}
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
    /// The document's disabled breakpoints, by source line (WN §15; sessions
    /// stored before this field load with nothing disabled).
    pub disabled_breakpoints: Vec<SavedBreakpoint>,
    /// When the draft (`text` with `dirty`) was kept, for the restore card's
    /// "from {hh:mm}" (WN §4.4; sessions stored before this field load
    /// without it, and the card leaves the time out).
    pub draft_at: Option<SystemTime>,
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
            disabled_breakpoints: Vec::new(),
            draft_at: (keep_text && doc.dirty).then(SystemTime::now),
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

/// The workbench as stored (SS §5.8), with notes about what had to be reset.
///
/// * Each stage key decodes on its own: a stage that is missing (while others
///   are stored) or fails to decode (corrupt, an unknown tab or group from a
///   newer build) gets its default layout and a [`LayoutNote::StageReset`];
///   the other stages keep theirs.
/// * Every decoded layout is repaired through the normalisation rules of
///   SS §5.5; one that cannot be repaired (a duplicate tab, no primary) is reset
///   with a note too.
/// * With no `mips.wb.*` key but an old `mips.dock` layout, every stage gets its
///   default and [`LayoutNote::LegacyReset`] (the one-time notice) is returned.
///   `mips.dock` is only checked for presence, and never written again.
///
/// The shell logs the notes.
pub fn load_workbench(storage: Option<&dyn eframe::Storage>) -> (Workbench, Vec<LayoutNote>) {
    let mut wb = Workbench::new();
    let mut notes = Vec::new();
    let Some(storage) = storage else {
        return (wb, notes);
    };
    let stored = |key: &str| storage.get_string(key).is_some();
    if !WB_KEYS.iter().any(|(key, _)| stored(key)) && !stored(KEY_WB_META) {
        if stored(KEY_DOCK) {
            wb.migrated_notice = true;
            notes.push(LayoutNote::LegacyReset);
        }
        return (wb, notes);
    }
    for (key, kind) in WB_KEYS {
        let mut layout: Option<StageLayout> = load(Some(storage), key);
        let mode = if kind.compact { LayoutMode::Compact } else { LayoutMode::Wide };
        let repaired = layout.as_mut().is_some_and(|l| layout::normalize(l, kind, mode));
        match layout {
            Some(layout) if repaired => *wb.kind_layout_mut(kind) = layout,
            _ => {
                let note = LayoutNote::StageReset(kind.stage);
                if !notes.contains(&note) {
                    notes.push(note);
                }
            }
        }
    }
    (wb, notes)
}

/// Store the workbench: the four `mips.wb.*` stage layouts (with
/// `user_sized`, hidden groups and tabs and floating windows) and
/// `mips.wb.meta`. The old `mips.dock` key is left as it is, so an older build
/// still finds the layout it saved.
pub fn save_workbench(storage: &mut dyn eframe::Storage, wb: &Workbench) {
    for (key, kind) in WB_KEYS {
        eframe::set_value(storage, key, wb.kind_layout(kind));
    }
    let seen_before = load::<WbMeta>(Some(&*storage), KEY_WB_META).is_some_and(|m| m.legacy_layout_seen);
    let legacy_layout_seen = seen_before || wb.migrated_notice || storage.get_string(KEY_DOCK).is_some();
    eframe::set_value(storage, KEY_WB_META, &WbMeta { version: WB_LAYOUT_VERSION, legacy_layout_seen });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::Tab;
    use crate::workbench::DockGroup;
    use eframe::Storage as _;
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

    fn st(storage: &MemStorage) -> Option<&dyn eframe::Storage> {
        Some(storage)
    }

    fn leaf_of(dock: &egui_dock::DockState<Tab>, tab: Tab) -> Vec<Tab> {
        let path = dock.find_tab(&tab).expect("tab open");
        dock.leaf(path.node_path()).unwrap().tabs.clone()
    }

    /// A stage layout as stored, with `edit` applied to its RON text.
    fn stored_layout(layout: &StageLayout, edit: impl FnOnce(String) -> String) -> String {
        let mut storage = MemStorage::default();
        eframe::set_value(&mut storage, "x", layout);
        edit(storage.0.remove("x").unwrap())
    }

    #[test]
    fn round_trips_everything() {
        let mut storage = MemStorage::default();
        let mut settings = Settings { font_size: 17.0, ..Settings::default() };
        settings.machine.delay_slots = true;
        settings.add_recent(PathBuf::from("a.asm"));
        let mut wb = Workbench::new();
        wb.toggle_tab(Tab::Pipeline);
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

        assert_eq!(load_settings(st(&storage)), settings);
        let (loaded, notes) = load_workbench(st(&storage));
        assert!(notes.is_empty());
        assert!(!loaded.is_open(Tab::Pipeline) && loaded.is_open(Tab::Editor));
        assert_eq!(load::<Session>(st(&storage), KEY_SESSION), Some(session));
        assert_eq!(load::<BreakpointStore>(st(&storage), KEY_BREAKPOINTS), Some(store));
        assert!(storage.get_string(KEY_DOCK).is_none(), "the old key is never written");
    }

    /// Every stage's layout comes back, with the user's changes.
    #[test]
    fn round_trips_every_stage() {
        let mut storage = MemStorage::default();
        let mut wb = Workbench::new();
        wb.focus(Tab::Examples);
        wb.toggle_group(DockGroup::RunConsole);
        wb.focus(Tab::Encoding);
        wb.run.user_sized = true;
        let body = eframe::egui::Rect::from_min_size(eframe::egui::Pos2::ZERO, eframe::egui::vec2(1000.0, 800.0));
        wb.pop_out(Tab::Inspector, body);
        let compact = wb.run_compact.dock.find_tab(&Tab::Memory).unwrap();
        let _ = wb.run_compact.dock.set_active_tab(compact);
        save_workbench(&mut storage, &wb);
        for key in [KEY_WB_WRITE, KEY_WB_ASSEMBLE, KEY_WB_RUN, KEY_WB_RUN_COMPACT, KEY_WB_META] {
            assert!(storage.get_string(key).is_some(), "{key} written");
        }
        let (mut back, notes) = load_workbench(st(&storage));
        assert!(notes.is_empty(), "{notes:?}");
        let tabs = |l: &StageLayout| l.dock.iter_all_tabs().map(|(p, t)| (p, *t)).collect::<Vec<_>>();
        for (a, b) in [(&wb.write, &back.write), (&wb.assemble, &back.assemble), (&wb.run, &back.run)] {
            assert_eq!(tabs(a), tabs(b));
            assert_eq!(
                (a.user_sized, &a.hidden_groups, &a.hidden_tabs),
                (b.user_sized, &b.hidden_groups, &b.hidden_tabs)
            );
        }
        assert_eq!(tabs(&wb.run_compact), tabs(&back.run_compact));
        back.switch(Stage::Write);
        assert!(back.is_active(Tab::Examples), "the front tab of each leaf");
        back.switch(Stage::Assemble);
        assert!(back.is_active(Tab::Encoding));
        assert!(!back.run.dock.find_tab(&Tab::Inspector).unwrap().surface.is_main(), "floating windows round-trip");
        assert!(back.run.user_sized && back.run.hidden_groups == [DockGroup::RunConsole]);
        assert_eq!(load::<WbMeta>(st(&storage), KEY_WB_META), Some(WbMeta { version: 1, legacy_layout_seen: false }));
    }

    #[test]
    fn legacy_dock_resets_once_with_notice() {
        let mut storage = MemStorage::default();
        let old = "(surfaces:[Main((nodes:[Leaf((tabs:[Editor,Registers],active:(0)))]))])";
        storage.0.insert(KEY_DOCK.into(), old.into());
        let (wb, notes) = load_workbench(st(&storage));
        assert_eq!(notes, vec![LayoutNote::LegacyReset]);
        assert!(wb.migrated_notice);
        assert_eq!(leaf_of(&wb.write.dock, Tab::Reference), layout::WRITE_SIDE.to_vec(), "the defaults");
        save_workbench(&mut storage, &wb);
        assert_eq!(storage.get_string(KEY_DOCK).as_deref(), Some(old), "mips.dock is never written");
        assert!(load::<WbMeta>(st(&storage), KEY_WB_META).is_some_and(|m| m.legacy_layout_seen));
        let (wb, notes) = load_workbench(st(&storage));
        assert!(notes.is_empty() && !wb.migrated_notice, "only once");
        // Saving again keeps the flag, also once the old key is gone.
        save_workbench(&mut storage, &wb);
        storage.0.remove(KEY_DOCK);
        save_workbench(&mut storage, &wb);
        assert!(load::<WbMeta>(st(&storage), KEY_WB_META).is_some_and(|m| m.legacy_layout_seen));
        // A fresh install has nothing to say.
        assert!(load_workbench(st(&MemStorage::default())).1.is_empty());
        assert!(load_workbench(None).1.is_empty());
    }

    #[test]
    fn corrupt_stage_key_resets_only_that_stage() {
        let mut storage = MemStorage::default();
        let mut wb = Workbench::new();
        wb.toggle_tab(Tab::Outline);
        wb.toggle_tab(Tab::Memory);
        save_workbench(&mut storage, &wb);
        storage.0.insert(KEY_WB_RUN.into(), "(dock: (surfaces: [Main(".into());
        let (back, notes) = load_workbench(st(&storage));
        assert_eq!(notes, vec![LayoutNote::StageReset(Stage::Run)]);
        assert!(back.is_open(Tab::Memory), "Run: the default layout");
        assert!(!back.is_open(Tab::Outline), "Write keeps its layout");
        // A missing stage key (while others are stored) is reset the same way.
        storage.0.remove(KEY_WB_ASSEMBLE);
        let (_, notes) = load_workbench(st(&storage));
        assert_eq!(notes, vec![LayoutNote::StageReset(Stage::Assemble), LayoutNote::StageReset(Stage::Run)]);
    }

    #[test]
    fn unknown_tab_variant_resets_stage_without_panic() {
        let mut storage = MemStorage::default();
        let wb = Workbench::new();
        save_workbench(&mut storage, &wb);
        let newer = stored_layout(&wb.assemble, |ron| ron.replace("Encoding", "Disassembly"));
        assert!(newer.contains("Disassembly"));
        storage.0.insert(KEY_WB_ASSEMBLE.into(), newer);
        let unknown_group = stored_layout(&wb.write, |ron| ron.replace("hidden_groups:[]", "hidden_groups:[Sidebar]"));
        assert!(unknown_group.contains("Sidebar"), "{unknown_group}");
        storage.0.insert(KEY_WB_WRITE.into(), unknown_group);
        let (back, notes) = load_workbench(st(&storage));
        assert_eq!(notes, vec![LayoutNote::StageReset(Stage::Write), LayoutNote::StageReset(Stage::Assemble)]);
        assert!(back.is_open(Tab::Encoding) && back.is_open(Tab::Reference));
        // Duplicates and a missing primary cannot be repaired either.
        let mut twice = wb.run.clone();
        twice.dock.push_to_first_leaf(Tab::Memory);
        let mut no_code = wb.run.clone();
        let code = no_code.dock.find_tab(&Tab::Code).unwrap();
        no_code.dock.remove_tab(code);
        for broken in [twice, no_code] {
            storage.0.insert(KEY_WB_RUN.into(), stored_layout(&broken, |ron| ron));
            let (back, notes) = load_workbench(st(&storage));
            assert!(notes.contains(&LayoutNote::StageReset(Stage::Run)));
            assert_eq!(back.run.dock.iter_all_tabs().count(), 13, "the default Run dock");
        }
    }

    #[test]
    fn missing_new_tab_is_added() {
        let mut storage = MemStorage::default();
        let mut wb = Workbench::new();
        save_workbench(&mut storage, &wb);
        // A layout saved before Variables and Stack existed (and with a foreign tab).
        for tab in [Tab::Variables, Tab::Stack] {
            let path = wb.run.dock.find_tab(&tab).unwrap();
            wb.run.dock.remove_tab(path);
        }
        wb.run.dock.push_to_first_leaf(Tab::Outline);
        storage.0.insert(KEY_WB_RUN.into(), stored_layout(&wb.run, |ron| ron));
        let (back, notes) = load_workbench(st(&storage));
        assert!(notes.is_empty());
        assert_eq!(leaf_of(&back.run.dock, Tab::Variables), layout::RUN_BOTTOM.to_vec());
        assert!(back.run.dock.find_tab(&Tab::Outline).is_none(), "foreign tabs are dropped");
        assert_eq!(leaf_of(&back.run.dock, Tab::Code), vec![Tab::Code], "the primary is alone again");
    }

    #[test]
    fn hidden_tabs_round_trip() {
        let mut storage = MemStorage::default();
        let mut wb = Workbench::new();
        wb.toggle_tab(Tab::Pipeline);
        wb.toggle_tab(Tab::Problems);
        save_workbench(&mut storage, &wb);
        let (mut back, _) = load_workbench(st(&storage));
        assert_eq!(back.run.hidden_tabs, vec![Tab::Pipeline]);
        assert_eq!(back.write.hidden_tabs, vec![Tab::Problems]);
        assert!(!back.is_open(Tab::Pipeline) && !back.is_open(Tab::Problems), "normalisation keeps them hidden");
        back.focus(Tab::Pipeline);
        assert!(back.is_active(Tab::Pipeline) && back.run.hidden_tabs.is_empty());
        // Layouts without the field (older builds) still load.
        let old = stored_layout(&wb.write, |ron| ron.replace(",hidden_tabs:[Problems]", ""));
        assert!(!old.contains("hidden_tabs"), "{old}");
        storage.0.insert(KEY_WB_WRITE.into(), old);
        let (back, notes) = load_workbench(st(&storage));
        assert!(notes.is_empty() && back.is_open(Tab::Problems), "re-added: that layout did not hide it");
    }

    /// D60: Phosphor is stored as `theme: Dark` plus `phosphor: true`, so an
    /// older build reads the file as Dark.
    #[test]
    fn phosphor_choice_round_trips_and_reads_as_dark() {
        let mut storage = MemStorage::default();
        let mut settings = Settings::default();
        settings.set_theme_choice(crate::settings::ThemeChoice::Phosphor);
        save(&mut storage, &settings, &Session::default(), &BreakpointStore::default());
        let ron = storage.get_string(KEY_SETTINGS).unwrap();
        assert!(ron.contains("theme:Dark") && ron.contains("phosphor:true"), "{ron}");
        assert_eq!(load_settings(st(&storage)).theme_choice(), crate::settings::ThemeChoice::Phosphor);
        // What an older build sees: the known variant; the new field is ignored.
        #[derive(Deserialize)]
        struct OldSettings {
            theme: crate::settings::ThemePref,
        }
        let old: OldSettings = eframe::get_value(&storage, KEY_SETTINGS).expect("an older build decodes it");
        assert_eq!(old.theme, crate::settings::ThemePref::Dark);
    }

    #[test]
    fn old_settings_without_new_fields_load() {
        let mut storage = MemStorage::default();
        storage.0.insert(KEY_SETTINGS.into(), "(theme: Light, font_size: 16.0, run_speed: 30)".into());
        let s = load_settings(st(&storage));
        assert_eq!((s.theme, s.font_size, s.run_speed), (crate::settings::ThemePref::Light, 16.0, 30));
        assert!(
            !s.phosphor && s.live_check && s.lint_hints && s.listing_show_expansions,
            "defaults for the new fields"
        );
        assert_eq!(s.theme_choice(), crate::settings::ThemeChoice::Light);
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
        assert!(s.disabled_breakpoints.is_empty());
    }

    /// Disabled breakpoints round-trip through the session and the per-file
    /// store, and data stored before they existed loads with none (WN §15).
    #[test]
    fn disabled_breakpoints_persist() {
        let bp = |file: Option<&str>, line| SavedBreakpoint { file: file.map(str::to_string), line, word: 0 };
        let session = Session {
            file: Some(PathBuf::from("fact.asm")),
            breakpoints: vec![bp(None, 34)],
            disabled_breakpoints: vec![bp(None, 42), bp(Some("lib.asm"), 3)],
            ..Session::default()
        };
        let mut store = BreakpointStore::default();
        store.set(std::path::Path::new("fact.asm"), vec![bp(None, 34)]);
        store.set_disabled(std::path::Path::new("fact.asm"), vec![bp(None, 42)]);
        let mut storage = MemStorage::default();
        save(&mut storage, &Settings::default(), &session, &store);
        assert_eq!(load::<Session>(st(&storage), KEY_SESSION), Some(session));
        assert_eq!(load::<BreakpointStore>(st(&storage), KEY_BREAKPOINTS), Some(store));

        // Today's formats before the field: nothing disabled.
        let mut old = MemStorage::default();
        old.0.insert(
            KEY_SESSION.into(),
            "(file: Some(\"fact.asm\"), dirty: false, breakpoints: [(file: None, line: 34, word: 0)])".into(),
        );
        old.0.insert(KEY_BREAKPOINTS.into(), "(files: [(\"fact.asm\", [(line: 34)])])".into());
        let s = load::<Session>(st(&old), KEY_SESSION).expect("an old session decodes");
        assert_eq!((s.breakpoints, s.disabled_breakpoints), (vec![bp(None, 34)], Vec::new()));
        let store = load::<BreakpointStore>(st(&old), KEY_BREAKPOINTS).expect("an old store decodes");
        assert_eq!(store.get(std::path::Path::new("fact.asm")), vec![bp(None, 34)]);
        assert!(store.get_disabled(std::path::Path::new("fact.asm")).is_empty() && store.disabled.is_empty());
    }

    #[test]
    fn missing_or_corrupt_storage_falls_back() {
        assert_eq!(load_settings(None), Settings::default());
        let mut storage = MemStorage::default();
        storage.0.insert(KEY_SETTINGS.into(), "this is not ron".into());
        storage.0.insert(KEY_DOCK.into(), "(nope".into());
        assert_eq!(load_settings(st(&storage)), Settings::default());
        assert!(load::<Session>(st(&storage), KEY_SESSION).is_none());
        let (wb, notes) = load_workbench(st(&storage));
        assert!(wb.is_open(Tab::Memory), "the default layout");
        assert_eq!(notes, vec![LayoutNote::LegacyReset], "an old layout, readable or not, is only a presence check");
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
        assert!(s.draft_at.is_some(), "the draft's time, for the restore card");
        let s = Session::capture(&doc, None, LineEnding::Lf, true);
        assert_eq!(s.text, None);
        assert!(!s.dirty && s.draft_at.is_none());

        // Untitled, unmodified example: the text is kept so it comes back.
        let doc = Document::new("li $v0, 10\n".into(), None);
        let s = Session::capture(&doc, Some("hello.asm"), LineEnding::Lf, true);
        assert_eq!(s.text.as_deref(), Some("li $v0, 10\n"));
        assert_eq!(s.example_name.as_deref(), Some("hello.asm"));
        assert!(!s.dirty);
    }
}

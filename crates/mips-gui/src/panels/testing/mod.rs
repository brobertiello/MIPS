//! Shared test support for the panels (all `#[cfg(test)]`): the four panel
//! harnesses, the [`TestCtx`] every harness builds its [`PanelCtx`] from, and
//! the readability audit and busy-state scenarios that later waves fill in.
//! The harness APIs are frozen (PLAN §0 rule 11, §3 C19).

pub mod audit;
pub mod editor;
pub mod paint;
pub mod reference;
pub mod regs;
pub mod scenarios;

use crate::appearance::{self, StyleKey};
use crate::breakpoint_list::BreakpointBook;
use crate::commands::UiState;
use crate::document::Document;
use crate::panels::{Action, Chrome, MessageLog, Nav, PanelCtx, RunInfo};
use crate::run_state::RunView;
use crate::settings::Settings;
use crate::workbench::{LayoutMode, Stage};
use eframe::egui;
use mips_core::{Machine, MachineConfig};

/// Everything a [`PanelCtx`] borrows, owned.
pub struct TestCtx {
    pub machine: Machine,
    pub doc: Document,
    pub settings: Settings,
    pub log: MessageLog,
    pub run: RunInfo,
    pub nav: Nav,
    pub actions: Vec<Action>,
    pub ui: UiState,
    pub run_view: RunView,
    pub breakpoints: BreakpointBook,
    pub chrome: Chrome,
}

impl Default for TestCtx {
    fn default() -> Self {
        Self::new()
    }
}

impl TestCtx {
    /// An idle machine, an empty document and default settings.
    pub fn new() -> Self {
        Self {
            machine: Machine::new(MachineConfig::default()),
            doc: Document::default(),
            settings: Settings::default(),
            log: MessageLog::default(),
            run: RunInfo::default(),
            nav: Nav::default(),
            actions: Vec::new(),
            ui: UiState::default(),
            run_view: RunView::default(),
            breakpoints: BreakpointBook::default(),
            chrome: Chrome::default(),
        }
    }

    /// A panel context over this state (Write stage, Wide layout).
    pub fn cx(&mut self) -> PanelCtx<'_> {
        PanelCtx {
            machine: &mut self.machine,
            doc: &mut self.doc,
            settings: &mut self.settings,
            log: &mut self.log,
            run: &self.run,
            nav: &mut self.nav,
            actions: &mut self.actions,
            stage: Stage::Write,
            mode: LayoutMode::Wide,
            ui: &self.ui,
            run_view: &self.run_view,
            breakpoints: &self.breakpoints,
            chrome: &mut self.chrome,
        }
    }
}

/// Prepare a test context as the app does: the font hook and the default appearance.
pub fn install(ctx: &egui::Context) {
    crate::fonts::install(ctx);
    appearance::apply(ctx, StyleKey::of(&Settings::default()));
}

/// Names every public item of PLAN §3 C1–C20, so a renamed or removed contract
/// fails to compile (the C21 app hooks are covered by their call sites),
/// including the CORE-A / CORE-B additions (`Machine::deepest_call`,
/// `DeepestCall`, `Devices::{KEY_QUEUE_CAP, dropped_keys}`,
/// `MachineConfig::key_queue_cap`, `AsmReport::{symbols, data_items}`; R22).
///
/// The `use … as _` lines are the check itself (a path that does not resolve
/// fails to compile), so they are allowed to be otherwise unused.
#[test]
#[allow(unused_imports)]
fn contracts_are_reachable() {
    use crate::panels::{self, Tab};
    use crate::wb;
    use eframe::egui;

    // C1 theme
    use crate::theme::{DARK as _, LIGHT as _, PHOSPHOR as _, PipeStage, Syn as _, ThemeId, Tokens as _};
    use crate::theme::{Palette, palette as _, palette_ctx as _, tokens as _};
    let _ = ThemeId::palette;
    let _ = ThemeId::from_visuals;
    let _ = Palette::stage;
    let _ = Palette::is_phosphor;
    let _ = PipeStage::Flushed;
    // C2 appearance
    use crate::appearance::{apply as _, theme_id as _, visuals as _};
    // C3 fonts
    use crate::fonts::{MONO_500, MONO_600, PLEX_BUNDLED, SANS_500, SANS_600, SANS_700, install as _, installed as _};
    let _ = (MONO_500, MONO_600, PLEX_BUNDLED, SANS_500, SANS_600, SANS_700);
    // C4 clock
    use crate::clock::{ago as _, day_label as _, hh_mm as _, hh_mm_ss as _, local_hms as _};

    // C5 wb
    use wb::{Icon as _, Metrics as _, Role, RoleColors as _, Tone, TypeRole as _, metrics as _};
    use wb::{card as _, eyebrow as _, panel_frame as _, popover_frame as _, section as _};
    let _ = Tone::color;
    let _ = Role::colors;
    use wb::button::{ButtonKind, ButtonSize, DisabledTip, WbButton, checkbox16 as _, key_chip as _, link as _};
    use wb::button::{radio14 as _, small_button as _};
    use wb::icons::{disc as _, glyph_icon as _, icon_label as _, inline as _, paint as _};
    use wb::text::{RoleSpec as _, Weight as _, append as _, family as _, font as _, font_ctx as _, glyph_or as _};
    use wb::text::{job as _, label_with_glyphs as _, missing_glyphs as _, rich as _, row_height as _, spec as _};
    let button = WbButton::new("x")
        .icon(wb::Icon::Play)
        .key("F5")
        .kind(ButtonKind::Primary)
        .size(ButtonSize::Small)
        .enabled(true)
        .tooltip("t")
        .disabled_tip(DisabledTip::Dark { title: "a", note: "b" })
        .min_width(10.0);
    let _ = (WbButton::measure, WbButton::show, button);
    use wb::banner::{banner as _, notice as _, notice_strip as _, notice_tail as _};
    use wb::chip::{ChipKind as _, chip as _, dropdown_chip as _, toggle_chip as _};
    use wb::menu::{MenuItem, context_frame as _, context_menu as _, group_title as _, item as _, menu_frame as _};
    use wb::menu::{rule as _, title as _};
    use wb::tabs::{SegStyle as _, segmented as _, stage_tabs as _};
    let row = MenuItem::new("x")
        .key("F5")
        .check(true)
        .enabled(true)
        .sub(false)
        .submenu(false)
        .rule_above(false)
        .hot(false)
        .tooltip("t")
        .disabled_tooltip("d");
    let _ = row;
    use wb::focus::{keyboard_nav as _, ring as _, ring_rect as _, track as _};
    use wb::input::{Field as _, FieldState as _, text_field as _};
    use wb::metrics::{TAB_BAR_W, chrome_scale as _, metrics_ctx as _, text_w as _};
    use wb::space::{S2, S4, S6, S8, S12, S16, S20, S24};
    use wb::table::{RowState as _, dashed_rect as _, dashed_rule as _, header_cell as _, row_bg as _};
    use wb::tooltip::dark as _;
    let _ = (TAB_BAR_W, S2, S4, S6, S8, S12, S16, S20, S24);
    use wb::bitfields::{BitFieldsStyle as _, FieldBox as _, FieldTone as _, bit_fields as _};
    use wb::canvas::{grid as _, scanlines as _};
    use wb::window::{CloseReason as _, ModalSpec as _, Scrim as _, ToolAnchor as _, ToolSpec as _};
    use wb::window::{clamp_window as _, footer as _, modal as _, section_title as _, tool_window as _};

    // C6 workbench, persist
    use crate::persist::{LayoutNote as _, load_workbench as _, save_workbench as _};
    use crate::workbench::{DockGroup as _, LayoutMode, Stage, StageLayout, Workbench, WorkbenchSnapshot as _};
    let _ = (Stage::ALL, Stage::number, Stage::label, LayoutMode::of, LayoutMode::gutter, LayoutMode::gap);
    let _ = StageLayout::new;
    let _ = (Workbench::new, Workbench::dock, Workbench::dock_mut, Workbench::layout_for, Workbench::switch);
    let _ = (Workbench::focus, Workbench::is_open, Workbench::is_active, Workbench::toggle_tab);
    let _ = (Workbench::toggle_group, Workbench::view_toggles, Workbench::reset, Workbench::snapshot);
    let _ = (Workbench::restore, Workbench::pop_out, Workbench::prepare, Workbench::show);
    let _ = (Workbench::set_input_waiting, Workbench::after_frame);

    // C7 tabs
    use panels::{BadgeMark as _, TabBadge as _};
    let _ = (Tab::ALL, Tab::title, Tab::menu_title, Tab::stage, Tab::group, Tab::is_primary, Tab::is_optional);
    let _ = Tab::alias_in;

    // C8 Panels, PanelCtx, Action, Nav, live, log
    use panels::{Chrome as _, EditorSelect, ListingKind, ListingSegment, ListingSelection, Panels};
    let _ = (Panels::new, Panels::tab_ui, Panels::badge, Panels::tab_bar_accessory, Panels::machine_strip);
    let mut t = TestCtx::new();
    let mut cx = t.cx();
    cx.act(panels::Action::RunAgain);
    let _ = cx.can_edit_state();
    cx.mark_state_edited();
    cx.note(crate::status_bar::NoteKind::Info, "note");
    let _ = [
        panels::Action::SwitchStage(Stage::Run),
        panels::Action::JumpToLatest,
        panels::Action::RewindTo(0),
        panels::Action::FocusConsoleInput,
        panels::Action::PopOut(Tab::Machine),
        panels::Action::ShowInPipeline(0),
        panels::Action::ShowInStack(0),
        panels::Action::SetBreakpointEnabled(0, true),
        panels::Action::OpenSettingsAt(crate::settings::SettingsFocus::Theme),
        panels::Action::LocateInclude(mips_core::SourceLoc::new(0, 1)),
        panels::Action::OpenExportSheet(None),
        panels::Action::OpenReferenceWindow(None),
    ];
    let nav = &t.nav;
    let _ = (&nav.listing_selection, &nav.listing_segment, &nav.editor_insert, &nav.editor_select);
    let _ = (&nav.problems_focus, &nav.pipeline_select, &nav.stack_addr, nav.open_messages_popover);
    let _ = ListingSelection { addr: 0, kind: ListingKind::Code };
    let _ = (ListingKind::Data, ListingSegment::KText);
    let _ = EditorSelect { loc: mips_core::SourceLoc::new(0, 1), column: 1, len: 1 };
    let mut live = panels::live::LiveSnapshot::<u8>::new();
    let _ = live.get_or_update(1, || 0);
    use panels::{LogSource, LogTime};
    let _ = LogTime { h: 0, m: 0, s: 0 };
    t.log.push_from(LogSource::Run, panels::LogKind::Info, "x");
    let entry = &t.log.entries[0];
    let _ = (&entry.time, &entry.source, &entry.label, &entry.file);

    // C9 commands, shortcuts
    use crate::commands::{AsmState, Command, EditorCommand, ShellWindow, UiState};
    let _ = [
        Command::ToggleGroup(crate::workbench::DockGroup::RunConsole),
        Command::OpenWindow(ShellWindow::Settings(None)),
        Command::OpenWindow(ShellWindow::Breakpoints),
        Command::OpenWindow(ShellWindow::Statistics),
        Command::OpenWindow(ShellWindow::Reference(None)),
        Command::SetTheme(crate::settings::ThemeChoice::Phosphor),
    ];
    let _ = (EditorCommand::Cut, EditorCommand::Copy, EditorCommand::Paste, EditorCommand::ALL.len());
    let _ = AsmState::Stale { edits: 0 };
    let ui = UiState::default();
    let _ = (ui.stage, ui.doc_empty, ui.edit_can_undo, ui.edit_can_redo, ui.edit_has_selection, ui.asm);
    let _ = (ui.history_len, ui.history_limit, ui.breakpoints);
    let _ = crate::shortcuts::EDITOR_KEYS;

    // C10 settings
    use crate::settings::{Settings, SettingsFocus, SettingsPage as _, ThemeChoice as _, ThemePref as _};
    let _ = (Settings::theme_choice, Settings::set_theme_choice, SettingsFocus::page);
    let s = Settings::default();
    let _ = (s.phosphor, s.live_check, s.lint_hints, s.listing_show_expansions);
    let _ = crate::settings_ui::LoadedState::default().last_reassemble_reason;

    // C11 run model
    use crate::run_state::{ANIMATE_BELOW, HANDLER_LOOP_MIN, SNAPSHOT_HZ, STUCK_REPEATS};
    let _ = (ANIMATE_BELOW, HANDLER_LOOP_MIN, SNAPSHOT_HZ, STUCK_REPEATS);
    use crate::run_state::{BackRefusal as _, ExceptionInfo as _, GoalInfo as _, GoalKind as _, HandlerInfo as _};
    use crate::run_state::{IrqSource as _, LastStop as _, Overlays as _, Phase as _, RunSituation as _};
    use crate::run_state::{RunView, SourceSnapshot as _, Stop as _, classify as _};
    let _ = RunView::default();
    use crate::history_bar::{HistoryBarCtx as _, show as _};
    use crate::run_controls::run_controls as _;
    use crate::run_controls::{Ctl as _, Primary as _, PrimaryKind as _, PrimaryStyle as _, RunControls as _};
    use crate::run_loop::speed_short as _;

    // C12 document and build model
    let doc = crate::document::Document::default();
    let _ = (&doc.encoding, doc.lossy, doc.crlf, &doc.opened_at, &doc.saved_at, &doc.draft_saved_at);
    let _ = (&doc.saved_text, &doc.assembled_text, &doc.last_build, &doc.live, doc.encoding_notice_dismissed);
    let _ = (&doc.kept_build_at, doc.unsaved_edits(), doc.stale_hunks(), doc.dirty_since(), doc.problems());
    use crate::build_report::{BuildReport, BuildStats as _, ErrorAction as _, ErrorEntry as _, ErrorKind as _};
    use crate::build_report::{IncludeFailure as _, Lint as _, LintKind as _, LiveState as _, MixKind as _};
    use crate::build_report::{Outcome as _, Problem as _, ProblemFix as _, ProblemView as _, QuickFix as _};
    let _ = BuildReport::build;
    use crate::app::AssembleOutcome as _;
    use panels::editor::edits::{TextEditOp as _, apply_edits as _};

    // C13 header, status bar, stage models, menus
    use crate::header::{APP_BRAND, HeaderAction as _, HeaderAnchors as _, HeaderControl as _, HeaderCtx as _};
    use crate::header::{HeaderResponse as _, StageHeader as _, StageInputs as _, show as _};
    let _ = APP_BRAND;
    use crate::assemble_stage::{header as _, run_available as _, stale_strip as _, status as _};
    use crate::menus::{MenuCtx as _, app_menu as _, export_menu as _, tab_description as _};
    use crate::status_bar::{StatusClick as _, StatusItem as _, StatusLead as _, StatusLine as _, StatusRole as _};
    use crate::status_bar::{line_for as _, show as _, status_caps as _};
    use crate::write_stage::{assemble_available as _, header as _, status as _};

    // C14 notifications
    use crate::notify::UndoToken as _;
    use crate::notify::{Notice as _, NoticeAction, NoticeBuilder, NoticeKind, Notifier, Surface as _, Ttl};
    let _ = NoticeBuilder::new(NoticeKind::Info, "x")
        .detail("d")
        .toast()
        .status_only()
        .action(NoticeAction::Dismiss)
        .ttl(Ttl::Sticky)
        .bold(0..1)
        .icon(wb::Icon::Info);
    let _ = (Notifier::note, Notifier::push, Notifier::status_note, Notifier::toasts, Notifier::tick);
    let _ = (Notifier::dismiss, Notifier::trigger, Notifier::take_triggered, Notifier::next_deadline);
    use crate::toasts::{ToastAnchor as _, show as _};

    // C15 window plumbing
    use crate::dialogs::{PromptChoice as _, PromptCtx as _, PromptTexts as _, WelcomeChoice, WindowCtx as _};
    use crate::dialogs::{about_window as _, prompt_texts as _, shortcuts_window as _, unsaved_prompt as _};
    let _ = (WelcomeChoice::OpenExamples, WelcomeChoice::Start);
    let _ = (crate::settings_ui::SettingsUi::open, crate::settings_ui::SettingsUi::show);
    use crate::breakpoint_list::BreakpointEvent;
    let _ = (BreakpointEvent::SetEnabled(0, true), BreakpointEvent::SetAllEnabled(false));
    let _ = crate::include_viewer::ViewerEvent::Assemble;
    use crate::include_viewer::{IncludeViewer, ViewerEvent};
    let _: fn(&mut IncludeViewer, &egui::Context, &mut crate::dialogs::WindowCtx) -> Vec<ViewerEvent> =
        IncludeViewer::show;
    let _ = crate::statistics::StatisticsWindow::show;
    use crate::range_dialog::{PrefillSource as _, RangeDialog, RangeRequest as _};
    let _ = (RangeDialog::open_with, RangeDialog::show);
    use crate::export_sheet::{ExportSheet, ExportSheetEvent as _};
    let _ = (ExportSheet::open, ExportSheet::show);
    use crate::reference_window::{ReferenceWindow, ReferenceWindowEvent as _};
    let _ = (ReferenceWindow::open, ReferenceWindow::show);

    // C16 breakpoint book
    use crate::breakpoint_list::BreakpointBook;
    let _ = (BreakpointBook::total, BreakpointBook::is_disabled, BreakpointBook::hits);
    let _ = (BreakpointBook::disabled_count, BreakpointBook::first_disabled_line);
    let _ = (BreakpointBook::record_hit, BreakpointBook::clear_hits);

    // C17 mips-core (types and stubs by SCAFFOLD)
    use mips_core::{CallFrame as _, FrameKind as _, Machine, MemPreview as _, Preview as _, RegSlot as _};
    use mips_core::{MachineEvent, RegTarget as _};
    let _ = (Machine::call_stack, Machine::call_stack_dropped, Machine::preview_next, Machine::exec_count);
    let _ = (Machine::exec_counts, Machine::edit_registers, Machine::edit_memory, Machine::last_div_by_zero);
    let _ = MachineEvent::DivByZero { pc: 0 };
    let _ = mips_core::io::Console::dropped_lines;
    // CORE-A / CORE-B additions (R22).
    use mips_core::DeepestCall as _;
    let _ = (Machine::deepest_call, mips_core::mmio::Devices::KEY_QUEUE_CAP, mips_core::mmio::Devices::dropped_keys);
    let _ = mips_core::MachineConfig::default().key_queue_cap;
    let report = mips_core::assembler::assemble_report("", &mips_core::AsmOptions::default());
    let _ = (&report.symbols, &report.data_items);

    // C18 per-panel hooks
    use panels::{code_view, console, devices, editor, machine, registers};
    let _ = (registers::RegistersPanel::gpr_ui, registers::RegistersPanel::fpu_ui, registers::RegistersPanel::cp0_ui);
    let _ = (registers::RegistersPanel::badge, devices::DevicesPanel::ui, console::ConsolePanel::summary);
    let _ = console::ConsoleSummary::default();
    let _ = (code_view::CodeViewPanel::selected_loc, code_view::CodeViewPanel::select_loc);
    let _ = machine::MachinePanel::strip;
    let _ = (editor::EditorPanel::can_undo, editor::EditorPanel::can_redo, editor::EditorPanel::has_selection);
    let _ = (editor::EditorPanel::status_hint, editor::caret_target);
    let _ = (editor::EditorRequest::Cut, editor::EditorRequest::Copy, editor::EditorRequest::Paste);
    let _ = (panels::outline::OutlinePanel::badge, panels::problems::ProblemsPanel::tab_bar_accessory);
    let _ = (panels::example_list::ExampleListPanel::ui, panels::report::ReportPanel::new);
    let _ = (panels::layout_map::LayoutMapPanel::ui, panels::encoding::EncodingPanel::ui);
    let _ = (panels::stack::StackPanel::ui, panels::variables::VariablesPanel::ui);

    // C19 test support
    use crate::panels::testing::audit::audit as _;
    use crate::panels::testing::audit::{
        AuditOptions as _, AuditProblem as _, AuditRule as _, MIN_CONTRAST, assert_readable as _,
    };
    use crate::panels::testing::scenarios::{Scenario as _, scenario as _};
    let _ = (MIN_CONTRAST, TestCtx::cx, install);

    // C20 APIs published by later packages
    use crate::lints::run as _;
    use crate::live_check::LiveChecker;
    use crate::quickfix::{extract as _, fix_all as _};
    use crate::text_diff::{Hunk as _, line_hunks as _};
    let _ = (LiveChecker::new, LiveChecker::new_inline, LiveChecker::tick);
    use code_view::hints::{Hint as _, HintEngine, LineSpan as _, fmt_value as _};
    use code_view::story::{BannerSpec as _, RowKind as _, RowOverride as _, StoryCtx as _, banner as _};
    use code_view::story::{crumb as _, focus_line as _, history_label as _, row_overrides as _, top_strip as _};
    let _ = (HintEngine::new, HintEngine::hints);
    use registers::cp0::badge as _;
    use registers::popover::{EditPopover, PopoverOutcome as _, show as _};
    let _ = EditPopover::new(mips_core::RegTarget::Pc, "pc", 0, egui::Rect::ZERO);
    use registers::fault::FaultContext;
    let _ = FaultContext::from_machine;
    use panels::memory::edit::{EditCardOutcome as _, MemEdit, MemEditKey as _, MemEditPreview as _, edit_card as _};
    let _ = (MemEdit::new, MemEdit::validate, MemEdit::commit);
    use crate::dialogs::welcome::{reopen_failed_notice as _, restored_draft_notice as _};
    use crate::include_viewer::body::{IncludeBodyCtx as _, IncludeScroll as _, include_body as _};
    use editor::help::{instantiate_operation as _, parse_operands as _};
    use editor::hover::card as _;
}

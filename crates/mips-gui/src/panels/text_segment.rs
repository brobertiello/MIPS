//! The Assemble stage Listing (WA §5.3): the assembled program, one row per
//! instruction word, in the segments `.text`, `.data` and `.ktext`.
//!
//! Top to bottom: a 34 px header strip (LISTING, the segment control, Show
//! pseudo expansions, Hex ▾, Follow PC / Go to PC / the go-to box while the
//! program runs, and a hint), at most one banner (out of date, or assembled
//! with warnings), the table (gutter, ADDRESS, CODE, [BINARY], BASIC, LINE,
//! SOURCE) and a 28 px footer that sums up the build. A failed build shows
//! the failure view ([`failure`]) instead of the table. The rows are drawn
//! by hand inside one `ScrollArea` viewport, so only the visible rows are
//! laid out each frame.
//!
//! The Run stage's transitional Code view wraps this panel (until R-CODE):
//! there ([`Stage::Run`]) the Listing shows the PC from the first step on and
//! no Assemble banners or failure view.

pub mod data_model;
pub mod failure;
pub mod model;
#[cfg(test)]
mod shots;
#[cfg(test)]
pub mod test_support;
#[cfg(test)]
mod tests;

use self::data_model::{DataModel, declaration_text};
use self::failure::{FailureEvent, FailureModel};
use self::model::{GotoTarget, RowModel, Section, SourceKind};
use super::{Action, ListingKind, ListingSegment, ListingSelection, PanelCtx, RefTarget, Tab};
use crate::assemble_stage::{self, BuildState, build_state};
use crate::breakpoint_list::BreakpointBook;
use crate::build_report::{BuildReport, LintKind, Outcome, QuickFix};
use crate::document::Document;
use crate::format::{bin32, hex32};
use crate::header;
use crate::panels::TabBadge;
use crate::panels::editor::edits::{TextEditOp, apply_edits};
use crate::theme::{Palette, palette};
use crate::wb::button::{ButtonKind, ButtonSize, WbButton, checkbox16, small_button};
use crate::wb::input::{Field, FieldState, text_field};
use crate::wb::menu::{self, MenuItem};
use crate::wb::tabs::{SegStyle, segmented};
use crate::wb::text::{self, GlyphText, Weight};
use crate::wb::{Icon, Role, TypeRole, focus, icons, metrics};
use crate::workbench::Stage;
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Layout, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder,
    Vec2, pos2, vec2,
};
use mips_core::isa::{self, DisasmOptions, Instr, Op};
use mips_core::program::{Diagnostic, Program, SourceLoc, TextEntry};
use mips_core::{Machine, Status, docs};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

/// Show a centred, de-emphasised hint that fills the remaining space
/// (used by panels when there is nothing to display yet).
pub fn empty_state(ui: &mut Ui, text: &str) {
    ui.centered_and_justified(|ui| {
        ui.weak(text);
    });
}

/// Column explanations shown by the legend (hover LISTING).
const LEGEND: &[(&str, &str)] = &[
    (
        "Gutter",
        "Click the gutter to set or clear a breakpoint (or select the row and press F9): running stops \
         before that instruction. While the program runs, the PC row (the next instruction) is highlighted; \
         ▲ marks a line with an assembler warning.",
    ),
    ("Address", "Where the instruction word is stored in memory. Every instruction takes 4 bytes."),
    (
        "Code",
        "The 32-bit machine code in hexadecimal: what the CPU really fetches. \
         It is highlighted if the program overwrote it while running.",
    ),
    ("Binary", "The same word as 32 bits in groups of four; each group is one hex digit (Hex ▾ ▸ Hex + binary)."),
    (
        "Basic",
        "The real hardware instruction decoded from the machine code, with label names for branch and jump targets.",
    ),
    ("Line", "The source line that produced the word (file:line for an included file)."),
    (
        "Source",
        "The labels and the statement you wrote. When a pseudo-instruction expands to several words, \
         the extra words are shown as ↳ (mnemonic, part k).",
    ),
];

/// The strip's hint on the right (verbatim).
pub const STRIP_HINT: &str = "click a row to see its encoding · gutter sets breakpoints";
/// Why `.ktext` is off (verbatim).
pub const NO_KTEXT: &str = "No .ktext in this program — exceptions stop the program.";
/// Run to here's tooltip (WN §3, verbatim).
pub const RUN_TO_TIP: &str = "Run to here: run until the PC reaches this instruction, then pause.";
/// Why Run to here is off.
pub const RUN_TO_OFF: &str = "The program is not runnable. Assemble or reset it (F12) first.";
/// Why Show in Pipeline is off (WN §3, verbatim).
pub const NOT_RUN_YET: &str = "This instruction has not run yet.";
/// The stale banner's title (verbatim).
pub const STALE_TITLE: &str = "This listing is out of date.";
/// The tail of the stale banner's text (verbatim).
const STALE_TAIL: &str = "Addresses below may no longer match your code.";
/// The Show pseudo expansions chip's label when the full one does not fit.
pub const EXPANSIONS_SHORT: &str = "Expansions";
/// Opacity of the table while the listing is out of date (WA §5.3.2).
pub const STALE_OPACITY: f32 = 0.45;

/// Something the user did in the table, applied after drawing.
#[derive(Clone, Debug, PartialEq)]
enum RowEvent {
    Select(u32),
    SelectData(u32),
    Inspect(u32),
    ToggleBreakpoint(u32),
    GotoSource(SourceLoc),
    RunTo(u32),
    ShowInMemory(u32),
    ShowInPipeline(u32),
    Reference(Op),
    Copy(String),
}

/// A request to scroll the table to a row this frame.
#[derive(Clone, Copy, Debug)]
struct ScrollRequest {
    row: usize,
    /// Centre the row; otherwise just bring it into view.
    center: bool,
}

/// A one-line message under the strip (go-to results and failures).
struct Note {
    error: bool,
    text: String,
}

/// What the strip asked for this frame.
#[derive(Default)]
struct StripRequest {
    goto: Option<u32>,
    jump_to_pc: bool,
    /// Height of the strip's second row (the live controls wrapped), or 0.
    extra_height: f32,
}

/// How long a row shown by navigation from elsewhere stays tinted, in seconds.
const FLASH_SECONDS: f64 = 1.5;

/// Who asked to go to an instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GoTo {
    /// The user picked it in this panel (the go-to box): select it, which
    /// also shows it in the Inspector.
    Select,
    /// The shell or another panel (`nav.text_addr`: assemble, reset, pause,
    /// breakpoints, "Show in Text Segment"): only scroll to it and tint it
    /// briefly. Selecting would pin the Inspector and stop it following the PC.
    Reveal,
}

/// Everything the Listing derives from one program, built once per program
/// (and again when Show pseudo expansions changes).
#[derive(Debug)]
pub struct Models {
    pub user: RowModel,
    pub kernel: RowModel,
    pub data: DataModel,
    /// First words of the lines with an assembler warning (▲ in the gutter).
    pub warn_addrs: BTreeSet<u32>,
    /// The first word of each source line that produced code (a build with a
    /// thousand warnings looks them up every frame).
    first_words: HashMap<SourceLoc, u32>,
}

impl Models {
    fn build(program: &Program, expansions: bool) -> Models {
        let mut first_words = HashMap::new();
        for e in program.text.iter().filter(|e| e.expansion_index == 0) {
            first_words.entry(e.loc).or_insert(e.addr);
        }
        let warn_addrs = program
            .diagnostics
            .iter()
            .filter(|d| !d.is_error())
            .filter_map(|d| first_words.get(&d.loc).copied())
            .collect();
        Models {
            user: RowModel::build(&program.text, Section::User, expansions),
            kernel: RowModel::build(&program.text, Section::Kernel, expansions),
            data: DataModel::build(program),
            warn_addrs,
            first_words,
        }
    }

    /// The first word of the first assembler warning in `diagnostics` whose
    /// line produced code (WA §5.3.2, §5.5), if any did.
    fn first_warning_addr(&self, diagnostics: &[Diagnostic]) -> Option<u32> {
        diagnostics.iter().filter(|d| !d.is_error()).find_map(|d| self.first_words.get(&d.loc).copied())
    }

    fn code(&self, section: Section) -> &RowModel {
        match section {
            Section::User => &self.user,
            Section::Kernel => &self.kernel,
        }
    }

    /// Rows in the current view.
    fn rows_in(&self, segment: ListingSegment) -> usize {
        match segment {
            ListingSegment::Text => self.user.rows.len(),
            ListingSegment::KText => self.kernel.rows.len(),
            ListingSegment::Data => self.data.rows.len(),
        }
    }
}

/// The section a code segment shows.
fn section_of(segment: ListingSegment) -> Option<Section> {
    match segment {
        ListingSegment::Text => Some(Section::User),
        ListingSegment::KText => Some(Section::Kernel),
        ListingSegment::Data => None,
    }
}

fn segment_of(section: Section) -> ListingSegment {
    match section {
        Section::User => ListingSegment::Text,
        Section::Kernel => ListingSegment::KText,
    }
}

/// The failure view's model, cached per build and document revision.
struct FailureCache {
    build: Arc<BuildReport>,
    revision: u64,
    model: Arc<FailureModel>,
    /// The fix each card's chip applies now (`None`: no fix, or no longer applies).
    fixes: Vec<Option<QuickFix>>,
}

/// The Listing panel.
pub struct TextSegmentPanel {
    /// Keep the PC row scrolled into view (and its segment shown).
    follow_pc: bool,
    /// Show the BINARY column (Hex ▾ ▸ Hex + binary).
    show_binary: bool,
    /// The strip (drawn before the table) had room for the Hex ▾ chip;
    /// without it the BINARY column gives way too (R89: SOURCE stays readable).
    binary_room: bool,
    /// The segment shown.
    segment: ListingSegment,
    /// Address of the selected code row. Only the user selects rows (click,
    /// arrow keys, go-to box); each selection is sent to the Inspector.
    selected: Option<u32>,
    /// Address of the selected `.data` row.
    data_selected: Option<u32>,
    /// Row revealed by navigation from elsewhere, tinted until the time
    /// (`InputState::time`) given.
    flash: Option<(u32, f64)>,
    goto_input: String,
    note: Option<Note>,
    /// The models of the program they were built for.
    cache: Option<(Arc<Program>, bool, Arc<Models>)>,
    failure: Option<FailureCache>,
    /// PC seen last frame (to detect when it moves).
    last_pc: Option<u32>,
    scroll: Option<ScrollRequest>,
    /// The table's scroll offset last frame (to bring a row into view).
    offset: f32,
    /// The table's opacity last frame (1, or [`STALE_OPACITY`] while out of date).
    opacity: f32,
    /// The table's rect last frame while it was dimmed (out of date), for audits.
    dimmed: Option<Rect>,
}

impl Default for TextSegmentPanel {
    fn default() -> Self {
        Self::new()
    }
}

/// Whether the program has started: the PC row, Follow PC, Go to PC and the
/// go-to box show from then on (WA §5.3.1, §5.3.3). Before its first step a
/// freshly assembled program is a static build view; the Run stage shows the
/// PC as soon as a program is loaded.
fn is_live(machine: &Machine, run_stage: bool) -> bool {
    machine.program.is_some()
        && match machine.status {
            Status::Idle => false,
            Status::Ready => run_stage || machine.stats.instructions > 0,
            Status::WaitingForInput(_) | Status::Halted(_) => true,
        }
}

impl TextSegmentPanel {
    pub fn new() -> Self {
        Self {
            follow_pc: true,
            show_binary: false,
            binary_room: true,
            segment: ListingSegment::Text,
            selected: None,
            data_selected: None,
            flash: None,
            goto_input: String::new(),
            note: None,
            cache: None,
            failure: None,
            last_pc: None,
            scroll: None,
            offset: 0.0,
            opacity: 1.0,
            dimmed: None,
        }
    }

    /// Address of the code row the user selected (click, arrow keys, go-to
    /// box), while a code segment is shown. F9 toggles its breakpoint while
    /// this tab is in front.
    pub fn selected(&self) -> Option<u32> {
        let section = section_of(self.segment)?;
        self.selected.filter(|&addr| Section::of(addr) == section)
    }

    /// Select the code row at `addr`, as a click does, and show its segment
    /// (used by the shell's tests and by the Run Code view, R14).
    pub fn select(&mut self, addr: u32) {
        self.selected = Some(addr);
        self.segment = segment_of(Section::of(addr));
    }

    /// The listing's dimmed table (out of date) as drawn last frame: exempt
    /// from the readability audit by design (WA §5.3.2).
    #[cfg(test)]
    pub fn dimmed_rect(&self) -> Option<Rect> {
        self.dimmed
    }

    /// The segment shown.
    pub fn segment(&self) -> ListingSegment {
        self.segment
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let p = palette(ui);
        let s = metrics(ui).s;
        let run_stage = cx.stage == Stage::Run;
        let program = cx.machine.program.clone();
        let build = cx.doc.last_build.clone();
        let failed = !run_stage && build.as_ref().is_some_and(|b| b.outcome == Outcome::Failed);
        let state = if run_stage { BuildState::None } else { build_state(cx.doc, cx.ui) };
        let models = program.as_ref().map(|p| self.models_for(p, cx.settings.listing_show_expansions, !run_stage));
        let live = is_live(cx.machine, run_stage);
        let pc = live.then_some(cx.machine.cpu.pc);
        if let Some(segment) = cx.nav.listing_segment.take() {
            self.segment = segment;
        }
        let has_kernel = models.as_ref().is_some_and(|m| !m.kernel.rows.is_empty());
        if self.segment == ListingSegment::KText && !has_kernel {
            self.segment = ListingSegment::Text;
        }
        // Follow PC shows the PC's segment when the PC moves (into .ktext and back).
        if self.follow_pc
            && pc != self.last_pc
            && let (Some(pc), Some(program)) = (pc, program.as_deref())
            && program.text_index(pc).is_some()
        {
            self.segment = segment_of(Section::of(pc));
        }

        let full = ui.available_rect_before_wrap();
        let strip_h = (34.0 * s).round();
        let footer_h = (28.0 * s).round();
        let strip_rect = Rect::from_min_size(full.min, vec2(full.width(), strip_h));
        let mut strip_ui = ui.new_child(
            UiBuilder::new().max_rect(strip_rect).id_salt("listing-strip").layout(Layout::left_to_right(Align::Center)),
        );
        let request = self.strip(&mut strip_ui, cx, program.as_deref(), live, has_kernel, &p);
        let mut top = strip_rect.bottom() + request.extra_height;

        if let Some(note) = &self.note {
            let color = if note.error { p.error } else { p.accent };
            let laid = text::glyph_text(
                ui,
                TypeRole::Ui,
                &note.text,
                color,
                TextWrapping::truncate_at_width((full.width() - 24.0 * s).max(1.0)),
            );
            let h = laid.size().y + 6.0 * s;
            laid.paint(ui.painter(), pos2(full.left() + 12.0 * s, top + 3.0 * s), color);
            top += h;
        }
        let nav_addr = cx.nav.text_addr.take();

        // At most one banner (WA §5.3.2): out of date, else assembled with warnings.
        let stale = !failed && program.is_some() && state == BuildState::Stale;
        // The strip shows the one warning count (R89) when the assembler warned
        // (lints alone keep the ok look, WA §2.4).
        let warnings = match (&build, state) {
            (Some(b), BuildState::Ok { warnings })
                if warnings > 0 && b.outcome == Outcome::Ok && b.warning_count() > 0 =>
            {
                Some(warnings)
            }
            _ => None,
        };
        if !failed && program.is_some() {
            let banner_rect = Rect::from_min_max(pos2(full.left(), top), pos2(full.right(), full.bottom()));
            let mut banner_ui = ui.new_child(UiBuilder::new().max_rect(banner_rect).id_salt("listing-banner"));
            if stale {
                if stale_banner(&mut banner_ui, &stale_text(cx.doc, build.as_deref()), &p) {
                    cx.act(Action::Assemble);
                }
            } else if let (Some(n), Some(b)) = (warnings, build.as_deref()) {
                match warnings_strip(&mut banner_ui, n, first_warning_line(b, models.as_deref()), &p) {
                    Some(StripAction::Review) => cx.act(Action::Focus(Tab::Report)),
                    Some(StripAction::Run) => cx.act(Action::Run),
                    None => {}
                }
            }
            top = banner_ui.min_rect().bottom().max(top);
        }

        let footer_rect = Rect::from_min_max(pos2(full.left(), full.bottom() - footer_h), full.max);
        let body = Rect::from_min_max(pos2(full.left(), top), pos2(full.right(), footer_rect.top()));
        let mut selection_line = None;

        if failed && let Some(build) = &build {
            self.failure_view(ui, body, build, cx);
        } else {
            self.failure = None;
            match (&program, &models) {
                (Some(program), Some(models)) => {
                    let now = ui.input(|i| i.time);
                    if let Some(addr) = nav_addr {
                        self.go_to(addr, GoTo::Reveal, pc, now, program, models, cx);
                    }
                    if let Some(addr) = request.goto {
                        self.go_to(addr, GoTo::Select, pc, now, program, models, cx);
                    }
                    let flash = match self.flash {
                        Some((addr, until)) if until > now => {
                            ui.ctx().request_repaint();
                            Some((addr, ((until - now) / FLASH_SECONDS) as f32))
                        }
                        _ => {
                            self.flash = None;
                            None
                        }
                    };
                    if request.jump_to_pc {
                        self.jump_to_pc(cx.machine.cpu.pc, program, models);
                    }
                    if self.follow_pc
                        && pc != self.last_pc
                        && let Some(section) = section_of(self.segment)
                        && let Some(row) = pc.and_then(|pc| models.code(section).row_of_addr(program, pc))
                    {
                        self.scroll.get_or_insert(ScrollRequest { row, center: false });
                    }
                    self.last_pc = pc;
                    let mut body_ui = ui.new_child(UiBuilder::new().max_rect(body).id_salt("listing-body"));
                    self.keyboard_navigation(&body_ui, program, models, cx);
                    self.opacity = if stale { STALE_OPACITY } else { 1.0 };
                    self.dimmed = stale.then_some(body);
                    if self.opacity < 1.0 {
                        body_ui.multiply_opacity(self.opacity);
                    }
                    let view = TableView {
                        program,
                        models,
                        machine: &*cx.machine,
                        breakpoints: cx.breakpoints,
                        reg_names: cx.settings.reg_names,
                        show_binary: self.show_binary && self.binary_room,
                        segment: self.segment,
                        selected: self.selected,
                        data_selected: self.data_selected,
                        flash,
                        pc,
                        live,
                        can_run: matches!(cx.machine.status, Status::Ready | Status::WaitingForInput(_)),
                        source: &|loc| source_line(cx.doc, &cx.run_view.sources, loc),
                        pal: p,
                    };
                    let events = if models.rows_in(self.segment) == 0 {
                        empty_state(&mut body_ui, empty_text(self.segment));
                        Vec::new()
                    } else {
                        self.draw_table(&mut body_ui, &view)
                    };
                    if !events.is_empty() {
                        // The new selection (and the Inspector, via `nav`) show on the next frame.
                        ui.ctx().request_repaint();
                    }
                    for event in events {
                        self.apply(event, ui, cx);
                    }
                    selection_line = self.selected_line(program, models);
                }
                _ => {
                    self.last_pc = pc;
                    let mut body_ui = ui.new_child(UiBuilder::new().max_rect(body).id_salt("listing-empty"));
                    empty_state(&mut body_ui, "Assemble the program (F3) to see the text segment.");
                }
            }
        }

        // The selection, every frame (the Encoding tab reads it). The Run
        // stage's Code view wraps its own Listing, whose selection is not the
        // Assemble Listing's.
        if !run_stage {
            cx.nav.listing_selection = match self.segment {
                ListingSegment::Data => {
                    self.data_selected.map(|addr| ListingSelection { addr, kind: ListingKind::Data })
                }
                _ => self.selected().map(|addr| ListingSelection { addr, kind: ListingKind::Code }),
            };
        }

        if program.is_some() || build.is_some() {
            let inputs = FooterInputs::of(self, cx, build.as_deref(), models.as_deref(), state, failed, selection_line);
            let (left, right) = footer_texts(&inputs);
            footer(ui, footer_rect, &left, &right, &p);
        }
        ui.advance_cursor_after_rect(full);
    }

    /// The models for `program`, rebuilt only when a new program is loaded or
    /// Show pseudo expansions changes.
    fn models_for(&mut self, program: &Arc<Program>, expansions: bool, assemble_view: bool) -> Arc<Models> {
        if let Some((cached, exp, models)) = &self.cache
            && Arc::ptr_eq(cached, program)
        {
            if *exp == expansions {
                return Arc::clone(models);
            }
            let models = Arc::new(Models::build(program, expansions));
            self.cache = Some((Arc::clone(program), expansions, Arc::clone(&models)));
            return models;
        }
        let models = Arc::new(Models::build(program, expansions));
        self.cache = Some((Arc::clone(program), expansions, Arc::clone(&models)));
        // A new program: forget a selection that no longer exists and
        // re-follow the PC from its entry point.
        if self.selected.is_some_and(|a| program.text_index(a).is_none()) {
            self.selected = None;
        }
        if self.data_selected.is_some_and(|a| models.data.row_of_addr(a).is_none()) {
            self.data_selected = None;
        }
        // Assembled with warnings: the first warning's row is selected (WA §5.5).
        if assemble_view && let Some(addr) = models.first_warning_addr(&program.diagnostics) {
            self.selected = Some(addr);
            self.segment = segment_of(Section::of(addr));
        }
        self.last_pc = None;
        self.note = None;
        self.offset = 0.0;
        models
    }

    /// The header strip (WA §5.3.1).
    fn strip(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelCtx,
        program: Option<&Program>,
        live: bool,
        has_kernel: bool,
        p: &Palette,
    ) -> StripRequest {
        let s = metrics(ui).s;
        let rect = ui.max_rect();
        let inner = rect.shrink2(vec2(12.0 * s, 0.0));
        let mut row = ui.new_child(
            UiBuilder::new().max_rect(inner).id_salt("listing-strip-row").layout(Layout::left_to_right(Align::Center)),
        );
        row.spacing_mut().item_spacing.x = 10.0 * s;
        let mut request = StripRequest::default();

        let title = text::glyph_text(&row, TypeRole::Section, "Listing", p.ink, TextWrapping::no_max_width());
        let (title_rect, title_response) = row.allocate_exact_size(title.size(), Sense::hover());
        title.paint(row.painter(), title_rect.min, p.ink);
        title_response.on_hover_ui(legend_ui);

        let mut segment = self.segment;
        let ktext_reason = (!has_kernel).then_some(NO_KTEXT);
        let options = [
            (ListingSegment::Text, ".text", None),
            (ListingSegment::Data, ".data", None),
            (ListingSegment::KText, ".ktext", ktext_reason),
        ];
        if segmented(&mut row, &mut segment, &options, SegStyle::Ink).changed() {
            self.segment = segment;
            self.offset = 0.0;
        }

        let mut expansions = cx.settings.listing_show_expansions;
        let mark = if expansions { "☑" } else { "☐" };
        let hex_label = if self.show_binary { "Hex + binary ▾" } else { "Hex ▾" };
        let gap = row.spacing().item_spacing.x;
        // Another row of the strip under the first (narrow windows, large text).
        let mut rows = 1;
        let next_row = |ui: &mut Ui, rows: &mut usize| {
            let top = rect.bottom() + (*rows - 1) as f32 * rect.height();
            *rows += 1;
            let r = Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), rect.height()));
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(r)
                    .id_salt(("listing-strip-row", *rows))
                    .layout(Layout::left_to_right(Align::Center)),
            );
            child.spacing_mut().item_spacing.x = gap;
            child
        };
        // In a narrow pane (or with large text) the chip says just
        // "Expansions"; then the Hex ▾ chip gives way (and the BINARY column
        // with it, R89); a chip that does not fit beside the segments at all
        // goes to a second row.
        let full = format!("{mark} Show pseudo expansions");
        let short = format!("{mark} {EXPANSIONS_SHORT}");
        let (full_w, short_w, hex_w) =
            (strip_chip_width(&row, &full), strip_chip_width(&row, &short), strip_chip_width(&row, hex_label));
        let room = inner.right() - row.cursor().left();
        let (chip_label, show_hex, own_row) = if full_w + gap + hex_w <= room {
            (full, true, false)
        } else if short_w + gap + hex_w <= room {
            (short, true, false)
        } else if short_w <= room {
            (short, false, false)
        } else {
            let label = if full_w + gap + hex_w <= inner.width() { full } else { short };
            let w = strip_chip_width(&row, &label);
            (label, w + gap + hex_w <= inner.width(), true)
        };
        self.binary_room = show_hex;
        let mut own = own_row.then(|| next_row(ui, &mut rows));
        let chips: &mut Ui = own.as_mut().unwrap_or(&mut row);
        if strip_chip(chips, &chip_label, p)
            .on_hover_text(
                "Show every real instruction a pseudo-instruction became. When this is off, the extra words \
                 are hidden and the first word's CODE shows +N.",
            )
            .clicked()
        {
            expansions = !expansions;
            cx.settings.listing_show_expansions = expansions;
        }

        if show_hex {
            let hex = strip_chip(chips, hex_label, p);
            egui::Popup::menu(&hex).frame(menu::menu_frame(p)).gap(2.0).show(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.set_min_width(160.0 * s);
                if menu::item(ui, MenuItem::new("Hex").check(!self.show_binary)).clicked() {
                    self.show_binary = false;
                    ui.close();
                }
                if menu::item(ui, MenuItem::new("Hex + binary").check(self.show_binary)).clicked() {
                    self.show_binary = true;
                    ui.close();
                }
            });
        }

        // Follow PC, Go to PC and the go-to box; on the next row of the strip
        // when they do not fit next to the chips (narrow windows, large text).
        if live {
            let last: &mut Ui = own.as_mut().unwrap_or(&mut row);
            if last.cursor().left() + self.live_controls_width(last) <= inner.right() {
                self.live_controls(last, program, &mut request);
            } else {
                let mut below = next_row(ui, &mut rows);
                self.live_controls(&mut below, program, &mut request);
            }
        }
        let extra = (rows - 1) as f32 * rect.height();
        ui.painter().hline(rect.x_range(), rect.bottom() + extra - 0.5, Stroke::new(1.0, p.ink));

        // The hint on the right, only when it fits.
        let hint = text::glyph_text(&row, TypeRole::Ui, STRIP_HINT, p.muted, TextWrapping::no_max_width());
        let room = inner.right() - row.cursor().left() - 10.0 * s;
        if hint.size().x <= room {
            hint.paint(
                row.painter(),
                pos2(inner.right() - hint.size().x, inner.center().y - hint.size().y / 2.0),
                p.muted,
            );
        }
        request.extra_height = extra;
        request
    }

    /// The width Follow PC, Go to PC and the go-to box take, with the gaps before them.
    fn live_controls_width(&self, ui: &Ui) -> f32 {
        let s = metrics(ui).s;
        let gap = ui.spacing().item_spacing.x;
        let follow =
            text::glyph_text(ui, TypeRole::Body, "Follow PC", Color32::PLACEHOLDER, TextWrapping::no_max_width());
        let follow_w = 16.0 * s + 8.0 * s + follow.size().x;
        let go_w = WbButton::new("Go to PC").kind(ButtonKind::Secondary).size(ButtonSize::Mini).measure(ui);
        let box_w = crate::wb::metrics::text_w(ui, 100.0, false);
        follow_w + go_w + box_w + 3.0 * gap
    }

    /// Follow PC, Go to PC and the go-to box (WA §5.3.1), shown while the program runs.
    fn live_controls(&mut self, row: &mut Ui, program: Option<&Program>, request: &mut StripRequest) {
        let follow = checkbox16(row, &mut self.follow_pc, "Follow PC").on_hover_text(
            "Keep the next instruction to execute (the PC row) scrolled into view while you step or run.",
        );
        if follow.changed() && self.follow_pc {
            self.last_pc = None;
        }
        if small_button(row, "Go to PC", true).on_hover_text("Scroll to the next instruction to execute.").clicked() {
            request.jump_to_pc = true;
        }
        let state = if self.note.as_ref().is_some_and(|n| n.error) { FieldState::Error } else { FieldState::Normal };
        let width = crate::wb::metrics::text_w(row, 100.0, false);
        let edit = text_field(
            row,
            Field {
                text: &mut self.goto_input,
                id_salt: egui::Id::new("text_segment_goto"),
                width: Some(width),
                hint: "address or label",
                state,
                role: TypeRole::Ui,
            },
        )
        .on_hover_text(
            "Jump to an instruction: type an address such as 0x00400010 (or just 400010) \
             or a label such as main, then press Enter.",
        );
        if edit.changed() {
            self.note = None;
        }
        if edit.lost_focus() && row.input(|i| i.key_pressed(egui::Key::Enter)) {
            match model::resolve_address(&self.goto_input, program) {
                Ok(addr) => request.goto = Some(addr),
                Err(message) => self.note = Some(Note { error: true, text: message }),
            }
        }
    }

    /// Scroll to the PC, or explain why there is none.
    fn jump_to_pc(&mut self, pc: u32, program: &Program, models: &Models) {
        if program.text_index(pc).is_none() {
            self.note =
                Some(Note { error: true, text: format!("The PC ({}) is not at an assembled instruction.", hex32(pc)) });
            return;
        }
        let section = Section::of(pc);
        self.segment = segment_of(section);
        if let Some(row) = models.code(section).row_of_addr(program, pc) {
            self.scroll = Some(ScrollRequest { row, center: true });
        }
    }

    /// Scroll to the instruction at (or just after) `addr`, or the data row
    /// holding it, showing its segment; select it if the user asked for it
    /// here, otherwise tint it briefly (unless it is the PC row, which is
    /// highlighted anyway).
    #[allow(clippy::too_many_arguments)]
    fn go_to(
        &mut self,
        addr: u32,
        how: GoTo,
        pc: Option<u32>,
        now: f64,
        program: &Program,
        models: &Models,
        cx: &mut PanelCtx,
    ) {
        match model::goto_target(&program.text, addr) {
            Some(target) => {
                let (GotoTarget::Exact(i) | GotoTarget::Following(i)) = target;
                let section = Section::of(program.text[i].addr);
                let rows = models.code(section);
                let Some(row) = rows.row_showing(&program.text, i) else { return };
                let shown = program.text[rows.rows[row]].addr;
                self.segment = segment_of(section);
                match how {
                    GoTo::Select => {
                        self.selected = Some(shown);
                        cx.nav.inspect_addr = Some(shown);
                        self.flash = None;
                    }
                    GoTo::Reveal => {
                        self.flash = (pc != Some(program.text[i].addr)).then_some((shown, now + FLASH_SECONDS));
                    }
                }
                self.scroll = Some(ScrollRequest { row, center: true });
                self.note = matches!(target, GotoTarget::Following(_)).then(|| Note {
                    error: false,
                    text: format!(
                        "No instruction starts at {}; showing the next one at {}.",
                        hex32(addr),
                        hex32(program.text[i].addr)
                    ),
                });
            }
            None => match models.data.row_of_addr(addr) {
                Some(row) => {
                    let shown = models.data.rows[row].addr;
                    self.segment = ListingSegment::Data;
                    match how {
                        GoTo::Select => {
                            self.data_selected = Some(shown);
                            self.flash = None;
                        }
                        GoTo::Reveal => self.flash = Some((shown, now + FLASH_SECONDS)),
                    }
                    self.scroll = Some(ScrollRequest { row, center: true });
                    self.note = None;
                }
                None => {
                    self.note = Some(Note {
                        error: true,
                        text: format!(
                            "{} is not inside the assembled code. Use the Memory panel to look at data.",
                            hex32(addr)
                        ),
                    });
                }
            },
        }
    }

    /// Up/Down move the selection while the pointer is over the table and no
    /// text field has keyboard focus.
    fn keyboard_navigation(&mut self, ui: &Ui, program: &Program, models: &Models, cx: &mut PanelCtx) {
        if !ui.rect_contains_pointer(ui.max_rect()) || ui.ctx().memory(|m| m.focused().is_some()) {
            return;
        }
        let (up, down) = ui.input(|i| (i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown)));
        if !up && !down {
            return;
        }
        match section_of(self.segment) {
            Some(section) => {
                let rows = models.code(section);
                let current = self.selected.filter(|&a| Section::of(a) == section);
                if let Some(addr) = rows.adjacent(program, current, down) {
                    self.selected = Some(addr);
                    cx.nav.inspect_addr = Some(addr);
                    if let Some(row) = rows.row_of_addr(program, addr) {
                        self.scroll = Some(ScrollRequest { row, center: false });
                    }
                }
            }
            None => {
                let data = &models.data;
                let next = match self.data_selected.and_then(|a| data.row_of_addr(a)) {
                    Some(row) if down => Some(row + 1),
                    Some(row) => row.checked_sub(1),
                    None => Some(0),
                };
                if let Some(row) = next.filter(|&r| r < data.rows.len()) {
                    self.data_selected = Some(data.rows[row].addr);
                    self.scroll = Some(ScrollRequest { row, center: false });
                }
            }
        }
    }

    fn apply(&mut self, event: RowEvent, ui: &Ui, cx: &mut PanelCtx) {
        match event {
            RowEvent::Select(addr) => {
                self.selected = Some(addr);
                cx.nav.inspect_addr = Some(addr);
            }
            RowEvent::SelectData(addr) => self.data_selected = Some(addr),
            RowEvent::Inspect(addr) => {
                self.selected = Some(addr);
                cx.nav.inspect_addr = Some(addr);
                cx.act(Action::Focus(Tab::Inspector));
            }
            RowEvent::ToggleBreakpoint(addr) => cx.act(Action::ToggleBreakpoint(addr)),
            RowEvent::GotoSource(loc) => cx.act(Action::GotoSource(loc)),
            RowEvent::RunTo(addr) => cx.act(Action::RunTo(addr)),
            RowEvent::ShowInMemory(addr) => cx.act(Action::ShowInMemory(addr)),
            RowEvent::ShowInPipeline(addr) => cx.act(Action::ShowInPipeline(addr)),
            RowEvent::Reference(op) => cx.act(Action::ShowReference(RefTarget::Instruction(op))),
            RowEvent::Copy(text) => ui.ctx().copy_text(text),
        }
    }

    /// The source line of the selected row in the current view.
    fn selected_line(&self, program: &Program, models: &Models) -> Option<SourceLoc> {
        match self.segment {
            ListingSegment::Data => {
                let row = models.data.row_of_addr(self.data_selected?)?;
                Some(models.data.rows[row].loc)
            }
            _ => program.text_at(self.selected()?).map(|e| e.loc),
        }
    }

    /// The failure view in `body`, with its events applied.
    fn failure_view(&mut self, ui: &mut Ui, body: Rect, build: &Arc<BuildReport>, cx: &mut PanelCtx) {
        let revision = cx.doc.revision;
        let fresh = self.failure.as_ref().is_some_and(|f| Arc::ptr_eq(&f.build, build) && f.revision == revision);
        if !fresh {
            let kept = cx.doc.kept_build_at.map(|t| header::time_label(t, std::time::SystemTime::now()));
            let model = self.failure.as_ref().filter(|f| Arc::ptr_eq(&f.build, build)).map(|f| Arc::clone(&f.model));
            let model = model.unwrap_or_else(|| {
                let mut reader = SourceReader::new(cx.doc, build);
                Arc::new(FailureModel::build(
                    build,
                    kept.as_deref(),
                    &mut |loc| reader.line(loc),
                    cx.settings.tab_width,
                ))
            });
            let fixes =
                model.cards.iter().map(|c| failure::current_fix(c, doc_line(&cx.doc.text, c.loc).as_deref())).collect();
            self.failure = Some(FailureCache { build: Arc::clone(build), revision, model, fixes });
        }
        let Some(cache) = &self.failure else { return };
        let fixable: Vec<bool> = cache.fixes.iter().map(Option::is_some).collect();
        let model = Arc::clone(&cache.model);
        let mut body_ui = ui.new_child(
            UiBuilder::new().max_rect(body).id_salt("listing-failure-view").layout(Layout::top_down(Align::Min)),
        );
        let events = failure::show(&mut body_ui, &model, &fixable);
        for event in events {
            match event {
                FailureEvent::Fix(i) => {
                    let fix = self.failure.as_ref().and_then(|f| f.fixes.get(i).cloned().flatten());
                    if let Some(fix) = fix {
                        let op = TextEditOp { line: fix.loc.line, chars: fix.chars, replacement: fix.replacement };
                        // One undo step; no re-assembly: the build stays as it was (WA §5.3.6).
                        apply_edits(ui.ctx(), cx.doc, &[op]);
                    }
                }
                FailureEvent::Locate(loc) => cx.act(Action::LocateInclude(loc)),
                FailureEvent::Open(path) => cx.act(Action::OpenPath(path)),
                FailureEvent::GoTo(loc) => {
                    cx.act(Action::SwitchStage(Stage::Write));
                    cx.act(Action::GotoSource(loc));
                }
                FailureEvent::MoreProblems => {
                    cx.act(Action::SwitchStage(Stage::Write));
                    cx.act(Action::Focus(Tab::Problems));
                }
            }
        }
    }
}

/// What an empty segment says.
fn empty_text(segment: ListingSegment) -> &'static str {
    match segment {
        ListingSegment::Text => {
            "The program has no instructions yet. Write some code after a .text directive and assemble (F3)."
        }
        ListingSegment::Data => "This program declares no data. Declarations after .data show here, one row per word.",
        ListingSegment::KText => NO_KTEXT,
    }
}

/// The line the warnings strip names: the first warning whose line produced
/// code (in the loaded program's `models`), else the first warning.
fn first_warning_line(build: &BuildReport, models: Option<&Models>) -> Option<u32> {
    let warnings = || build.diagnostics.iter().filter(|d| !d.is_error());
    let with_code = models.and_then(|m| warnings().find(|d| m.first_words.contains_key(&d.loc)));
    with_code.or_else(|| warnings().next()).map(|d| d.loc.line)
}

/// Line `loc.line` (1-based) of `text`.
fn doc_line(text: &str, loc: SourceLoc) -> Option<String> {
    let i = (loc.line as usize).checked_sub(1)?;
    text.split('\n').nth(i).map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
}

/// A source line of the loaded program: the text it was assembled from (the
/// shell's snapshot), else the document for the main file.
fn source_line(doc: &Document, sources: &crate::run_state::SourceSnapshot, loc: SourceLoc) -> Option<String> {
    match sources.files.get(usize::from(loc.file)).and_then(Option::as_ref) {
        Some(text) => doc_line(text, loc),
        None if loc.file == 0 => doc_line(&doc.text, loc),
        None => None,
    }
}

/// Reads the lines of a failed build's files: the document for the main
/// file, each included file from disk once.
struct SourceReader<'a> {
    doc: &'a Document,
    build: &'a BuildReport,
    files: Vec<Option<Option<String>>>,
}

impl<'a> SourceReader<'a> {
    fn new(doc: &'a Document, build: &'a BuildReport) -> Self {
        Self { doc, build, files: vec![None; build.files.len()] }
    }

    fn line(&mut self, loc: SourceLoc) -> Option<String> {
        if loc.file == 0 {
            return doc_line(&self.doc.text, loc);
        }
        let k = usize::from(loc.file);
        let slot = self.files.get_mut(k)?;
        let text = slot.get_or_insert_with(|| {
            self.build.files.get(k).and_then(|f| f.path.as_ref()).and_then(|p| std::fs::read_to_string(p).ok())
        });
        doc_line(text.as_deref()?, loc)
    }
}

/// The stale banner's text (WA §5.3.2, verbatim patterns).
fn stale_text(doc: &Document, build: Option<&BuildReport>) -> String {
    let edited = build.is_none_or(|b| b.revision != doc.revision);
    if !edited && doc.includes_changed {
        let names: Vec<String> = doc
            .includes
            .iter()
            .filter(|f| crate::document::modified_time(&f.path) != f.modified)
            .filter_map(|f| f.path.file_name().map(|n| n.to_string_lossy().into_owned()))
            .collect();
        let name = if names.len() == 1 { names[0].clone() } else { "An included file".to_string() };
        return format!("{name} changed on disk after assembling. {STALE_TAIL}");
    }
    let file = build.map_or_else(|| doc.file_name(), |b| b.file_name.clone());
    let lines: Vec<u32> = doc.stale_hunks().iter().map(|h| h.start).collect();
    format!("You edited {file} after assembling{}. {STALE_TAIL}", edited_lines(&lines))
}

/// ` (line 18)`, ` (lines 18 and 42)`, ` (lines 18, 42 and 3 more)`, or nothing.
pub fn edited_lines(lines: &[u32]) -> String {
    match lines {
        [] => String::new(),
        [a] => format!(" (line {})", line_no(*a)),
        [a, b] => format!(" (lines {} and {})", line_no(*a), line_no(*b)),
        [a, b, rest @ ..] => format!(
            " (lines {}, {} and {} more)",
            line_no(*a),
            line_no(*b),
            crate::run_loop::group_thousands(rest.len() as u64)
        ),
    }
}

/// A line number as the Listing's texts show it: `1,031` (PLAN §0 rule 6).
pub fn line_no(line: u32) -> String {
    crate::run_loop::group_thousands(u64::from(line))
}

/// A source location in running text: `1,031`, or `macros.asm:12` for an
/// included file ([`model::loc_text`] with the line grouped; the narrow LINE
/// column keeps the plain form).
fn loc_label(program: &Program, loc: SourceLoc) -> String {
    match program.files.get(usize::from(loc.file)) {
        _ if loc.file == 0 => line_no(loc.line),
        Some(f) if !f.name.is_empty() => format!("{}:{}", f.name, line_no(loc.line)),
        _ => format!("file {}:{}", loc.file, line_no(loc.line)),
    }
}

/// Paint `text` in `role` with `weight` (one line, or wrapped at `width`).
fn laid(ui: &Ui, role: TypeRole, weight: Weight, text_: &str, wrap: TextWrapping) -> GlyphText {
    let format = text::format_with(text::font_weighted(ui, role, weight), role, Color32::PLACEHOLDER);
    text::layout_glyphs(ui.ctx(), &[(text_, format)], wrap)
}

/// A chip of the strip: 1 px `border`, padding 2 × 8, 12 px `ink` text with
/// painted glyphs (☑, ▾), hover `btn_hover`.
fn strip_chip(ui: &mut Ui, label: &str, p: &Palette) -> Response {
    let s = metrics(ui).s;
    let text = laid(ui, TypeRole::Ui, Weight::Regular, label, TextWrapping::no_max_width());
    let size = strip_chip_size(text.size(), s);
    let (rect, response) = crate::wb::button::allocate(ui, size, true, Sense::click());
    let plain = label.replace(['☑', '☐', '▾'], "");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, plain.trim()));
    if ui.is_rect_visible(rect) {
        let bg = if response.hovered() { p.btn_hover } else { p.panel };
        ui.painter().rect(rect, CornerRadius::same(p.btn_radius), bg, Stroke::new(1.0, p.border), StrokeKind::Inside);
        text.paint(ui.painter(), rect.center() - text.size() / 2.0, p.ink);
        focus::ring(ui, &response);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn strip_chip_size(text: Vec2, s: f32) -> Vec2 {
    text + 2.0 * vec2(8.0, 2.0) * s + vec2(2.0, 2.0)
}

/// The width a [`strip_chip`] with `label` takes.
fn strip_chip_width(ui: &Ui, label: &str) -> f32 {
    let text = laid(ui, TypeRole::Ui, Weight::Regular, label, TextWrapping::no_max_width());
    strip_chip_size(text.size(), metrics(ui).s).x
}

/// A banner button: `label` in 600 on `bg`, with a `border`, padding 4 × 10.
struct BannerButton {
    text: GlyphText,
    size: Vec2,
}

impl BannerButton {
    fn new(ui: &Ui, label: &str) -> Self {
        let s = metrics(ui).s;
        let text = laid(ui, TypeRole::Body13, Weight::SemiBold, label, TextWrapping::no_max_width());
        let size = vec2(text.size().x, text::row_height(ui, TypeRole::Body13)) + 2.0 * vec2(10.0, 4.0) * s;
        Self { text, size }
    }

    fn show(&self, ui: &mut Ui, rect: Rect, id: egui::Id, look: (Color32, Color32, Stroke)) -> Response {
        let response = ui.interact(rect, id, Sense::click());
        let label = self.text.galley.text().to_owned();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
        let p = palette(ui);
        let (bg, fg, border) = look;
        let bg = if response.hovered() && bg == p.panel { p.btn_hover } else { bg };
        ui.painter().rect(rect, CornerRadius::same(p.btn_radius), bg, border, StrokeKind::Inside);
        self.text.paint(ui.painter(), rect.center() - self.text.size() / 2.0, fg);
        focus::ring(ui, &response);
        response.on_hover_cursor(CursorIcon::PointingHand)
    }
}

/// The look of a filled primary button on a tinted strip; Phosphor's
/// `primary_bg` is the stale strip's own green, so there it is a secondary box.
fn primary_look(p: &Palette, on_hi: bool, hovered: bool) -> (Color32, Color32, Stroke) {
    let kind = if on_hi && p.is_phosphor() { ButtonKind::Secondary } else { ButtonKind::Primary };
    let look = kind.look(p, true, hovered);
    (look.bg, look.fg, look.border)
}

/// The out-of-date banner: `hi_bg`, a 2 px `label` rule below, the bold title
/// and the text (each wraps as the board's flex row does), and Re-assemble F3.
/// Returns whether Re-assemble was clicked.
fn stale_banner(ui: &mut Ui, detail: &str, p: &Palette) -> bool {
    let s = metrics(ui).s;
    let c = Role::Hi.colors(p);
    let pad = vec2(14.0, 10.0) * s;
    let gap = 10.0 * s;
    let width = ui.available_width();
    let button = BannerButton::new(ui, "Re-assemble F3");
    let room = (width - 2.0 * pad.x - button.size.x - 2.0 * gap).max(40.0);
    let natural = |t: &str, w: Weight| laid(ui, TypeRole::Body13, w, t, TextWrapping::no_max_width()).size().x;
    let (title_w, text_w) =
        flex_shrink(natural(STALE_TITLE, Weight::Bold), natural(detail, Weight::Regular), room - gap);
    let title = laid(ui, TypeRole::Body13, Weight::Bold, STALE_TITLE, TextWrapping::wrap_at_width(title_w.max(1.0)));
    let body = laid(ui, TypeRole::Body13, Weight::Regular, detail, TextWrapping::wrap_at_width(text_w.max(1.0)));
    let row_h = title.size().y.max(body.size().y).max(button.size.y);
    let rule = 2.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, row_h + 2.0 * pad.y + rule), Sense::hover());
    let cy = rect.top() + pad.y + row_h / 2.0;
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, c.bg);
    painter.rect_filled(Rect::from_min_max(pos2(rect.left(), rect.bottom() - rule), rect.max), 0.0, c.line);
    let x = rect.left() + pad.x;
    title.paint(painter, pos2(x, cy - title.size().y / 2.0), c.ink);
    body.paint(painter, pos2(x + title.size().x + gap, cy - body.size().y / 2.0), c.ink);
    let brect = Rect::from_min_size(pos2(rect.right() - pad.x - button.size.x, cy - button.size.y / 2.0), button.size);
    let hovered = ui.rect_contains_pointer(brect);
    button
        .show(ui, brect, response.id.with("reassemble"), primary_look(p, true, hovered))
        .on_hover_text("Assemble the current text again (F3), so the listing matches your code.")
        .clicked()
}

/// How two flex items with natural widths `a` and `b` share `room` (CSS
/// flex-shrink 1: each gives up space in proportion to its width).
fn flex_shrink(a: f32, b: f32, room: f32) -> (f32, f32) {
    let total = a + b;
    if total <= room || total <= 0.0 {
        return (a, b);
    }
    let over = total - room;
    (a - over * a / total, b - over * b / total)
}

/// A click in the warnings strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StripAction {
    Review,
    Run,
}

/// The warnings strip (WA §5.3.2): `warn_bg`, a 2 px `warn` rule, a 20 px
/// `warn` square with ▲, the bold count, the line to check (cut with "…"),
/// Review in Report and Run anyway F5.
fn warnings_strip(ui: &mut Ui, warnings: usize, line: Option<u32>, p: &Palette) -> Option<StripAction> {
    let s = metrics(ui).s;
    let c = Role::Warn.colors(p);
    let pad = vec2(14.0, 9.0) * s;
    let gap = 10.0 * s;
    let square = 20.0 * s;
    let width = ui.available_width();
    let title_text = format!("Assembled with {}.", header::counted(warnings, "warning", "warnings"));
    let detail = match line {
        Some(l) => format!("They don’t block Run — but check line {} first.", line_no(l)),
        None => "They don’t block Run.".to_string(),
    };
    let review = BannerButton::new(ui, "Review in Report");
    let run = BannerButton::new(ui, "Run anyway F5");
    let buttons_w = review.size.x + 6.0 * s + run.size.x;
    let title_full = laid(ui, TypeRole::Body13, Weight::Bold, &title_text, TextWrapping::no_max_width());
    // One row when the title fits beside the buttons; else the buttons go on a
    // second row (narrow panes, large text) and the title is cut with "…".
    let one_row = width - 2.0 * pad.x - square - title_full.size().x - buttons_w - 2.0 * gap >= 0.0;
    let title_room = (width - 2.0 * pad.x - square - gap).max(1.0);
    let title = if one_row {
        title_full
    } else {
        laid(ui, TypeRole::Body13, Weight::Bold, &title_text, TextWrapping::truncate_at_width(title_room))
    };
    let room = if one_row { width - 2.0 * pad.x - square - title.size().x - buttons_w - 4.0 * gap } else { 0.0 };
    let body = laid(ui, TypeRole::Body13, Weight::Regular, &detail, TextWrapping::truncate_at_width(room.max(1.0)));
    let row_h = title.size().y.max(review.size.y).max(square);
    let second = if one_row { 0.0 } else { review.size.y.max(run.size.y) + 6.0 * s };
    let rule = 2.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, row_h + second + 2.0 * pad.y + rule), Sense::hover());
    let cy = rect.top() + pad.y + row_h / 2.0;
    let painter = ui.painter().clone();
    painter.rect_filled(rect, 0.0, c.bg);
    painter.rect_filled(Rect::from_min_max(pos2(rect.left(), rect.bottom() - rule), rect.max), 0.0, c.line);
    let mut x = rect.left() + pad.x;
    let sq = Rect::from_min_size(pos2(x, cy - square / 2.0), vec2(square, square));
    painter.rect_filled(sq, CornerRadius::same(p.btn_radius.min(3)), c.line);
    icons::paint_mark(&painter, sq.shrink(square * 0.24), Icon::Triangle, crate::wb::banner::strip_icon_ink(p));
    x = sq.right() + gap;
    title.paint(&painter, pos2(x, cy - title.size().y / 2.0), c.ink);
    x += title.size().x + gap;
    if room > 8.0 {
        body.paint(&painter, pos2(x, cy - body.size().y / 2.0), c.ink);
    }
    let by = if one_row { cy } else { rect.top() + pad.y + row_h + 6.0 * s + review.size.y.max(run.size.y) / 2.0 };
    let run_rect = Rect::from_min_size(pos2(rect.right() - pad.x - run.size.x, by - run.size.y / 2.0), run.size);
    let review_rect =
        Rect::from_min_size(pos2(run_rect.left() - 6.0 * s - review.size.x, by - review.size.y / 2.0), review.size);
    let mut clicked = None;
    let review_look = (c.bg, c.ink, Stroke::new(2.0, c.line));
    if review
        .show(ui, review_rect, response.id.with("review"), review_look)
        .on_hover_text("Show the warnings in the Report tab.")
        .clicked()
    {
        clicked = Some(StripAction::Review);
    }
    let hovered = ui.rect_contains_pointer(run_rect);
    if run
        .show(ui, run_rect, response.id.with("run"), primary_look(p, false, hovered))
        .on_hover_text("Run the program (F5): warnings don’t stop it.")
        .clicked()
    {
        clicked = Some(StripAction::Run);
    }
    clicked
}

/// What the footer sums up.
#[derive(Clone, Debug, PartialEq)]
pub struct FooterInputs {
    pub kind: FooterKind,
    pub segment: ListingSegment,
    /// `[start, end)` of the user `.text` words.
    pub text_range: Option<(u32, u32)>,
    pub user_words: usize,
    pub kernel_words: usize,
    /// `[start, end)` of the `.data` declarations, their bytes and count.
    pub data_range: Option<(u32, u32)>,
    pub data_bytes: u64,
    pub declarations: usize,
    pub delay_slots: bool,
    /// The selected row of the current view and its line.
    pub selected: Option<(u32, Option<SourceLoc>)>,
}

/// The outcome the footer describes (WA §5.3.4).
#[derive(Clone, Debug, PartialEq)]
pub enum FooterKind {
    /// Assembled (or a program shown in the Run stage).
    Ok,
    /// Assembled with assembler warnings on these lines.
    Warnings {
        count: usize,
        lines: Vec<u32>,
    },
    /// Out of date; built at this time.
    Stale {
        from: String,
    },
    Failed {
        errors: usize,
        warnings: usize,
    },
    IncludeMissing {
        errors: usize,
        follow_on: usize,
    },
    /// The Run stage's view: the selection without the Encoding tab.
    Run,
}

impl FooterInputs {
    fn of(
        panel: &TextSegmentPanel,
        cx: &PanelCtx,
        build: Option<&BuildReport>,
        models: Option<&Models>,
        state: BuildState,
        failed: bool,
        line: Option<SourceLoc>,
    ) -> FooterInputs {
        let kind = match (build, failed) {
            (Some(b), true) if !b.include_failures.is_empty() => FooterKind::IncludeMissing {
                errors: b.errors.len() - b.follow_on_count(),
                follow_on: b.follow_on_count(),
            },
            // The status bar's counts (assembler errors; the Report's warnings).
            (Some(b), true) => {
                FooterKind::Failed { errors: b.error_count(), warnings: assemble_stage::report_warnings(cx.doc, b) }
            }
            _ if cx.stage == Stage::Run => FooterKind::Run,
            _ => match state {
                BuildState::Stale => FooterKind::Stale {
                    from: build.map_or_else(String::new, |b| header::time_label(b.when, std::time::SystemTime::now())),
                },
                BuildState::Ok { warnings } if warnings > 0 && build.is_none_or(|b| b.warning_count() > 0) => {
                    // The lines of the warnings the count holds: the assembler's
                    // and the unused-label lints' of the main file.
                    let mut lines: Vec<u32> = build
                        .map(|b| {
                            let lints = assemble_stage::build_lints(cx.doc, b);
                            let unused = lints.iter().filter(|l| l.kind == LintKind::UnusedLabel && l.loc.file == 0);
                            b.diagnostics
                                .iter()
                                .filter(|d| !d.is_error())
                                .map(|d| d.loc.line)
                                .chain(unused.map(|l| l.loc.line))
                                .collect()
                        })
                        .unwrap_or_default();
                    lines.sort_unstable();
                    lines.dedup();
                    FooterKind::Warnings { count: warnings, lines }
                }
                _ => FooterKind::Ok,
            },
        };
        let program = cx.machine.program.as_deref();
        let text = program.map_or(&[][..], |p| &p.text[..]);
        let (user_words, kernel_words) = (Section::User.entries(text).len(), Section::Kernel.entries(text).len());
        let selected = match panel.segment {
            ListingSegment::Data => panel.data_selected,
            _ => panel.selected(),
        };
        FooterInputs {
            kind,
            segment: panel.segment,
            text_range: program.and_then(Program::user_text_range),
            user_words,
            kernel_words,
            data_range: models.and_then(|m| m.data.range()),
            data_bytes: models.map_or(0, |m| m.data.bytes),
            declarations: models.map_or(0, |m| m.data.declarations),
            delay_slots: cx.settings.machine.delay_slots,
            selected: selected.map(|a| (a, line)),
        }
    }
}

/// `s` with a plural `noun` for `n` (grouped).
fn count(n: usize, one: &str, many: &str) -> String {
    header::counted(n, one, many)
}

/// The footer's items and its right-hand text (WA §5.3.4).
pub fn footer_texts(f: &FooterInputs) -> (Vec<String>, String) {
    let range = |(a, b): (u32, u32)| format!("{}–{}", hex32(a), hex32(b));
    let selection = |encoding: bool| match (f.selected, encoding) {
        (Some((addr, _)), true) => format!("selected: {} → Encoding tab", hex32(addr)),
        (Some((addr, Some(loc))), false) => format!("selected: {} → line {}", hex32(addr), line_no(loc.line)),
        (Some((addr, None)), false) => format!("selected: {}", hex32(addr)),
        (None, true) => "select a row to see its encoding".to_string(),
        (None, false) => String::new(),
    };
    let delay = if f.delay_slots {
        "delay slots on · branches run the next instruction"
    } else {
        "delay slots off · no nops inserted"
    };
    match &f.kind {
        FooterKind::Failed { errors, warnings } => (
            vec![
                "no machine code".into(),
                format!("{} · {}", count(*errors, "error", "errors"), count(*warnings, "warning", "warnings")),
            ],
            "errors are listed in source order".into(),
        ),
        FooterKind::IncludeMissing { errors, follow_on } => (
            vec!["no machine code".into(), format!("{} · {follow_on} follow-on", count(*errors, "error", "errors"))],
            "include problems are listed first".into(),
        ),
        _ if f.segment == ListingSegment::Data => {
            let mut left = Vec::new();
            if let Some(r) = f.data_range {
                left.push(format!(".data {}", range(r)));
            }
            left.push(format!(
                "{} in {}",
                count(f.data_bytes as usize, "byte", "bytes"),
                count(f.declarations, "declaration", "declarations")
            ));
            (left, selection(f.kind != FooterKind::Run))
        }
        kind => {
            let mut left = Vec::new();
            if let Some(r) = f.text_range {
                left.push(format!(".text {}", range(r)));
            }
            let mut words = count(f.user_words, "word", "words");
            if f.kernel_words > 0 {
                words.push_str(&format!(" + {}", count(f.kernel_words, "kernel word", "kernel words")));
            }
            match kind {
                FooterKind::Stale { from } => {
                    if !from.is_empty() {
                        words.push_str(&format!(" · from {from}"));
                    }
                    left.push(words);
                    (left, "out of date".into())
                }
                FooterKind::Warnings { count: n, lines } => {
                    left.push(words);
                    let mut shown: Vec<String> = lines.iter().take(6).map(|&l| line_no(l)).collect();
                    if lines.len() > 6 {
                        shown.push("…".into());
                    }
                    let noun = if lines.len() == 1 { "line" } else { "lines" };
                    left.push(format!("▲ {} · {noun} {}", count(*n, "warning", "warnings"), shown.join(", ")));
                    (left, selection(false))
                }
                FooterKind::Run => {
                    left.push(words);
                    (left, selection(false))
                }
                _ => {
                    left.push(words);
                    left.push(delay.to_string());
                    (left, selection(true))
                }
            }
        }
    }
}

/// The 28 px footer: a 1 px `ink` rule on top, 12 px `muted` items 18 px
/// apart (those that fit) and the right-hand text.
fn footer(ui: &mut Ui, rect: Rect, left: &[String], right: &str, p: &Palette) {
    let s = metrics(ui).s;
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(rect, 0.0, p.panel);
    painter.hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, p.ink));
    let pad = 14.0 * s;
    let gap = 18.0 * s;
    let cy = rect.center().y;
    let right_laid = text::glyph_text(ui, TypeRole::Ui, right, p.muted, TextWrapping::no_max_width());
    let right_x = rect.right() - pad - right_laid.size().x;
    if !right.is_empty() {
        right_laid.paint(&painter, pos2(right_x, cy - right_laid.size().y / 2.0), p.muted);
    }
    let mut x = rect.left() + pad;
    for (i, item) in left.iter().enumerate() {
        let laid = text::glyph_text(ui, TypeRole::Ui, item, p.muted, TextWrapping::no_max_width());
        if x + laid.size().x > right_x - gap {
            // The first item is cut with "…" to the room left of the right-hand text, never under it.
            let room = right_x - gap - x;
            if i == 0 && room > 40.0 * s {
                let cut = text::glyph_text(ui, TypeRole::Ui, item, p.muted, TextWrapping::truncate_at_width(room));
                cut.paint(&painter, pos2(x, cy - cut.size().y / 2.0), p.muted);
            }
            break;
        }
        laid.paint(&painter, pos2(x, cy - laid.size().y / 2.0), p.muted);
        x += laid.size().x + gap;
    }
}

fn legend_ui(ui: &mut Ui) {
    ui.strong("Listing columns");
    egui::Grid::new("text_segment_legend").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
        for (name, text_) in LEGEND {
            ui.strong(*name);
            text::label_with_glyphs(ui, TypeRole::Body, text_, palette(ui).ink);
            ui.end_row();
        }
    });
    ui.separator();
    ui.weak(
        "Click a row to see its encoding, double-click to open its source line, right-click for more actions. \
         With the mouse over the table, the Up and Down arrow keys move the selection.",
    );
}

/// Everything the table needs to draw one frame.
struct TableView<'a> {
    program: &'a Program,
    models: &'a Models,
    machine: &'a Machine,
    breakpoints: &'a BreakpointBook,
    reg_names: bool,
    show_binary: bool,
    segment: ListingSegment,
    selected: Option<u32>,
    data_selected: Option<u32>,
    /// Row revealed by navigation, with the remaining tint strength (1 → 0).
    flash: Option<(u32, f32)>,
    pc: Option<u32>,
    /// The program has started (the PC row and the live selection look).
    live: bool,
    /// "Run to here" makes sense (program loaded and not halted).
    can_run: bool,
    /// Reads a source line of the program.
    source: &'a dyn Fn(SourceLoc) -> Option<String>,
    pal: Palette,
}

/// The x positions of the table's columns (points, from the table's left).
#[derive(Clone, Copy, Debug)]
struct Columns {
    addr: f32,
    code: f32,
    binary: Option<f32>,
    basic: f32,
    line: f32,
    source: f32,
    /// BASIC has room (else it gave way to SOURCE and is not drawn).
    basic_shown: bool,
}

impl Columns {
    /// The columns of a table `width` wide. SOURCE keeps [`SOURCE_MIN_PX`]
    /// in a narrow pane or with large text (R89): first BASIC gives up room
    /// (its text is cut with "…") down to [`BASIC_MIN_PX`], then ADDRESS and
    /// CODE shrink to their eight digits, then BASIC gives way altogether,
    /// then BINARY. SOURCE takes what is left after that.
    fn new(ui: &Ui, show_binary: bool, width: f32) -> Self {
        let s = metrics(ui).s;
        let w = |px: f32| crate::wb::metrics::text_w(ui, px, true);
        let narrow = ui.ctx().content_rect().width() < 1280.0;
        let (digit, gap) = {
            let font = text::font(ui, TypeRole::CodeSmall);
            (ui.ctx().fonts_mut(|f| f.glyph_width(&font, '0')), 8.0 * s)
        };
        let addr = 24.0 * s;
        // BINARY is 280 board px, but never narrower than its 39 characters.
        let binary_w = show_binary.then(|| w(280.0).max(digit * 39.0 + 12.0 * s));
        let line_w = w(40.0);
        // What ADDRESS, CODE and BASIC may take.
        let room = width - addr - line_w - w(SOURCE_MIN_PX) - binary_w.unwrap_or(0.0);
        let hex_full = w(92.0);
        // Eight digits and the cell gap; CODE also keeps room for its "+N" badge.
        let (addr_min, code_min) = (digit * 8.0 + gap + 4.0 * s, digit * 8.0 + gap + w(22.0));
        if binary_w.is_some() && room < addr_min + code_min {
            // BINARY gives way last, before SOURCE would.
            return Self::new(ui, false, width);
        }
        let basic_full = w(if narrow { 180.0 } else { 220.0 });
        let basic_min = w(BASIC_MIN_PX);
        let (addr_w, code_w, basic_w) = if 2.0 * hex_full + basic_min <= room {
            (hex_full, hex_full, basic_full.min(room - 2.0 * hex_full))
        } else if addr_min + code_min + basic_min <= room {
            // ADDRESS and CODE give up what BASIC still needs.
            let half = (room - addr_min - code_min - basic_min) / 2.0;
            let addr_w = (addr_min + half).min(hex_full.max(addr_min));
            let code_w = (code_min + half).min(hex_full.max(code_min));
            (addr_w, code_w, (room - addr_w - code_w).max(basic_min))
        } else {
            (addr_min, code_min, 0.0)
        };
        let code = addr + addr_w;
        let (binary, basic) = match binary_w {
            Some(b) => (Some(code + code_w), code + code_w + b),
            None => (None, code + code_w),
        };
        let basic_shown = basic_w >= basic_min - 0.5;
        let line = basic + if basic_shown { basic_w } else { 0.0 };
        let source = line + line_w;
        Columns { addr, code, binary, basic, line, source, basic_shown }
    }
}

/// The least room (board px) BASIC keeps before it gives way altogether.
const BASIC_MIN_PX: f32 = 60.0;

/// The least room (board px) SOURCE keeps in a narrow listing.
const SOURCE_MIN_PX: f32 = 120.0;

/// How a row is filled.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    Normal,
    /// A word of a multi-word statement.
    Expansion,
    /// Selected before the program runs: `hi_bg` + 4 px `label` bar.
    Selected,
    /// Selected while the program runs: `field` + 2 px `accent` bar.
    SelectedLive,
    /// The PC row: `cur_bg` + 4 px `cur_bar`.
    Current,
    /// Revealed by navigation: `hi_bg` fading out over `base`.
    Flash(f32, bool),
}

/// The text colours of a row.
#[derive(Clone, Copy, Debug)]
struct Inks {
    addr: Color32,
    code: Color32,
    basic: Color32,
    line: Color32,
    label: Color32,
    source: Color32,
    dim: Color32,
    bad: Color32,
}

impl Look {
    fn of(selected: bool, pc: bool, live: bool, expansion: bool, flash: Option<f32>) -> Look {
        if pc {
            Look::Current
        } else if selected {
            if live { Look::SelectedLive } else { Look::Selected }
        } else if let Some(strength) = flash {
            Look::Flash(strength.clamp(0.0, 1.0), expansion)
        } else if expansion {
            Look::Expansion
        } else {
            Look::Normal
        }
    }

    /// Fill and left bar (colour, width).
    fn fill(self, p: &Palette) -> (Option<Color32>, Option<(Color32, f32)>) {
        match self {
            Look::Normal => (None, None),
            Look::Expansion => (Some(p.expansion_bg), None),
            Look::Selected => (Some(p.hi_bg), Some((Role::Hi.colors(p).line, 4.0))),
            Look::SelectedLive => (Some(p.field), Some((p.accent, 2.0))),
            Look::Current => (Some(p.cur_bg), Some((p.cur_bar, 4.0))),
            Look::Flash(_, expansion) => (expansion.then_some(p.expansion_bg), None),
        }
    }

    fn inks(self, p: &Palette) -> Inks {
        let base = Inks {
            addr: p.muted,
            code: p.ink,
            basic: p.accent,
            line: p.faint,
            label: p.label,
            source: p.ink,
            dim: p.disabled,
            bad: p.warn,
        };
        // Phosphor inverts the highlight fills: every glyph on them is #050805.
        let all = |c: Color32| Inks { addr: c, code: c, basic: c, line: c, label: c, source: c, dim: c, bad: c };
        match self {
            Look::Normal => base,
            Look::Expansion => Inks { line: p.muted, ..base },
            Look::Current => p.cur_ink.map_or(Inks { line: p.muted, ..base }, all),
            Look::Selected if p.is_phosphor() => all(p.hi_ink),
            Look::Flash(s, _) if s > 0.5 && p.is_phosphor() => all(p.hi_ink),
            Look::Selected | Look::Flash(..) => Inks { line: p.muted, ..base },
            // Light keeps label and warn text off `field` (SS §1.2).
            Look::SelectedLive => Inks { line: p.muted, label: p.ink, bad: p.ink, ..base },
        }
    }
}

/// One cell's text, laid out in the row font.
fn cell(ui: &Ui, runs: &[(&str, TextFormat)], width: f32) -> GlyphText {
    text::layout_glyphs(ui.ctx(), runs, TextWrapping::truncate_at_width(width.max(1.0)))
}

impl TextSegmentPanel {
    /// The column header row and the rows of the current view. Returns what
    /// the user did.
    fn draw_table(&mut self, ui: &mut Ui, v: &TableView) -> Vec<RowEvent> {
        let mut events = Vec::new();
        let p = &v.pal;
        let s = metrics(ui).s;
        let rect = ui.available_rect_before_wrap();
        let cols = Columns::new(ui, v.show_binary, rect.width());

        // Column headers: 11 px 600 +0.06 em muted, a dashed rule below.
        let head_font = text::font_weighted(ui, TypeRole::Micro, Weight::SemiBold);
        let head_format = TextFormat {
            extra_letter_spacing: 0.06 * head_font.size,
            ..TextFormat::simple(head_font.clone(), p.muted)
        };
        let head_h = ui.ctx().fonts_mut(|f| f.row_height(&head_font)) + 6.0 * s;
        let head_rect = Rect::from_min_size(rect.min, vec2(rect.width(), head_h));
        {
            let painter = ui.painter();
            let put = |x: f32, label: &str, right: Option<f32>| {
                let laid = cell(ui, &[(label, head_format.clone())], f32::INFINITY);
                let x = match right {
                    Some(r) => r - laid.size().x,
                    None => x,
                };
                laid.paint(painter, pos2(rect.left() + x, head_rect.center().y - laid.size().y / 2.0), p.muted);
            };
            put(cols.addr, "ADDRESS", None);
            put(cols.code, "CODE", None);
            if let Some(b) = cols.binary {
                put(b, "BINARY", None);
            }
            if cols.basic_shown {
                put(cols.basic, "BASIC", None);
            }
            put(0.0, "LINE", Some(cols.source - 10.0 * s));
            put(cols.source, "SOURCE", None);
            crate::wb::table::dashed_rule(painter, head_rect.bottom(), rect.x_range(), p.dashed);
        }

        let rows_rect = Rect::from_min_max(pos2(rect.left(), head_rect.bottom() + 1.0), rect.max);
        let row_h = text::row_height(ui, TypeRole::CodeSmall).round();
        let total = v.models.rows_in(v.segment);
        let view_h = rows_rect.height().max(row_h);
        let target = self.scroll.take().and_then(|req| {
            let top = req.row as f32 * row_h;
            if req.center {
                Some((top + row_h / 2.0 - view_h / 2.0).max(0.0))
            } else if top < self.offset {
                Some(top)
            } else if top + row_h > self.offset + view_h {
                Some(top + row_h - view_h)
            } else {
                None
            }
        });
        let mut rows_ui = ui.new_child(UiBuilder::new().max_rect(rows_rect).id_salt(("listing-rows", v.segment as u8)));
        // The scroll area clips its content a few points outside its rect
        // (`clip_rect_margin`): keep a row scrolled half out of view off the header.
        rows_ui.set_clip_rect(rows_rect.intersect(ui.clip_rect()));
        let mut area =
            egui::ScrollArea::vertical().id_salt(("listing-scroll", v.segment as u8)).auto_shrink([false, false]);
        if let Some(offset) = target {
            area = area.vertical_scroll_offset(offset);
        }
        let output = area.show_viewport(&mut rows_ui, |ui, viewport| {
            ui.set_height(row_h * total as f32);
            let content = ui.max_rect();
            let first = ((viewport.min.y / row_h).floor().max(0.0) as usize).min(total);
            let last = ((viewport.max.y / row_h).ceil().max(0.0) as usize).min(total);
            for i in first..last {
                let row_rect = Rect::from_min_size(
                    pos2(content.left(), content.top() + i as f32 * row_h),
                    vec2(content.width(), row_h),
                );
                match section_of(v.segment) {
                    Some(section) => {
                        if let Some(&entry) = v.models.code(section).rows.get(i) {
                            code_row(ui, v, &cols, row_rect, entry, &mut events);
                        }
                    }
                    None => data_row(ui, v, &cols, row_rect, i, &mut events),
                }
            }
        });
        self.offset = output.state.offset.y;
        ui.advance_cursor_after_rect(rect);
        events
    }
}

/// Paint a row's fill and bar.
fn paint_row(ui: &Ui, rect: Rect, look: Look, p: &Palette) {
    let painter = ui.painter();
    let (fill, bar) = look.fill(p);
    if let Some(fill) = fill {
        painter.rect_filled(rect, 0.0, fill);
    }
    if let Look::Flash(strength, _) = look {
        painter.rect_filled(rect, 0.0, p.hi_bg.gamma_multiply(strength));
    }
    if let Some((color, width)) = bar {
        painter.rect_filled(Rect::from_min_max(rect.min, pos2(rect.left() + width, rect.bottom())), 0.0, color);
    }
}

/// The breakpoint dot (or the disabled ring, or the hover ghost), the PC
/// arrow and the warning ▲ in the 24 px gutter.
fn paint_gutter(ui: &Ui, gutter: Rect, addr: u32, v: &TableView, hovered: bool, is_pc: bool, look: Look) {
    let p = &v.pal;
    let painter = ui.painter();
    let s = metrics(ui).s;
    let center = pos2(gutter.left() + 12.0 * s, gutter.center().y);
    let r = 5.0 * s;
    let has_bp = v.machine.breakpoints.contains(&addr);
    if has_bp {
        painter.circle_filled(center, r, p.bp);
    } else if v.breakpoints.is_disabled(addr) {
        painter.circle_stroke(center, r - 0.75, Stroke::new(1.5, p.bp_off));
    } else if hovered {
        painter.circle_filled(center, r, p.bp_ghost);
    } else if v.models.warn_addrs.contains(&addr) {
        let ink = look.inks(p);
        let color = if ink.bad == p.warn { p.warn } else { ink.bad };
        icons::paint(painter, Rect::from_center_size(center, vec2(10.0, 10.0) * s), Icon::Triangle, color);
    }
    if is_pc {
        // Right of the dot, clear of the address text.
        let x = gutter.right() - 9.0 * s;
        let h = 4.5 * s;
        let pts = vec![pos2(x, center.y - h), pos2(x + 6.0 * s, center.y), pos2(x, center.y + h)];
        let color = p.cur_ink.unwrap_or(p.cur_bar);
        painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
    }
}

/// One instruction row.
fn code_row(ui: &mut Ui, v: &TableView, cols: &Columns, rect: Rect, index: usize, events: &mut Vec<RowEvent>) {
    let Some(entry) = v.program.text.get(index) else { return };
    let p = &v.pal;
    let s = metrics(ui).s;
    let addr = entry.addr;
    let is_pc = v.pc == Some(addr) || v.pc.is_some_and(|pc| hidden_in(v, index, pc));
    let selected = v.selected == Some(addr);
    let flash = v.flash.filter(|(a, _)| *a == addr).map(|(_, f)| f);
    let look = Look::of(selected, is_pc, v.live, entry.expansion_len > 1, flash);
    let ink = look.inks(p);
    let word = v.machine.mem.peek_u32(addr);
    let modified = word != entry.word;
    let instr = isa::decode(word);
    let lookup = |a: u32| v.program.label_at(a).map(str::to_string);
    let opts = DisasmOptions { reg_names: v.reg_names, hex_imm: false, symbols: Some(&lookup) };
    let basic = instr.map(|ins| isa::disassemble(&ins, addr, &opts));

    let response = ui.interact(rect, ui.id().with(("listing-row", addr)), Sense::click());
    let gutter = Rect::from_min_size(rect.min, vec2(cols.addr, rect.height()));
    let gutter_response = ui.interact(gutter, ui.id().with(("listing-gutter", addr)), Sense::click());
    if ui.is_rect_visible(rect) {
        paint_row(ui, rect, look, p);
        paint_gutter(ui, gutter, addr, v, gutter_response.hovered(), is_pc, look);
        focus::ring(ui, &response);
        focus::ring(ui, &gutter_response);
        let font = text::font(ui, TypeRole::CodeSmall);
        let fmt = |c: Color32| TextFormat::simple(font.clone(), c);
        let bold = |c: Color32| TextFormat::simple(text::font_weighted(ui, TypeRole::CodeSmall, Weight::SemiBold), c);
        let painter = ui.painter();
        let cy = rect.center().y;
        let at = |x: f32| rect.left() + x;
        let put = |laid: &GlyphText, x: f32, color: Color32| {
            laid.paint(painter, pos2(x, cy - laid.size().y / 2.0), color);
        };
        let gap = 8.0 * s;
        // ADDRESS.
        let addr_text = format!("{addr:08x}");
        put(&cell(ui, &[(&addr_text, fmt(ink.addr))], cols.code - cols.addr - gap), at(cols.addr), ink.addr);
        // CODE (+N while expansions are hidden), on chg_bg when the program overwrote it.
        let code_text = format!("{word:08x}");
        let code_color = if modified { p.chg_value } else { ink.code };
        let code_laid = cell(ui, &[(&code_text, fmt(code_color))], f32::INFINITY);
        let code_x = at(cols.code);
        if modified {
            let r = Rect::from_min_size(
                pos2(code_x - 3.0 * s, rect.top() + 2.0),
                vec2(code_laid.size().x + 6.0 * s, rect.height() - 4.0),
            );
            painter.rect_filled(r, CornerRadius::same(2), p.chg_bg);
        }
        put(&code_laid, code_x, code_color);
        let hidden = v.models.code(Section::of(addr)).hidden_words(entry);
        if hidden > 0 {
            let badge =
                text::glyph_text(ui, TypeRole::Micro, &format!("+{hidden}"), ink.addr, TextWrapping::no_max_width());
            put(&badge, code_x + code_laid.size().x + 6.0 * s, ink.addr);
        }
        // BINARY.
        if let Some(b) = cols.binary {
            let bits = cell(ui, &[(&bin32(word), fmt(code_color))], cols.basic - b - gap);
            if modified {
                let r = Rect::from_min_size(
                    pos2(at(b) - 3.0 * s, rect.top() + 2.0),
                    vec2(bits.size().x + 6.0 * s, rect.height() - 4.0),
                );
                painter.rect_filled(r, CornerRadius::same(2), p.chg_bg);
            }
            put(&bits, at(b), code_color);
        }
        // BASIC (unless it gave way to SOURCE).
        let basic_w = cols.line - cols.basic - gap;
        match &basic {
            _ if !cols.basic_shown => {}
            Some(text_) => put(&cell(ui, &[(text_, fmt(ink.basic))], basic_w), at(cols.basic), ink.basic),
            None => {
                let bad = format!(".word {}", hex32(word));
                put(&cell(ui, &[(&bad, fmt(ink.bad))], basic_w), at(cols.basic), ink.bad);
            }
        }
        // LINE (empty for continuation words).
        if entry.expansion_index == 0 {
            let loc = model::loc_text(v.program, entry.loc);
            let laid = cell(ui, &[(&loc, fmt(ink.line))], cols.source - cols.line - 10.0 * s);
            put(&laid, at(cols.source - 10.0 * s) - laid.size().x, ink.line);
        }
        // SOURCE: bold labels, then the statement; continuation words name their part.
        let width = rect.width() - cols.source - gap;
        let laid = if entry.expansion_index == 0 {
            let labels: String =
                model::labels_at(&v.program.symbols, addr).map(|sym| format!("{}: ", sym.name)).collect();
            let color = if entry.expansion_len > 1 { ink.dim } else { ink.source };
            cell(ui, &[(&labels, bold(ink.label)), (&entry.source, fmt(color))], width)
        } else {
            let (mnemonic, _) = model::split_mnemonic(entry.source.trim_start());
            let part = format!("↳ ({mnemonic}, part {})", u32::from(entry.expansion_index) + 1);
            cell(ui, &[(&part, fmt(ink.dim))], width)
        };
        put(&laid, at(cols.source), ink.source);
    }

    let gutter_response = gutter_response.on_hover_text(gutter_tip(v, addr, is_pc));
    if gutter_response.clicked() {
        events.push(RowEvent::ToggleBreakpoint(addr));
    }
    if response.clicked() {
        events.push(RowEvent::Select(addr));
    }
    if response.double_clicked() {
        events.push(RowEvent::GotoSource(entry.loc));
    }
    let response = cell_tooltips(response, ui, v, cols, entry, word, instr, basic.as_deref());
    code_menu(&response, v, entry, word, instr, basic.as_deref(), events);
}

/// Whether the PC is on a word hidden in the row of `text[index]` (expansions off).
fn hidden_in(v: &TableView, index: usize, pc: u32) -> bool {
    let Some(i) = v.program.text_index(pc) else { return false };
    let e = &v.program.text[i];
    e.expansion_index > 0
        && !v.models.code(Section::of(pc)).expansions
        && i.checked_sub(usize::from(e.expansion_index)) == Some(index)
}

fn gutter_tip(v: &TableView, addr: u32, is_pc: bool) -> String {
    let mut tip = if v.machine.breakpoints.contains(&addr) {
        "Breakpoint set: running stops before this instruction. Click to clear it (or select the row and press F9)."
            .to_string()
    } else if v.breakpoints.is_disabled(addr) {
        "Disabled breakpoint: running does not stop here. Click to set an active breakpoint.".to_string()
    } else {
        "Click to set a breakpoint here (or select the row and press F9): running will stop before this instruction."
            .to_string()
    };
    if v.models.warn_addrs.contains(&addr) {
        tip.push_str("\n▲ The assembler warned about this line (see the Report tab).");
    }
    if is_pc {
        tip.push_str("\nThe arrow marks the PC: this instruction executes next.");
    }
    tip
}

/// The tooltip of the cell under the pointer.
#[allow(clippy::too_many_arguments)]
fn cell_tooltips(
    response: Response,
    ui: &Ui,
    v: &TableView,
    cols: &Columns,
    entry: &TextEntry,
    word: u32,
    instr: Option<Instr>,
    basic: Option<&str>,
) -> Response {
    let Some(x) = response.hover_pos().map(|pos| pos.x - response.rect.left()) else { return response };
    let p = v.pal;
    let program = v.program;
    let loc = model::loc_text(program, entry.loc);
    let s = metrics(ui).s;
    if x >= cols.addr && x < cols.code {
        let addr = entry.addr;
        response.on_hover_ui(move |ui| {
            let segment = mips_core::layout::Segment::of(addr).name();
            match model::label_offset_text(&program.symbols, addr) {
                Some(place) => ui.label(format!("{} = {place} (in {segment})", hex32(addr))),
                None => ui.label(format!("{} (in {segment})", hex32(addr))),
            };
            ui.weak("The memory address of this instruction word.");
        })
    } else if x >= cols.code && x < cols.basic {
        let assembled = entry.word;
        response.on_hover_ui(move |ui| code_tooltip(ui, word, assembled, &p))
    } else if x >= cols.basic && x < cols.line {
        let basic = basic.map(str::to_string);
        response.on_hover_ui(move |ui| match (instr, &basic) {
            (Some(ins), Some(text_)) => basic_tooltip(ui, &ins, text_),
            _ => {
                ui.label("This word is not a valid MIPS32 instruction. Executing it raises a Reserved Instruction exception.");
            }
        })
    } else if x >= cols.line - 10.0 * s {
        let kind = model::source_kind(entry, instr.map(|i| i.op));
        response.on_hover_ui(move |ui| source_tooltip(ui, entry, &loc, kind))
    } else {
        response
    }
}

/// The code row menu (WN §3, WinContextMenus).
fn code_menu(
    response: &Response,
    v: &TableView,
    entry: &TextEntry,
    word: u32,
    instr: Option<Instr>,
    basic: Option<&str>,
    events: &mut Vec<RowEvent>,
) {
    let addr = entry.addr;
    menu::context_menu(response, menu_w(&response.ctx, 310.0), |ui| {
        menu::title(ui, &format!("{}  {}", hex32(addr), basic.unwrap_or("(not an instruction)")));
        let mut item = |ui: &mut Ui, it: MenuItem<'_>, event: RowEvent| {
            if menu::item(ui, it).clicked() {
                events.push(event);
                ui.close();
            }
        };
        item(ui, MenuItem::new("Inspect this instruction"), RowEvent::Inspect(addr));
        let has_bp = v.machine.breakpoints.contains(&addr);
        let bp_label = if has_bp { "Clear breakpoint" } else { "Set breakpoint" };
        item(ui, MenuItem::new(bp_label).key("F9"), RowEvent::ToggleBreakpoint(addr));
        item(
            ui,
            MenuItem::new("Run to here").enabled(v.can_run).tooltip(RUN_TO_TIP).disabled_tooltip(RUN_TO_OFF),
            RowEvent::RunTo(addr),
        );
        let goto = format!("Go to source line {}", loc_label(v.program, entry.loc));
        item(ui, MenuItem::new(&goto), RowEvent::GotoSource(entry.loc));
        item(ui, MenuItem::new("Show in Memory"), RowEvent::ShowInMemory(addr));
        if let Some(ins) = instr {
            let reference = format!("Reference: {}", ins.op.mnemonic());
            item(ui, MenuItem::new(&reference), RowEvent::Reference(ins.op));
        }
        item(ui, MenuItem::new("Copy address").rule_above(true), RowEvent::Copy(hex32(addr)));
        item(ui, MenuItem::new("Copy machine code"), RowEvent::Copy(hex32(word)));
        if let Some(text_) = basic {
            item(ui, MenuItem::new("Copy basic instruction"), RowEvent::Copy(text_.to_string()));
        }
        item(ui, MenuItem::new("Copy source"), RowEvent::Copy(entry.source.clone()));
        let ran = v.machine.trace.iter().any(|r| r.pc == addr);
        item(
            ui,
            MenuItem::new("Show in Pipeline").rule_above(true).enabled(ran).disabled_tooltip(NOT_RUN_YET),
            RowEvent::ShowInPipeline(addr),
        );
    });
}

/// A menu's minimum width of `px` board px: it holds text, so it scales like
/// `wb::metrics::text_w` (the menu's own style is the context's).
pub fn menu_w(ctx: &egui::Context, px: f32) -> f32 {
    px * egui::TextStyle::Body.resolve(&ctx.global_style()).size / 12.5
}

/// One `.data` row.
fn data_row(ui: &mut Ui, v: &TableView, cols: &Columns, rect: Rect, index: usize, events: &mut Vec<RowEvent>) {
    let Some(row) = v.models.data.rows.get(index) else { return };
    let p = &v.pal;
    let s = metrics(ui).s;
    let selected = v.data_selected == Some(row.addr);
    let flash = v.flash.filter(|(a, _)| *a == row.addr).map(|(_, f)| f);
    let look = Look::of(selected, false, false, false, flash);
    let ink = look.inks(p);
    let response = ui.interact(rect, ui.id().with(("listing-data", row.addr)), Sense::click());
    if ui.is_rect_visible(rect) {
        paint_row(ui, rect, look, p);
        focus::ring(ui, &response);
        let font = text::font(ui, TypeRole::CodeSmall);
        let fmt = |c: Color32| TextFormat::simple(font.clone(), c);
        let bold = |c: Color32| TextFormat::simple(text::font_weighted(ui, TypeRole::CodeSmall, Weight::SemiBold), c);
        let painter = ui.painter();
        let cy = rect.center().y;
        let at = |x: f32| rect.left() + x;
        let gap = 8.0 * s;
        let put =
            |laid: &GlyphText, x: f32, color: Color32| laid.paint(painter, pos2(x, cy - laid.size().y / 2.0), color);
        put(
            &cell(ui, &[(&format!("{:08x}", row.addr), fmt(ink.addr))], cols.code - cols.addr - gap),
            at(cols.addr),
            ink.addr,
        );
        let word = format!("{:08x}", row.word);
        put(&cell(ui, &[(&word, fmt(ink.code))], f32::INFINITY), at(cols.code), ink.code);
        if let Some(b) = cols.binary {
            put(&cell(ui, &[(&bin32(row.word), fmt(ink.code))], cols.basic - b - gap), at(b), ink.code);
        }
        if cols.basic_shown {
            put(&cell(ui, &[(&row.basic, fmt(ink.basic))], cols.line - cols.basic - gap), at(cols.basic), ink.basic);
        }
        if row.first {
            let loc = model::loc_text(v.program, row.loc);
            let laid = cell(ui, &[(&loc, fmt(ink.line))], cols.source - cols.line - 10.0 * s);
            put(&laid, at(cols.source - 10.0 * s) - laid.size().x, ink.line);
            let item = &v.program.data_items[row.item];
            let labels: String = item.labels.iter().map(|l| format!("{l}: ")).collect();
            let source = (v.source)(row.loc).map(|l| declaration_text(&l)).unwrap_or_default();
            let laid =
                cell(ui, &[(&labels, bold(ink.label)), (&source, fmt(ink.source))], rect.width() - cols.source - gap);
            put(&laid, at(cols.source), ink.source);
        }
    }
    if response.clicked() {
        events.push(RowEvent::SelectData(row.addr));
    }
    if response.double_clicked() {
        events.push(RowEvent::GotoSource(row.loc));
    }
    let addr = row.addr;
    let (word, basic, loc) = (row.word, row.basic.clone(), row.loc);
    menu::context_menu(&response, menu_w(&response.ctx, 260.0), |ui| {
        menu::title(ui, &format!("{}  {basic}", hex32(addr)));
        let mut item = |ui: &mut Ui, it: MenuItem<'_>, event: RowEvent| {
            if menu::item(ui, it).clicked() {
                events.push(event);
                ui.close();
            }
        };
        let goto = format!("Go to source line {}", loc_label(v.program, loc));
        item(ui, MenuItem::new(&goto), RowEvent::GotoSource(loc));
        item(ui, MenuItem::new("Show in Memory"), RowEvent::ShowInMemory(addr));
        item(ui, MenuItem::new("Copy address").rule_above(true), RowEvent::Copy(hex32(addr)));
        item(ui, MenuItem::new("Copy word"), RowEvent::Copy(hex32(word)));
    });
}

fn code_tooltip(ui: &mut Ui, word: u32, assembled: u32, p: &Palette) {
    ui.label(egui::RichText::new(format!("{}  =  {}", hex32(word), bin32(word))).monospace());
    ui.label(format!("As a number: {word} (unsigned), {} (signed)", word as i32));
    if word != assembled {
        ui.colored_label(
            p.ink,
            format!("Overwritten while running (self-modifying code); it was assembled as {}.", hex32(assembled)),
        );
    }
    ui.weak("Machine code: the 32-bit word the CPU fetches from memory and decodes.");
}

fn basic_tooltip(ui: &mut Ui, instr: &Instr, text_: &str) {
    ui.label(egui::RichText::new(text_).monospace().strong());
    let doc = docs::instr_doc(instr.op);
    if doc.op == instr.op && !doc.summary.is_empty() {
        ui.label(doc.summary);
    }
    let info = instr.op.info();
    ui.weak(format!("{} · {}", info.format.label(), info.category.label()));
    ui.weak("Basic: the real hardware instruction decoded from the machine code. Click the row to see its encoding.");
}

fn source_tooltip(ui: &mut Ui, entry: &TextEntry, loc: &str, kind: SourceKind) {
    ui.label(egui::RichText::new(format!("Line {loc}: {}", entry.source)).monospace());
    let len = entry.expansion_len;
    if entry.is_expanded() {
        ui.label(format!(
            "Pseudo-instruction: the assembler expanded it into {len} real instructions. \
             This row is word {} of {len}.",
            u32::from(entry.expansion_index) + 1
        ));
    } else if kind == SourceKind::Pseudo {
        ui.label("Pseudo-instruction: assembled as the single real instruction shown in the Basic column.");
    } else if kind == SourceKind::Directive {
        ui.label("A data directive that placed this word directly into the text segment.");
    }
    ui.weak("Double-click the row to open this line in the editor.");
}

/// Dock hooks (PLAN §3 C18).
impl TextSegmentPanel {
    /// The tab's badge (title suffix and mark): none.
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let _ = cx;
        None
    }

    /// Items drawn in the tab bar to the right of the tabs: none (the Listing
    /// is a primary view without a tab bar).
    pub fn tab_bar_accessory(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let _ = (ui, cx);
    }
}

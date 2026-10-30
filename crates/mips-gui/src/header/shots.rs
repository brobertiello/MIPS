//! Shots of the header (PLAN §0 rule 14).
//!
//! The frame loop adopts the header in SHELL (wave 3, in parallel), so these
//! `#[ignore]` tests draw the real header, status line (Write and Assemble
//! models through `status_bar::line_for`) and canvas in their own wgpu
//! harness, at each board's size and in its state, to
//! `target/shots/shell-header/`:
//!
//! * `write_*`: `1-wb/WbWrite.png` (editing) and `3-states/WbWriteEmpty.png`.
//! * `assemble_*`: `1-wb/WbAssemble.png`, `3-states/WbAssembleFailed.png`,
//!   `WbAssembleStale.png` (with the dock-wide stale strip),
//!   `4-more/WbAssembleWarnings.png`, `WbAssembleIncludeMissing.png`.
//! * `run_*`: `1-wb/WbRun.png`, `4-more/WbRunHistStart.png` and
//!   `WbRunHistOff.png` (Back hovered: the dark tip), `2-system/SysNarrow1280.png`,
//!   `SysNarrow1024.png` (and its More ▾ menu open).
//! * `logo_open_light.png`: `5-windows/WbWindow.png` (the open logo).
//! * Dark and Phosphor variants of each stage, and the header at 24 pt.
//!
//! The status bar in these shots is a preview of the Write and Assemble
//! status models (SHELL-STATUS draws the real bar in parallel).

use super::fixtures::{self, Fixture};
use super::{HeaderLayout, Part};
use crate::appearance::{self, StyleKey};
use crate::build_report::{Lint, LintKind};
use crate::panels::testing::TestCtx;
use crate::run_controls::RunControls;
use crate::settings::ThemeChoice;
use crate::shots::out_dir;
use crate::status_bar::{self, StatusLine, StatusRole};
use crate::theme::palette;
use crate::wb::{TypeRole, canvas, focus, icons, metrics, text};
use crate::workbench::Stage;
use eframe::egui::{self, Color32, CornerRadius, Frame, Panel, Rect, StrokeKind, UiBuilder, Vec2, pos2, vec2};
use egui_kittest::Harness;
use mips_core::SourceLoc;
use std::cell::RefCell;
use std::rc::Rc;

/// What a shot draws under the header.
#[derive(Clone, Copy, PartialEq)]
enum Extra {
    None,
    /// The Assemble dock with the stale strip, where `WbAssembleStale` has it.
    StaleDock,
}

/// The status line as SS §8.1 lays it out, for comparing the Write and
/// Assemble models with the boards (`status_bar::show` is SHELL-STATUS's;
/// until it lands this preview stands in): Status role caps on `status_bg`,
/// padding 0 20, gap 22, the lead's painted icon and text in its role colour,
/// the items in `status_fg` and the right text at the right.
fn status_preview(ui: &mut egui::Ui, line: &StatusLine) {
    let p = palette(ui);
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, p.status_bg);
    let cy = rect.center().y;
    let mut x = rect.left() + 20.0;
    let font = text::font(ui, TypeRole::Status);
    let paint = |ui: &egui::Ui, x: f32, s: &str, color: Color32| {
        let galley = ui.painter().layout_no_wrap(s.to_string(), font.clone(), color);
        let w = galley.size().x;
        ui.painter().galley(pos2(x, cy - galley.size().y / 2.0), galley, color);
        w
    };
    if let Some(lead) = &line.lead {
        let color = match lead.role {
            StatusRole::Fg => p.status_fg,
            StatusRole::Ok => p.status_ok,
            StatusRole::Warn => p.status_warn,
            StatusRole::Error => p.status_error,
            StatusRole::Info => p.status_info,
        };
        icons::paint(ui.painter(), Rect::from_center_size(pos2(x + 5.0, cy), vec2(10.0, 10.0)), lead.icon, color);
        x += 16.0;
        x += paint(ui, x, &lead.text, color) + 22.0;
    }
    for item in &line.items {
        x += paint(ui, x, &item.text, p.status_fg) + 22.0;
    }
    let galley = ui.painter().layout_no_wrap(line.right.clone(), font.clone(), p.status_fg);
    let right = rect.right() - 20.0 - galley.size().x;
    ui.painter().galley(pos2(right, cy - galley.size().y / 2.0), galley, p.status_fg);
}

/// A header board rendered by wgpu.
struct Board {
    harness: Harness<'static>,
    parts: Rc<RefCell<Vec<(Part, Rect)>>>,
}

impl Board {
    fn new(
        size: Vec2,
        theme: ThemeChoice,
        body: f32,
        stage: Stage,
        fx: Fixture,
        run: RunControls,
        extra: Extra,
    ) -> Self {
        let parts: Rc<RefCell<Vec<(Part, Rect)>>> = Rc::default();
        let recorded = parts.clone();
        let mut first = true;
        let mut tcx = TestCtx::new();
        tcx.doc = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0).stale(2).doc;
        let harness = Harness::builder().with_size(size).with_pixels_per_point(1.0).with_max_steps(60).wgpu().build_ui(
            move |ui| {
                if first {
                    first = false;
                    crate::fonts::install(ui.ctx());
                    appearance::apply(ui.ctx(), StyleKey { theme, body, mono: body });
                    ui.ctx().request_repaint();
                }
                focus::track(ui.ctx());
                // The whole window, without the harness's 8 px margin.
                let screen = ui.ctx().content_rect();
                let mut root = ui.new_child(UiBuilder::new().max_rect(screen));
                root.set_clip_rect(screen);
                let ui = &mut root;
                let p = palette(ui);
                let mut out = Vec::new();
                let layout: HeaderLayout = fx.header(ui, stage, &run, &mut out);
                *recorded.borrow_mut() = layout.parts;
                let inputs = fx.inputs();
                let line = status_bar::line_for(stage, &inputs);
                let status_h = metrics(ui).status_h;
                Panel::bottom("wb-status").exact_size(status_h).frame(Frame::NONE.fill(p.status_bg)).show(ui, |ui| {
                    status_preview(ui, &line);
                });
                let body_rect = ui.available_rect_before_wrap();
                canvas::grid(ui.painter(), body_rect, &p);
                if extra == Extra::StaleDock {
                    // The Assemble dock: 500 px at the right, under a 36 px tab bar.
                    let dock = Rect::from_min_max(
                        pos2(body_rect.right() - 20.0 - 500.0, body_rect.top() + 16.0),
                        pos2(body_rect.right() - 20.0, body_rect.bottom() - 16.0),
                    );
                    ui.painter().rect(dock, CornerRadius::same(p.radius), p.panel, p.frame, StrokeKind::Inside);
                    let inner = dock.shrink(p.frame.width);
                    let bar = metrics(ui).tab_bar_h;
                    ui.painter().hline(inner.x_range(), inner.top() + bar, p.rule);
                    let mut child = ui.new_child(
                        UiBuilder::new()
                            .max_rect(Rect::from_min_max(pos2(inner.left(), inner.top() + bar + 1.0), inner.max)),
                    );
                    crate::assemble_stage::stale_strip(&mut child, &mut tcx.cx());
                }
                canvas::scanlines(ui.ctx(), ui.ctx().content_rect());
            },
        );
        let mut board = Self { harness, parts };
        board.settle();
        board
    }

    fn settle(&mut self) {
        let _ = self.harness.try_run();
        self.harness.run_steps(2);
    }

    fn part(&self, part: Part) -> Rect {
        self.parts
            .borrow()
            .iter()
            .find(|(p, _)| *p == part)
            .map(|(_, r)| *r)
            .unwrap_or_else(|| panic!("shots: no {part:?} in the header"))
    }

    fn hover(&mut self, part: Part) -> &mut Self {
        let at = self.part(part).center();
        self.harness.hover_at(at);
        self.settle();
        self.harness.run_steps(4);
        self
    }

    fn click(&mut self, part: Part) -> &mut Self {
        let at = self.part(part).center();
        self.harness.hover_at(at);
        for pressed in [true, false] {
            self.harness.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        self.settle();
        self.harness.run_steps(3);
        self
    }

    fn save(&mut self, name: &str) -> &mut Self {
        let image = self.harness.render().unwrap_or_else(|e| panic!("shots: rendering failed: {e}"));
        let path = out_dir("shell-header").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        image.save(&path).unwrap_or_else(|e| panic!("shots: could not write {}: {e}", path.display()));
        self
    }
}

const BOARD: Vec2 = vec2(1440.0, 900.0);

fn theme_name(theme: ThemeChoice) -> &'static str {
    match theme {
        ThemeChoice::Light => "light",
        ThemeChoice::Dark => "dark",
        ThemeChoice::Phosphor => "phosphor",
        ThemeChoice::System => "system",
    }
}

/// Board `WbWrite`: fact.asm edited, one error, Undo available.
fn write_editing() -> Fixture {
    let mut fx = Fixture::new(fixtures::FACT).edited();
    fx.ui.edit_can_undo = true;
    fx.problem_counts = (1, 0);
    fx
}

/// Board `WbAssemble`: fact.asm + macros.asm, one unused-label lint.
fn assemble_ok() -> Fixture {
    let mut fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm", "macros.asm"], 0);
    fx.doc.live.revision = fx.doc.revision;
    fx.doc.live.lints =
        vec![Lint { kind: LintKind::UnusedLabel, loc: SourceLoc::new(0, 2), text: "unused".into(), fix: None }];
    fx
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_shell_header_write() {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let name = theme_name(theme);
        Board::new(BOARD, theme, 14.0, Stage::Write, write_editing(), fixtures::paused(), Extra::None)
            .save(&format!("write_editing_{name}.png"));
        Board::new(BOARD, theme, 14.0, Stage::Write, Fixture::empty(), fixtures::paused(), Extra::None)
            .save(&format!("write_empty_{name}.png"));
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_shell_header_assemble() {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let name = theme_name(theme);
        let states = [
            ("ok", assemble_ok(), Extra::None),
            ("failed", Fixture::new(fixtures::FACT).failed(&["fact.asm"], 3, 1, &[]), Extra::None),
            ("stale", Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0).stale(2), Extra::StaleDock),
            ("warnings", Fixture::new(fixtures::FACT).assembled(&["fact.asm", "macros.asm"], 5), Extra::None),
            (
                "includemissing",
                Fixture::new(fixtures::FACT).failed(&["fact.asm", "io.asm"], 3, 0, &["macros.asm"]),
                Extra::None,
            ),
        ];
        for (state, fx, extra) in states {
            Board::new(BOARD, theme, 14.0, Stage::Assemble, fx, fixtures::paused(), extra)
                .save(&format!("assemble_{state}_{name}.png"));
        }
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_shell_header_run() {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let name = theme_name(theme);
        let fx = || Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0);
        Board::new(BOARD, theme, 14.0, Stage::Run, fx(), fixtures::paused(), Extra::None)
            .save(&format!("run_paused_{name}.png"));
        Board::new(BOARD, theme, 14.0, Stage::Run, fx(), fixtures::ready_histstart(), Extra::None)
            .hover(Part::Control(0))
            .save(&format!("run_histstart_{name}.png"));
        Board::new(BOARD, theme, 14.0, Stage::Run, fx(), fixtures::paused_histoff(), Extra::None)
            .hover(Part::Control(0))
            .save(&format!("run_histoff_{name}.png"));
        Board::new(BOARD, theme, 14.0, Stage::Run, fx(), fixtures::running(), Extra::None)
            .save(&format!("run_running_{name}.png"));
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_shell_header_narrow() {
    let fx = || Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0);
    for theme in [ThemeChoice::Light, ThemeChoice::Dark] {
        let name = theme_name(theme);
        Board::new(vec2(1280.0, 800.0), theme, 14.0, Stage::Run, fx(), fixtures::paused(), Extra::None)
            .save(&format!("run_1280_{name}.png"));
        let mut narrow =
            Board::new(vec2(1024.0, 768.0), theme, 14.0, Stage::Run, fx(), fixtures::paused(), Extra::None);
        narrow.save(&format!("run_1024_{name}.png"));
        narrow.click(Part::More).save(&format!("run_1024_more_{name}.png"));
        for stage in [Stage::Write, Stage::Assemble] {
            let fx = if stage == Stage::Write { write_editing() } else { assemble_ok() };
            Board::new(vec2(1024.0, 768.0), theme, 14.0, stage, fx, fixtures::paused(), Extra::None)
                .save(&format!("{}_1024_{name}.png", stage.label().to_lowercase()));
        }
    }
    // 960 px, the minimum window width.
    Board::new(vec2(960.0, 600.0), ThemeChoice::Light, 14.0, Stage::Run, fx(), fixtures::paused(), Extra::None)
        .save("run_960_light.png");
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_shell_header_large_text() {
    for stage in Stage::ALL {
        let fx = match stage {
            Stage::Write => write_editing(),
            _ => Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0),
        };
        Board::new(BOARD, ThemeChoice::Light, 24.0, stage, fx, fixtures::paused(), Extra::None)
            .save(&format!("{}_24pt_light.png", stage.label().to_lowercase()));
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_shell_header_logo_open() {
    let fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0);
    let mut board = Board::new(BOARD, ThemeChoice::Light, 14.0, Stage::Run, fx, fixtures::paused(), Extra::None);
    board.hover(Part::Logo).save("logo_hover_light.png");
    board.click(Part::Logo).save("logo_open_light.png");
}

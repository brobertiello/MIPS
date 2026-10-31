//! Tests of the Statistics window: the mix, the report, step back, the
//! cache, the cycle breakdown, the rows' texts, the window in three themes,
//! its first position and the 960 × 600 clamp, the glyphs, and its shots
//! (board 5-windows/WinStatistics).

use super::*;
use crate::appearance::{self, StyleKey};
use crate::panels::testing::{self, audit};
use crate::settings::{Settings, ThemeChoice};
use eframe::egui::{Context, FullOutput, RawInput};
use std::sync::Arc;

fn run(src: &str) -> Machine {
    let program = mips_core::assemble(src, &mips_core::AsmOptions::default()).expect("assembles");
    let mut m = Machine::new(mips_core::MachineConfig::default());
    m.load(Arc::new(program));
    m.run(100_000);
    m
}

const LOOP: &str = "
        .data
arr:    .word 1, 2, 3, 4
        .text
main:   la   $t0, arr
        li   $t1, 4
        li   $t2, 0
loop:   lw   $t3, 0($t0)
        add  $t2, $t2, $t3
        sw   $t2, 0($t0)
        addi $t0, $t0, 4
        addi $t1, $t1, -1
        bnez $t1, loop
        li   $v0, 10
        syscall
";

const SCREEN: Rect = Rect { min: Pos2::ZERO, max: Pos2::new(1440.0, 900.0) };
const WORKSPACE: Rect = Rect { min: Pos2::new(0.0, 56.0), max: Pos2::new(1440.0, 836.0) };

/// A context in `theme` at the default text sizes, after one pass.
fn themed(theme: ThemeChoice) -> Context {
    let ctx = Context::default();
    testing::install(&ctx);
    let d = Settings::default();
    appearance::apply(&ctx, StyleKey { theme, body: d.font_size, mono: d.code_font_size });
    ctx.run_ui(RawInput::default(), |_| {}).textures_delta.clear();
    ctx
}

/// One frame of the window over `screen`, with `workspace`.
fn frame(ctx: &Context, w: &mut StatisticsWindow, m: &Machine, screen: Rect, workspace: Rect) -> FullOutput {
    let settings = PipelineSettings::default();
    let view = StatsView { machine: m, settings: &settings, running: false, file_label: "fact.asm", workspace };
    let input = RawInput { screen_rect: Some(screen), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| {
        let mut open = true;
        w.draw(ui.ctx(), &mut open, &view);
    });
    out.textures_delta.clear();
    out
}

/// Every text drawn in `out`.
fn texts(out: &FullOutput) -> String {
    let mut all = String::new();
    for clipped in &out.shapes {
        if let egui::Shape::Text(t) = &clipped.shape {
            all.push_str(t.galley.text());
            all.push('\n');
        }
    }
    all
}

#[test]
fn every_instruction_is_in_one_row() {
    let m = run(LOOP);
    let rows = mix_rows(&m.stats);
    let sum: u64 = rows.iter().map(|r| r.count).sum();
    assert_eq!(sum, m.stats.instructions);
    let count = |label: &str| rows.iter().find(|r| r.label == label).unwrap().count;
    assert_eq!(count("Loads"), 4);
    assert_eq!(count("Stores"), 4);
    assert_eq!(count("Branches"), 4);
    assert_eq!(count("Syscalls"), 1);
    assert_eq!(m.stats.branches_taken, 3);
    let shares: f64 = rows.iter().map(|r| percent(r.count, m.stats.instructions)).sum();
    assert!((shares - 100.0).abs() < 1e-9);
    assert_eq!(percent(1, 0), 0.0);
}

#[test]
fn the_report_names_the_mix_and_the_pipeline() {
    let m = run(LOOP);
    let pipe = pipeline_summary(&m.trace.to_vec(), &PipelineSettings::default(), false);
    assert_eq!(pipe.instructions, m.stats.instructions);
    assert!(pipe.cpi >= 1.0);
    let text = report_text(&m.stats, Some(&pipe));
    assert!(text.starts_with(&format!("Instructions executed: {}\n", m.stats.instructions)), "{text}");
    assert!(text.contains("  Loads"), "{text}");
    assert!(text.contains("Branches taken: 3 of 4 (75.0%)"), "{text}");
    assert!(text.contains("Pipeline model (last"), "{text}");
    assert!(text.contains("forwarding on, branches resolved in ID"), "{text}");
    let empty = report_text(&Stats::default(), None);
    assert!(empty.contains("Instructions executed: 0") && !empty.contains("Pipeline"), "{empty}");
}

#[test]
fn step_back_takes_the_counts_back() {
    let program = mips_core::assemble(LOOP, &mips_core::AsmOptions::default()).unwrap();
    let mut m = Machine::new(mips_core::MachineConfig::default());
    m.load(Arc::new(program));
    for _ in 0..6 {
        m.step();
    }
    let before = mix_rows(&m.stats);
    m.step(); // add
    m.step_back();
    assert_eq!(mix_rows(&m.stats), before);
}

/// Deliberately changed in STATS-RANGE: `draw` takes a [`StatsView`].
#[test]
fn the_window_renders_and_caches_the_pipeline_model() {
    let m = run(LOOP);
    let ctx = egui::Context::default();
    let mut w = StatisticsWindow::default();
    for _ in 0..2 {
        frame(&ctx, &mut w, &m, SCREEN, WORKSPACE);
    }
    let (key, summary, _) = w.cache.expect("computed");
    assert_eq!(key.executed, m.stats.instructions);
    assert_eq!(summary.instructions, m.stats.instructions);
}

/// The cycle bar's four parts add up to the model's cycles (WN §13).
#[test]
fn cycle_breakdown_adds_up() {
    let m = run(LOOP);
    for settings in [
        PipelineSettings::default(),
        PipelineSettings { forwarding: false, ..PipelineSettings::default() },
        PipelineSettings { branch_in_id: false, ..PipelineSettings::default() },
    ] {
        let pipe = pipeline_summary(&m.trace.to_vec(), &settings, false);
        let sum: u64 = CyclePart::ALL.iter().map(|c| c.cycles(&pipe)).sum();
        assert_eq!(pipe.instructions + pipe.fill_cycles() + pipe.stalls + pipe.squashed, pipe.cycles, "{pipe:?}");
        assert_eq!(sum, pipe.cycles, "{pipe:?}");
        assert_eq!(pipe.fill_cycles(), 4, "the pipeline fill: {pipe:?}");
    }
    let pipe = pipeline_summary(&m.trace.to_vec(), &PipelineSettings::default(), false);
    assert_eq!(CyclePart::Issue.legend(&pipe), format!("{} issue", pipe.instructions));
    assert_eq!(CyclePart::Fill.legend(&pipe), "4 fill");
    // An empty trace has no fill.
    let empty = pipeline_summary(&[], &PipelineSettings::default(), false);
    assert_eq!(empty.fill_cycles(), 0);
}

/// The grid's rows, the pipeline lines and the "since" text (WN §13).
#[test]
fn the_rows_read_as_on_the_board() {
    let m = run(LOOP);
    let more = more_rows(&m.stats);
    let keys: Vec<&str> = more.iter().map(|r| r.key).collect();
    assert_eq!(keys, ["Branches taken", "Memory accesses", "Exceptions", "Interrupts"]);
    assert_eq!(more[0].value, "3 of 4 (75.0%)");
    assert_eq!(more[0].hint, "a taken branch makes a pipeline discard what it fetched");
    assert!(more[1].value.ends_with("% of instructions)"), "{:?}", more[1]);
    assert_eq!(more[1].hint, "loads + stores");
    assert_eq!(more[2].hint, "overflow, address error, trap, …");
    assert_eq!(more[3].hint, "device or software interrupts taken");
    assert!(more[0].tip.is_some() && more[1].tip.is_none() && more[3].tip.is_some());
    let pipe = pipeline_summary(&m.trace.to_vec(), &PipelineSettings::default(), false);
    let (first, second) = pipeline_lines(&pipe);
    assert!(first.starts_with(&format!("Last {} instructions: ", pipe.instructions)), "{first}");
    assert!(first.ends_with("without the 4 fill cycles)."), "{first}");
    assert!(second.ends_with("; forwarding on, branches resolved in ID."), "{second}");
    assert_eq!(since_text("fact.asm"), "since fact.asm was loaded or reset");
    assert_eq!(since_text(""), "since the program was loaded or reset");
    // Category colours (WN §1.1).
    let p = crate::theme::LIGHT;
    assert_eq!(mix_colors(&p), [p.accent, p.ok, p.warn, p.label, p.error, p.ink, p.faint, p.disabled]);
    assert_eq!(CyclePart::Fill.color(&p), p.disabled);
    assert_eq!(CyclePart::Flushed.color(&p), p.label);
}

/// The window shows the board's texts, and is readable in three themes,
/// with and without a program run.
#[test]
fn the_window_is_readable_in_three_themes() {
    let ran = run(LOOP);
    let fresh = Machine::new(mips_core::MachineConfig::default());
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        for m in [&ran, &fresh] {
            let ctx = themed(theme);
            let mut w = StatisticsWindow::default();
            let mut out = frame(&ctx, &mut w, m, SCREEN, WORKSPACE);
            // Past the window's fade-in.
            for _ in 0..20 {
                out = frame(&ctx, &mut w, m, SCREEN, WORKSPACE);
            }
            audit::assert_readable(&ctx, &out);
            let all = texts(&out);
            for t in [TITLE, "KIND", "COUNT", "SHARE", "Branches taken", "PIPELINE MODEL", COPY_LABEL] {
                assert!(all.contains(t), "{theme:?}: {t} in {all}");
            }
            if m.stats.instructions == 0 {
                assert!(all.contains(EMPTY_TEXT) && all.contains(NO_TRACE), "{all}");
            } else {
                assert!(all.contains("since fact.asm was loaded or reset"), "{all}");
                assert!(all.contains("4 fill") && all.contains(" cycles"), "{all}");
                assert!(!all.contains(EMPTY_TEXT), "{all}");
            }
        }
    }
}

/// The window opens below the header (R25) and fits a 960 × 600 window,
/// its body scrolling when the workspace is too short.
#[test]
fn the_window_opens_below_the_header_and_fits_960_by_600() {
    let m = run(LOOP);
    for (screen, workspace) in [
        (SCREEN, WORKSPACE),
        (Rect::from_min_size(Pos2::ZERO, vec2(960.0, 600.0)), Rect::from_min_max(pos2(0.0, 56.0), pos2(960.0, 566.0))),
    ] {
        let ctx = themed(ThemeChoice::Light);
        let mut w = StatisticsWindow::default();
        for _ in 0..3 {
            frame(&ctx, &mut w, &m, screen, workspace);
        }
        let rect = ctx.memory(|mem| mem.area_rect(Id::new("mips-statistics"))).expect("shown");
        assert!(rect.top() >= workspace.top(), "{screen:?}: below the header: {rect:?}");
        assert!(rect.bottom() <= workspace.bottom() + 1.0, "{screen:?}: above the status bar: {rect:?}");
        assert!(rect.right() <= screen.right(), "{screen:?}: {rect:?}");
        if screen == SCREEN {
            assert_eq!(rect.left_top(), pos2(250.0, 88.0), "the board's position");
            // The board's 560 px, scaled with the text (R74).
            assert!((rect.width() - window_width(&ctx)).abs() < 1.0, "{rect:?}");
            assert!(rect.width() > 600.0, "{rect:?}");
        }
    }
    assert_eq!(first_position(WORKSPACE, 1.0), pos2(250.0, 88.0));
    let tiny = Rect::from_min_max(pos2(0.0, 56.0), pos2(700.0, 300.0));
    let pos = first_position(tiny, 1.0);
    assert!(tiny.contains(pos), "{pos:?}");
}

/// The window's own strings use only glyphs the fonts have.
#[test]
fn statistics_glyphs_render() {
    let ctx = themed(ThemeChoice::Light);
    let m = run(LOOP);
    let more: Vec<String> = more_rows(&m.stats).iter().flat_map(|r| [r.value.clone(), r.hint.to_string()]).collect();
    let mut strings: Vec<String> = [SUBTITLE, EMPTY_TEXT, NO_TRACE, TOTAL_TIP, CPI_TIP, COPY_CAPTION, OPTIONS_CAPTION]
        .iter()
        .map(|s| s.to_string())
        .collect();
    strings.extend(more);
    strings.push(since_text("fact.asm"));
    let sans = egui::FontFamily::Proportional;
    for text in &strings {
        let missing = crate::wb::text::missing_glyphs(&ctx, &sans, text);
        assert!(missing.is_empty(), "{text:?}: {missing:?}");
    }
}

mod shots {
    use crate::app::MipsApp;
    use crate::settings::ThemeChoice;
    use crate::shots::{Shot, out_dir};
    use crate::workbench::Stage;
    use eframe::egui;
    use std::path::Path;

    /// The boards' fact.asm: a title string, prompts, and a recursive
    /// factorial of 5 (no input needed).
    pub const FACT: &str = "# fact.asm: recursive factorial\n        .data\ns_title: .asciiz \"Recursive factorial\\n\"\n\
                            s_eq:   .asciiz \"! = \"\ns_big:  .asciiz \"13! does not fit in 32 bits - enter a number from 0 to 12.\\n\"\n\
                            \x20       .align 2\nresults: .word 1, 1\n        .text\n\
                            main:   la $a0, s_title\n        li $v0, 4\n        syscall\n\
                            \x20       li $a0, 5\n        jal fact\n        move $a0, $v0\n        li $v0, 1\n        syscall\n\
                            \x20       li $v0, 10\n        syscall\n\
                            fact:   addi $sp, $sp, -8\n        sw $ra, 4($sp)\n        sw $a0, 0($sp)\n\
                            \x20       slti $t0, $a0, 2\n        beq $t0, $zero, recurse\n        li $v0, 1\n\
                            \x20       addi $sp, $sp, 8\n        jr $ra\n\
                            recurse: addi $a0, $a0, -1\n        jal fact\n        lw $a0, 0($sp)\n\
                            \x20       lw $ra, 4($sp)\n        addi $sp, $sp, 8\n        mul $v0, $a0, $v0\n        jr $ra\n";

    /// Close every toast (R45).
    pub fn dismiss_toasts(app: &mut MipsApp) {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    }

    /// fact.asm assembled in `theme` and stepped `steps` times, in the Run stage.
    pub fn fact_shot(dir: &Path, theme: ThemeChoice, size: egui::Vec2, steps: usize) -> Shot {
        let main = dir.join("fact.asm");
        std::fs::write(&main, FACT).unwrap();
        let mut shot = Shot::new(size.x, size.y);
        shot.app(|app: &mut MipsApp| {
            app.settings.set_theme_choice(theme);
            app.doc = crate::document::Document::new(FACT.to_string(), Some(main.clone()));
        });
        shot.key(egui::Key::F3, egui::Modifiers::NONE);
        shot.app(|app| app.workbench.switch(Stage::Run));
        for _ in 0..steps {
            shot.key(egui::Key::F7, egui::Modifiers::NONE);
        }
        shot
    }

    /// Board 5-windows/WinStatistics: the window over the Run stage after
    /// 40 steps of fact.asm, in Light, Dark and Phosphor; also nothing run
    /// yet and a 960 × 600 window.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_stats_range_ --test-threads=1`"]
    fn shots_stats_range_statistics() {
        let dir = std::env::temp_dir().join(format!("mips-gui-stats-shots-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = out_dir("stats_range");
        for (theme, name) in
            [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
        {
            let mut shot = fact_shot(&dir, theme, egui::vec2(1440.0, 900.0), 40);
            shot.app(|app| {
                app.shell.windows.statistics.open = true;
                dismiss_toasts(app);
            });
            shot.frames(3);
            shot.save(out.join(format!("win_statistics_{name}.png")));
        }
        let mut shot = fact_shot(&dir, ThemeChoice::Light, egui::vec2(1440.0, 900.0), 0);
        shot.app(|app| {
            app.shell.windows.statistics.open = true;
            dismiss_toasts(app);
        });
        shot.frames(3);
        shot.save(out.join("win_statistics_empty_light.png"));
        let mut shot = fact_shot(&dir, ThemeChoice::Light, egui::vec2(960.0, 600.0), 40);
        shot.app(|app| {
            app.shell.windows.statistics.open = true;
            dismiss_toasts(app);
        });
        shot.frames(3);
        shot.save(out.join("win_statistics_960x600.png"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

pub use shots::{FACT, dismiss_toasts, fact_shot};

/// R74: at the default text size both footer captions fit beside Copy as
/// text (the window widens with the text), and in Phosphor the cycle bar's
/// four parts have four distinct colours (its flushed slots are not drawn in
/// a white that reads as the issue slots' mint). Light keeps the board's
/// colours (WbWindow2: #1F5FD1, #9AABC2, #B45309, #C2410C).
#[test]
fn the_footer_captions_fit_and_the_cycle_parts_differ() {
    let light: Vec<Color32> = CyclePart::ALL.iter().map(|c| c.color(&crate::theme::LIGHT)).collect();
    let board = [0x1F5FD1, 0x9AABC2, 0xB45309, 0xC2410C]
        .map(|c: u32| Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8));
    assert_eq!(light, board);
    let m = run(LOOP);
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let ctx = themed(theme);
        let mut w = StatisticsWindow::default();
        let mut out = frame(&ctx, &mut w, &m, SCREEN, WORKSPACE);
        for _ in 0..20 {
            out = frame(&ctx, &mut w, &m, SCREEN, WORKSPACE);
        }
        let all = texts(&out);
        assert!(all.contains(COPY_CAPTION) && all.contains(OPTIONS_CAPTION), "{theme:?}: {all}");
        let p = crate::theme::palette_ctx(&ctx);
        let colors: Vec<Color32> = CyclePart::ALL.iter().map(|c| c.color(&p)).collect();
        if theme != ThemeChoice::Phosphor {
            continue;
        }
        // Apart by at least 48 in some channel (hue or lightness).
        let apart = |a: Color32, b: Color32| {
            [(a.r(), b.r()), (a.g(), b.g()), (a.b(), b.b())].iter().any(|&(x, y)| x.abs_diff(y) >= 48)
        };
        for (i, a) in colors.iter().enumerate() {
            for b in &colors[i + 1..] {
                assert!(apart(*a, *b), "{theme:?}: {a:?} vs {b:?} in {colors:?}");
            }
        }
    }
}

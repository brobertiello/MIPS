//! Readability audit of painted text: contrast and token-placement rules (filled by TOKENS, PLAN §3 C19).
//!
//! Stub → TOKENS: `audit` reports nothing yet.

use eframe::egui::{self, Color32, Rect};

/// D63: the contrast floor for every painted text run.
pub const MIN_CONTRAST: f32 = 2.2;

/// What the audit leaves out.
#[derive(Clone, Debug, Default)]
pub struct AuditOptions {
    /// Regions dimmed by design (exempt).
    pub dimmed: Vec<Rect>,
}

/// The rule a problem breaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditRule {
    Contrast,
    FaintOffPanel,
    LightRoleOnField,
    DarkErrorOnField,
    PhosphorHighlight,
}

/// A text run that breaks a rule.
#[derive(Clone, Debug)]
pub struct AuditProblem {
    pub rule: AuditRule,
    pub text: String,
    pub rect: Rect,
    pub color: Color32,
    pub fill: Color32,
    pub contrast: f32,
}

/// Every problem of the painted text of a frame.
pub fn audit(ctx: &egui::Context, output: &egui::FullOutput, opts: &AuditOptions) -> Vec<AuditProblem> {
    // stub → TOKENS
    let _ = (ctx, output, opts);
    Vec::new()
}

/// Panic with one line per problem of the frame.
pub fn assert_readable(ctx: &egui::Context, output: &egui::FullOutput) {
    let problems = audit(ctx, output, &AuditOptions::default());
    let lines: Vec<String> = problems
        .iter()
        .map(|p| format!("{:?}: {:?} ({:?} on {:?}, {:.2})", p.rule, p.text, p.color, p.fill, p.contrast))
        .collect();
    assert!(lines.is_empty(), "unreadable text:\n{}", lines.join("\n"));
}

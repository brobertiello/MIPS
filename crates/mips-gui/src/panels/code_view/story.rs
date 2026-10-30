//! The run story: crumb, banner, row overrides and history-label texts.

use crate::breakpoint_list::BreakpointBook;
use crate::panels::Action;
use crate::run_state::{RunSituation, RunView};
use crate::settings::Settings;
use crate::wb;
use mips_core::{Machine, SourceLoc};

/// What the story texts read.
pub struct StoryCtx<'a> {
    pub machine: &'a Machine,
    pub situation: &'a RunSituation,
    pub run_view: &'a RunView,
    pub breakpoints: &'a BreakpointBook,
    pub settings: &'a Settings,
}

/// The Code view's header crumb ("main ▸ fact(2)").
pub fn crumb(cx: &StoryCtx) -> String {
    // stub → R-STORY
    let _ = cx;
    String::new()
}

/// The line the Code view keeps in sight.
pub fn focus_line(cx: &StoryCtx) -> Option<SourceLoc> {
    // stub → R-STORY
    let _ = cx;
    None
}

/// A banner over the code: role, title, text and its actions.
pub struct BannerSpec {
    pub role: wb::Role,
    pub title: String,
    pub text: String,
    pub actions: Vec<(String, Action)>,
}

/// The banner of the situation, if any.
pub fn banner(cx: &StoryCtx) -> Option<BannerSpec> {
    // stub → R-STORY
    let _ = cx;
    None
}

/// How a code row is highlighted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Normal,
    Cur,
    Run,
    Bad,
    Warn,
}

/// A row whose look or hint the story overrides.
pub struct RowOverride {
    pub loc: SourceLoc,
    pub kind: RowKind,
    pub hint: Option<String>,
}

/// The rows the situation overrides.
pub fn row_overrides(cx: &StoryCtx) -> Vec<RowOverride> {
    // stub → R-STORY
    let _ = cx;
    Vec::new()
}

/// The history bar's label.
pub fn history_label(cx: &StoryCtx) -> String {
    // stub → R-STORY
    let _ = cx;
    String::new()
}

/// The strip over the top dock, if any.
pub fn top_strip(cx: &StoryCtx) -> Option<(wb::Role, String)> {
    // stub → R-STORY
    let _ = cx;
    None
}

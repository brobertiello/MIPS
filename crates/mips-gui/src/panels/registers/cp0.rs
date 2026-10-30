//! The CP0 registers tab.

use crate::panels::{PanelCtx, TabBadge};

/// The CP0 tab's badge (● error / ● handler / ◐ masked interrupt).
pub fn badge(cx: &PanelCtx) -> Option<TabBadge> {
    // stub → B-CP0
    let _ = cx;
    None
}

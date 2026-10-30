//! Busy-state scenarios for render and audit tests (filled by INTEGRATION, PLAN §3 C19).

use super::TestCtx;

/// A busy state to render. Stub → INTEGRATION: the variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scenario {}

/// The panel state of a scenario.
pub fn scenario(s: Scenario) -> TestCtx {
    // stub → INTEGRATION
    match s {}
}

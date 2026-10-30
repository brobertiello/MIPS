//! Shared test support for the panels (all `#[cfg(test)]`): the four panel
//! harnesses, and the readability audit and busy-state scenarios that later
//! waves fill in. The harness APIs are frozen (PLAN §0 rule 11, §3 C19).

pub mod audit;
pub mod editor;
pub mod paint;
pub mod reference;
pub mod regs;
pub mod scenarios;

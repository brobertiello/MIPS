//! Local time of day for the UI ("10:42", "today 10:41", "2 min ago"), PLAN D2.
//!
//! Stub → TOKENS: the local offset is not known yet, so the local-time
//! functions return `None` and callers fall back to [`ago`].

use std::time::SystemTime;

/// `"10:42"` in local time; `None` when the local offset is unknown.
pub fn hh_mm(t: SystemTime) -> Option<String> {
    // stub → TOKENS
    let _ = t;
    None
}

/// `"10:42:07"` in local time; `None` when the local offset is unknown.
pub fn hh_mm_ss(t: SystemTime) -> Option<String> {
    // stub → TOKENS
    let _ = t;
    None
}

/// `(hour, minute, second)` in local time; `None` when the local offset is unknown.
pub fn local_hms(t: SystemTime) -> Option<(u8, u8, u8)> {
    // stub → TOKENS
    let _ = t;
    None
}

/// `"today 10:41"`, `"yesterday"` or `"Mar 3"`; `None` when the local offset is unknown.
pub fn day_label(t: SystemTime, now: SystemTime) -> Option<String> {
    // stub → TOKENS
    let _ = (t, now);
    None
}

/// `"just now"`, `"2 min ago"`, `"3 h ago"` or `"2 days ago"`.
pub fn ago(t: SystemTime, now: SystemTime) -> String {
    // stub → TOKENS
    let _ = (t, now);
    "just now".to_string()
}

//! Built-in example programs (embedded in the executable).
//! OWNED BY: examples agent — see DESIGN.md. This stub has the required API.

/// One example program shown in File ▸ Examples.
#[derive(Debug)]
pub struct Example {
    /// Menu label, e.g. "Hello, World".
    pub title: &'static str,
    /// Menu group, e.g. "Basics", "Functions", "Floating point", "Devices", "Advanced".
    pub category: &'static str,
    /// One-sentence description (tooltip).
    pub description: &'static str,
    /// Suggested file name when saving, e.g. "hello.asm".
    pub file_name: &'static str,
    /// The program source.
    pub source: &'static str,
}

/// All examples, in menu order.
pub static EXAMPLES: &[Example] = &[Example {
    title: "Hello, World",
    category: "Basics",
    description: "Print a string with syscall 4 and exit.",
    file_name: "hello.asm",
    source: "# Hello, World\n        .data\nmsg:    .asciiz \"Hello, World!\\n\"\n\n        .text\nmain:   li   $v0, 4\n        la   $a0, msg\n        syscall\n        li   $v0, 10\n        syscall\n",
}];

/// The program shown in the editor on first launch.
pub fn default_program() -> &'static str {
    EXAMPLES[0].source
}

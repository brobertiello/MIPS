//! Built-in example programs, embedded in the executable from the repository's
//! `examples/` directory so the menu works without any files on disk.
//!
//! Every program starts with a header comment explaining what it teaches,
//! which panels to watch and any settings it needs.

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

/// Declares one [`Example`] whose source is `examples/<file>`.
macro_rules! example {
    ($title:literal, $category:literal, $file:literal, $description:literal) => {
        Example {
            title: $title,
            category: $category,
            description: $description,
            file_name: $file,
            source: include_str!(concat!("../../../examples/", $file)),
        }
    };
}

/// All examples, in menu order (grouped by category, simplest first).
pub static EXAMPLES: &[Example] = &[
    // ---- Basics
    example!("Hello, World", "Basics", "hello.asm", "Print a string with syscall 4 and exit with syscall 10."),
    example!(
        "Integer arithmetic",
        "Basics",
        "arithmetic.asm",
        "add, sub, mul and div with HI/LO, 64-bit products, and signed vs unsigned printing."
    ),
    example!(
        "Reading input",
        "Basics",
        "read_input.asm",
        "Read a name (syscall 8) and an age (syscall 5) from the console and answer."
    ),
    example!("Loops", "Basics", "loops.asm", "for, while, do-while and nested loops built from labels and branches."),
    example!(
        "Conditionals and switch",
        "Basics",
        "conditionals.asm",
        "if/else chains, a branch-free maximum with movn, and a switch using a jump table."
    ),
    example!(
        "Bit operations",
        "Basics",
        "bit_ops.asm",
        "Masks, shifts, rotates, bit fields and bit tricks, printed in hex and binary."
    ),
    // ---- Arrays and strings
    example!(
        "Arrays",
        "Arrays and strings",
        "arrays.asm",
        "Index and pointer loops over a word array, statistics, in-place reversal and a 2-D matrix."
    ),
    example!(
        "Strings",
        "Arrays and strings",
        "strings.asm",
        "Hand-written strlen, upper-case, reverse, character count and strcmp on NUL-terminated strings."
    ),
    example!(
        "Bubble sort",
        "Arrays and strings",
        "bubble_sort.asm",
        "Sort an array in place with an early-exit bubble sort and count passes and swaps."
    ),
    example!(
        "Heap memory (sbrk)",
        "Arrays and strings",
        "heap.asm",
        "Allocate a run-time sized array and a linked list on the heap with syscall 9."
    ),
    // ---- Functions
    example!(
        "Functions and the stack",
        "Functions",
        "functions.asm",
        "jal/jr, arguments and results, leaf and non-leaf functions, and saving $ra and $s registers."
    ),
    example!(
        "Recursive factorial",
        "Functions",
        "factorial.asm",
        "Recursion with one stack frame per call; watch $sp and the stack view while stepping."
    ),
    example!(
        "Fibonacci",
        "Functions",
        "fibonacci.asm",
        "Fibonacci numbers computed with a loop and with double recursion, counting the calls."
    ),
    // ---- Floating point
    example!(
        "Floating point",
        "Floating point",
        "floating_point.asm",
        "Single and double precision arithmetic, rounding modes, conversions and comparisons."
    ),
    // ---- System calls
    example!(
        "Random numbers",
        "System calls",
        "random.asm",
        "Seeded dice rolls with syscalls 40-43 and a histogram of the results."
    ),
    example!(
        "Dialog boxes",
        "System calls",
        "dialogs.asm",
        "Input and message dialogs (syscalls 50-59) that check every status code and answer each one."
    ),
    example!(
        "File I/O",
        "System calls",
        "file_io.asm",
        "Create, append to and read back a text file with syscalls 13-16 (needs file I/O enabled)."
    ),
    // ---- Devices
    example!(
        "Bitmap display",
        "Devices",
        "bitmap_demo.asm",
        "Draw a picture in memory for the Bitmap Display (units 8x8, display 256x256, base 0x10010000)."
    ),
    example!(
        "Keyboard echo (polling)",
        "Devices",
        "keyboard_echo.asm",
        "Echo keys from the Keyboard & Display tab by polling the memory-mapped device registers."
    ),
    example!(
        "Keyboard interrupts",
        "Devices",
        "interrupts.asm",
        "A kernel interrupt handler receives keys from the Keyboard & Display tab while main keeps working."
    ),
    // ---- Advanced
    example!(
        "Macros and .eqv",
        "Advanced",
        "macros.asm",
        "Named constants with .eqv and reusable code with .macro, including local labels and overloading."
    ),
    example!(
        "Exception handler",
        "Advanced",
        "exception_handler.asm",
        "A kernel handler at 0x80000180 reports overflow, address errors, traps and break, then resumes."
    ),
    example!(
        "Delay slots",
        "Advanced",
        "delay_slots.asm",
        "Branch delay slots and jal linking to PC+8 (turn on Settings > Delay slots first)."
    ),
    example!(
        "Pipeline hazards",
        "Advanced",
        "pipeline_hazards.asm",
        "Load-use and branch hazards, forwarding, and scheduling; step through it with the Pipeline tab open."
    ),
];

/// The program shown in the editor on first launch: "Hello, World".
pub fn default_program() -> &'static str {
    EXAMPLES.iter().find(|e| e.file_name == "hello.asm").unwrap_or(&EXAMPLES[0]).source
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::path::Path;

    #[test]
    fn metadata_is_complete_and_unique() {
        let mut titles = HashSet::new();
        let mut files = HashSet::new();
        for e in EXAMPLES {
            assert!(!e.title.trim().is_empty(), "{} has no title", e.file_name);
            assert!(!e.category.trim().is_empty(), "{} has no category", e.file_name);
            assert!(!e.description.trim().is_empty(), "{} has no description", e.file_name);
            assert!(e.description.ends_with('.'), "description of {} should be a sentence", e.file_name);
            assert!(e.file_name.ends_with(".asm"), "{} should be an .asm file", e.file_name);
            assert!(titles.insert(e.title), "duplicate title {}", e.title);
            assert!(files.insert(e.file_name), "duplicate file name {}", e.file_name);
        }
    }

    #[test]
    fn categories_are_contiguous_in_menu_order() {
        let mut seen: Vec<&str> = Vec::new();
        for e in EXAMPLES {
            if seen.last() != Some(&e.category) {
                assert!(!seen.contains(&e.category), "category {} is split in the menu", e.category);
                seen.push(e.category);
            }
        }
        assert_eq!(seen.first(), Some(&"Basics"));
    }

    #[test]
    fn every_source_has_a_teaching_header_and_main() {
        for e in EXAMPLES {
            assert!(e.source.starts_with("# ===="), "{} must start with a header comment block", e.file_name);
            assert!(e.source.contains("What this teaches"), "{} header lacks 'What this teaches'", e.file_name);
            assert!(e.source.contains("Try this in the simulator"), "{} header lacks hints", e.file_name);
            assert!(e.source.contains("Settings"), "{} header lacks required settings", e.file_name);
            assert!(e.source.contains("\nmain:"), "{} has no main label", e.file_name);
            assert!(!e.source.contains('\r'), "{} has CRLF line endings", e.file_name);
        }
    }

    #[test]
    fn every_example_file_on_disk_is_embedded() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let on_disk: HashSet<String> = std::fs::read_dir(&dir)
            .expect("examples directory exists")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".asm"))
            .collect();
        let embedded: HashSet<String> = EXAMPLES.iter().map(|e| e.file_name.to_string()).collect();
        assert_eq!(on_disk, embedded, "examples/*.asm and EXAMPLES must list the same files");
    }

    /// The string literals in a Rust source file (the labels the GUI shows).
    fn string_literals(src: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut chars = src.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                // A '"' character literal does not start a string.
                '\'' if chars.peek() == Some(&'"') => {
                    chars.next();
                }
                '"' => {
                    let mut s = String::new();
                    while let Some(c) = chars.next() {
                        match c {
                            '\\' => {
                                chars.next();
                            }
                            '"' => break,
                            c => s.push(c),
                        }
                    }
                    out.push(s);
                }
                _ => {}
            }
        }
        out
    }

    /// Every "Settings > A > B" path an example gives (in its source or its
    /// menu description) names real items: each step must be a label that the
    /// menu bar, the toolbar or the Settings window actually shows.
    #[test]
    fn settings_paths_name_real_menu_items() {
        let ui = [include_str!("menus.rs"), include_str!("settings_ui.rs"), include_str!("toolbar.rs")];
        let labels: Vec<String> = ui
            .iter()
            .flat_map(|src| string_literals(src))
            .filter(|l| l.chars().next().is_some_and(|c| c.is_alphabetic()))
            .collect();
        let is_label_at_start = |step: &str| {
            labels.iter().any(|l| {
                step.strip_prefix(l.as_str()).is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric()))
            })
        };
        let mut paths = 0;
        let mut failures = Vec::new();
        for e in EXAMPLES {
            for line in e.source.lines().chain([e.description]) {
                for (at, _) in line.match_indices("Settings > ") {
                    paths += 1;
                    for step in line[at..].split(" > ") {
                        let step = step.trim_start_matches('"').replace("...", "…");
                        if !is_label_at_start(&step) {
                            failures.push(format!(
                                "{}: {:?} is not a GUI label, in: {}",
                                e.file_name,
                                step,
                                line.trim()
                            ));
                        }
                    }
                }
            }
        }
        assert!(paths >= 3, "found only {paths} settings paths");
        assert!(failures.is_empty(), "settings paths that do not exist:\n{}", failures.join("\n"));
    }

    #[test]
    fn string_literals_are_found() {
        let src = "let a = \"Delay slots\"; let q = '\"'; f(\"All settings…\", \"say \\\"hi\\\"\");";
        assert_eq!(string_literals(src), vec!["Delay slots", "All settings…", "say hi"]);
    }

    #[test]
    fn default_program_is_hello_world() {
        let src = default_program();
        assert!(src.contains("Hello, World!"));
        assert_eq!(EXAMPLES[0].file_name, "hello.asm");
    }
}

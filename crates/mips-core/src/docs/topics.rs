//! Tutorial and concept pages, in reading order.
//!
//! Bodies use the lightweight markdown described on [`Topic`]: every
//! paragraph and every bullet is a single line, code blocks use plain
//! ``` fences, and headings are `# ` or `## `. The tests check this, that
//! every code block with a `main:` label or a segment directive (`.data`,
//! `.text`, ...) assembles, and that the complete programs run as described.
//! Menu paths are written in bold (`**File > Examples**`) and must name real
//! menu items (see `MENU_PATHS` in the tests).

mod basics;
mod control;
mod machine;
mod services;
mod system;

use super::Topic;

pub(super) static TOPICS: &[Topic] = &[
    Topic { id: "getting-started", title: "Getting Started with the Simulator", body: basics::GETTING_STARTED },
    Topic { id: "program-structure", title: "Anatomy of a MIPS Program", body: basics::PROGRAM_STRUCTURE },
    Topic {
        id: "registers-and-conventions",
        title: "Registers and Calling Conventions",
        body: basics::REGISTERS_AND_CONVENTIONS,
    },
    Topic { id: "memory-layout", title: "The Memory Map", body: basics::MEMORY_LAYOUT },
    Topic {
        id: "number-representation",
        title: "Binary, Hexadecimal and Two's Complement",
        body: machine::NUMBER_REPRESENTATION,
    },
    Topic {
        id: "instruction-formats",
        title: "Instruction Formats and Machine Code",
        body: machine::INSTRUCTION_FORMATS,
    },
    Topic { id: "reference-notation", title: "Reading the Instruction Reference", body: machine::REFERENCE_NOTATION },
    Topic { id: "pseudo-instructions", title: "Pseudo-instructions", body: control::PSEUDO_INSTRUCTIONS },
    Topic { id: "branches-and-loops", title: "Branches, Conditions and Loops", body: control::BRANCHES_AND_LOOPS },
    Topic { id: "arrays-and-strings", title: "Arrays and Strings", body: control::ARRAYS_AND_STRINGS },
    Topic { id: "functions-and-the-stack", title: "Functions and the Stack", body: control::FUNCTIONS_AND_THE_STACK },
    Topic { id: "syscalls-and-io", title: "System Calls and Console I/O", body: services::SYSCALLS_AND_IO },
    Topic { id: "floating-point", title: "Floating-Point Arithmetic", body: services::FLOATING_POINT },
    Topic { id: "macros-and-eqv", title: "Macros, .eqv and .include", body: services::MACROS_AND_EQV },
    Topic {
        id: "exceptions-and-interrupts",
        title: "Exceptions and Interrupts",
        body: system::EXCEPTIONS_AND_INTERRUPTS,
    },
    Topic {
        id: "memory-mapped-io",
        title: "Memory-Mapped I/O: Keyboard, Display and Bitmap",
        body: system::MEMORY_MAPPED_IO,
    },
    Topic { id: "pipelining", title: "The Five-Stage Pipeline", body: system::PIPELINING },
    Topic { id: "delay-slots", title: "Branch Delay Slots", body: system::DELAY_SLOTS },
    Topic { id: "debugging-tips", title: "Debugging Tips", body: system::DEBUGGING_TIPS },
];

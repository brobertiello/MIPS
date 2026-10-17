//! Assembler directive reference (DESIGN.md section 5.2).

use super::DirectiveDoc;

/// Description shared by the directives that are accepted but ignored.
macro_rules! ignored {
    ($name:literal, $what:literal, $operands:literal) => {
        DirectiveDoc {
            name: $name,
            syntax: concat!($name, " ..."),
            summary: concat!("Accepted and ignored (", $what, ")"),
            description: concat!(
                "Compilers such as GCC emit ",
                $name,
                " to describe ",
                $what,
                ". This assembler does not need that information: the directive and its operands are skipped with a warning, so compiler-generated listings can be assembled without editing."
            ),
            example: concat!(
                "        .text\nmain:   ",
                $name,
                " ",
                $operands,
                "    # skipped with a warning\n        li   $v0, 10\n        syscall"
            ),
        }
    };
}

pub(super) static DIRECTIVE_DOCS: &[DirectiveDoc] = &[
    // ---------------------------------------------------------------- segments
    DirectiveDoc {
        name: ".text",
        syntax: ".text [address]",
        summary: "Switch to the user text (code) segment",
        description: "Everything that follows is assembled as instructions into the text segment, which starts at 0x00400000. Without an address the assembler continues where the previous .text section left off, so you can alternate between .data and .text freely. Only instructions and .word (raw instruction words) are allowed in a text segment.",
        example: "        .text\nmain:   li   $v0, 10\n        syscall",
    },
    DirectiveDoc {
        name: ".data",
        syntax: ".data [address]",
        summary: "Switch to the data segment",
        description: "Everything that follows is placed in the data segment, which starts at 0x10010000. Use it for variables, arrays, strings and constants. Without an address the assembler continues where the previous .data section left off. Instructions are not allowed in a data segment.",
        example: "        .data\ncount:  .word 0\nmsg:    .asciiz \"Hello\\n\"",
    },
    DirectiveDoc {
        name: ".ktext",
        syntax: ".ktext [address]",
        summary: "Switch to the kernel text segment (exception handler code)",
        description: "Following instructions go into the kernel text segment, which starts at 0x80000000. Code placed at 0x80000180 (.ktext 0x80000180) is the exception handler: whenever an exception or interrupt occurs, the CPU jumps there. Without such a handler, exceptions stop the program with an error message.",
        example: "        .ktext 0x80000180\n        mfc0  $k0, $14         # EPC = address of the faulting instruction\n        addiu $k0, $k0, 4      # skip it\n        mtc0  $k0, $14\n        eret",
    },
    DirectiveDoc {
        name: ".kdata",
        syntax: ".kdata [address]",
        summary: "Switch to the kernel data segment",
        description: "Following data goes into the kernel data segment, which starts at 0x90000000. Exception handlers use it for their own variables, for example to save registers they need to borrow.",
        example: "        .kdata\nsaved_a0: .word 0\nkmsg:   .asciiz \"exception!\\n\"",
    },
    // ---------------------------------------------------------------- data
    DirectiveDoc {
        name: ".word",
        syntax: ".word value [, value ...]",
        summary: "Store 32-bit words",
        description: "Stores each value as a 32-bit little-endian word, after aligning to a multiple of 4. Values may be numbers, character literals, constant expressions or labels (which store the label's address, handy for pointer tables). value:n repeats a value n times. In a text segment .word emits raw instruction words.",
        example: "        .data\nprimes: .word 2, 3, 5, 7, 11\nzeros:  .word 0:10             # ten words of 0\ntable:  .word primes, zeros    # addresses of the two arrays",
    },
    DirectiveDoc {
        name: ".half",
        syntax: ".half value [, value ...]",
        summary: "Store 16-bit halfwords",
        description: "Stores each value as a 16-bit little-endian halfword, after aligning to a multiple of 2. Values must be in the range -32768..65535 (so both signed and unsigned 16-bit values fit).",
        example: "        .data\nshorts: .half 1, -1, 0x7fff",
    },
    DirectiveDoc {
        name: ".byte",
        syntax: ".byte value [, value ...]",
        summary: "Store 8-bit bytes",
        description: "Stores each value as one byte. Values must be in the range -128..255; character literals such as 'A' are allowed. No alignment is applied.",
        example: "        .data\nvowels: .byte 'a', 'e', 'i', 'o', 'u'\nsmall:  .byte -1, 255, 0x7f     # -1 and 255 are the same bit pattern",
    },
    DirectiveDoc {
        name: ".float",
        syntax: ".float value [, value ...]",
        summary: "Store single-precision floats",
        description: "Stores each value as a 32-bit IEEE-754 single-precision float, after aligning to a multiple of 4. Accepts decimals (1.5), exponents (-2.0e-3), integers (3), inf and nan. value:n repeats a value n times. Load them with l.s or lwc1.",
        example: "        .data\npi:     .float 3.14159\nscale:  .float 0.5, 2, 1.0e-3",
    },
    DirectiveDoc {
        name: ".double",
        syntax: ".double value [, value ...]",
        summary: "Store double-precision floats",
        description: "Stores each value as a 64-bit IEEE-754 double, after aligning to a multiple of 8 (required by ldc1/sdc1). The low word is stored first (little-endian). value:n repeats a value n times. Load them with l.d or ldc1 into an even register.",
        example: "        .data\ne:      .double 2.718281828459045\nsums:   .double 0.0:4          # four doubles of 0.0",
    },
    DirectiveDoc {
        name: ".ascii",
        syntax: ".ascii \"text\" [, \"text\" ...]",
        summary: "Store string bytes without a terminator",
        description: "Stores the characters of each string, one byte each, with no NUL terminator. Characters are Latin-1, as in MARS: ASCII plus accented letters such as é (233); a character outside Latin-1, such as an emoji, is an error. Escapes \\n, \\t, \\r, \\0, \\\\, \\\", \\' and \\xHH are understood. Use it to build a string from pieces; the last piece is usually written with .asciiz.",
        example: "        .data\ngreeting: .ascii \"Hello, \"\n          .asciiz \"world!\\n\"  # continues the same string",
    },
    DirectiveDoc {
        name: ".asciiz",
        syntax: ".asciiz \"text\" [, \"text\" ...]   # also spelled .asciz",
        summary: "Store NUL-terminated strings",
        description: "Stores the characters of each string followed by a zero byte (NUL), the format expected by print_string (syscall 4) and by C. Each string in the list gets its own terminator. The same escapes as .ascii are understood. .asciz, the spelling used by the GNU assembler, means the same.",
        example: "        .data\nprompt: .asciiz \"Enter a number: \"\nnewline: .asciiz \"\\n\"",
    },
    DirectiveDoc {
        name: ".space",
        syntax: ".space n",
        summary: "Reserve n zero bytes",
        description: "Reserves n bytes filled with zeros, without alignment. Use it for buffers and uninitialised arrays; put .align 2 before it if the space will hold words.",
        example: "        .data\nbuffer: .space 64               # room for a 63-character string + NUL\n        .align 2\nnums:   .space 40               # ten words",
    },
    DirectiveDoc {
        name: ".align",
        syntax: ".align n",
        summary: "Align the next data to a multiple of 2^n bytes",
        description: "Pads with zero bytes until the current address is a multiple of 2 to the power n (n = 0..3, so 1, 2, 4 or 8 bytes). .half, .word, .float and .double align themselves automatically; .align matters for .space buffers and for labels that must be aligned. .align 0 turns off automatic alignment until the next segment directive.",
        example: "        .data\nflag:   .byte 1\n        .align 2               # next address is a multiple of 4\nbuf:    .space 16              # can now be accessed with lw/sw",
    },
    // ---------------------------------------------------------------- symbols
    DirectiveDoc {
        name: ".globl",
        syntax: ".globl symbol [, symbol ...]",
        summary: "Mark symbols as global",
        description: "Declares labels as global (visible to other files). In a single-file program it has no effect on execution, but it is conventional to write .globl main; the Labels & Variables panel shows which symbols are global. A warning is given if a declared symbol is never defined.",
        example: "        .globl main\n        .text\nmain:   li   $v0, 10\n        syscall",
    },
    DirectiveDoc {
        name: ".global",
        syntax: ".global symbol [, symbol ...]",
        summary: "Mark symbols as global (same as .globl)",
        description: "An alternative spelling of .globl.",
        example: "        .global main\n        .text\nmain:   li   $v0, 10\n        syscall",
    },
    DirectiveDoc {
        name: ".extern",
        syntax: ".extern symbol size",
        summary: "Reserve a global variable in the .extern segment",
        description: "Defines symbol and reserves size bytes for it in the .extern segment (word aligned, starting at 0x10000000). These variables lie within 32 KiB of $gp (0x10008000), so they can be reached with a single instruction such as lw $t0, offset($gp).",
        example: "        .extern total 4         # total is at 0x10000000\n        .text\nmain:   lw   $t0, -32768($gp)  # one instruction: $gp - 32768 = 0x10000000\n        lw   $t1, total        # the same word, address built by the assembler",
    },
    DirectiveDoc {
        name: ".eqv",
        syntax: ".eqv NAME replacement text",
        summary: "Define a named constant (textual substitution)",
        description: "From this point on, every occurrence of NAME as a separate token is replaced by the replacement text before the line is assembled. Use it for constants such as syscall numbers or array sizes. Redefining a name is an error. .eqv works like a simple #define in C.",
        example: "        .eqv PRINT_INT 1\n        .eqv SIZE 10\n        .text\nmain:   li   $v0, PRINT_INT\n        li   $a0, SIZE\n        syscall",
    },
    DirectiveDoc {
        name: ".macro",
        syntax: ".macro name [(%param, ...)]",
        summary: "Begin a macro definition",
        description: "Starts a macro: the lines up to .end_macro are not assembled now but inserted wherever the macro is used, with each %param replaced by the corresponding argument. Parameters may be written with or without parentheses. Labels inside the body are renamed for every expansion, so a macro can contain loops. Macros must be defined before they are used, may call other macros and may be overloaded by parameter count.",
        example: "        .macro print_int(%x)\n        li   $v0, 1\n        move $a0, %x\n        syscall\n        .end_macro\n        .text\nmain:   li   $t0, 42\n        print_int($t0)         # expands to the three lines above",
    },
    DirectiveDoc {
        name: ".end_macro",
        syntax: ".end_macro",
        summary: "End a macro definition",
        description: "Ends the macro started by the most recent .macro.",
        example: "        .macro exit\n        li   $v0, 10\n        syscall\n        .end_macro\n        .text\nmain:\n        exit                   # expands to li + syscall",
    },
    DirectiveDoc {
        name: ".include",
        syntax: ".include \"file\"",
        summary: "Insert the contents of another source file",
        description: "Assembles the named file as if its text appeared here. The path is relative to the file that contains the .include (for an unsaved program, relative to the working directory). Typical use: a shared file of macros and .eqv constants.",
        example: "        .include \"macros.asm\"   # e.g. defines print_int and exit\n        .text\nmain:\n        exit",
    },
    DirectiveDoc {
        name: ".set",
        syntax: ".set option",
        summary: "Accepted and ignored (assembler options such as noreorder)",
        description: "Real MIPS assemblers use .set to change assembler options, for example .set noreorder or .set noat. This assembler never reorders instructions, so .set is accepted and ignored. Note that pseudo-instructions still use $at even after .set noat.",
        example: "        .set noreorder\n        .text\nmain:   li   $v0, 10\n        syscall",
    },
    // ---------------------------------------------------------------- ignored (compiler output)
    ignored!(".ent", "where a function begins", "main"),
    ignored!(".end", "where a function ends", "main"),
    ignored!(".frame", "the stack frame of a function", "$sp, 8, $ra"),
    ignored!(".mask", "which integer registers a function saves", "0x80000000, -4"),
    ignored!(".fmask", "which floating-point registers a function saves", "0x00000000, 0"),
    ignored!(".type", "whether a symbol is a function or an object", "main"),
    ignored!(".size", "the size of a symbol", "main, 8"),
    ignored!(".section", "named output sections", ".text"),
];

# Changelog

All notable changes to this project are documented in this file. The format
follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the
project uses [Semantic Versioning](https://semver.org/).

## [0.1.0] - 2026-11-27

First release.

### Added

- MIPS32 assembler and simulator with the FPU (coprocessor 1) and CP0
  exceptions and interrupts.
- MARS compatibility: syntax, directives, pseudo-instructions, memory map and
  syscalls follow MARS 4.5, so existing course material runs unchanged.
- Step back through execution history, breakpoints, step over and step out.
- Pipeline view showing a classic five-stage pipeline with hazards and
  forwarding.
- Memory-mapped bitmap display and keyboard/display MMIO devices.
- The MIPS/LAB Workbench desktop app (`mips-sim`): Write, Assemble and Run
  stages, Light, Dark and Phosphor themes, bundled IBM Plex fonts and a
  built-in instruction and syscall reference.
- `mips-cli` command-line runner for scripting and grading.
- Windows installer (per user, no admin rights) built with Inno Setup.

[0.1.0]: https://github.com/brobertiello/MIPS/releases/tag/v0.1.0

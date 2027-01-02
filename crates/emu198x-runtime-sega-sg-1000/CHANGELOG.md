# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.54.5](https://github.com/emu198x/sega-sg-1000/compare/emu198x-runtime-sega-sg-1000-v0.54.4...emu198x-runtime-sega-sg-1000-v0.54.5) - 2027-01-02

### Added

- *(runtime)* keep an SG-1000 cartridge's type and RAM in saves

## [0.54.4](https://github.com/emu198x/sega-sg-1000/compare/emu198x-runtime-sega-sg-1000-v0.54.3...emu198x-runtime-sega-sg-1000-v0.54.4) - 2026-12-31

### Fixed

- play noise at the right speed on the SG-1000

## [0.54.3](https://github.com/emu198x/sega-sg-1000/compare/emu198x-runtime-sega-sg-1000-v0.54.2...emu198x-runtime-sega-sg-1000-v0.54.3) - 2026-12-30

### Performance

- run the SG-1000 with 59% less processor time

## [0.54.2](https://github.com/emu198x/sega-sg-1000/compare/emu198x-runtime-sega-sg-1000-v0.54.1...emu198x-runtime-sega-sg-1000-v0.54.2) - 2026-12-30

### Dependencies

- updated the following local packages: emu198x-common-sega-sg-1000, emu198x-machine-sega-sg-1000-ii-ntsc, emu198x-machine-sega-sg-1000-ntsc, emu198x-machine-sega-sg-1000-pal

## [0.54.1](https://github.com/emu198x/sega-sg-1000/compare/emu198x-runtime-sega-sg-1000-v0.54.0...emu198x-runtime-sega-sg-1000-v0.54.1) - 2026-12-22

### Fixed

- show the project's homepage on crates.io

## [0.54.0](https://github.com/emu198x/sega-sg-1000/compare/emu198x-runtime-sega-sg-1000-v0.53.3...emu198x-runtime-sega-sg-1000-v0.54.0) - 2026-12-22

### Added

- [**breaking**] move the runtime to shell 0.45

### Changed

- First release under the `emu198x-runtime-sega-sg-1000` name. Until now the crate was
  `runtime-sega-sg-1000`, versioned with the Emu198x suite and unpublished.

### Changed

- Advance live-machine snapshots to version 3 and rehydrate the Z80 walker sequence before resumed execution; version 2 cannot preserve accepted interrupt response identity

## [0.2.0](https://github.com/emu198x/emu198x/releases/tag/runtime-sega-sg-1000-v0.2.0) - 2026-06-04

### Added

- debug-target macros + SG-1000 on the shared debug tools
- *(sg-1000)* operational parity — runtime crate, MCP server, shell-backed script

### Other

- *(release)* independent per-machine versioning, baseline 0.2.0
- rustfmt the workspace clean

# sega-sg-1000

The Sega SG-1000 family: shared SG-1000 wiring, the NTSC, PAL and SG-1000 II boards, and the headless runtime.

| Crate | Registry |
|---|---|
| [`emu198x-common-sega-sg-1000`](crates/emu198x-common-sega-sg-1000) | [crates.io](https://crates.io/crates/emu198x-common-sega-sg-1000) |
| [`emu198x-machine-sega-sg-1000-ntsc`](crates/emu198x-machine-sega-sg-1000-ntsc) | [crates.io](https://crates.io/crates/emu198x-machine-sega-sg-1000-ntsc) |
| [`emu198x-machine-sega-sg-1000-pal`](crates/emu198x-machine-sega-sg-1000-pal) | [crates.io](https://crates.io/crates/emu198x-machine-sega-sg-1000-pal) |
| [`emu198x-machine-sega-sg-1000-ii-ntsc`](crates/emu198x-machine-sega-sg-1000-ii-ntsc) | [crates.io](https://crates.io/crates/emu198x-machine-sega-sg-1000-ii-ntsc) |
| [`emu198x-runtime-sega-sg-1000`](crates/emu198x-runtime-sega-sg-1000) | [crates.io](https://crates.io/crates/emu198x-runtime-sega-sg-1000) |

Part of [Emu198x](https://github.com/emu198x/emu198x), a family of
cycle-accurate retro-computing emulators. Used by the Emu198x SG-1000 binary and the browser fleet.

Each crate is versioned on its own and bumps only when it changes. Releases go
through release-plz: merging its release pull request tags the crate and
publishes it.

Licensed GPL-2.0-or-later.

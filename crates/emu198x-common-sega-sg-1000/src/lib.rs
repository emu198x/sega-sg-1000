//! Sega SG-1000 machine wiring.
//!
//! Runtime profiles model the console; the SC-3000 PPI, keyboard and
//! expanded RAM are not implemented by sharing these chips.
//!
//! Fresh-write against the workspace pin-driven bus pattern (RULES.md
//! rule 6). The donor at `Emu198x-Oldest/crates/machine-sega-sg-1000`
//! used the deprecated `emu_core::Bus` callback and could not port
//! directly; this file uses it as a system spec — memory map, I/O
//! port routing, controller layout, **3:2 VDP-phase clock model** —
//! but the wiring is written against [`emu198x_zilog_z80::Z80`]'s public pin
//! fields and `bus_request()` collapse.
//!
//! # Hardware
//!
//! - **CPU:** Z80A @ 3.579545 MHz (NTSC) / 3.546893 MHz (PAL)
//! - **VDP:** TMS9918A (16 KB VRAM)
//! - **PSG:** SN76489A
//! - **RAM:** 1 KB at `$C000-$C3FF`, mirrored through `$FFFF` (SG-1000
//!   has 1 KB; SC-3000 expanded to 2 KB but the SG-1000 cartridge
//!   target is 1 KB)
//! - **Cartridge:** up to 48 KB at `$0000-$BFFF` — **no BIOS**, the
//!   cart is the reset vector
//!
//! # Memory map
//!
//! | Range         | Contents                              |
//! |---------------|---------------------------------------|
//! | `$0000-$BFFF` | Cartridge ROM (up to 48 KB)           |
//! | `$C000-$FFFF` | 1 KB RAM, mirrored every 1 KB         |
//!
//! A few cartridges add RAM of their own: see [`CartridgeType`].
//!
//! # I/O map
//!
//! | Port range    | R/W   | Function                              |
//! |---------------|-------|---------------------------------------|
//! | `$40-$7F`     | write | SN76489 PSG                           |
//! | `$80-$BF` even| r/w   | VDP data port                         |
//! | `$80-$BF` odd | r/w   | VDP control / status port             |
//! | `$C0-$FF` even| read  | P1 controls + P2 up/down (active-low)     |
//! | `$C0-$FF` odd | read  | P2 left/right/buttons (active-low)     |
//!
//! # Pause / NMI
//!
//! Sega's SG-1000 product page lists the console's hold button. The
//! existing pause input drives the Z80 NMI line, as MAME's `sg1000`
//! `trigger_nmi` does. [`Sg1000::set_pause_pressed`] holds the line until
//! released. This does not implement the SC-3000 keyboard or PPI.
//!
//! # Clock model
//!
//! The shared cadence driver advances two Z80 half-cycles per T-state.
//! VDP dots accumulate at 3:4 per half-cycle, giving three dots for every
//! two T-states on NTSC. PAL accumulates its independent VDP oscillator
//! against the CPU half-cycles. The PSG advances once per T-state.

use emu198x_ti_sn76489::{NoiseLfsr, Sn76489};
use emu198x_ti_tms9918::{Tms9918, VdpRegion};
use emu198x_z80_cadence::Z80Machine;
use emu198x_zilog_z80::{BusOp, Z80};
use serde::{Deserialize, Serialize};
use serde_big_array::BigArray;

mod cartridge;
pub use cartridge::CartridgeType;

/// VDP dot ticks per CPU T-state, numerator.
const VDP_DOT_PHASE_NUMERATOR: u32 = 3;
/// VDP dot ticks per CPU T-state, denominator.
// Accumulated per CPU **half-cycle**, so the denominator is 4 rather
// than 2: three dots per four half-cycles is the same 3:2 against
// T-states, interleaved twice as finely.
const VDP_DOT_PHASE_DENOMINATOR: u32 = 4;

/// CPU T-states per scanline (342 VDP dots × 2 / 3).
const CPU_TSTATES_PER_SCANLINE: u64 = 228;
const NTSC_SCANLINES_PER_FRAME: u64 = 262;
const PAL_SCANLINES_PER_FRAME: u64 = 313;
const NTSC_TSTATES_PER_FRAME: u64 = CPU_TSTATES_PER_SCANLINE * NTSC_SCANLINES_PER_FRAME;
const PAL_TSTATES_PER_FRAME: u64 =
    (342 * PAL_SCANLINES_PER_FRAME * 2 * 3_580_000_u64).div_ceil(10_738_635);

const NTSC_PSG_CLOCK_HZ: u32 = 3_579_545;
const PAL_PSG_CLOCK_HZ: u32 = 3_580_000;
/// TMS9929 oscillator, independent of the PAL console CPU/PSG clock.
pub const PAL_VDP_CRYSTAL_HZ: u32 = 10_738_635;

/// SG-1000 region.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sg1000Region {
    Ntsc,
    Pal,
}

impl Sg1000Region {
    /// Nominal CPU/PSG frequency for this implemented configuration.
    pub const fn cpu_hz(self) -> u32 {
        match self {
            Self::Ntsc => NTSC_PSG_CLOCK_HZ,
            Self::Pal => PAL_PSG_CLOCK_HZ,
        }
    }
    /// Rounded-up host pacing hint. Native requests stop at the VDP wrap.
    pub const fn frame_ticks(self) -> u64 {
        match self {
            Self::Ntsc => NTSC_TSTATES_PER_FRAME,
            Self::Pal => PAL_TSTATES_PER_FRAME,
        }
    }
    fn dot_ratio(self) -> (u32, u32) {
        match self {
            Self::Ntsc => (VDP_DOT_PHASE_NUMERATOR, VDP_DOT_PHASE_DENOMINATOR),
            Self::Pal => (PAL_VDP_CRYSTAL_HZ, 4 * PAL_PSG_CLOCK_HZ),
        }
    }
}

/// SG-1000 controller — direction pad + two buttons.
#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize)]
pub struct ControllerState {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    pub button1: bool,
    pub button2: bool,
}

impl ControllerState {
    /// Active-low byte (1 = not pressed).
    fn read_port(&self) -> u8 {
        let mut val = 0xFF;
        if self.up {
            val &= !0x01;
        }
        if self.down {
            val &= !0x02;
        }
        if self.left {
            val &= !0x04;
        }
        if self.right {
            val &= !0x08;
        }
        if self.button1 {
            val &= !0x10;
        }
        if self.button2 {
            val &= !0x20;
        }
        val
    }
}

/// One captured I/O port access, for the debug trace.
#[derive(Debug, Clone, Copy)]
pub struct IoEvent {
    /// CPU program counter at the time of the access.
    pub pc: u16,
    /// I/O port (low 8 bits of the address bus).
    pub port: u8,
    /// Byte written, or byte returned on a read.
    pub value: u8,
    /// `true` for `OUT`, `false` for `IN`.
    pub write: bool,
}

/// SG-1000 console machine.
///
/// Fully serialisable for save-states: the Z80, the TMS9918 VDP, the SN76489
/// PSG, cart ROM, and RAM all carry live state. `io_trace` is a host-side debug
/// buffer, not machine state, so it is skipped and defaults on restore.
#[derive(Serialize, Deserialize)]
pub struct Sg1000 {
    cpu: Z80,
    vdp: Tms9918,
    psg: Sn76489,
    cart_rom: Vec<u8>,
    #[serde(with = "BigArray")]
    ram: [u8; 1024],
    controller1: ControllerState,
    controller2: ControllerState,
    pause_pressed: bool,
    region: Sg1000Region,
    /// CPU T-state counter.
    cpu_tstates: u64,
    /// The cadence driver's half-cycle phase; a restore lands on a T-state
    /// boundary, so it is not part of the snapshot.
    #[serde(skip)]
    cadence_hc: u64,
    /// T-states per frame for the active region.
    tstates_per_frame: u64,
    /// VDP dot phase accumulator (numerator units).
    vdp_phase: u32,
    /// Frame counter.
    frame_count: u64,
    /// Transient observation for a bounded native-frame request.
    #[serde(skip)]
    native_frame_ready: bool,
    /// When `Some`, every I/O port access is appended here (debug trace).
    #[serde(skip)]
    io_trace: Option<Vec<IoEvent>>,
    // Last, so a save from before cartridge types is this one without its end.
    cartridge_type: CartridgeType,
    /// RAM on the cartridge or its adapter, [`CartridgeType::ram_size`] bytes.
    cartridge_ram: Vec<u8>,
}

impl Sg1000 {
    /// Validate restored board configuration and allocations before installation.
    pub fn validate_board(&self, expected: Sg1000Region) -> Result<(), String> {
        let vdp_region = match expected {
            Sg1000Region::Ntsc => VdpRegion::Ntsc,
            Sg1000Region::Pal => VdpRegion::Pal,
        };
        if self.region != expected
            || self.tstates_per_frame != expected.frame_ticks()
            || self.vdp_phase >= expected.dot_ratio().1
            || self.vdp.framebuffer_width() != vdp_region.framebuffer_width()
            || self.vdp.framebuffer().len()
                != (vdp_region.framebuffer_width() * vdp_region.framebuffer_height()) as usize
            || self.vdp.scanline() >= vdp_region.lines_per_frame()
        {
            return Err("saved SG-1000 board, phase or video geometry does not match the selected configuration".into());
        }
        if self.cartridge_ram.len() != self.cartridge_type.ram_size() {
            return Err("saved SG-1000 cartridge RAM does not match the cartridge's type".into());
        }
        Ok(())
    }

    /// Original cartridge image retained by the live machine.
    #[must_use]
    pub fn cartridge_rom(&self) -> &[u8] {
        &self.cart_rom
    }

    /// What the cartridge has besides its ROM.
    #[must_use]
    pub fn cartridge_type(&self) -> CartridgeType {
        self.cartridge_type
    }

    /// Create a new SG-1000 with the given cartridge ROM, whose type is
    /// [`CartridgeType::identify`]'s.
    #[must_use]
    pub fn new(cart_rom: Vec<u8>, region: Sg1000Region) -> Self {
        let cartridge_type = CartridgeType::identify(&cart_rom);
        Self::with_cartridge(cart_rom, cartridge_type, region)
    }

    /// Create a new SG-1000 with a cartridge of the given type.
    #[must_use]
    pub fn with_cartridge(
        cart_rom: Vec<u8>,
        cartridge_type: CartridgeType,
        region: Sg1000Region,
    ) -> Self {
        let vdp_region = match region {
            Sg1000Region::Ntsc => VdpRegion::Ntsc,
            Sg1000Region::Pal => VdpRegion::Pal,
        };
        let psg_clock_hz = match region {
            Sg1000Region::Ntsc => NTSC_PSG_CLOCK_HZ,
            Sg1000Region::Pal => PAL_PSG_CLOCK_HZ,
        };
        let tstates_per_frame = match region {
            Sg1000Region::Ntsc => NTSC_TSTATES_PER_FRAME,
            Sg1000Region::Pal => PAL_TSTATES_PER_FRAME,
        };
        Self {
            cpu: Z80::new(),
            vdp: Tms9918::new(vdp_region),
            psg: Sn76489::new(psg_clock_hz, NoiseLfsr::Tms15),
            cart_rom,
            ram: [0; 1024],
            controller1: ControllerState::default(),
            controller2: ControllerState::default(),
            pause_pressed: false,
            region,
            cpu_tstates: 0,
            cadence_hc: 0,
            tstates_per_frame,
            vdp_phase: 0,
            frame_count: 0,
            native_frame_ready: false,
            io_trace: None,
            cartridge_type,
            cartridge_ram: vec![0; cartridge_type.ram_size()],
        }
    }

    /// Run one frame and return T-states consumed.
    /// Stop on the video chip's next raster wrap, not a rounded CPU budget.
    /// The two-field safety budget reports false rather than inventing a frame.
    pub fn run_native_frame(&mut self) -> (u64, bool) {
        let start = self.cpu_tstates;
        self.native_frame_ready = false;
        let limit = start + 2 * self.tstates_per_frame;
        while !self.native_frame_ready && self.cpu_tstates < limit {
            self.run_ahead(limit - self.cpu_tstates);
        }
        if self.native_frame_ready {
            self.frame_count += 1;
        }
        (self.cpu_tstates - start, self.native_frame_ready)
    }

    pub fn run_frame(&mut self) -> u64 {
        let target = self.cpu_tstates + self.tstates_per_frame;
        while self.cpu_tstates < target {
            self.run_ahead(target - self.cpu_tstates);
        }
        self.frame_count += 1;
        self.tstates_per_frame
    }

    /// Advance one Z80 T-state and the chips it drives. The cadence — two
    /// CPU half-cycles, the interrupt pins fed before each — is
    /// `emu198x-z80-cadence`'s; the VDP ticks on every half-cycle after the
    /// CPU and the PSG once per T-state, as the hand-rolled loop always
    /// had them.
    fn tick_tstate(&mut self) {
        self.advance_tstates(1);
    }

    /// Advance up to `limit` T-states, and at least one: the Z80 alone until
    /// the VDP could interrupt it or finish a frame, or until it uses a port.
    /// The chips then catch up with it. The result is the same as that many
    /// [`Self::tick_tstate`]s.
    fn run_ahead(&mut self, limit: u64) {
        let quiet = self.quiet_tstates().min(limit);
        if quiet == 0 || self.cadence_hc % 2 != 0 {
            self.tick_tstate();
            return;
        }
        // The interrupt cannot change before the chips catch up.
        self.feed_interrupt_pins();
        let end = 2 * quiet;
        let mut ran = 0;
        while ran < end {
            let left = u32::try_from(end - ran).unwrap_or(u32::MAX);
            let (half_cycles, request) = self.cpu.run_to_bus(left);
            ran += u64::from(half_cycles);
            if matches!(request, Some(BusOp::IoRead | BusOp::IoWrite)) {
                let half_cycle = ran - 1;
                self.catch_up(half_cycle);
                self.handle_bus(request);
                // The rest of this T-state, as the cadence has it.
                self.tick_chips_halfcycle();
                self.cadence_hc += 1;
                if half_cycle % 2 == 0 {
                    self.advance_halfcycles(1);
                } else {
                    self.tick_chips();
                }
                return;
            }
            self.handle_bus(request);
        }
        self.catch_up(2 * quiet);
    }

    /// How many T-states can pass before the one in which the VDP could
    /// interrupt or finish a frame.
    fn quiet_tstates(&self) -> u64 {
        let (numerator, denominator) = self.region.dot_ratio();
        // The half-cycle that gives the VDP its last quiet dot, and one more.
        let dots = u64::from(self.vdp.quiet_dots()) + 1;
        let phase = dots * u64::from(denominator) - u64::from(self.vdp_phase);
        (phase.div_ceil(u64::from(numerator)) - 1) / 2
    }

    /// Bring the chips up to the Z80, `half_cycles` ahead of them.
    fn catch_up(&mut self, half_cycles: u64) {
        let (numerator, denominator) = self.region.dot_ratio();
        let phase = u64::from(self.vdp_phase) + half_cycles * u64::from(numerator);
        self.vdp_phase = (phase % u64::from(denominator)) as u32;
        self.native_frame_ready |= self.vdp.run((phase / u64::from(denominator)) as u32);
        let tstates = (half_cycles / 2) as u32;
        self.psg.run(tstates);
        self.cpu_tstates += u64::from(tstates);
        self.cadence_hc += half_cycles;
    }

    fn handle_bus(&mut self, request: Option<BusOp>) {
        match request {
            Some(BusOp::MemRead) => {
                self.cpu.data_in = self.mem_read(self.cpu.addr);
            }
            Some(BusOp::MemWrite) => {
                self.mem_write(self.cpu.addr, self.cpu.data);
            }
            Some(BusOp::IoRead) => {
                self.cpu.data_in = self.io_read(self.cpu.addr);
            }
            Some(BusOp::IoWrite) => {
                self.io_write(self.cpu.addr, self.cpu.data);
            }
            Some(BusOp::IntAck) => {
                // The TMS9918A drives IRQ directly, with no acknowledge
                // device; Ares and MAME both leave the external bus at $FF.
                // IM 1 then selects RST 38h independently of that byte. See
                // decisions/sg-1000-interrupt-acknowledge.md.
                self.cpu.data_in = 0xFF;
            }
            None => {}
        }
    }

    fn mem_read(&self, addr: u16) -> u8 {
        if let Some(offset) = self.cartridge_type.ram_offset(addr) {
            return self.cartridge_ram[offset];
        }
        match addr {
            0x0000..=0xBFFF => {
                let idx = addr as usize;
                if idx < self.cart_rom.len() {
                    self.cart_rom[idx]
                } else {
                    0xFF
                }
            }
            0xC000..=0xFFFF => self.ram[(addr & 0x03FF) as usize],
        }
    }

    fn mem_write(&mut self, addr: u16, data: u8) {
        if let Some(offset) = self.cartridge_type.ram_offset(addr) {
            self.cartridge_ram[offset] = data;
        } else if (0xC000..=0xFFFF).contains(&addr) {
            self.ram[(addr & 0x03FF) as usize] = data;
        }
    }

    fn io_read(&mut self, port: u16) -> u8 {
        let pc = self.cpu.regs.pc;
        let p = port as u8;
        let value = match p {
            0x80..=0xBF if p & 1 == 0 => self.vdp.read_data(),
            0x80..=0xBF => self.vdp.read_status(),
            // The home console multiplexes P2 across both bytes: up/down
            // share the even byte with P1, and its other four inputs occupy
            // the odd byte's low nibble. The SC-3000/arcade PPI is different.
            // See the SG-1000 primary-library controller wiring note;
            // Ares CPU::in and MAME peripheral_r use this same packing.
            0xC0..=0xFF if p & 1 == 0 => {
                (self.controller1.read_port() & 0x3F) | (self.controller2.read_port() << 6)
            }
            0xC0..=0xFF => 0xF0 | ((self.controller2.read_port() >> 2) & 0x0F),
            _ => 0xFF,
        };
        if let Some(trace) = &mut self.io_trace {
            trace.push(IoEvent {
                pc,
                port: p,
                value,
                write: false,
            });
        }
        value
    }

    fn io_write(&mut self, port: u16, data: u8) {
        let p = port as u8;
        if let Some(trace) = &mut self.io_trace {
            trace.push(IoEvent {
                pc: self.cpu.regs.pc,
                port: p,
                value: data,
                write: true,
            });
        }
        match p {
            0x40..=0x7F => self.psg.write(data),
            0x80..=0xBF if p & 1 == 0 => self.vdp.write_data(data),
            0x80..=0xBF => self.vdp.write_control(data),
            _ => {}
        }
    }

    /// Framebuffer (ARGB32) — TMS9918A active display plus canonical
    /// TV-visible border.
    #[must_use]
    pub fn framebuffer(&self) -> &[u32] {
        self.vdp.framebuffer()
    }

    #[must_use]
    pub fn framebuffer_width(&self) -> u32 {
        self.vdp.framebuffer_width()
    }

    #[must_use]
    pub fn framebuffer_height(&self) -> u32 {
        self.vdp.framebuffer_height()
    }

    /// Take the accumulated mono PSG audio buffer (f32, 48 kHz).
    pub fn take_audio_buffer(&mut self) -> Vec<f32> {
        self.psg.take_buffer()
    }

    /// Mutable access to controller 1.
    pub fn controller1_mut(&mut self) -> &mut ControllerState {
        &mut self.controller1
    }

    /// Mutable access to controller 2.
    pub fn controller2_mut(&mut self) -> &mut ControllerState {
        &mut self.controller2
    }

    /// Console hold/pause NMI line (level-driven, host-controlled).
    pub fn set_pause_pressed(&mut self, pressed: bool) {
        self.pause_pressed = pressed;
    }

    /// CPU reference.
    #[must_use]
    pub fn cpu(&self) -> &Z80 {
        &self.cpu
    }

    /// CPU mutable reference.
    pub fn cpu_mut(&mut self) -> &mut Z80 {
        &mut self.cpu
    }

    /// VDP reference.
    #[must_use]
    pub fn vdp(&self) -> &Tms9918 {
        &self.vdp
    }

    /// Region.
    #[must_use]
    pub fn region(&self) -> Sg1000Region {
        self.region
    }

    /// Total T-states executed since power-on.
    #[must_use]
    pub fn cpu_tstates(&self) -> u64 {
        self.cpu_tstates
    }

    /// Observe one byte on the Z80 bus without side effects.
    /// Resolves cartridge / RAM via the standard SG-1000 memory map.
    #[must_use]
    pub fn peek(&self, addr: u16) -> u8 {
        self.mem_read(addr)
    }

    /// Write one byte through the bus (RAM accepts it; ROM ignores it).
    pub fn poke(&mut self, addr: u16, value: u8) {
        self.mem_write(addr, value);
    }

    /// Start (or restart) the I/O port-access trace.
    pub fn start_io_trace(&mut self) {
        self.io_trace = Some(Vec::new());
    }

    /// Stop tracing and return the captured I/O events.
    pub fn take_io_trace(&mut self) -> Vec<IoEvent> {
        self.io_trace.take().unwrap_or_default()
    }

    /// Frame count since power-on.
    #[must_use]
    pub fn frame_count(&self) -> u64 {
        self.frame_count
    }
}

impl Z80Machine for Sg1000 {
    fn hc(&self) -> u64 {
        self.cadence_hc
    }

    fn hc_mut(&mut self) -> &mut u64 {
        &mut self.cadence_hc
    }

    fn feed_interrupt_pins(&mut self) {
        // 1. Pins before the tick, not after. The Z80 samples `/INT`
        //    at an instruction boundary during its own tick, so
        //    feeding the line afterwards hands it the VDP's state
        //    from the previous half-cycle. See
        //    `decisions/zilog-z80-samples-int-at-the-instruction-boundary.md`.
        self.cpu.irq = self.vdp.interrupt;
        // 2. Pause line → Z80 NMI (level-driven; the host releases).
        self.cpu.nmi = self.pause_pressed;
    }

    fn tick_cpu_and_bus(&mut self) {
        // 3. CPU half-cycle tick + pin-driven bus inspection.
        self.cpu.tick();
        let request = self.cpu.bus_request();
        self.handle_bus(request);
    }

    fn tick_chips_halfcycle(&mut self) {
        // 4. NTSC uses CPUCLK; PAL has an independent VDP oscillator.
        let (numerator, denominator) = self.region.dot_ratio();
        self.vdp_phase += numerator;
        while self.vdp_phase >= denominator {
            self.native_frame_ready |= self.vdp.tick();
            self.vdp_phase -= denominator;
        }
    }

    fn tick_chips(&mut self) {
        // 5. PSG runs at the Z80 clock on SG-1000.
        self.psg.tick();

        self.cpu_tstates += 1;
    }
}

impl emu198x_zilog_z80::Z80Stepper for Sg1000 {
    fn z80_instructions_retired(&self) -> u64 {
        self.cpu.instructions_retired()
    }

    fn step_tick(&mut self) {
        self.tick_tstate();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_frame_stops_at_the_chip_wrap_after_partial_stepping() {
        for region in [Sg1000Region::Ntsc, Sg1000Region::Pal] {
            let mut machine = Sg1000::new(trap_cart(), region);
            let line = |m: &Sg1000| m.vdp.scanline();
            for _ in 0..37 {
                machine.tick_tstate();
            }
            for _ in 0..4 {
                let bytes = postcard::to_allocvec(&machine).expect("encode partial state");
                let mut direct: Sg1000 = postcard::from_bytes(&bytes).expect("restore control");
                let start = direct.cpu_tstates;
                loop {
                    let before = line(&direct);
                    direct.tick_tstate();
                    assert!(direct.cpu_tstates - start < 200_000, "control must wrap");
                    if line(&direct) < before {
                        break;
                    }
                }
                let (ticks, completed) = machine.run_native_frame();
                assert!(completed);
                assert_eq!(
                    ticks,
                    direct.cpu_tstates - start,
                    "elapsed time must match the chip event"
                );
                assert_eq!(
                    line(&machine),
                    0,
                    "raster must wrap, not merely consume a nominal budget"
                );
                assert_eq!(machine.cpu_tstates, direct.cpu_tstates);
                // A debugger can leave us partway through the next field.
                for _ in 0..53 {
                    machine.tick_tstate();
                }
            }
        }
    }

    #[test]
    fn independent_pal_oscillator_reaches_the_expected_raster_phase() {
        let mut machine = Sg1000::new(trap_cart(), Sg1000Region::Pal);
        for ticks in [1_u64, 2, 37, 71_364, 3_580_000] {
            while machine.cpu_tstates() < ticks {
                machine.tick_tstate();
            }
            let expected_dots = ticks * 10_738_635 / (2 * 3_580_000);
            let mut vdp = Vec::new();
            machine.vdp.save_state(&mut vdp);
            let dot = u16::from_le_bytes([vdp[16], vdp[17]]);
            let actual = u64::from(machine.vdp.scanline()) * 342 + u64::from(dot);
            assert_eq!(actual, expected_dots % (342 * 313), "at {ticks} CPU clocks");
        }
    }

    /// Save-state must capture LIVE machine state (Z80 + TMS9918 VDP + SN76489
    /// PSG + RAM), not cold-boot from the cart. Serialise, advance (so the state
    /// differs), then deserialise the first snapshot and confirm re-serialising
    /// it is byte-identical — every stateful field across all three chips
    /// round-trips, including the VDP's 16 KB VRAM.
    #[test]
    fn snapshot_round_trips_live_state() {
        let mut sys = Sg1000::new(trap_cart(), Sg1000Region::Ntsc);
        sys.run_frame();
        sys.poke(0xC100, 0xA5); // a work-RAM byte to carry across the snapshot
        sys.run_frame();
        let s1 = postcard::to_allocvec(&sys).expect("encode snapshot");

        sys.run_frame(); // advance past the snapshot point
        let s2 = postcard::to_allocvec(&sys).expect("encode again");
        assert_ne!(s1, s2, "running a frame should change the serialised state");

        let restored: Sg1000 = postcard::from_bytes(&s1).expect("decode snapshot");
        let s3 = postcard::to_allocvec(&restored).expect("re-encode restored");
        assert_eq!(
            s1, s3,
            "restore should reproduce the snapshot state exactly"
        );
    }

    fn trap_cart() -> Vec<u8> {
        // 48 KB cart full of NOPs with a JR -2 trap at $0008 — gives
        // the Z80 something legal to run for boot-smoke tests that
        // don't load real software.
        let mut cart = vec![0u8; 0xC000];
        cart[0x0008] = 0x18;
        cart[0x0009] = 0xFE;
        cart
    }

    #[test]
    fn ntsc_frame_returns_expected_tstates() {
        let mut sys = Sg1000::new(trap_cart(), Sg1000Region::Ntsc);
        let t = sys.run_frame();
        assert_eq!(t, NTSC_TSTATES_PER_FRAME);
        assert_eq!(sys.frame_count(), 1);
    }

    #[test]
    fn pal_frame_returns_expected_tstates() {
        let mut sys = Sg1000::new(trap_cart(), Sg1000Region::Pal);
        let t = sys.run_frame();
        assert_eq!(t, PAL_TSTATES_PER_FRAME);
    }

    #[test]
    fn vdp_dot_ratio_is_three_per_two_tstates() {
        // After exactly 2 T-states we expect 3 VDP dots ticked.
        // Use the phase counter directly: each T-state adds 3 to phase,
        // each dot consumes 2. Run 2 T-states → 6 added, 3 dots taken.
        let mut sys = Sg1000::new(trap_cart(), Sg1000Region::Ntsc);
        let start = sys.vdp.scanline();
        // Manually tick 4 T-states; expect 6 VDP dots which is well
        // within the same scanline at start (342 dots per line). The
        // VDP scanline shouldn't change yet, but the phase counter
        // should hold the running fractional remainder.
        for _ in 0..4 {
            sys.tick_tstate();
        }
        assert_eq!(sys.vdp.scanline(), start);
        // 4 × 3 = 12 phase units, 12 / 2 = 6 dots, 12 % 2 = 0 leftover.
        assert_eq!(sys.vdp_phase, 0);
    }

    #[test]
    fn pause_line_drives_z80_nmi() {
        let mut sys = Sg1000::new(trap_cart(), Sg1000Region::Ntsc);
        sys.set_pause_pressed(true);
        sys.tick_tstate();
        assert!(sys.cpu.nmi);
        sys.set_pause_pressed(false);
        sys.tick_tstate();
        assert!(!sys.cpu.nmi);
    }

    #[test]
    fn controller_routing_by_port_parity() {
        let mut sys = Sg1000::new(trap_cart(), Sg1000Region::Ntsc);
        sys.controller1.button1 = true;
        sys.controller2.button2 = true;
        sys.controller2.up = true;
        // Even port → P1 controls and P2 up/down.
        let c1 = sys.io_read(0xC0);
        // Odd port → P2 left/right/buttons in the low nibble.
        let c2 = sys.io_read(0xC1);
        // Button 1 = bit 4, active-low.
        assert_eq!(c1 & 0x10, 0);
        // P2 up = even bit 6; P2 button 2 = odd bit 3, active-low.
        assert_eq!(c1 & 0x40, 0);
        assert_eq!(c2 & 0x08, 0);
        assert_eq!(c2 & 0xF0, 0xF0);
        // Cross-check: c1's button2 bit (controller 1) is unset (1).
        assert_eq!(c1 & 0x20, 0x20);
    }

    #[test]
    fn psg_write_port_range() {
        let mut sys = Sg1000::new(trap_cart(), Sg1000Region::Ntsc);
        // Write to $40 — should land on the PSG. Cheapest test: it
        // doesn't panic. PSG state inspection is the PSG crate's job.
        sys.io_write(0x40, 0x80);
        sys.io_write(0x7F, 0xFF);
    }

    #[test]
    fn many_frames_complete_without_panic() {
        let mut sys = Sg1000::new(trap_cart(), Sg1000Region::Ntsc);
        for _ in 0..60 {
            sys.run_frame();
        }
        assert_eq!(sys.frame_count(), 60);
    }

    /// Run two machines through the same random program: one with
    /// [`Sg1000::run_ahead`], one stepping every chip.
    #[test]
    fn running_ahead_matches_stepping_every_chip() {
        let (mut frames, mut interrupts, mut heard) = (0, 0, 0);
        for seed in 1..=12_u64 {
            let mut state = 0x5EED_3713 * seed;
            let mut rng = move |n: u64| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 20) % n
            };
            let region = [Sg1000Region::Ntsc, Sg1000Region::Pal][seed as usize % 2];
            let (f, i, h) = race(seed, &mut rng, region);
            frames += f;
            interrupts += i;
            heard += h;
        }
        assert!(
            frames > 60 && interrupts > 120 && heard > 10_000,
            "too little: {frames} frames, {interrupts} interrupts, {heard} samples"
        );
    }

    /// How much happened: frames, interrupts and samples that were not silent.
    fn race(
        seed: u64,
        rng: &mut impl FnMut(u64) -> u64,
        region: Sg1000Region,
    ) -> (u32, u32, usize) {
        let (mut frames, mut heard) = (0, 0);
        let rom = random_rom(rng);
        let make = || Sg1000::new(rom.clone(), region);
        let (mut ahead, mut stepped) = (make(), make());
        for turn in 0..900 {
            let limit = [1 + rng(8), 1 + rng(300), 1 + rng(9_000)][rng(3) as usize];
            let target = ahead.cpu_tstates + limit;
            if rng(8) == 0 {
                ahead.pause_pressed = !ahead.pause_pressed;
                stepped.pause_pressed = ahead.pause_pressed;
            }
            ahead.native_frame_ready = false;
            stepped.native_frame_ready = false;
            while ahead.cpu_tstates < target && !ahead.native_frame_ready {
                ahead.run_ahead(target - ahead.cpu_tstates);
            }
            while stepped.cpu_tstates < target && !stepped.native_frame_ready {
                stepped.tick_tstate();
            }
            let place = |m: &Sg1000| (m.cpu_tstates, m.native_frame_ready, m.cadence_hc);
            assert_eq!(
                place(&ahead),
                place(&stepped),
                "seed {seed}, turn {turn}: where it stopped"
            );
            assert!(
                postcard::to_allocvec(&ahead).expect("saves")
                    == postcard::to_allocvec(&stepped).expect("saves"),
                "seed {seed}, turn {turn}: saved state"
            );
            assert!(
                ahead.framebuffer() == stepped.framebuffer(),
                "seed {seed}, turn {turn}: picture"
            );
            if stepped.native_frame_ready || rng(20) == 0 {
                frames += u32::from(stepped.native_frame_ready);
                let sound = stepped.take_audio_buffer();
                assert_eq!(ahead.take_audio_buffer(), sound);
                heard += sound.iter().filter(|&&sample| sample != 0.0).count();
            }
        }
        let pc = stepped.cpu.regs.pc;
        assert!(pc < 0x2000, "seed {seed} left its program: {pc:04X}");
        let interrupts = u32::from(u16::from_le_bytes([
            stepped.mem_read(0xC200),
            stepped.mem_read(0xC201),
        ]));
        (frames, interrupts, heard)
    }

    /// Random use of the VDP, PSG and controllers, with delays and HALTs, under the
    /// VDP's interrupt and the pause button's.
    fn random_rom(rng: &mut impl FnMut(u64) -> u64) -> Vec<u8> {
        fn out(code: &mut Vec<u8>, port: u8, value: u8) {
            code.extend([0x3E, value, 0xD3, port]); // LD A,value : OUT (port),A
        }
        let mut rom = vec![0; 0x2000];
        rom[..3].copy_from_slice(&[0xC3, 0x00, 0x01]); // JP $0100
        let mut code = vec![0x31, 0xF0, 0xC3, 0xED, 0x56]; // LD SP,$C3F0 : IM 1
        for value in [0xE0, 0x81] {
            out(&mut code, 0xBF, value); // Display and VDP interrupt on
        }
        code.push(0xFB); // EI
        let start = 0x100 + code.len() as u16;
        while code.len() < 0x1A00 {
            match rng(16) {
                0 | 1 => out(&mut code, 0xBE, rng(256) as u8), // VRAM
                2 | 3 => {
                    // A VDP register, with its interrupt mostly on, or an address
                    let register = rng(8) as u8;
                    let value = match register {
                        1 => [0x60, 0x60, 0x60, 0x40][rng(4) as usize] | rng(4) as u8,
                        _ => rng(256) as u8,
                    };
                    let command = [0x80 | register, rng(0x80) as u8][rng(2) as usize];
                    out(&mut code, 0xBF, value);
                    out(&mut code, 0xBF, command);
                }
                4 | 5 => out(&mut code, 0x7F, rng(256) as u8), // PSG
                6 | 7 => {
                    let ports = [0xBE, 0xBF, 0xC0, 0xC1];
                    let port = ports[rng(ports.len() as u64) as usize];
                    code.extend([0xDB, port, 0x32, rng(256) as u8, 0xC0]);
                }
                8 => {
                    // Make sure of an interrupt, then HALT: DI : IN A,(status)
                    code.extend([0xF3, 0xDB, 0xBF]);
                    for value in [0xE0, 0x81] {
                        out(&mut code, 0xBF, value);
                    }
                    code.extend([0xFB, 0x76]); // EI : HALT
                }
                9 => code.push([0xF3, 0xFB, 0xFB][rng(3) as usize]), // DI or EI
                // LD B,n : DJNZ
                _ => code.extend([0x06, 1 + rng(255) as u8, 0x10, 0xFE]),
            }
        }
        let [lo, hi] = start.to_le_bytes();
        code.extend([0xC3, lo, hi]);
        rom[0x100..0x100 + code.len()].copy_from_slice(&code);
        rom[0x38..0x3B].copy_from_slice(&[0xC3, 0x00, 0x1D]); // JP $1D00
        rom[0x66..0x68].copy_from_slice(&[0xED, 0x45]); // RETN
        // Count the interrupt, read the VDP's status and return.
        // PUSH AF : PUSH HL : LD HL,(n) : INC HL : LD (n),HL : IN A,(status)
        let mut handler = vec![
            0xF5, 0xE5, 0x2A, 0x00, 0xC2, 0x23, 0x22, 0x00, 0xC2, 0xDB, 0xBF,
        ];
        handler.extend([0xE1, 0xF1, 0xFB, 0xC9]); // POP HL : POP AF : return
        rom[0x1D00..0x1D00 + handler.len()].copy_from_slice(&handler);
        rom
    }
}

pub mod owner;

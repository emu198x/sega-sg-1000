//! What each cartridge type answers, seen from the Z80.

use emu198x_common_sega_sg_1000::{CartridgeType, Sg1000, Sg1000Region};

/// ROM that reads as `$76` everywhere a 48 KB cartridge can.
fn console(cartridge_type: CartridgeType) -> Sg1000 {
    Sg1000::with_cartridge(vec![0x76; 0xC000], cartridge_type, Sg1000Region::Ntsc)
}

/// Each `(start, end, size)` in `ram` must hold `size` bytes of RAM, repeated
/// from `start` to `end`. Everything else below `$C000` must be ROM.
fn assert_ram(cartridge_type: CartridgeType, ram: &[(u16, u16, u16)]) {
    let mut sys = console(cartridge_type);
    let find = |addr: u16| {
        ram.iter()
            .find(|(start, end, _)| (*start..=*end).contains(&addr))
    };
    let pattern = |addr: u16| (addr as u8) ^ ((addr >> 8) as u8).wrapping_mul(29) ^ 0x5A;
    for addr in 0..=0xFFFF {
        sys.poke(addr, pattern(addr));
    }
    for addr in 0..=0xFFFF {
        // The last copy of a repeated byte was written last.
        let expected = find(addr).map_or(0x76, |(_, end, size)| pattern(end - (end - addr) % size));
        assert_eq!(
            sys.peek(addr),
            expected,
            "{cartridge_type:?} at ${addr:04X}"
        );
    }
}

const CONSOLE_RAM: (u16, u16, u16) = (0xC000, 0xFFFF, 0x0400);

#[test]
fn a_plain_cartridge_has_no_ram() {
    assert_ram(CartridgeType::Plain, &[CONSOLE_RAM]);
}

#[test]
fn othello_has_2k_at_8000() {
    assert_ram(
        CartridgeType::Ram2K,
        &[(0x8000, 0x9FFF, 0x0800), CONSOLE_RAM],
    );
}

#[test]
fn the_castle_has_8k_at_8000() {
    assert_ram(
        CartridgeType::Ram8K,
        &[(0x8000, 0x9FFF, 0x2000), CONSOLE_RAM],
    );
}

#[test]
fn adapter_a_has_8k_at_2000() {
    assert_ram(
        CartridgeType::AdapterA,
        &[(0x2000, 0x3FFF, 0x2000), CONSOLE_RAM],
    );
}

#[test]
fn adapter_b_replaces_the_console_ram() {
    assert_ram(CartridgeType::AdapterB, &[(0xC000, 0xFFFF, 0x2000)]);
}

/// The Z80 reaches the cartridge's RAM through the same path: a program copies
/// itself there and jumps to the copy.
#[test]
fn the_z80_runs_code_from_cartridge_ram() {
    let mut rom = vec![0; 0x8000];
    rom[..14].copy_from_slice(&[
        0x21, 0x20, 0x00, // LD HL,$0020
        0x11, 0x00, 0x90, // LD DE,$9000
        0x01, 0x06, 0x00, // LD BC,6
        0xED, 0xB0, // LDIR
        0xC3, 0x00, 0x90, // JP $9000
    ]);
    // LD A,$A7 : LD ($C000),A : HALT
    rom[0x20..0x26].copy_from_slice(&[0x3E, 0xA7, 0x32, 0x00, 0xC0, 0x76]);
    for (cartridge_type, expected) in [(CartridgeType::Plain, 0), (CartridgeType::Ram8K, 0xA7)] {
        let mut sys = Sg1000::with_cartridge(rom.clone(), cartridge_type, Sg1000Region::Ntsc);
        sys.run_frame();
        assert_eq!(sys.peek(0xC000), expected, "{cartridge_type:?}");
    }
}

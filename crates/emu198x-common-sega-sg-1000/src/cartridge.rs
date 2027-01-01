//! Cartridge types.
//!
//! The console gives a cartridge `$0000-$BFFF` and keeps its own 1 KB of RAM at
//! `$C000-$FFFF` ("Memory Map", SMS Power! development wiki). Nearly every
//! cartridge is plain ROM. The rest known to have been sold for the console add
//! RAM, either on their own board or in an adapter that sits between them and
//! the console. None has banked ROM or a battery.
//!
//! - **The Castle** (Sega/ASCII, 1986, G-1046) has 8 KB of RAM and **Othello**
//!   (Sega, 1985, G-1044) has 2 KB, according to their pages in the SMS Power!
//!   games database. Both put it at `$8000`: the games' own code says so.
//! - Taiwanese conversions of MSX games came with an 8 KB adapter, in two
//!   layouts: type A has RAM at `$2000-$3FFF`, and type B replaces the
//!   console's RAM from `$C000` up (Omar Cornut, "Taiwan 8 KB RAM adapter for
//!   playing MSX ports on SG-1000 II", SMS Power! forums, 2012).
//!
//! A ROM image says nothing about any of this, so the known games are
//! recognised by checksum. Anything else is plain ROM unless the caller says
//! otherwise.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// What a cartridge has besides its ROM.
///
/// Saved states hold the variant's position in this list, so add new ones at
/// the end.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum CartridgeType {
    /// Nothing: ROM of up to 48 KB at `$0000`.
    #[default]
    Plain,
    /// 2 KB of RAM at `$8000`, repeated up to `$9FFF`: Othello.
    Ram2K,
    /// 8 KB of RAM at `$8000-$9FFF`: The Castle.
    Ram8K,
    /// The Taiwanese adapter, type A: 8 KB of RAM at `$2000-$3FFF`.
    AdapterA,
    /// The Taiwanese adapter, type B: 8 KB of RAM at `$C000-$DFFF`, repeated
    /// at `$E000`, instead of the console's own.
    AdapterB,
}

impl CartridgeType {
    /// Every type, in the order of [`Self::NAMES`].
    const ALL: [Self; 5] = [
        Self::Plain,
        Self::Ram2K,
        Self::Ram8K,
        Self::AdapterA,
        Self::AdapterB,
    ];

    /// The names a caller can give a type by.
    pub const NAMES: [&'static str; 5] = ["plain", "ram-2k", "ram-8k", "adapter-a", "adapter-b"];

    /// This type's entry in [`Self::NAMES`].
    #[must_use]
    pub const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// The type of a known game's cartridge, or [`Self::Plain`].
    ///
    /// The layouts are those in MEKA's game list (`meka.nam`, Omar Cornut). The
    /// SMS Power! games database has the same checksums and says the same games
    /// need more RAM, except for Pac-Man, which I did not find there.
    #[must_use]
    pub fn identify(rom: &[u8]) -> Self {
        // Every known one is 32 KB or 48 KB.
        if !matches!(rom.len(), 0x8000 | 0xC000) {
            return Self::Plain;
        }
        match crc32(rom) {
            0xAF4F_14BC // Othello (Japan)
            | 0x1D1A_0CA3 // Othello (Taiwan)
            => Self::Ram2K,
            0x092F_29D6 // The Castle (Japan)
            => Self::Ram8K,
            0x16F2_40D3 // Adventure Island
            | 0xCE56_48C3 // Bomberman Special (DahJee)
            | 0x4041_4556 // The Goonies
            | 0x2233_97A1 // King's Valley
            | 0x281D_2888 // Knightmare
            | 0x2E71_66D5 // The Legend of Kage
            | 0x8971_0330 // Pac-Man
            | 0xDF7C_BFA5 // Pippols
            | 0x306D_5F78 // Rally-X (DahJee)
            | 0x29E0_47CC // Road Fighter (Jumbo)
            | 0xE081_6BB7 // Star Soldier
            | 0x5CBD_1163 // Tank Battalion
            | 0xC550_B4F0 // TwinBee
            | 0xFC87_463C // Yie Ar Kung-Fu II
            | 0x7C55_057C // Zanac
            => Self::AdapterA,
            0x69FC_1494 // Bomberman Special
            | 0x2E36_6CCF // The Castle, converted from the MSX version
            | 0xFFC4_EE3F // Magical Kid Wiz
            | 0xAAAC_12CF // Rally-X
            | 0xD2ED_D329 // Road Fighter
            => Self::AdapterB,
            _ => Self::Plain,
        }
    }

    /// Bytes of RAM the cartridge or its adapter adds.
    #[must_use]
    pub const fn ram_size(self) -> usize {
        match self {
            Self::Plain => 0,
            Self::Ram2K => 0x0800,
            Self::Ram8K | Self::AdapterA | Self::AdapterB => 0x2000,
        }
    }

    /// Where `addr` falls in the added RAM, if it does.
    pub(crate) fn ram_offset(self, addr: u16) -> Option<usize> {
        let answers = match self {
            Self::Plain => false,
            // I have no source for `$A000-$BFFF`, which neither game uses.
            Self::Ram2K | Self::Ram8K => (0x8000..=0x9FFF).contains(&addr),
            Self::AdapterA => (0x2000..=0x3FFF).contains(&addr),
            Self::AdapterB => addr >= 0xC000,
        };
        answers.then(|| usize::from(addr) & (self.ram_size() - 1))
    }
}

impl fmt::Display for CartridgeType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for CartridgeType {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|known| known.name() == name)
            .ok_or_else(|| {
                format!(
                    "unknown cartridge type `{name}`; expected {}",
                    Self::NAMES.join(" | ")
                )
            })
    }
}

/// The CRC-32 that zip files and ROM databases use.
fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg())
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn every_type_has_its_own_name() {
        for (known, name) in CartridgeType::ALL.into_iter().zip(CartridgeType::NAMES) {
            assert_eq!(known.to_string(), name);
            assert_eq!(name.parse(), Ok(known));
        }
        let error = "sega".parse::<CartridgeType>().expect_err("unknown");
        assert!(error.contains("plain | ram-2k | ram-8k | adapter-a | adapter-b"));
    }

    #[test]
    fn unknown_images_are_plain() {
        for size in [0, 1, 0x2000, 0x8000, 0xA000, 0xC000, 0x1_0000] {
            assert_eq!(
                CartridgeType::identify(&vec![0x76; size]),
                CartridgeType::Plain
            );
        }
    }
}

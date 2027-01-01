//! Postcard-encoded snapshot envelope for the SG-1000 runtime.
//!
//! Serialises the **live machine** (Z80, TMS9918 VDP, SN76489 PSG, cart ROM,
//! and RAM) so a restore resumes exactly, rather than the old bootstrap envelope
//! that cold-booted from the cart. Mirrors the Game Boy / Jupiter Ace shape: a
//! borrowing envelope for encode (no clone), an owning envelope for decode.

use emu198x_common_sega_sg_1000::Sg1000;
use emu198x_shell::{MachineCore, MachineError, MachineTime};
use serde::{Deserialize, Serialize};

use crate::runtime::Sg1000Runtime;

/// Bumped to 5 when the TMS9918 began holding a CPU access until its VRAM
/// access window. The live chip now carries that pending access, so an older
/// payload decodes the fields after it at the wrong offsets.
///
/// Bumped to 4 when the VDP framebuffer became region-sized. A snapshot
/// carries the live chip, framebuffer included, so a version-3 PAL snapshot
/// holds a 240-line buffer that a version-4 PAL machine would never allocate.
/// Restoring it would resume into a geometry the machine disagrees with, and
/// silently — so the version check rejects it instead.
// V6 changes PAL phase units and clock configuration; v5 NTSC remains exact.
// Version 7 marks saves whose SN76489 holds its noise clock's level
// (emu198x/emu198x#211), in a bit that version 6 left clear. An earlier
// release may not be able to read it. The layout is the same, and an older
// save loads with the clock low.
// Version 8 adds the cartridge's type and any RAM of its own, at the end
// (emu198x/emu198x#223). Older saves have neither.
const SNAPSHOT_VERSION: u16 = 8;
/// What version 8 adds to a save, for a plain cartridge: type 0 and no RAM.
const PLAIN_CARTRIDGE: [u8; 2] = [0, 0];

/// Borrowing envelope used during encode — avoids cloning the live machine.
#[derive(Serialize)]
struct Sg1000RuntimeSnapshotRefV3<'a> {
    version: u16,
    time: u64,
    model_id: &'a str,
    machine: Option<&'a Sg1000>,
}

/// Owning envelope used during decode.
#[derive(Deserialize)]
struct Sg1000RuntimeSnapshotV3 {
    version: u16,
    time: u64,
    model_id: String,
    machine: Option<Sg1000>,
}

pub(crate) fn encode(runtime: &Sg1000Runtime) -> Result<Vec<u8>, MachineError> {
    let snapshot = Sg1000RuntimeSnapshotRefV3 {
        version: SNAPSHOT_VERSION,
        time: runtime.time().get(),
        model_id: runtime.model().model_id(),
        machine: runtime.machine().map(|m| m.state()),
    };
    postcard::to_allocvec(&snapshot).map_err(|reason| MachineError::InvalidSnapshot {
        reason: format!("encode failed: {reason}"),
    })
}

pub(crate) fn decode(runtime: &mut Sg1000Runtime, bytes: &[u8]) -> Result<(), MachineError> {
    let (version, _) = postcard::take_from_bytes::<u16>(bytes).map_err(|reason| {
        MachineError::InvalidSnapshot {
            reason: format!("decode failed: {reason}"),
        }
    })?;
    if !(5..=SNAPSHOT_VERSION).contains(&version) {
        return Err(MachineError::InvalidSnapshot {
            reason: format!(
                "unsupported snapshot version {version}; expected 5 to {SNAPSHOT_VERSION}"
            ),
        });
    }
    if version == 5 && runtime.model() == crate::Model::Sg1000Pal {
        return Err(MachineError::InvalidSnapshot {
            reason: "v5 PAL saves use the old clock/phase model; expected v6 or later".into(),
        });
    }
    // Before version 8 every cartridge ran as a plain one, so an older save
    // carries on as one. A reset goes by its ROM again.
    let upgraded = (version < 8).then(|| [bytes, &PLAIN_CARTRIDGE].concat());
    let bytes = upgraded.as_deref().unwrap_or(bytes);
    let snapshot: Sg1000RuntimeSnapshotV3 =
        postcard::from_bytes(bytes).map_err(|reason| MachineError::InvalidSnapshot {
            reason: format!("decode failed: {reason}"),
        })?;
    debug_assert_eq!(snapshot.version, version);
    if snapshot.model_id != runtime.model().model_id() {
        return Err(MachineError::InvalidSnapshot {
            reason: format!(
                "snapshot model {} does not match runtime model {}",
                snapshot.model_id,
                runtime.model().model_id()
            ),
        });
    }
    let machine = snapshot.machine;
    if let Some(machine) = &machine {
        let region = if runtime.model() == crate::Model::Sg1000Pal {
            emu198x_common_sega_sg_1000::Sg1000Region::Pal
        } else {
            emu198x_common_sega_sg_1000::Sg1000Region::Ntsc
        };
        machine
            .validate_board(region)
            .map_err(|reason| MachineError::InvalidSnapshot { reason })?;
    }
    let machine = machine
        .map(|state| crate::Sg1000Machine::from_state(runtime.model(), state))
        .transpose()
        .map_err(|reason| MachineError::InvalidSnapshot { reason })?;
    runtime.set_time(MachineTime::new(snapshot.time));
    runtime.set_machine(machine);
    if version < 8 {
        runtime.identify_cartridge();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{SNAPSHOT_VERSION, decode};
    use crate::profiles::Model;
    use crate::runtime::Sg1000Runtime;
    use emu198x_shell::MachineError;

    #[test]
    fn decode_rejects_future_version_before_payload_decode() {
        let mut runtime = Sg1000Runtime::blank(Model::Sg1000Ntsc);
        let future_version = SNAPSHOT_VERSION + 1;
        let bytes = postcard::to_allocvec(&future_version).expect("future version should encode");

        let err = decode(&mut runtime, &bytes).expect_err("future version should reject");
        match err {
            MachineError::InvalidSnapshot { reason } => {
                assert!(
                    reason.contains(&format!("unsupported snapshot version {future_version}")),
                    "unexpected reason: {reason}"
                );
            }
            other => panic!("expected InvalidSnapshot, got {other:?}"),
        }
    }

    /// Version 2 cannot preserve the accepted Z80 interrupt sequence identity.
    #[test]
    fn decode_rejects_version_2_before_payload_decode() {
        let mut runtime = Sg1000Runtime::blank(Model::Sg1000Ntsc);
        let bytes = postcard::to_allocvec(&2_u16).expect("legacy version should encode");

        let err = decode(&mut runtime, &bytes).expect_err("version 2 should reject");
        match err {
            MachineError::InvalidSnapshot { reason } => {
                assert!(
                    reason.contains("unsupported snapshot version 2"),
                    "unexpected reason: {reason}"
                );
            }
            other => panic!("expected InvalidSnapshot, got {other:?}"),
        }
    }
}

#[cfg(test)]
#[path = "snapshot_validation_tests.rs"]
mod validation_tests;

#[cfg(test)]
#[path = "cartridge_type_tests.rs"]
mod cartridge_type_tests;

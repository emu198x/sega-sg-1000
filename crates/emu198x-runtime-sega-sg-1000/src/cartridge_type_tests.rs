//! Cartridges with RAM of their own, through saves and resets.
use super::{Sg1000RuntimeSnapshotRefV3, decode};
use crate::{CartridgeType, Model, Sg1000Runtime, Sg1000SessionQueryProvider};
use emu198x_common_sega_sg_1000::{Sg1000, Sg1000Region};
use emu198x_shell::{MachineCore, ResetKind, SessionQueryProvider};

fn region(model: Model) -> Sg1000Region {
    match model {
        Model::Sg1000Pal => Sg1000Region::Pal,
        _ => Sg1000Region::Ntsc,
    }
}

fn save(model: Model, version: u16, machine: &Sg1000) -> Vec<u8> {
    postcard::to_allocvec(&Sg1000RuntimeSnapshotRefV3 {
        version,
        time: 0,
        model_id: model.model_id(),
        machine: Some(machine),
    })
    .expect("save")
}

#[test]
fn a_save_keeps_the_cartridge_type_and_its_ram() {
    for model in Model::ALL {
        for (cartridge_type, address) in [
            (CartridgeType::Ram2K, 0x87FF),
            (CartridgeType::Ram8K, 0x9FFF),
            (CartridgeType::AdapterA, 0x3FFF),
            (CartridgeType::AdapterB, 0xDFFF),
        ] {
            let mut machine =
                Sg1000::with_cartridge(vec![0x76; 0x8000], cartridge_type, region(model));
            machine.poke(address, 0xA7);
            let saved = save(model, 8, &machine);
            let mut restored = Sg1000Runtime::blank(model);
            restored.restore(&saved).expect("restore");
            let live = restored.machine().expect("machine");
            assert_eq!(live.cartridge_type(), cartridge_type);
            assert_eq!(live.peek(address), 0xA7, "{cartridge_type:?}");
            assert!(restored.snapshot().expect("again") == saved);
            let shown = Sg1000SessionQueryProvider
                .query(&restored, "cartridge.type")
                .expect("query")
                .expect("answer");
            assert_eq!(shown.value, cartridge_type.name());
            // A reset keeps the type and clears the RAM.
            restored.reset(ResetKind::Hard);
            let live = restored.machine().expect("machine");
            assert_eq!(live.cartridge_type(), cartridge_type);
            assert_eq!(live.peek(address), 0, "{cartridge_type:?}");
        }
    }
}

#[test]
fn a_save_from_version_7_is_a_plain_cartridge() {
    let model = Model::Sg1000Ntsc;
    let mut machine =
        Sg1000::with_cartridge(vec![0x76; 0x8000], CartridgeType::Plain, region(model));
    machine.poke(0xC3FF, 0xA7);
    let new = save(model, 8, &machine);
    let mut old = new.clone();
    old[0] = 7;
    old.truncate(old.len() - 2);
    let mut restored = Sg1000Runtime::blank(model);
    decode(&mut restored, &old).expect("version 7");
    assert!(restored.snapshot().expect("now version 8") == new);
    // Version 8 itself may not stop short.
    old[0] = 8;
    assert!(decode(&mut restored, &old).is_err());
}

#[test]
fn a_save_whose_ram_does_not_fit_its_cartridge_is_refused() {
    let model = Model::Sg1000Ntsc;
    let machine = Sg1000::with_cartridge(vec![0x76; 0x8000], CartridgeType::Plain, region(model));
    let mut saved = save(model, 8, &machine);
    let kind = saved.len() - 2;
    saved[kind] = 2; // Ram8K, with no RAM
    let mut live = Sg1000Runtime::new(model, vec![0x76; 0x2000]);
    let before = live.snapshot().expect("before");
    let error = live.restore(&saved).expect_err("refused").to_string();
    assert!(error.contains("cartridge RAM"), "{error}");
    assert!(live.snapshot().expect("unchanged") == before);
}

// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The sideband program ROM of the E2E source (`rtl/dp_ref/sb_rom.svh`) is generated from `dp::sbdev` and gated here: `DP_WRITE_SBROM=1 cargo test -p dp --test sbrom` regenerates it.

use dp::sbdev::{self, Op};

#[test]
fn the_rom_file_is_the_generated_one() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../rtl/dp_ref/sb_rom.svh");
    let want = sbdev::rom_svh();
    if std::env::var_os("DP_WRITE_SBROM").is_some() {
        std::fs::write(path, &want).expect("write sb_rom.svh");
    }
    let have = std::fs::read_to_string(path).expect("rtl/dp_ref/sb_rom.svh (run with DP_WRITE_SBROM=1)");
    assert_eq!(have, want, "rtl/dp_ref/sb_rom.svh is out of date");
}

#[test]
fn the_program_covers_the_defects() {
    let r = sbdev::rom();
    assert_eq!(r.variants.len(), sbdev::NVARIANTS);
    let n = r.variants[0].len();
    // variant 5 has one more request and one more reply, the others have the clean length
    assert_eq!(r.variants[5].len(), n + 2);
    for v in [1, 2, 3, 4, 6, 7, 8] {
        assert_eq!(r.variants[v].len(), n, "variant {v}");
    }
    assert_eq!(r.variants[6], r.variants[0]);
    assert_eq!(r.variants[7], r.variants[0]);
    assert_eq!(r.variants[0].iter().filter(|o| matches!(o, Op::Rup)).count(), 3);
    assert_eq!(sbdev::program_downs(), 15);
    // the packets fit the AUX buffers: at most 48 bytes each
    for v in &r.variants {
        for o in v {
            if let Op::Wreq { len, .. } | Op::Wup { len, .. } = o {
                assert!(*len <= 48);
            }
        }
    }
}

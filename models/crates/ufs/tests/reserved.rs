// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! UFS-U5 (reserved fields of the UPIU header are 0, JESD220 10.6.2 h; Tables 10.13, 10.15, 10.21 - 10.33): for every UPIU type and direction and
//! every bit of the header and the transaction specific fields, whether setting that single bit is reported. The matrix is `tests/golden/reserved.txt`
//! (one line per type: the reserved bit mask of the Flags, LUN, bytes 4, 5, 6, 7, the Device Information byte and the 20 bytes of the transaction
//! specific fields); `UFS_WRITE_GOLDEN=1` regenerates it. Fields that carry a value in a type (Task Tag, LUN of a COMMAND, the Query Function in byte 6,
//! the CDB, the sizes) have mask 0.
use ufs::chk::{ChkCfg, LinkChk};
use ufs::rules::Rule;
use ufs::upiu::Upiu;

fn reserved(code: u8) -> Vec<u8> {
    // [flags, lun, b4, b5, b6, b7, dev_info, tsf 0..20]
    let mut out = vec![0u8; 27];
    for (field, slot) in out.iter_mut().enumerate() {
        for bit in 0..8 {
            let mut u = Upiu::new(code, 0, 5);
            match field {
                0 => u.flags = 1 << bit,
                1 => u.lun = 1 << bit,
                2 => u.b4 = 1 << bit,
                3 => u.b5 = 1 << bit,
                4 => u.b6 = 1 << bit,
                5 => u.b7 = 1 << bit,
                6 => u.dev_info = 1 << bit,
                f => u.tsf[f - 7] = 1 << bit,
            }
            let mut c = LinkChk::new(ChkCfg::default());
            c.upiu(1_000_000, code & 0x20 == 0, &u.to_bytes());
            if c.rules().contains(&Rule::ReservedZero) {
                *slot |= 1 << bit;
            }
        }
    }
    out
}

#[test]
fn reserved_bits_of_every_upiu_type() {
    let mut s = String::new();
    for (name, code) in [("NOP OUT", 0x00u8), ("COMMAND", 0x01), ("DATA OUT", 0x02), ("TASK MANAGEMENT REQUEST", 0x04), ("QUERY REQUEST", 0x16), ("NOP IN", 0x20), ("RESPONSE", 0x21), ("DATA IN", 0x22), ("TASK MANAGEMENT RESPONSE", 0x24), ("READY TO TRANSFER", 0x31), ("QUERY RESPONSE", 0x36)] {
        let m = reserved(code);
        s.push_str(&format!("{name} ({code:02x}): {}\n", m.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")));
    }
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/reserved.txt");
    if std::env::var_os("UFS_WRITE_GOLDEN").is_some() {
        std::fs::write(path, &s).unwrap();
    }
    assert_eq!(std::fs::read_to_string(path).expect("tests/golden/reserved.txt (UFS_WRITE_GOLDEN=1 regenerates it)"), s);
}

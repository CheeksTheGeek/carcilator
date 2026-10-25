//! FST output must decode to the same content as Verilator's `verilated_fst_c`.
//!
//! Raw bytes cannot be compared: lz4_flex/flate2 compress differently from liblz4/zlib and
//! the header carries a date.  Both files are decoded by `fst::reader` and compared field by
//! field: header, hierarchy, geometry, initial values, every value change with its time.
mod common;

use std::io::Cursor;

use carcilator_trace::fst::FstWriter;
use carcilator_trace::fst::reader::FstFile;

fn generate(name: &str) -> (Vec<u8>, u32, u32) {
    let (w, codes, next) = common::replay(
        &common::scenario(name),
        FstWriter::new(Cursor::new(Vec::new())),
    );
    (w.into_inner().into_inner(), codes, next)
}

#[test]
fn golden_files_decode() {
    for name in common::SCENARIOS {
        let f =
            FstFile::parse(&common::golden(name, "fst")).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(!f.changes.is_empty(), "{name}: no changes decoded");
        assert!(f.header.num_handles > 0);
    }
}

#[test]
fn fst_decodes_identically_to_verilator() {
    for name in common::SCENARIOS {
        let (bytes, codes, next_code) = generate(name);
        assert_eq!(next_code, codes + 1, "{name}");
        let got = FstFile::parse(&bytes).unwrap_or_else(|e| panic!("{name} (rust): {e}"));
        let want = FstFile::parse(&common::golden(name, "fst"))
            .unwrap_or_else(|e| panic!("{name} (golden): {e}"));
        let (mut gh, mut wh) = (got.header.clone(), want.header.clone());
        // The date is the wall clock at close
        gh.date.clear();
        wh.date.clear();
        assert_eq!(gh, wh, "{name}: header");
        assert_eq!(got.hier, want.hier, "{name}: hierarchy");
        assert_eq!(got.geometry, want.geometry, "{name}: geometry");
        assert_eq!(got.initial, want.initial, "{name}: initial values");
        assert_eq!(got.block_times, want.block_times, "{name}: timestamps");
        assert_eq!(
            got.changes.len(),
            want.changes.len(),
            "{name}: change count"
        );
        for (i, (a, b)) in got.changes.iter().zip(&want.changes).enumerate() {
            assert_eq!(a, b, "{name}: change #{i}");
        }
    }
}

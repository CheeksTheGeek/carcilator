//! SAIF output must be byte-identical to Verilator's `verilated_saif_c`.
mod common;

use carcilator_trace::saif::SaifWriter;

#[test]
fn saif_matches_verilator_byte_for_byte() {
    for name in common::SCENARIOS {
        let (w, _, _) = common::replay(&common::scenario(name), SaifWriter::new(Vec::new()));
        let got = String::from_utf8(w.into_inner()).expect("utf8");
        let want = String::from_utf8(common::golden(name, "saif")).expect("utf8");
        if got != want {
            let at = got
                .bytes()
                .zip(want.bytes())
                .position(|(a, b)| a != b)
                .unwrap_or(got.len().min(want.len()));
            panic!(
                "{name}.saif differs at byte {at} (got {} bytes, want {}): got {:?} want {:?}",
                got.len(),
                want.len(),
                &got[at.saturating_sub(60)..(at + 60).min(got.len())],
                &want[at.saturating_sub(60)..(at + 60).min(want.len())],
            );
        }
    }
}

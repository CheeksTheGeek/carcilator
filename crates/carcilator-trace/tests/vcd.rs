//! VCD output must be byte-identical to Verilator's `verilated_vcd_c`.
mod common;

use carcilator_trace::vcd::VcdWriter;

#[test]
fn vcd_matches_verilator_byte_for_byte() {
    for name in common::SCENARIOS {
        let (w, codes, next_code) =
            common::replay(&common::scenario(name), VcdWriter::new(Vec::new()));
        assert_eq!(
            next_code,
            codes + 1,
            "{name}: scenario `codes` disagrees with the code allocation"
        );
        let got = w.into_inner();
        let want = common::golden(name, "vcd");
        if got != want {
            let at = got
                .iter()
                .zip(&want)
                .position(|(a, b)| a != b)
                .unwrap_or(got.len().min(want.len()));
            panic!(
                "{name}.vcd differs at byte {at} (got {} bytes, want {}): got {:?} want {:?}",
                got.len(),
                want.len(),
                String::from_utf8_lossy(&got[at.saturating_sub(40)..(at + 40).min(got.len())]),
                String::from_utf8_lossy(&want[at.saturating_sub(40)..(at + 40).min(want.len())]),
            );
        }
    }
}

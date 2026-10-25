// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `DriverMain::parse` against real driver output.
use carcilator_rt::driver_main::DriverMain;

#[test]
fn corpus_roundtrips() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/driver_main");
    let mut n = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let p = e.unwrap().path();
        let text = std::fs::read_to_string(&p).unwrap();
        let dm = DriverMain::parse(&text).unwrap_or_else(|| panic!("not recognised: {p:?}"));
        assert_eq!(dm.render(), text, "{p:?}");
        n += 1;
    }
    assert!(n >= 5, "corpus too small: {n}");
}

#[test]
fn hand_written_main_is_rejected() {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/driver_main/plain_clk.cpp"),
    )
    .unwrap();
    assert!(DriverMain::parse(&text.replace("srand48(5);", "srand48(6);")).is_none());
    assert!(DriverMain::parse("int main() { return 0; }").is_none());
}

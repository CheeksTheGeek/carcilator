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

#[test]
fn rollover_file_names() {
    use carcilator_trace::vcd::next_cat_name;
    assert_eq!(next_cat_name("obj/sim.vcd"), "obj/sim_cat0000.vcd");
    assert_eq!(next_cat_name("obj/sim_cat0000.vcd"), "obj/sim_cat0001.vcd");
    assert_eq!(next_cat_name("obj/sim_cat0009.vcd"), "obj/sim_cat0010.vcd");
    assert_eq!(next_cat_name("obj/sim_cat9999.vcd"), "obj/sim_cat0000.vcd");
}

/// `rolloverSize`: the header goes alone into `_cat0000`, the dump continues in `_cat0001` and
/// moves on once the flushed bytes of a file pass the size; the concatenation of the files
/// holds every value change (each later file starts with a full dump).
#[test]
fn rollover_splits_header_and_data() {
    use std::cell::RefCell;
    use std::io::Write;
    use std::rc::Rc;

    type Files = Rc<RefCell<Vec<(String, Vec<u8>)>>>;
    struct Sink(Files, usize);
    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.borrow_mut()[self.1].1.extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let files: Files = Rc::default();
    let open = {
        let files = files.clone();
        move |name: &str| -> std::io::Result<Sink> {
            files.borrow_mut().push((name.to_owned(), Vec::new()));
            Ok(Sink(files.clone(), files.borrow().len() - 1))
        }
    };
    let first = open("w_cat0000.vcd").unwrap();
    let writer = VcdWriter::new(first).with_rollover(1000, "w_cat0000.vcd".into(), open);
    let (w, ..) = common::replay(&common::scenario("random"), writer);
    drop(w);
    let files = files.borrow();
    assert!(
        files.len() >= 3,
        "header + at least two data files: {}",
        files.len()
    );
    let text = |i: usize| String::from_utf8_lossy(&files[i].1).into_owned();
    assert!(text(0).contains("$enddefinitions $end"));
    assert!(
        !text(0).lines().any(|l| l.starts_with('#')),
        "the header file has no time"
    );
    assert!(text(1).lines().any(|l| l.starts_with('#')));
    assert_eq!(files[1].0, "w_cat0001.vcd");
    assert_eq!(files[2].0, "w_cat0002.vcd");
    assert!(
        !text(2).contains("$var"),
        "later files carry no declarations, only values"
    );
}

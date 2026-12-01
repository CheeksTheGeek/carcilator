use usbpd::cc::{Cable, MS};
use usbpd::chk::{Cfg, Checker, Class};
use usbpd::harness::PdSim;
use usbpd::node::{Act, Fault, NodeCfg};
use usbpd::typec::PortRole;

fn run(f: Fault, dut_role: PortRole, class: Class, lp_script: Vec<(u64, Act)>, dut_script: Vec<(u64, Act)>, ms: u64, on_lp: bool) -> String {
    let lp_role = if dut_role == PortRole::Source { PortRole::Sink } else if dut_role == PortRole::Sink { PortRole::Source } else { PortRole::Drp };
    let mut a = NodeCfg::new(dut_role, 1);
    let mut b = NodeCfg::new(lp_role, 101);
    a.script = dut_script;
    b.script = lp_script;
    if on_lp {
        b.faults.push(f);
    } else {
        a.faults.push(f);
    }
    if dut_role == PortRole::Drp {
        a.tc.timers.drp = 61 * MS;
        b.tc.timers.drp = 83 * MS;
    }
    let mut s = PdSim::new(a, b);
    s.run_to(ms * MS);
    let mut c = Checker::new(Cfg { class, cable: Cable { a_pin: 0, b_pin: 1, plug_ra: true }, vconn_required: true, unchunked_ok: false, pd: true });
    c.run(&s.events, s.t);
    let mut ids: std::collections::BTreeMap<&str, (usize, u64)> = Default::default();
    for v in &c.viol {
        let e = ids.entry(v.rule.id()).or_insert((0, v.t / 1_000_000_000));
        e.0 += 1;
    }
    format!("{:?}: {}", f, ids.iter().map(|(k, v)| format!("{k}x{}@{}ms", v.0, v.1)).collect::<Vec<_>>().join(" "))
}

#[test]
fn explore() {
    let src = PortRole::Source;
    let snk = PortRole::Sink;
    let l = |v: Vec<Act>| v.into_iter().enumerate().map(|(i, a)| ((100 + 400 * i as u64) * MS, a)).collect::<Vec<_>>();
    let none: Vec<(u64, Act)> = vec![];
    let mut out = vec![];
    for f in [Fault::GoodCrcLate, Fault::GoodCrcWrongId, Fault::NoGoodCrc, Fault::IdStuck, Fault::BadCrc, Fault::ShortPreamble, Fault::BitRateDrift, Fault::UiTooLong, Fault::SlowRelease, Fault::NoInterFrameGap, Fault::LateSourceCap, Fault::BadCapsOrder, Fault::SlowAccept, Fault::EarlyPsRdy, Fault::TooManyRetries, Fault::RetryNewId, Fault::WrongPowerRole, Fault::WrongDataRole, Fault::DuplicateVoltagePdo, Fault::NoHardResetOnTimeout, Fault::SoftResetAcceptId] {
        out.push(run(f, src, Class::Source, l(vec![Act::SoftReset]), none.clone(), 4000, false));
    }
    for f in [Fault::BadRequestPos, Fault::OverCurrentRequest, Fault::RdoMaxOpCurrent, Fault::SlowRequest, Fault::NoHardResetOnTimeout, Fault::SoftResetId, Fault::NoSinkTxNg, Fault::SinkTxWhileNg] {
        out.push(run(f, snk, Class::Sink, none.clone(), l(vec![Act::GetSourceCap, Act::SoftReset]), 4000, false));
    }
    for line in out {
        eprintln!("{line}");
    }
}

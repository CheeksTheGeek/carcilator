// Port of t/t_vpi_onetime_cbs.cpp (the VPI library) run under the `--binary --vpi` main.
// Every timed callback reason registers itself again from inside its own callback; cbNextSimTime
// goes through cbAtEndOfSimTime so it lands in the next time step.
use crate::vpi_main::generated_main;
use crate::{CbReason, Check, Dut, Env, Vpi};
use std::cell::RefCell;
use std::rc::Rc;

const FILE: &str = "t_vpi_onetime_cbs.cpp";

#[derive(Default, Clone)]
struct CbStats {
    count: u32,
    exp_times: Vec<u32>,
}

type Stats = Rc<RefCell<Vec<CbStats>>>;

fn idx(r: CbReason) -> usize {
    r.to_vpi() as usize
}

fn time_is_delay(r: CbReason) -> bool {
    // For some callbacks, time is interpreted as a delay from current time instead of absolute.
    matches!(r, CbReason::ReadOnlySynch | CbReason::ReadWriteSynch)
}

fn at_end_of_sim_time_callback(
    check: &Rc<Check>,
    stats: &Stats,
    vpi: &mut Vpi<'_>,
    reason: CbReason,
) {
    if !check.result(FILE, 100, reason.to_vpi(), CbReason::AtEndOfSimTime.to_vpi()) {
        return;
    }
    let t = vpi.time() as u32;
    {
        let mut s = stats.borrow_mut();
        let st = &mut s[idx(reason)];
        if !check.result(FILE, 108, u32::from(st.count < st.exp_times.len() as u32), 1) {
            return;
        }
        if !check.result(FILE, 109, t, st.exp_times[st.count as usize]) {
            return;
        }
        st.count += 1;
    }
    // Non-zero time to check that it's ignored.
    let (c2, s2) = (check.clone(), stats.clone());
    let h = vpi.at_time(CbReason::NextSimTime, 417, move |vpi, ev| {
        the_callback(&c2, &s2, vpi, ev.reason)
    });
    check.nz(FILE, 124, h.is_some());
}

fn the_callback(check: &Rc<Check>, stats: &Stats, vpi: &mut Vpi<'_>, reason: CbReason) {
    let t = vpi.time() as u32;
    let (done, next_time) = {
        let mut s = stats.borrow_mut();
        let st = &mut s[idx(reason)];
        if !check.result(FILE, 140, u32::from(st.count < st.exp_times.len() as u32), 1) {
            return;
        }
        if !check.result(FILE, 141, t, st.exp_times[st.count as usize]) {
            return;
        }
        st.count += 1;
        if st.count as usize >= st.exp_times.len() {
            (true, 0)
        } else {
            (false, st.exp_times[st.count as usize])
        }
    };
    if done {
        return;
    }
    let (c2, s2) = (check.clone(), stats.clone());
    let h = if reason == CbReason::NextSimTime {
        // A cbNextSimTime callback scheduled from another cbNextSimTime callback would be called
        // in the same time step, so register through cbAtEndOfSimTime at the current time.
        vpi.at_time(CbReason::AtEndOfSimTime, u64::from(t), move |vpi, ev| {
            at_end_of_sim_time_callback(&c2, &s2, vpi, ev.reason)
        })
    } else {
        let delay = if time_is_delay(reason) {
            next_time - t
        } else {
            next_time
        };
        vpi.at_time(reason, u64::from(delay), move |vpi, ev| {
            the_callback(&c2, &s2, vpi, ev.reason)
        })
    };
    check.nz(FILE, 177, h.is_some());
}

pub fn run<M: Dut>(env: &Env) -> i32 {
    let ctx = env.new_ctx();
    let check = Rc::new(Check::new(&ctx));
    let stats: Stats = Rc::new(RefCell::new(vec![CbStats::default(); 32]));
    let (c, s, c2) = (check.clone(), stats.clone(), ctx.clone());
    let rc = generated_main::<M>(env, true, move |vpi| {
        // VPIRegister: clear stats
        {
            let mut st = s.borrow_mut();
            st[idx(CbReason::StartOfSimulation)].exp_times = vec![0];
            st[idx(CbReason::EndOfSimulation)].exp_times = vec![100];
        }
        let (cs, ss) = (c.clone(), s.clone());
        vpi.on(CbReason::StartOfSimulation, move |vpi, ev| {
            let t = vpi.time() as u32;
            if !cs.result(
                FILE,
                198,
                t,
                ss.borrow()[idx(ev.reason)].exp_times[0],
            ) {
                return;
            }
            ss.borrow_mut()[idx(ev.reason)].count += 1;
            // (reason, absolute times / delays it is registered with, expected times)
            let plan: [(CbReason, u64, &[u32]); 4] = [
                (CbReason::AtStartOfSimTime, 5, &[5, 15, 20]),
                (CbReason::ReadWriteSynch, 6, &[6, 16, 21]),
                (CbReason::ReadOnlySynch, 7, &[7, 17, 22]),
                (CbReason::NextSimTime, 8, &[5, 6, 7, 10, 15, 16, 17, 20, 21, 22]),
            ];
            for (reason, at, exp) in plan {
                ss.borrow_mut()[idx(reason)].exp_times = exp.to_vec();
                let (c3, s3) = (cs.clone(), ss.clone());
                let h = vpi.at_time(reason, at, move |vpi, ev| {
                    the_callback(&c3, &s3, vpi, ev.reason)
                });
                cs.nz(FILE, 224, h.is_some());
            }
            ss.borrow_mut()[idx(CbReason::AtEndOfSimTime)].exp_times =
                vec![5, 6, 7, 10, 15, 16, 17, 20, 21];
        });
        let (cs, ss) = (c.clone(), s.clone());
        vpi.on(CbReason::EndOfSimulation, move |vpi, _| {
            let t = vpi.time() as u32;
            let st = ss.borrow();
            let ok = cs.result(FILE, 253, t, st[idx(CbReason::EndOfSimulation)].exp_times[0]);
            if !ok {
                return;
            }
            drop(st);
            ss.borrow_mut()[idx(CbReason::EndOfSimulation)].count += 1;
            let st = ss.borrow();
            for (r, n) in [
                (CbReason::StartOfSimulation, 1),
                (CbReason::AtStartOfSimTime, 3),
                (CbReason::NextSimTime, 10),
                (CbReason::ReadWriteSynch, 3),
                (CbReason::ReadOnlySynch, 3),
                (CbReason::AtEndOfSimTime, 9),
                (CbReason::EndOfSimulation, 1),
            ] {
                if !cs.result(FILE, 258, st[idx(r)].count, n) {
                    return;
                }
            }
            if cs.errors() == 0 {
                c2.print("*-* All Finished *-*\n");
            }
        });
    });
    rc
}

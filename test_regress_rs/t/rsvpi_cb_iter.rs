// Port of t/t_vpi_cb_iter.cpp: a value-change and a read-write-synch callback that remove and
// re-register themselves from inside their own callback while the callback lists are being
// walked, plus two "filler" callbacks that stay registered.
use crate::sim::CbId;
use crate::{CbReason, Check, Dut, Env, Vpi, WithVpi};
use std::cell::Cell;
use std::rc::Rc;

const FILE: &str = "t_vpi_cb_iter.cpp";

struct State {
    check: Rc<Check>,
    vh_value_cb: Cell<Option<CbId>>,
    vh_rw_cb: Cell<Option<CbId>>,
    last_value_cb_time: Cell<u32>,
    last_rw_cb_time: Cell<u32>,
    main_time: Cell<u32>,
}

fn reregister_value_cb(st: &Rc<State>, vpi: &mut Vpi<'_>) {
    if let Some(cb) = st.vh_value_cb.take() {
        let ret = vpi.remove_cb(cb);
        st.check.eq(FILE, 62, i32::from(ret), 1);
        st.check
            .ne(FILE, 69, st.main_time.get(), st.last_value_cb_time.get());
        st.last_value_cb_time.set(st.main_time.get());
    }
    let vh1 = vpi.var("t.count");
    st.check.nz(FILE, 86, vh1.is_some());
    let st2 = st.clone();
    let cb = vh1.and_then(|v| {
        vpi.on_value_change(&v, move |vpi, _| reregister_value_cb(&st2, vpi))
    });
    st.check.nz(FILE, 92, cb.is_some());
    st.vh_value_cb.set(cb);
}

fn reregister_rw_cb(st: &Rc<State>, vpi: &mut Vpi<'_>) {
    if let Some(cb) = st.vh_rw_cb.take() {
        let ret = vpi.remove_cb(cb);
        st.check.eq(FILE, 101, i32::from(ret), 1);
        st.check
            .ne(FILE, 108, st.main_time.get(), st.last_rw_cb_time.get());
        st.last_rw_cb_time.set(st.main_time.get());
    }
    let st2 = st.clone();
    let cb = vpi.on(CbReason::ReadWriteSynch, move |vpi, _| {
        reregister_rw_cb(&st2, vpi)
    });
    st.check.nz(FILE, 118, cb.is_some());
    st.vh_rw_cb.set(cb);
}

fn register_filler_cb(st: &Rc<State>, vpi: &mut Vpi<'_>) {
    let cb1 = vpi.on(CbReason::ReadWriteSynch, |_, _| {});
    st.check.nz(FILE, 135, cb1.is_some());
    let vh2 = vpi.var("t.count");
    st.check.nz(FILE, 149, vh2.is_some());
    let cb2 = vh2.and_then(|v| vpi.on_value_change(&v, |_, _| {}));
    st.check.nz(FILE, 156, cb2.is_some());
    // `TestVpiHandle` frees these at scope end, which only releases the handle, not the
    // callback: the fillers stay registered (no `Drop` on `CbId`).
}

pub fn run<M: Dut>(env: &Env) -> i32 {
    let sim_time = 100u32;
    let ctx = env.new_ctx();
    let check = Rc::new(Check::new(&ctx));
    // Note null name - we're flattening it out
    let mut topp = M::with_name(&ctx, "");
    let st = Rc::new(State {
        check: check.clone(),
        vh_value_cb: Cell::new(None),
        vh_rw_cb: Cell::new(None),
        last_value_cb_time: Cell::new(0),
        last_rw_cb_time: Cell::new(0),
        main_time: Cell::new(0),
    });

    topp.vpi(|vpi| {
        reregister_value_cb(&st, vpi);
        st.check.nz(FILE, 168, st.vh_value_cb.get().is_some());
        reregister_rw_cb(&st, vpi);
        st.check.nz(FILE, 170, st.vh_rw_cb.get().is_some());
        register_filler_cb(&st, vpi);
    })
    .expect("model built with --vpi");

    topp.eval();
    topp.set_bool("clk", false);

    while st.main_time.get() < sim_time && !ctx.got_finish() {
        st.main_time.set(st.main_time.get() + 1);
        let clk = topp.get_bool("clk");
        topp.set_bool("clk", !clk);
        topp.eval();
        topp.vpi(|vpi| {
            vpi.call_value_cbs();
            vpi.call_cbs(CbReason::ReadWriteSynch);
        });
        if check.errors() != 0 {
            env.stop(&ctx, FILE, 191);
        }
    }

    if !ctx.got_finish() {
        env.fatal(&ctx, FILE, 195, "%Error: Timeout; never got a $finish");
    }
    topp.final_();
    if check.errors() != 0 { 10 } else { 0 }
}

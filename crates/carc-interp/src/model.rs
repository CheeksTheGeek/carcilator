// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The interpreter as a [`VerilatedModel`]: `InterpModel` gives a Rust testbench the same
//! surface as a generated native `V<top>` (typed/limb port access, `eval`, `final`, time via the
//! shared [`ContextRef`]), so one testbench runs on both backends.
//!
//! Port values are shadowed in limb vectors like a generated model's port members. Inputs
//! changed through [`PortAccess::port_mut`] are pushed to the interpreter at the next `eval`;
//! outputs are refreshed after each `eval`. The interpreter owns its `Context` by value while the
//! model API shares one through `Rc<RefCell<_>>`, so the shared context is swapped into the
//! interpreter for the duration of each call.
//!
//! Limitations: the 4-state unknown plane is dropped (X reads as the value plane); only the
//! first top module's bit-vector ports are visible; `VerilatedModel::with_name` has no design
//! argument, so [`InterpModel::install`] must be called first on the thread that constructs
//! models via `new`/`with_name` (the explicit [`InterpModel::create`] needs no install);
//! [`PortAccess::ports`] is an associated function, so it reports the ports of the most
//! recently created model on the thread.

use crate::bitvec::BitVec;
use crate::interp::{Interp, RtOptions};
use carc_ir::{Design, PortDir as IrDir};
use carcilator_rt::ContextRef;
use carcilator_rt::context::Context;
use carcilator_rt::model::{PortAccess, PortDir, PortInfo, VerilatedModel, mask_to_width};
use std::cell::{Cell, RefCell};

type Installed = (&'static Design, RtOptions, Option<carc_schedule::Schedule>);

/// Builds the C side of DPI for each model created on this thread.
type DpiFactory = Box<dyn Fn(&ContextRef) -> Box<dyn crate::dpi::DpiHost>>;

thread_local! {
    static INSTALLED: RefCell<Option<Installed>> = const { RefCell::new(None) };
    static DPI_FACTORY: RefCell<Option<DpiFactory>> = const { RefCell::new(None) };
    static LAST_PORTS: Cell<&'static [PortInfo]> = const { Cell::new(&[]) };
}

struct Shadow {
    name: String,
    width: u32,
    input: bool,
    /// Current value as the testbench sees it.
    cur: Vec<u64>,
    /// Value last pushed to the interpreter (inputs only).
    pushed: Vec<u64>,
}

/// An interpreter-backed model of the first top module.
pub struct InterpModel {
    ctx: ContextRef,
    name: String,
    it: Interp<'static>,
    ports: Vec<Shadow>,
    ended: bool,
}

fn limbs_of(b: &BitVec, width: u32) -> Vec<u64> {
    let n = (width as usize).div_ceil(64).max(1);
    let mut v = vec![0u64; n];
    let (val, unk) = (b.val_plane(), b.unk_plane());
    for (i, x) in v.iter_mut().enumerate() {
        *x = val.get(i).copied().unwrap_or(0) & !unk.get(i).copied().unwrap_or(0);
    }
    mask_to_width(&mut v, width);
    v
}

impl InterpModel {
    /// Make `d` the design built by [`VerilatedModel::new`] / `with_name` on this thread.
    pub fn install(d: &Design, opts: RtOptions) {
        Self::install_scheduled(d, opts, None);
    }

    /// [`Self::install`] with a static schedule (the `--sched` mode) for every model built.
    pub fn install_scheduled(d: &Design, opts: RtOptions, s: Option<carc_schedule::Schedule>) {
        let d: &'static Design = Box::leak(Box::new(d.clone()));
        INSTALLED.with(|i| *i.borrow_mut() = Some((d, opts, s)));
    }

    /// Give every model built on this thread a DPI host made by `f` (called with the model's
    /// context, so the host can bind it for `svdpi.h` time and scope queries).
    pub fn install_dpi(f: impl Fn(&ContextRef) -> Box<dyn crate::dpi::DpiHost> + 'static) {
        DPI_FACTORY.with(|d| *d.borrow_mut() = Some(Box::new(f)));
    }

    /// Build a model of `d` under `ctx`, named `name` (the `%m` prefix, e.g. `"top"`).
    pub fn create(
        ctx: &ContextRef,
        name: &str,
        d: &'static Design,
        mut opts: RtOptions,
    ) -> InterpModel {
        ctx.check_new_model(name);
        opts.top_name = Some(name.to_owned());
        let legacy = opts.legacy_random_stream;
        let mut it = Interp::new(d, opts, Context::new());
        if let Some(h) = DPI_FACTORY.with(|f| f.borrow().as_ref().map(|f| f(ctx))) {
            it.set_dpi_host(h);
        }
        ctx.with(|c| {
            // the model's steps run on the shared context, not the construction-time one
            if legacy {
                c.set_legacy_random_stream(true);
            }
            c.set_time_precision(i32::from(d.timescale.precision.0));
            c.set_time_unit(i32::from(d.timescale.unit.0));
        });
        let tops = it.top_ports();
        let ports: Vec<Shadow> = tops
            .iter()
            .map(|p| {
                let n = (p.width as usize).div_ceil(64).max(1);
                Shadow {
                    name: p.name.clone(),
                    width: p.width,
                    input: matches!(p.dir, IrDir::Input | IrDir::Inout),
                    cur: vec![0; n],
                    pushed: vec![0; n],
                }
            })
            .collect();
        let infos: Vec<PortInfo> = tops
            .iter()
            .map(|p| PortInfo {
                name: Box::leak(p.name.clone().into_boxed_str()),
                width: p.width,
                dir: match p.dir {
                    IrDir::Input => PortDir::Input,
                    IrDir::Output => PortDir::Output,
                    _ => PortDir::Inout,
                },
                signed: p.signed,
            })
            .collect();
        LAST_PORTS.with(|l| l.set(Box::leak(infos.into_boxed_slice())));
        InterpModel {
            ctx: ctx.clone(),
            name: name.to_owned(),
            it,
            ports,
            ended: false,
        }
    }

    /// Replace the interpreter's schedule (the `--sched` mode).
    pub fn with_schedule(mut self, s: carc_schedule::Schedule) -> Self {
        self.it = self.it.with_schedule(s);
        self
    }

    fn with_ctx<R>(&mut self, f: impl FnOnce(&mut Interp<'static>) -> R) -> R {
        let shared = self.ctx.clone();
        let mut c = shared.with(|c| std::mem::replace(c, Context::new()));
        std::mem::swap(&mut c, &mut self.it.ctx);
        let r = f(&mut self.it);
        std::mem::swap(&mut c, &mut self.it.ctx);
        shared.with(|s| *s = c);
        r
    }

    fn report(&mut self, r: Result<(), String>) {
        if let Err(e) = r {
            eprintln!("%Error-CARC-INTERP: {e}");
            self.ctx.set_got_error(true);
            self.ctx.set_got_finish(true);
        }
    }

    fn push_inputs(&mut self) {
        let mut errs = Vec::new();
        for i in 0..self.ports.len() {
            let p = &self.ports[i];
            if p.input && p.cur != p.pushed {
                let mut bv = BitVec::zero(p.width);
                for (k, &limb) in p.cur.iter().enumerate() {
                    for b in 0..64u32 {
                        let bit = k as u32 * 64 + b;
                        if bit < p.width && (limb >> b) & 1 != 0 {
                            bv.set_bit(bit, crate::bitvec::Bit::One);
                        }
                    }
                }
                let name = p.name.clone();
                let r = self.with_ctx(|it| it.set_input(&name, &bv));
                if let Err(e) = r {
                    errs.push(e);
                }
                let p = &mut self.ports[i];
                p.pushed = p.cur.clone();
            }
        }
        for e in errs {
            self.report(Err(e));
        }
    }

    fn pull_outputs(&mut self) {
        for i in 0..self.ports.len() {
            let name = self.ports[i].name.clone();
            if let Some(b) = self.it.get_top(&name) {
                let limbs = limbs_of(&b, self.ports[i].width);
                // A design may assign its own input (t_sched_ico_change_detect_input_assigned);
                // the C++ model's member then shows the design's value, so read it back, and do
                // not push that value again.
                if self.ports[i].input {
                    self.ports[i].pushed = limbs.clone();
                }
                self.ports[i].cur = limbs;
            }
        }
    }
}

impl VerilatedModel for InterpModel {
    const MODEL_NAME: &'static str = "TOP";
    const TIMING: bool = true;

    fn with_name(ctx: &ContextRef, name: &str) -> Self {
        let (d, opts, sched) = INSTALLED
            .with(|i| i.borrow().clone())
            .expect("InterpModel::install must be called before VerilatedModel::new");
        let m = InterpModel::create(ctx, name, d, opts);
        match sched {
            Some(s) => m.with_schedule(s),
            None => m,
        }
    }
    fn name(&self) -> &str {
        &self.name
    }
    fn model_name(&self) -> &str {
        "Vtop"
    }
    fn context(&self) -> &ContextRef {
        &self.ctx
    }
    fn eval_step(&mut self) {
        if self.ended {
            return;
        }
        self.push_inputs();
        let r = self.with_ctx(|it| it.eval());
        self.report(r);
        self.pull_outputs();
    }
    fn final_(&mut self) {
        if self.ended {
            return;
        }
        self.ended = true;
        let r = self.with_ctx(|it| it.finish_run());
        self.report(r);
        self.pull_outputs();
    }
    fn events_pending(&self) -> bool {
        self.it.events_pending()
    }
    fn next_time_slot(&self) -> u64 {
        self.it
            .next_time_slot()
            .expect("nextTimeSlot() with no event pending")
    }
}

impl PortAccess for InterpModel {
    fn ports() -> &'static [PortInfo] {
        LAST_PORTS.with(Cell::get)
    }
    fn port(&self, name: &str) -> Option<&[u64]> {
        self.ports
            .iter()
            .find(|p| p.name == name)
            .map(|p| p.cur.as_slice())
    }
    fn port_mut(&mut self, name: &str) -> Option<&mut [u64]> {
        self.ports
            .iter_mut()
            .find(|p| p.name == name)
            .map(|p| p.cur.as_mut_slice())
    }
    fn port_width(&self, name: &str) -> Option<u32> {
        self.ports.iter().find(|p| p.name == name).map(|p| p.width)
    }
}

//! Model state and `Model` hooks (generated).
use crate::*;

/// `V<top>___024root`.
#[repr(C)]
pub struct Root {
    pub __vm_did_init: bool,
    pub tb__DOT__clk: u8,
    pub tb__DOT__rst_n: u8,
    pub tb__DOT__cnt: u8,
    pub __Vtrigprevexpr___TOP__tb__DOT__clk__0: u8,
    pub __Vi: u32,
    pub __VstlTriggered: [u64; 1],
    pub __VicoTriggered: [u64; 1],
    pub __VactTriggered: [u64; 1],
    pub __VactTriggeredAcc: [u64; 1],
    pub __VnbaTriggered: [u64; 1],
    pub __VdlySched: timing::DelayScheduler,
}

impl Root {
    /// `V<top>::V<top>`: construct, set the time units and reset the variables.
    pub fn new(ctx: &mut Context) -> Box<Root> {
        ctx.set_time_unit(-12);
        ctx.set_time_precision(-12);
        let mut root = Box::new(Root {
            __vm_did_init: false,
            tb__DOT__clk: 0u8,
            tb__DOT__rst_n: 0u8,
            tb__DOT__cnt: 0u8,
            __Vtrigprevexpr___TOP__tb__DOT__clk__0: 0u8,
            __Vi: 0u32,
            __VstlTriggered: [0u64; 1],
            __VicoTriggered: [0u64; 1],
            __VactTriggered: [0u64; 1],
            __VactTriggeredAcc: [0u64; 1],
            __VnbaTriggered: [0u64; 1],
            __VdlySched: timing::DelayScheduler::new(),
        });
        _ctor_var_reset(&mut root, ctx);
        root
    }

    /// `eventsPending()`.
    pub fn events_pending(&self, ctx: &Context) -> bool {
        !self.__VdlySched.empty() && !ctx.got_finish
    }

    /// `nextTimeSlot()`.
    pub fn next_time_slot(&mut self, ctx: &mut Context) -> u64 {
        self.__VdlySched.next_time_slot(ctx)
    }

    /// `final()`: run the `$final` blocks.
    pub fn final_(&mut self, ctx: &mut Context) {
        ctx.executing_final = true;
        Model::eval_final(self, ctx);
        ctx.executing_final = false;
    }
}

impl Model for Root {
    fn did_init(&self) -> bool {
        self.__vm_did_init
    }

    fn set_did_init(&mut self, v: bool) {
        self.__vm_did_init = v;
    }

    fn eval_end(&mut self, _ctx: &mut Context) {
        self.__VdlySched.cleanup_forevered();
    }

    fn eval_static(&mut self, ctx: &mut Context) {
        _eval_static(self, ctx);
    }

    fn eval_initial(&mut self, ctx: &mut Context) {
        _eval_initial(self, ctx);
    }

    fn eval_sample(&mut self, ctx: &mut Context) {
        _eval_sample(self, ctx);
    }

    fn eval_stl(&mut self, ctx: &mut Context, first: bool) -> bool {
        _eval_stl(self, ctx, first as u8)
    }

    fn eval_ico(&mut self, ctx: &mut Context, first: bool) -> bool {
        _eval_ico(self, ctx, first as u8)
    }

    fn eval_act(&mut self, ctx: &mut Context) -> bool {
        _eval_act(self, ctx)
    }

    fn eval_inact(&mut self, ctx: &mut Context) -> bool {
        _eval_inact(self, ctx)
    }

    fn eval_nba(&mut self, ctx: &mut Context) -> bool {
        _eval_nba(self, ctx)
    }

    fn eval_obs(&mut self, ctx: &mut Context) -> bool {
        _eval_obs(self, ctx)
    }

    fn eval_react(&mut self, ctx: &mut Context) -> bool {
        _eval_react(self, ctx)
    }

    fn eval_postponed(&mut self, ctx: &mut Context) {
        _eval_postponed(self, ctx);
    }

    fn eval_final(&mut self, ctx: &mut Context) {
        _eval_final(self, ctx);
    }

}

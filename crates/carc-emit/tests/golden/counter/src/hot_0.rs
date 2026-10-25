//! Generated model functions.
use crate::*;

/// `_eval_initial` (COMMAND_LINE:0)
pub fn _eval_initial(root: &mut Root, ctx: &mut Context) {
    { let __rp = std::hint::black_box(&mut *root as *mut Root); let __cp = std::hint::black_box(&mut *ctx as *mut Context); timing::spawn(_eval_initial__TOP__Vtiming__0(__rp, __cp)); }
    { let __rp = std::hint::black_box(&mut *root as *mut Root); let __cp = std::hint::black_box(&mut *ctx as *mut Context); timing::spawn(_eval_initial__TOP__Vtiming__1(__rp, __cp)); }
}

/// `_eval_sample` (COMMAND_LINE:0)
pub fn _eval_sample(root: &mut Root, ctx: &mut Context) {
}

/// `_eval_ico` (COMMAND_LINE:0)
pub fn _eval_ico(root: &mut Root, ctx: &mut Context, firstIteration: u8) -> bool {
    root.__VicoTriggered[(0u32) as usize] = ((18446744073709551614u64 & root.__VicoTriggered[(0u32) as usize]) | ((((firstIteration) as u32)) as u64));
    return false;
}

/// `_eval_act` (COMMAND_LINE:0)
pub fn _eval_act(root: &mut Root, ctx: &mut Context) -> bool {
    let mut __VactExecute: u8 = 0u8;
    {
        root.__VactTriggered[(0u32) as usize] = ((((((root.__VdlySched.awaiting_current_time(&*ctx)) as u32) << 1u32) | (((root.tb__DOT__clk) as u32) & (!((root.__Vtrigprevexpr___TOP__tb__DOT__clk__0) as u32))))) as u64);
        root.__Vtrigprevexpr___TOP__tb__DOT__clk__0 = root.tb__DOT__clk;
    }
    _trigger_orInto__act_vec_vec(&mut root.__VactTriggered, &root.__VactTriggeredAcc);
    _trigger_orInto__act_vec_vec(&mut root.__VnbaTriggered, &root.__VactTriggered);
    __VactExecute = ((_trigger_anySet__act(&root.__VactTriggered)) as u8);
    if ((__VactExecute) != 0) {
        root.__VactTriggeredAcc.fill(0u64);
        {
            if (((0x2u64 & root.__VactTriggered[0])) != 0) {
                { let __rp = std::hint::black_box(&mut *root as *mut Root); let __cp = std::hint::black_box(&mut *ctx as *mut Context); unsafe { (*__rp).__VdlySched.resume(&mut *__cp); } }
            }
        }
    }
    return ((__VactExecute) != 0);
}

/// `_eval_inact` (COMMAND_LINE:0)
pub fn _eval_inact(root: &mut Root, ctx: &mut Context) -> bool {
    let mut __VinactExecute: u8 = 0u8;
    __VinactExecute = ((root.__VdlySched.awaiting_zero_delay()) as u8);
    if ((__VinactExecute) != 0) {
        ctx.fatal(FileLine::new("/root/carcilator/.claude/worktrees/p8-emit/crates/carc-emit/tests/designs/counter.sv", 1), "ZERODLY: Des ... omitted ...");
    }
    return ((__VinactExecute) != 0);
}

/// `_eval_nba` (COMMAND_LINE:0)
pub fn _eval_nba(root: &mut Root, ctx: &mut Context) -> bool {
    let mut __VnbaExecute: u8 = 0u8;
    __VnbaExecute = ((_trigger_anySet__act(&root.__VnbaTriggered)) as u8);
    if ((__VnbaExecute) != 0) {
        {
            if (((0x1u64 & root.__VnbaTriggered[0])) != 0) {
                {
                    root.tb__DOT__cnt = (((if ((((root.tb__DOT__rst_n) as u32)) != 0) { (255u32 & (1u32).wrapping_add(((root.tb__DOT__cnt) as u32))) } else { 0u32 })) as u8);
                }
            }
        }
        _trigger_clear__act(&mut root.__VnbaTriggered);
    }
    return ((__VnbaExecute) != 0);
}

/// `_eval_obs` (COMMAND_LINE:0)
pub fn _eval_obs(root: &mut Root, ctx: &mut Context) -> bool {
    return false;
}

/// `_eval_react` (COMMAND_LINE:0)
pub fn _eval_react(root: &mut Root, ctx: &mut Context) -> bool {
    return false;
}

/// `_eval_postponed` (COMMAND_LINE:0)
pub fn _eval_postponed(root: &mut Root, ctx: &mut Context) {
}

/// `_eval_initial__TOP__Vtiming__0` (tb.sv:1)
pub async fn _eval_initial__TOP__Vtiming__0(root_p: *mut Root, ctx_p: *mut Context) {
    loop {
        { let __d = { let root = unsafe { &mut *root_p }; let ctx = unsafe { &mut *ctx_p }; root.__VdlySched.delay(&*ctx, 5u64) }; __d.await; }
        { let root = unsafe { &mut *root_p }; let ctx = unsafe { &mut *ctx_p }; root.tb__DOT__clk = (((1u32 & (!((root.tb__DOT__clk) as u32)))) as u8); }
    }
}

/// `_eval_initial__TOP__Vtiming__1` (tb.sv:1)
pub async fn _eval_initial__TOP__Vtiming__1(root_p: *mut Root, ctx_p: *mut Context) {
    { let __d = { let root = unsafe { &mut *root_p }; let ctx = unsafe { &mut *ctx_p }; root.__VdlySched.delay(&*ctx, 12u64) }; __d.await; }
    { let root = unsafe { &mut *root_p }; let ctx = unsafe { &mut *ctx_p }; root.tb__DOT__rst_n = 1u8; }
    { let __d = { let root = unsafe { &mut *root_p }; let ctx = unsafe { &mut *ctx_p }; root.__VdlySched.delay(&*ctx, 100u64) }; __d.await; }
    { let root = unsafe { &mut *root_p }; let ctx = unsafe { &mut *ctx_p }; { let __w0 = [(root.tb__DOT__cnt) as u64]; fmt::display(ctx, &FmtSpec::from("cnt=%0d\n"), &[Arg::Int { bits: 8, signed: false, words: &__w0 }]); } }
    { let root = unsafe { &mut *root_p }; let ctx = unsafe { &mut *ctx_p }; ctx.finish(FileLine::new("tb.sv", 14)); }
}

/// `_trigger_anySet__ico` (COMMAND_LINE:0)
pub fn _trigger_anySet__ico(r#in: &[u64; 1]) -> bool {
    let mut n: u32 = 0u32;
    n = 0u32;
    loop {
        if (((*r#in)[(n) as usize]) != 0) {
            return true;
        }
        n = (1u32).wrapping_add(n);
        if !(1u32 > n) { break; }
    }
    return false;
}

/// `_trigger_anySet__act` (COMMAND_LINE:0)
pub fn _trigger_anySet__act(r#in: &[u64; 1]) -> bool {
    let mut n: u32 = 0u32;
    n = 0u32;
    loop {
        if (((*r#in)[(n) as usize]) != 0) {
            return true;
        }
        n = (1u32).wrapping_add(n);
        if !(1u32 > n) { break; }
    }
    return false;
}

/// `_trigger_orInto__act_vec_vec` (COMMAND_LINE:0)
pub fn _trigger_orInto__act_vec_vec(out: &mut [u64; 1], r#in: &[u64; 1]) {
    let mut n: u32 = 0u32;
    n = 0u32;
    loop {
        (*out)[(n) as usize] = ((*out)[(n) as usize] | (*r#in)[(n) as usize]);
        n = (1u32).wrapping_add(n);
        if !(0u32 >= n) { break; }
    }
}

/// `_trigger_clear__act` (COMMAND_LINE:0)
pub fn _trigger_clear__act(out: &mut [u64; 1]) {
    let mut n: u32 = 0u32;
    n = 0u32;
    loop {
        (*out)[(n) as usize] = 0u64;
        n = (1u32).wrapping_add(n);
        if !(1u32 > n) { break; }
    }
}

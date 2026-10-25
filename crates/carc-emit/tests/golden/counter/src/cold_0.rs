//! Generated model functions.
use crate::*;

/// `_eval_static` (COMMAND_LINE:0)
pub fn _eval_static(root: &mut Root, ctx: &mut Context) {
    {
        root.tb__DOT__clk = 0u8;
        root.tb__DOT__rst_n = 0u8;
    }
    root.__Vtrigprevexpr___TOP__tb__DOT__clk__0 = 0u8;
    loop {
        root.__VactTriggeredAcc[(root.__Vi) as usize] = root.__VactTriggered[(root.__Vi) as usize];
        root.__Vi = (1u32).wrapping_add(root.__Vi);
        if !(0u32 >= root.__Vi) { break; }
    }
}

/// `_eval_stl` (COMMAND_LINE:0)
pub fn _eval_stl(root: &mut Root, ctx: &mut Context, firstIteration: u8) -> bool {
    root.__VstlTriggered[(0u32) as usize] = ((18446744073709551614u64 & root.__VstlTriggered[(0u32) as usize]) | ((((firstIteration) as u32)) as u64));
    return false;
}

/// `_eval_final` (COMMAND_LINE:0)
pub fn _eval_final(root: &mut Root, ctx: &mut Context) {
}

/// `_trigger_anySet__stl` (COMMAND_LINE:0)
pub fn _trigger_anySet__stl(r#in: &[u64; 1]) -> bool {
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

/// `_ctor_var_reset` (tb.sv:1)
pub fn _ctor_var_reset(root: &mut Root, ctx: &mut Context) {
    // __VscopeHash = VL_MURMUR64_HASH(vlNamep) with an empty name
    let __VscopeHash: u64 = 0u64;
    root.tb__DOT__cnt = ctx.scoped_rand_reset_i(8, __VscopeHash, 9735159064345271568u64) as u8;
    root.__VstlTriggered[0] = 0;
    root.__VicoTriggered[0] = 0;
    root.__VactTriggered[0] = 0;
    root.__VactTriggeredAcc[0] = 0;
    root.__Vtrigprevexpr___TOP__tb__DOT__clk__0 = 0;
    root.__VnbaTriggered[0] = 0;
    root.__Vi = 0;
}

// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DPI module of the function-based example (rtl/scemi/tb_func.sv). The imports of `func_xactor.sv` are served here; the
//! exports of the transactor are called through `cx` inside the import that runs (Carcilator offers exports only there).

use scemi_carc::scemi::funcbus::{Exports, Val};

scemi_carc::scemi_dpi_core!(scemi_carc::func_hosts::setup);

/// The exports of `func_xactor`, as the glue sees them.
struct Ex<'a, 'b>(&'a mut crate::DpiCx<'b>);

impl Exports for Ex<'_, '_> {
    fn call(&mut self, name: &str, args: &[Val]) -> Option<Val> {
        match name {
            "xa_put" => Some(Val::Bit(self.0.xa_put(args[0].as_u32(), args[1].as_bool()))),
            "xa_credit" => {
                self.0.xa_credit(args[0].as_u32());
                None
            }
            other => panic!("SCEMI FUNC: no export `{other}` in this design"),
        }
    }
}

pub fn svc_register(cx: &mut crate::DpiCx<'_>, id: i32) {
    scemi_carc::func_glue::register(cx.scope(), id);
}

pub fn svc_poll(cx: &mut crate::DpiCx<'_>, t: u64) {
    let scope = cx.scope();
    scemi_carc::func_glue::poll(scope, t, &mut Ex(cx));
}

pub fn xa_result(cx: &mut crate::DpiCx<'_>, crc: u32, len: u32, sum: u32) {
    let scope = cx.scope();
    scemi_carc::func_glue::import_call(scope, "xa_result", &[Val::U32(crc), Val::U32(len), Val::U32(sum)], &mut Ex(cx));
}

pub fn xa_note(cx: &mut crate::DpiCx<'_>, x: u32) {
    let scope = cx.scope();
    scemi_carc::func_glue::import_call(scope, "xa_note", &[Val::U32(x)], &mut Ex(cx));
}

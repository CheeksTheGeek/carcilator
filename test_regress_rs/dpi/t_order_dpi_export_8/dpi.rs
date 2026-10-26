// Rust DPI module for t/t_order_dpi_export_8.v. SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0

pub fn call_set_x(cx: &mut crate::DpiCx<'_>, val: bool) {
    cx.set_x(val);
}

// Port of the C++ twin test_regress_rs/vpi/values/t_rsvpi_values.cpp: every kind of read and
// write a testbench does through VPI (formats, indexes, part selects, ranges, parameters,
// scope and variable iteration, inertial puts, value-change and timed callbacks), through the
// Rust API. The reference output is the twin built with the reference Verilator.
use crate::sim::{Scope, Var, Vecval};
use crate::{CbReason, Dut, Env, Format, Value, Vpi, WithVpi};
use carcilator_rt::ContextRef;
use std::cell::Cell;
use std::rc::Rc;

fn get(vpi: &Vpi<'_>, v: &Var, fmt: Format) -> String {
    match vpi.get(v, fmt) {
        Ok(Value::BinStr(s) | Value::OctStr(s) | Value::HexStr(s) | Value::DecStr(s)) => {
            format!("'{s}'")
        }
        Ok(Value::Str(b)) => format!("'{}'", String::from_utf8_lossy(&b)),
        Ok(Value::Int(i)) => i.to_string(),
        Ok(Value::Real(r)) => r.to_string(),
        Ok(Value::Scalar(b)) => i32::from(b).to_string(),
        Ok(Value::Vector(w)) => w
            .iter()
            .map(|e| format!("{:08x}/{:x}", e.aval, e.bval))
            .collect::<Vec<_>>()
            .join(" "),
        Ok(Value::Suppress) => String::new(),
        Err(e) => format!("error: {e}"),
    }
}

fn scopes(vpi: &Vpi<'_>, list: Vec<Scope>, out: &mut String, ind: &str) {
    for s in list {
        out.push_str(&format!("{ind}{} ({})\n", s.full_name, s.def_name));
        scopes(vpi, vpi.child_scopes(&s), out, &format!("{ind}  "));
    }
}

pub fn run<M: Dut>(env: &Env) -> i32 {
    let ctx = env.new_ctx();
    let mut topp = M::with_name(&ctx, "");
    topp.eval();
    let p = |ctx: &ContextRef, s: String| ctx.print(&s);
    let c = ctx.clone();

    topp.vpi(|vpi| {
        // scopes
        let mut out = String::new();
        scopes(vpi, vpi.top_scopes(), &mut out, "");
        p(&c, format!("scopes:\n{out}"));

        // variables of t, parameters, sizes and types
        let t = vpi.scope("t").expect("scope t");
        for v in vpi.vars(&t) {
            p(
                &c,
                format!(
                    "var {} size={} type={} signed={} scalar={}\n",
                    v.name(),
                    v.size(),
                    v.type_name(),
                    i32::from(v.is_signed()),
                    i32::from(v.is_scalar())
                ),
            );
        }
        for v in vpi.params(&t) {
            p(
                &c,
                format!(
                    "param {} = {} type={}\n",
                    v.name(),
                    get(vpi, &v, Format::Int),
                    v.type_name()
                ),
            );
        }

        // every readable format
        let r8 = vpi.var("t.r8").expect("r8");
        let s16 = vpi.var("t.s16").expect("s16");
        let wide = vpi.var("t.wide").expect("wide");
        let b1 = vpi.var("t.b1").expect("b1");
        let rl = vpi.var("t.rl").expect("rl");
        for (n, f) in [
            (1, Format::BinStr),
            (2, Format::OctStr),
            (4, Format::HexStr),
            (3, Format::DecStr),
            (6, Format::Int),
            (5, Format::Scalar),
            (9, Format::Vector),
        ] {
            p(&c, format!("r8 fmt{n} {}\n", get(vpi, &r8, f)));
        }
        let _ = vpi.put(&r8, &Value::text("Z"));
        p(&c, format!("r8 string put/get {}\n", get(vpi, &r8, Format::Str)));
        let _ = vpi.put(&r8, &Value::HexStr("a5".into()));
        p(
            &c,
            format!(
                "s16 int {} hex {} dec {}\n",
                get(vpi, &s16, Format::Int),
                get(vpi, &s16, Format::HexStr),
                get(vpi, &s16, Format::DecStr)
            ),
        );
        p(
            &c,
            format!(
                "wide hex {} bin-len {} vec {}\n",
                get(vpi, &wide, Format::HexStr),
                get(vpi, &wide, Format::BinStr).len(),
                get(vpi, &wide, Format::Vector)
            ),
        );
        p(
            &c,
            format!(
                "b1 scalar {} int {}\n",
                get(vpi, &b1, Format::Scalar),
                get(vpi, &b1, Format::Int)
            ),
        );
        p(&c, format!("rl real {}\n", get(vpi, &rl, Format::Real)));

        // ranges, indices, part selects
        for n in ["t.wide", "t.mem", "t.r8"] {
            let v = vpi.var(n).expect("var");
            let r: String = vpi
                .ranges(&v)
                .iter()
                .map(|(l, r)| format!(" [{l}:{r}]"))
                .collect();
            p(&c, format!("ranges {n}:{r}\n"));
        }
        let mem = vpi.var("t.mem").expect("mem");
        for e in vpi.elements(&mem) {
            p(
                &c,
                format!(
                    "mem elem {} = {}\n",
                    e.full_name(),
                    get(vpi, &e, Format::HexStr)
                ),
            );
        }
        let by_name = vpi.var("t.mem[2]").expect("mem[2]");
        let by_index = vpi.index(&mem, 3).expect("mem index 3");
        p(
            &c,
            format!(
                "mem[2] {} via index {}\n",
                get(vpi, &by_name, Format::HexStr),
                get(vpi, &by_index, Format::HexStr)
            ),
        );
        let hi = vpi.var("t.r8[7:4]").expect("r8[7:4]");
        let lo = vpi.var("t.r8[0]").expect("r8[0]");
        p(
            &c,
            format!(
                "r8[7:4] {} r8[0] {}\n",
                get(vpi, &hi, Format::HexStr),
                get(vpi, &lo, Format::BinStr)
            ),
        );
        let ws = vpi.var("t.wide[67:60]").expect("wide[67:60]");
        p(&c, format!("wide[67:60] {}\n", get(vpi, &ws, Format::HexStr)));
        p(
            &c,
            format!(
                "missing {} bad index {}\n",
                i32::from(vpi.var("t.nope").is_some()),
                i32::from(vpi.var("t.mem[9]").is_some())
            ),
        );
        // writes
        let _ = vpi.put(&r8, &Value::Int(0x3c));
        p(
            &c,
            format!(
                "after int put: {} need={}\n",
                get(vpi, &r8, Format::HexStr),
                i32::from(vpi.eval_needed())
            ),
        );
        vpi.clear_eval_needed();
        for (label, v) in [
            ("hex", Value::HexStr("f0".into())),
            ("bin", Value::BinStr("1010_0101".into())),
            ("dec", Value::DecStr("77".into())),
        ] {
            let _ = vpi.put(&r8, &v);
            p(&c, format!("after {label} put: {}\n", get(vpi, &r8, Format::HexStr)));
        }
        let _ = vpi.put(
            &wide,
            &Value::Vector(vec![
                Vecval { aval: 0x89ab_cdef, bval: 0 },
                Vecval { aval: 0x0123_4567, bval: 0 },
                Vecval { aval: 0x3f, bval: 0 },
            ]),
        );
        p(&c, format!("after vec put: {}\n", get(vpi, &wide, Format::HexStr)));
        let _ = vpi.put(&by_name, &Value::Int(0xd));
        p(&c, format!("mem[2] after put {}\n", get(vpi, &by_name, Format::HexStr)));
        let _ = vpi.put(&hi, &Value::Int(0x9));
        p(&c, format!("r8 after part put {}\n", get(vpi, &r8, Format::HexStr)));
        let _ = vpi.put(&rl, &Value::Real(2.25));
        p(&c, format!("rl after put {}\n", get(vpi, &rl, Format::Real)));
        let _ = vpi.put(&s16, &Value::Int(-7));
        p(&c, format!("s16 after put {}\n", get(vpi, &s16, Format::Int)));
        // inertial: held until doInertialPuts
        let _ = vpi.put_inertial(&r8, &Value::Int(0x11));
        let held = get(vpi, &r8, Format::HexStr);
        vpi.do_inertial_puts();
        p(
            &c,
            format!("inertial held: {held} applied: {}\n", get(vpi, &r8, Format::HexStr)),
        );
    })
    .expect("model built with --vpi");
    topp.eval();

    // force and release
    topp.vpi(|vpi| {
        let r8 = vpi.var("t.r8").expect("r8");
        let _ = vpi.force(&r8, &Value::Int(0x77));
        ctx.print(&format!("forced: {}", get(vpi, &r8, Format::HexStr)));
    });
    topp.eval();
    topp.vpi(|vpi| {
        let r8 = vpi.var("t.r8").expect("r8");
        ctx.print(&format!(" after eval: {}", get(vpi, &r8, Format::HexStr)));
        let _ = vpi.release(&r8);
    });
    topp.eval();
    topp.vpi(|vpi| {
        let r8 = vpi.var("t.r8").expect("r8");
        ctx.print(&format!(" released: {}\n", get(vpi, &r8, Format::HexStr)));
    });

    // callbacks
    let changes = Rc::new(Cell::new(0u32));
    let vcb = topp
        .vpi(|vpi| {
            let cnt = vpi.var("t.cnt").expect("cnt");
            let (c1, ch) = (ctx.clone(), changes.clone());
            let id = vpi.on_value_change(&cnt, move |vpi, ev| {
                let v = ev.var.as_ref().expect("value change has its variable");
                c1.print(&format!(
                    "cb cnt={} at {}\n",
                    get(vpi, v, Format::HexStr),
                    vpi.time()
                ));
                ch.set(ch.get() + 1);
            });
            let c2 = ctx.clone();
            vpi.after_delay(5, move |vpi, _| {
                c2.print(&format!("timed cb at {}\n", vpi.time()));
            });
            c2_print_deadline(&ctx, vpi);
            id
        })
        .flatten();
    let mut vcb = vcb;

    topp.set_bool("clk", false);
    while !ctx.got_finish() && ctx.time() < 100 {
        ctx.time_inc(1);
        let clk = topp.get_bool("clk");
        topp.set_bool("clk", !clk);
        topp.eval();
        topp.vpi(|vpi| {
            vpi.call_value_cbs();
            vpi.call_timed_cbs();
            if changes.get() == 3
                && let Some(id) = vcb.take()
            {
                vpi.remove_cb(id);
                ctx.print(&format!("removed value cb at {}\n", ctx.time()));
            }
        });
    }
    topp.final_();
    0
}

fn c2_print_deadline(ctx: &ContextRef, vpi: &Vpi<'_>) {
    ctx.print(&format!(
        "deadline {} has timed {}\n",
        vpi.next_deadline().map_or(-1, |t| t as i64),
        i32::from(vpi.has_cbs(CbReason::AfterDelay))
    ));
}

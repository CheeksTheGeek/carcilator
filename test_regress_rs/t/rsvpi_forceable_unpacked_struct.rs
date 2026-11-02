// Port of t/t_vpi_forceable_unpacked_struct.cpp (the VPI library) run under the `--binary --vpi`
// main: iterate the members of an unpacked struct (including a nested one), check sizes, and
// put/get an integer through every member.
use crate::vpi_main::generated_main;
use crate::{Check, Dut, Env, Format, Value, Vpi, CbReason};
use std::collections::HashSet;
use std::rc::Rc;

const FILE: &str = "t_vpi_forceable_unpacked_struct.cpp";

fn get_value(vpi: &Vpi<'_>, v: &crate::sim::Var) -> i32 {
    match vpi.get(v, Format::Int) {
        Ok(Value::Int(i)) => i,
        _ => 0,
    }
}

fn member_names(vpi: &Vpi<'_>, st: &crate::sim::Var) -> HashSet<String> {
    vpi.members(st).iter().map(crate::sim::Var::full_name).collect()
}

fn mon_check(check: &Check, vpi: &mut Vpi<'_>) -> bool {
    let forceable_response = vpi.var("t.forceable_response");
    check.nz(FILE, 52, forceable_response.is_some());
    let Some(forceable_response) = forceable_response else {
        return true;
    };
    if check.errors() != 0 {
        return true;
    }
    let discoverable_by_iterate = member_names(vpi, &forceable_response);
    let expected: HashSet<String> = [
        "t.forceable_response.a",
        "t.forceable_response.b",
        "t.forceable_response.nested",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    check.check(
        FILE,
        65,
        discoverable_by_iterate.len(),
        expected.len(),
        discoverable_by_iterate == expected,
    );

    let a = vpi.var("t.forceable_response.a");
    let b = vpi.var("t.forceable_response.b");
    let nested = vpi.var("t.forceable_response.nested");
    let c = vpi.var("t.forceable_response.nested.c");
    for h in [&a, &b, &nested, &c] {
        check.nz(FILE, 76, h.is_some());
    }
    let (Some(a), Some(b), Some(nested), Some(c)) = (a, b, nested, c) else {
        return true;
    };
    if check.errors() != 0 {
        return true;
    }
    let nested_members = member_names(vpi, &nested);
    let expected_nested: HashSet<String> =
        ["t.forceable_response.nested.c".to_owned()].into_iter().collect();
    check.check(
        FILE,
        93,
        nested_members.len(),
        expected_nested.len(),
        nested_members == expected_nested,
    );
    check.eq(FILE, 96, a.size(), 32);
    check.eq(FILE, 97, b.size(), 16);
    check.eq(FILE, 98, c.size(), 8);

    for (v, n) in [(&a, 11), (&b, 22), (&c, 33)] {
        let _ = vpi.put(v, &Value::Int(n));
    }
    check.eq(FILE, 104, get_value(vpi, &a), 11);
    check.eq(FILE, 105, get_value(vpi, &b), 22);
    check.eq(FILE, 106, get_value(vpi, &c), 33);
    check.errors() != 0
}

pub fn run<M: Dut>(env: &Env) -> i32 {
    let ctx = env.new_ctx();
    let check = Rc::new(Check::new(&ctx));
    generated_main::<M>(env, true, move |vpi| {
        // vpi_compat_bootstrap: a start-of-simulation callback runs the check.
        let c = check.clone();
        vpi.on(CbReason::StartOfSimulation, move |vpi, _| {
            if mon_check(&c, vpi) {
                // vpi_control(vpiStop)
                vpi.stop(FILE, 112);
            }
        });
    })
}

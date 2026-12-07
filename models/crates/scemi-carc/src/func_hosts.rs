// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The host program of the function-based example (`rtl/scemi/tb_func.sv`): a host thread that streams messages to the two
//! transactors with calls of the exported function `xa_put` (retrying while it answers 0, the transactor's FIFO is full), receives
//! the results in the handler of the imported function `xa_result` (which answers with the export `xa_credit`, the second level of
//! nesting) and keeps its per scope state in the user data of the scope (`svPutUserData` / `svGetUserData`).
//!
//! Plusargs: `+SCEMI_N=<messages>` (default 20), `+SCEMI_SEED=<n>`, `+SCEMI_FUNC_FAULT=<name>` a misuse the checker must report by its
//! rule: `scope_early` (SCEMI-F-SCOPE-EARLY: svGetScopeFromName before elaboration is complete), `task_ctx` (SCEMI-F-TASK-CTX: an
//! exported task called from the C side). `+SCEMI_DEEP=1` (read by the transactor) makes xa_put call an import: SCEMI-F-NEST.
//!
//! Output: `SCEMI FUNC E2E PASS n=<n> words=<w> calls=<c>` or `SCEMI FUNC E2E FAIL <why>`.

use crate::glue;
use crate::hosts::{expected, messages_max};
use scemi::funcbus::{FuncBus, Val};
use scemi::host::{Cosim, HostCtx};

const KEY: usize = 0x5ce1;

fn plusarg(name: &str) -> Option<String> {
    let key = format!("+{name}=");
    std::env::args().find_map(|a| a.strip_prefix(&key).map(str::to_string))
}

#[derive(Default)]
struct ScopeState {
    results: Vec<(u32, u32, u32)>,
    credits: u32,
}

fn host_main(ctx: &HostCtx) {
    let bus = FuncBus::global();
    let n = plusarg("SCEMI_N").and_then(|v| v.parse().ok()).unwrap_or(20usize);
    let seed = plusarg("SCEMI_SEED").and_then(|v| v.parse().ok()).unwrap_or(1u64);
    let fault = plusarg("SCEMI_FUNC_FAULT").unwrap_or_default();
    // the scopes of the two transactors (the registration import ran at elaboration)
    let scopes: Vec<(&str, scemi::func::Scope)> = ["tb.xa", "tb.xb"].iter().map(|n| (*n, bus.scope_from_name(n).unwrap_or_else(|| panic!("no scope {n}")))).collect();
    for (_, s) in &scopes {
        bus.put_user_data(*s, KEY, ScopeState::default());
    }
    assert_eq!(bus.name_from_scope(scopes[0].1).as_deref(), Some("tb.xa"));
    if fault == "task_ctx" {
        bus.call_export_task("tb.xa", "xa_task");
    }
    // the imported function: store the result in the scope's user data, answer with the export xa_credit (import -> export)
    let b2 = std::sync::Arc::clone(&bus);
    bus.register_import("xa_result", move |scope, args, ex| {
        let sc = b2.scope_from_name(scope).expect("scope of the calling import");
        b2.with_user_data::<ScopeState, _>(sc, KEY, |st| {
            st.results.push((args[0].as_u32(), args[1].as_u32(), args[2].as_u32()));
            st.credits += 1;
        });
        ex.call("xa_credit", &[Val::U32(1)]);
        None
    });
    bus.register_import("xa_note", |_, _, _| None);

    let msgs = messages_max(n, seed, 37);
    let mut sent: [Vec<usize>; 2] = [Vec::new(), Vec::new()];
    let mut calls = 0u64;
    let mut words = 0usize;
    for (k, m) in msgs.iter().enumerate() {
        let which = k % 2;
        sent[which].push(k);
        for (i, w) in m.iter().enumerate() {
            let last = i + 1 == m.len();
            loop {
                calls += 1;
                match bus.call_export(ctx, scopes[which].0, "xa_put", vec![Val::U32(*w), Val::Bit(last)]) {
                    Some(Val::Bit(true)) => break,
                    Some(Val::Bit(false)) => {}
                    other => panic!("xa_put returned {other:?}"),
                }
            }
            words += 1;
        }
    }
    // wait for the results
    let total = |bus: &FuncBus| -> usize { scopes.iter().map(|(_, s)| bus.with_user_data::<ScopeState, _>(*s, KEY, |st| st.results.len()).unwrap_or(0)).sum() };
    let mut guard = 0;
    while total(&bus) < n {
        ctx.sleep_ps(10_000);
        guard += 1;
        assert!(guard < 1_000_000, "results did not arrive");
    }
    for (which, (name, s)) in scopes.iter().enumerate() {
        let (res, credits) = bus.with_user_data::<ScopeState, _>(*s, KEY, |st| (st.results.clone(), st.credits)).unwrap();
        let want: Vec<(u32, u32, u32)> = sent[which].iter().map(|k| expected(&msgs[*k])).collect();
        if res != want {
            let bad = res.iter().zip(&want).position(|(a, b)| a != b).unwrap_or(0);
            println!("SCEMI FUNC E2E FAIL {name}: result {bad} is {:?}, expected {:?}", res.get(bad), want.get(bad));
            glue::host_done();
            return;
        }
        if credits as usize != want.len() {
            println!("SCEMI FUNC E2E FAIL {name}: {credits} credits for {} results", want.len());
            glue::host_done();
            return;
        }
    }
    println!("SCEMI FUNC E2E PASS n={n} words={words} calls={calls}");
    glue::host_done();
}

/// The setup function of the function-based example testbench (`scemi_carc::scemi_dpi_core!(scemi_carc::func_hosts::setup)`).
pub fn setup(cosim: &mut Cosim) {
    glue::expect_hosts(1);
    let bus = FuncBus::global();
    if plusarg("SCEMI_FUNC_FAULT").as_deref() == Some("scope_early") {
        // before the end of elaboration: no scope function may be called yet (5.6.2.4 note)
        let _ = bus.scope_from_name("tb.xa");
    }
    glue::at_start(|_| FuncBus::global().elaboration_done());
    cosim.spawn("func", host_main);
}

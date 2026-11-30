// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The function-based interface rules (`SCEMI-F-*`): the DPI subset of Table 5.3 on real SV declarations (the declarations of the
//! standard's own examples are the clean twins), the SV-Connect pairing rules, scope utilities and the call chain.

use scemi::func::*;
use scemi::rules::FuncRule;

fn ids(src: &str) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = lint_sv(src).into_iter().map(|(_, r, _)| r.id()).collect();
    v.sort_unstable();
    v.dedup();
    v
}

#[test]
fn the_declarations_of_the_standards_examples_are_in_the_subset() {
    // 4.7.3, 4.7.9, 5.6.1.3.2, 5.6.1.3.3 (the DPI return type cannot be a packed vector: shortint unsigned for PortID)
    let src = r#"
        import "DPI-C" function shortint unsigned PortID(input bit [47:0] destAddr);
        import "DPI-C" context MyCFunc = function integer MapID(int portID);
        import "DPI-C" function void identifyMyself(input string myId);
        typedef struct packed { byte unsigned idNum; int unsigned value; } TransactionType;
        import "DPI-C" function void receiveTransaction(output TransactionType transactionOut);
        import "DPI-C" function void passArray(input bit [2:3][1:2][3:0] arrayIn);
        export "DPI-C" function configQuery;
        function bit [7:0] configQuery;
            input enableParity;
            begin configQuery = 0; end
        endfunction
        export "DPI-C" function passTransaction;
        function void passTransaction( input TransactionType transactionIn );
        endfunction
    "#;
    assert_eq!(ids(src), Vec::<&str>::new());
    let decls = parse_sv_decls(src);
    assert_eq!(decls.len(), 7);
    let p = decls.iter().find(|d| d.name == "PortID").unwrap();
    assert_eq!(p.ret, DpiType::ShortInt { unsigned: true });
    assert_eq!(p.args[0].ty, DpiType::BitVec { width: 48 });
    let m = decls.iter().find(|d| d.name == "MapID").unwrap();
    assert_eq!((m.c_name.as_str(), m.context), ("MyCFunc", true));
    let t = decls.iter().find(|d| d.name == "receiveTransaction").unwrap();
    assert_eq!(t.args[0].ty, DpiType::PackedStruct { width: 40, four_state: false });
    assert_eq!(t.args[0].dir, ArgDir::Output);
    let a = decls.iter().find(|d| d.name == "passArray").unwrap();
    assert_eq!(a.args[0].ty, DpiType::BitVec { width: 16 }, "2*2*4 bits, linearised");
    let q = decls.iter().find(|d| d.name == "configQuery").unwrap();
    assert_eq!((q.side, q.ret.clone()), (Side::Export, DpiType::BitVec { width: 8 }));
    let x = decls.iter().find(|d| d.name == "passTransaction").unwrap();
    assert_eq!(x.args[0].ty, DpiType::PackedStruct { width: 40, four_state: false });
}

#[test]
fn type_rule() {
    assert_eq!(ids(r#"import "DPI-C" function real f(input int a);"#), ["SCEMI-F-TYPE"]);
    assert_eq!(ids(r#"import "DPI-C" function void f(input real a);"#), ["SCEMI-F-TYPE"]);
    assert_eq!(ids(r#"import "DPI-C" function void f(input logic a);"#), ["SCEMI-F-TYPE"]);
    assert_eq!(ids(r#"import "DPI-C" function chandle f(input int a);"#), ["SCEMI-F-TYPE"]);
    // an unpacked array argument is not in Table 5.3 (the 5.6.1.4 example declares one: the text of the table governs)
    assert_eq!(ids(r#"import "DPI-C" function void f(output bit [15:0] a [1:10]);"#), ["SCEMI-F-TYPE"]);
    // an argument without a name is a type, not an implicit scalar
    assert_eq!(ids(r#"import "DPI-C" function void f(input real);"#), ["SCEMI-F-TYPE"]);
    assert_eq!(ids(r#"import "DPI-C" function void f(input chandle);"#), ["SCEMI-F-TYPE"]);
    assert_eq!(ids(r#"import "DPI-C" function void f(real);"#), ["SCEMI-F-TYPE"]);
    // clean twins
    assert!(ids(r#"import "DPI-C" function void f(input bit [15:0] a, output logic [31:0] b, input byte unsigned c, input longint d);"#).is_empty());
}

#[test]
fn string_rule() {
    assert!(ids(r#"import "DPI-C" function void f(input string s);"#).is_empty());
    let src = r#"
        export "DPI-C" function g;
        function void g(input string s); endfunction
    "#;
    assert_eq!(ids(src), ["SCEMI-F-STR-DIR"]);
    assert_eq!(ids(r#"import "DPI-C" function void f(output string s);"#), ["SCEMI-F-STR-DIR"]);
    assert_eq!(ids(r#"import "DPI-C" function string f(input int a);"#), ["SCEMI-F-STR-DIR"]);
}

#[test]
fn comments_are_skipped() {
    let src = r#"
        // import "DPI-C" function void bad(input real a);
        /* import "DPI-C" function void bad2(input real a); */
        import "DPI-C" function void good(input int a);
    "#;
    assert_eq!(parse_sv_decls(src).len(), 1);
    assert!(ids(src).is_empty());
}

fn sig_in(name: &str, args: Vec<Arg>, ret: DpiType) -> Signature {
    Signature::import(name, Kind::Function, ret, args)
}

#[test]
fn pairing_rules() {
    // 5.6.3.2.1 / 5.6.3.2.2: xyz_master_configure and svc_xyz_master_configure
    let hdl = Signature::export("xyz_master_configure", Kind::Function, DpiType::Bit, vec![arg("val", ArgDir::Input, DpiType::Int { unsigned: true })]);
    let hvl = sig_in(
        "svc_xyz_master_configure",
        vec![arg("scope", ArgDir::Input, DpiType::Chandle), arg("val", ArgDir::Input, DpiType::Int { unsigned: true })],
        DpiType::Bit,
    );
    assert!(check_pair(&hdl, &hvl, "svc_").is_empty());
    // wrong prefix
    let mut bad = hvl.clone();
    bad.name = "xyz_master_configure".into();
    let r: Vec<_> = check_pair(&hdl, &bad, "svc_").into_iter().map(|x| x.0.id()).collect();
    assert_eq!(r, ["SCEMI-F-PAIR-NAME"]);
    // the same declaration is right with the empty prefix
    assert!(check_pair(&hdl, &bad, "").is_empty());
    // return type differs
    let mut bad = hvl.clone();
    bad.ret = DpiType::Int { unsigned: false };
    let r: Vec<_> = check_pair(&hdl, &bad, "svc_").into_iter().map(|x| x.0.id()).collect();
    assert_eq!(r, ["SCEMI-F-PAIR-RET"]);
    // no leading chandle, argument type changed, order changed
    let mut bad = hvl.clone();
    bad.args.remove(0);
    assert_eq!(check_pair(&hdl, &bad, "svc_").into_iter().map(|x| x.0.id()).collect::<Vec<_>>(), ["SCEMI-F-PAIR-ARGS"]);
    let mut bad = hvl.clone();
    bad.args[1].ty = DpiType::Int { unsigned: false };
    assert_eq!(check_pair(&hdl, &bad, "svc_").into_iter().map(|x| x.0.id()).collect::<Vec<_>>(), ["SCEMI-F-PAIR-ARGS"]);
    // tasks are not allowed
    let mut task = hdl.clone();
    task.kind = Kind::Task;
    assert!(check_pair(&task, &hvl, "svc_").iter().any(|x| x.0 == FuncRule::FuncOnly));
}

#[test]
fn scope_utilities_and_user_data() {
    let mut s = ScopeTable::new();
    let a = s.define("top.tb.a");
    let b = s.define("top.tb.b");
    assert_ne!(a, b);
    assert_eq!(s.define("top.tb.a"), a);
    // before the end of elaboration the scope functions are an error (5.6.2.4)
    assert!(s.get_scope_from_name("top.tb.a").is_some());
    assert_eq!(s.violations().ids(), ["SCEMI-F-SCOPE-EARLY"]);
    s.take_violations();
    s.elaboration_done();
    assert_eq!(s.get_scope_from_name("top.tb.b"), Some(b));
    assert_eq!(s.get_scope_from_name("top.tb.zzz"), None);
    assert_eq!(s.get_name_from_scope(a), Some("top.tb.a"));
    assert_eq!(s.get_scope(), None);
    assert_eq!(s.set_scope(b), None);
    assert_eq!(s.get_scope(), Some(b));
    assert_eq!(s.set_scope(a), Some(b));
    // user data: per scope and key
    s.put_user_data(a, 1, String::from("model of a"));
    s.put_user_data(b, 1, String::from("model of b"));
    s.put_user_data(a, 2, 77u32);
    assert_eq!(s.get_user_data::<String>(a, 1).map(|x| x.clone()), Some("model of a".to_string()));
    assert_eq!(s.get_user_data::<String>(b, 1).map(|x| x.clone()), Some("model of b".to_string()));
    assert_eq!(s.get_user_data::<u32>(a, 2).map(|x| *x), Some(77));
    assert!(s.get_user_data::<u32>(a, 3).is_none(), "another key");
    assert!(s.get_user_data::<u32>(b, 2).is_none(), "another scope");
    assert!(s.get_user_data::<u64>(a, 2).is_none(), "another type");
    assert!(s.violations().is_empty());
}

#[test]
fn nesting_rule() {
    let mut t = CallTracker::new();
    // HDL calls an import, which calls an export: two levels (supported)
    t.enter_import("ServiceTick", Kind::Function, true, 100);
    t.enter_export("SetParityGetConfig", Kind::Function, 100);
    t.exit_export();
    t.exit_import(100);
    assert!(t.violations().is_empty());
    assert_eq!(t.max_depth(), 2);
    // the export calls an import again: three levels (undefined)
    t.enter_import("ServiceTick", Kind::Function, true, 200);
    t.enter_export("SetParityGetConfig", Kind::Function, 200);
    t.enter_import("Log", Kind::Function, true, 200);
    t.exit_import(200);
    t.exit_export();
    t.exit_import(200);
    assert_eq!(t.violations().ids(), ["SCEMI-F-NEST"]);
    assert_eq!(t.max_depth(), 3);
}

#[test]
fn task_rules() {
    // an exported task inside a context import chain is fine
    let mut t = CallTracker::new();
    t.enter_import("imp_task", Kind::Task, true, 50);
    t.enter_export("exp_task", Kind::Task, 50);
    t.exit_export();
    t.exit_import(50);
    assert!(t.violations().is_empty());
    // outside any import chain, or inside a non-context one: error (5.6.2.1)
    let mut t = CallTracker::new();
    t.enter_export("exp_task", Kind::Task, 60);
    t.exit_export();
    assert_eq!(t.violations().ids(), ["SCEMI-F-TASK-CTX"]);
    let mut t = CallTracker::new();
    t.enter_import("plain", Kind::Task, false, 70);
    t.enter_export("exp_task", Kind::Task, 70);
    assert_eq!(t.violations().ids(), ["SCEMI-F-TASK-CTX"]);
    // an exported function needs no context (4.10 extends its scope of calling)
    let mut t = CallTracker::new();
    t.enter_export("exp_fn", Kind::Function, 80);
    t.exit_export();
    assert!(t.violations().is_empty());
    // an imported task that takes time
    let mut t = CallTracker::new();
    t.enter_import("slow_task", Kind::Task, true, 1000);
    t.exit_import(1500);
    assert_eq!(t.violations().ids(), ["SCEMI-F-TASK-TIME"]);
    let mut t = CallTracker::new();
    t.enter_import("slow_task", Kind::Task, true, 1000);
    t.exit_import(1000);
    assert!(t.violations().is_empty());
}

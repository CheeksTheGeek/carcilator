// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
use carc_ast::*;
use carc_util::FileLineId;
use std::collections::HashMap;

type Golden = (usize, Vec<(u16, String)>, HashMap<String, (u16, u16)>);

fn golden() -> Golden {
    let text = include_str!("vntype_golden.txt");
    let mut num = 0;
    let mut leaves = Vec::new();
    let mut groups = HashMap::new();
    for l in text.lines().filter(|l| !l.starts_with('#')) {
        let w: Vec<&str> = l.split_whitespace().collect();
        match w[0] {
            "num_types" => num = w[1].parse().unwrap(),
            "leaf" => leaves.push((w[1].parse().unwrap(), w[2].to_string())),
            "group" => {
                groups.insert(
                    w[1].to_string(),
                    (w[2].parse().unwrap(), w[3].parse().unwrap()),
                );
            }
            _ => panic!("bad golden line {l}"),
        }
    }
    (num, leaves, groups)
}

#[test]
fn spec_counts() {
    assert_eq!(NUM_KINDS, 496, "concrete kinds");
    assert_eq!(NodeKind::ALL.len(), 497, "496 + Deleted");
    assert_eq!(NODE_INFO.len(), 497);
    // 38 abstract classes plus the root `Node`.
    assert_eq!(NUM_GROUPS, 39);
    assert_eq!(
        GROUP_INFO.len() - 1,
        38,
        "abstract kinds excluding the root"
    );
    assert_eq!(NodeKind::Deleted as usize, 496);
}

#[test]
fn group_ranges() {
    assert!(NodeKind::Add.is_node_expr());
    assert!(!NodeKind::Var.is_node_expr());
    assert!(NodeKind::Add.is_node_bi_com_asv());
    assert!(NodeKind::Add.is_node_biop());
    assert!(!NodeKind::Add.is_node_stmt());
    assert!(NodeKind::Var.is_node());
    assert!(!NodeKind::Deleted.is_node());
    assert!(NodeKind::BasicDType.is_node_d_type());
    assert!(NodeKind::Add.is_group(Group::NodeExpr));
}

#[test]
fn group_ranges_agree_with_hierarchy() {
    // Walking `parent` links from every leaf must agree with the range predicates.
    for info in NODE_INFO.iter().take(NUM_KINDS) {
        let mut chain = std::collections::HashSet::new();
        let mut g = Some(info.parent);
        while let Some(x) = g {
            chain.insert(x);
            g = x.info().parent;
        }
        for grp in Group::ALL {
            assert_eq!(
                info.kind.is_group(grp),
                chain.contains(&grp),
                "{} in {}",
                info.name,
                grp.info().name
            );
        }
    }
}

#[test]
fn arity_var() {
    let i = NodeKind::Var.info();
    assert_eq!(
        i.op_arity,
        [
            Arity::Optional,
            Arity::Optional,
            Arity::Optional,
            Arity::List
        ]
    );
    assert_eq!(i.op_names, ["childDTypep", "delayp", "valuep", "attrsp"]);
    assert_eq!(i.op_types[0], "NodeDType");
    assert_eq!(i.op_types[2], "NodeExpr|NodeDType");
    assert_eq!(i.parent, Group::Node);
}

#[test]
fn inherited_ops_and_aliases() {
    let add = NodeKind::Add.info();
    assert_eq!(
        add.op_arity,
        [
            Arity::Required,
            Arity::Required,
            Arity::Unused,
            Arity::Unused
        ]
    );
    assert_eq!(add.op_names[..2], ["lhsp", "rhsp"]);
    // NodeSel renames op1/op2 of NodeBiop; leaves inherit the alias.
    assert_eq!(NodeKind::ArraySel.info().op_names[..2], ["fromp", "bitp"]);
    assert_eq!(NodeKind::Sel.info().op_names[..2], ["fromp", "lsbp"]);
    assert_eq!(NodeKind::Cond.info().op_arity[2], Arity::Required);
}

#[test]
fn kind_order_matches_astgen() {
    let (num, leaves, _) = golden();
    assert_eq!(num, NUM_KINDS);
    assert_eq!(leaves.len(), NUM_KINDS);
    for (id, name) in &leaves {
        let k = NodeKind::from_u16(*id).unwrap();
        assert_eq!(k.name(), name, "kind {id}");
        assert_eq!(k as u16, *id);
        assert_eq!(k.info().kind, k);
    }
}

#[test]
fn group_bounds_match_astgen() {
    let (_, _, groups) = golden();
    assert_eq!(groups.len(), NUM_GROUPS);
    for gi in GROUP_INFO.iter() {
        let &(first, last) = groups
            .get(gi.name)
            .unwrap_or_else(|| panic!("no golden group {}", gi.name));
        assert_eq!((gi.first, gi.last), (first, last), "{}", gi.name);
    }
}

#[test]
fn traceability_and_members() {
    for info in NODE_INFO.iter().take(NUM_KINDS) {
        assert!(
            info.header.starts_with("V3AstNode") && info.line > 0,
            "{}",
            info.name
        );
        for f in info.fields {
            assert!(
                !f.cpp_type.is_empty() && !f.rust_type.is_empty(),
                "{}.{}",
                info.name,
                f.name
            );
        }
    }
    let var = NodeKind::Var.info();
    assert_eq!(var.header, "V3AstNodeOther.h");
    let vt = var.fields.iter().find(|f| f.name == "varType").unwrap();
    assert_eq!((vt.rust_type, vt.cpp_type), ("VVarType", "VVarType"));
    // bit-fields keep their width in the C++ type
    let ansi = var.fields.iter().find(|f| f.name == "ansi").unwrap();
    assert_eq!((ansi.rust_type, ansi.cpp_type), ("bool", "bool : 1"));
    // inherited members precede own ones: NodeDType.width is first for BasicDType
    assert_eq!(NodeKind::BasicDType.info().fields[0].name, "width");
    let sens = var.ptrs.iter().find(|p| p.name == "sensIfacep").unwrap();
    assert_eq!((sens.arity, sens.ty), (Arity::Optional, "Iface"));
    assert!(NodeKind::Add.info().make_dfg_vertex);
    assert!(!NodeKind::Var.info().make_dfg_vertex);
}

#[test]
fn header_lines_match_reference_when_present() {
    let dir = "/root/verilator-og-reference/src";
    if !std::path::Path::new(dir).is_dir() {
        return;
    }
    let mut cache: HashMap<&str, Vec<String>> = HashMap::new();
    for info in NODE_INFO
        .iter()
        .take(NUM_KINDS)
        .map(|i| (i.name, i.header, i.line))
    {
        let lines = cache.entry(info.1).or_insert_with(|| {
            std::fs::read_to_string(format!("{dir}/{}", info.1))
                .unwrap()
                .lines()
                .map(String::from)
                .collect()
        });
        let l = &lines[info.2 as usize - 1];
        assert!(
            l.contains(&format!("Ast{} ", info.0)),
            "{}:{} is {l:?}",
            info.1,
            info.2
        );
    }
}

#[test]
fn payload_structs() {
    let v = VarData::default();
    assert_eq!(v.name, "");
    assert!(!v.ansi);
    assert_eq!(v.sens_ifacep, None);
    let c = ConsArrayData::default();
    assert!(c.itemps.is_empty());
    // member names are keyword-safe
    let f = IfaceRefDTypeData::default();
    assert!(!f.virtual_);
}

struct Seen(Vec<&'static str>);
impl Visitor for Seen {
    fn visit_node_biop(&mut self, _ast: &mut Ast, _id: NodeId) {
        self.0.push("biop");
    }
}

#[test]
fn visitor_default_chain() {
    let mut ast = Ast::new();
    let add = ast.new_node(NodeKind::Add, FileLineId::NONE);
    let var = ast.new_node(NodeKind::Var, FileLineId::NONE);
    let mut v = Seen(Vec::new());
    ast.accept(&mut v, add);
    ast.accept(&mut v, var); // default chain ends in visit_node (iterate_children)
    assert_eq!(v.0, ["biop"]);
}

struct Leaf(Vec<&'static str>);
impl Visitor for Leaf {
    fn visit_add(&mut self, ast: &mut Ast, id: NodeId) {
        self.0.push("add");
        self.visit_node_bi_com_asv(ast, id); // continue up the chain explicitly
    }
    fn visit_node_expr(&mut self, _ast: &mut Ast, _id: NodeId) {
        self.0.push("expr");
    }
}

#[test]
fn visitor_leaf_override_and_chain_order() {
    let mut ast = Ast::new();
    let add = ast.new_node(NodeKind::Add, FileLineId::NONE);
    let sub = ast.new_node(NodeKind::Sub, FileLineId::NONE);
    let mut v = Leaf(Vec::new());
    ast.accept(&mut v, add);
    ast.accept(&mut v, sub);
    assert_eq!(v.0, ["add", "expr", "expr"]);
}

//! Port of V3GraphTest.cpp (`V3Graph::selfTest`) plus unit tests for the other graph algorithms.

use carc_util::graph::alg::ParallelismReport;
use carc_util::graph::pairing_heap::{HeapKey, HeapNodes, PairingHeap};
use carc_util::graph::stable_sort::stable_sort_by;
use carc_util::graph::stream::{GraphStream, GraphStreamUnordered};
use carc_util::graph::{EdgeId, Graph, GraphWay, VertexData, VertexId};

struct TestV {
    name: String,
    var: bool,
}
impl VertexData for TestV {
    fn name(&self) -> String {
        self.name.clone()
    }
    fn dot_color(&self) -> String {
        if self.var { "blue" } else { "black" }.into()
    }
}
type G = Graph<TestV, ()>;

fn var(g: &mut G, n: &str) -> VertexId {
    g.add_vertex(TestV {
        name: n.into(),
        var: true,
    })
}
fn plain(g: &mut G, n: &str) -> VertexId {
    g.add_vertex(TestV {
        name: n.into(),
        var: false,
    })
}
fn edge(g: &mut G, f: VertexId, t: VertexId, w: i32, cutable: bool) -> EdgeId {
    g.add_edge(f, t, w, cutable, ())
}
fn no_errors(s: String) {
    panic!("unexpected acyclic error: {s}");
}

#[test]
fn selftest_strong() {
    let mut g = G::new();
    let i = var(&mut g, "*INPUTS*");
    let a = var(&mut g, "a");
    let b = var(&mut g, "b");
    let g1 = var(&mut g, "g1");
    let g2 = var(&mut g, "g2");
    let g3 = var(&mut g, "g3");
    let q = var(&mut g, "q");
    for (f, t) in [
        (i, a),
        (a, b),
        (b, g1),
        (b, g2),
        (b, g3),
        (g1, a),
        (g3, g2),
        (g2, g3),
        (g1, q),
        (g2, q),
        (g3, q),
    ] {
        edge(&mut g, f, t, 2, true);
    }
    g.strongly_connected(G::follow_always_true);
    assert!(g.color(i) != g.color(a) && g.color(a) != g.color(g2) && g.color(g2) != g.color(q));
    assert!(g.color(a) == g.color(b) && g.color(a) == g.color(g1));
    assert!(g.color(g2) == g.color(g3));
}

#[test]
fn selftest_acyc() {
    let mut g = G::new();
    let i = var(&mut g, "*INPUTS*");
    let a = var(&mut g, "a");
    let b = var(&mut g, "b");
    let g1 = var(&mut g, "g1");
    let g2 = var(&mut g, "g2");
    let g3 = var(&mut g, "g3");
    for (f, t) in [
        (i, a),
        (a, b),
        (b, g1),
        (b, g2),
        (b, g3),
        (g1, a),
        (g2, a),
        (g3, a),
    ] {
        edge(&mut g, f, t, 2, true);
    }
    g.acyclic(G::follow_always_true, true, &mut no_errors);
    g.order();
    // A simple alg would make 3 breaks; only the a->b edge has to be cut.
    let cut: Vec<String> = g
        .vertices()
        .flat_map(|v| g.out_edges(v).collect::<Vec<_>>())
        .filter(|&e| g.weight(e) == 0)
        .map(|e| g.edge_name(e))
        .collect();
    assert_eq!(cut, vec!["a->b".to_string()]);
    // Result must be loop free (rank() panics on loops)
    g.rank_with(G::follow_always_true);
}

#[test]
fn selftest_vars() {
    let mut g = G::new();
    let clk = var(&mut g, "$clk");
    let a = var(&mut g, "$a");
    let a_dly = var(&mut g, "$a_dly");
    let a_dlyblk = var(&mut g, "$a_dlyblk");
    let b = var(&mut g, "$b");
    let b_dly = var(&mut g, "$b_dly");
    let b_dlyblk = var(&mut g, "$b_dlyblk");
    let c = var(&mut g, "$c");
    let i = var(&mut g, "$i");
    let ap = var(&mut g, "$a_pre");
    let bp = var(&mut g, "$b_pre");
    let cp = var(&mut g, "$c_pre");

    let n = plain(&mut g, "*INPUTS*");
    edge(&mut g, n, clk, 2, false);
    edge(&mut g, n, i, 2, false);

    let posedge = plain(&mut g, "*posedge clk*");
    edge(&mut g, clk, posedge, 2, false);

    let n = plain(&mut g, "a_dly<PRE=a");
    edge(&mut g, n, a_dlyblk, 2, false);
    edge(&mut g, n, a_dly, 2, false);
    edge(&mut g, ap, n, 2, true);
    edge(&mut g, posedge, n, 2, false);
    let n = plain(&mut g, "b_dly<PRE=b");
    edge(&mut g, n, b_dlyblk, 2, false);
    edge(&mut g, n, b_dly, 2, false);
    edge(&mut g, bp, n, 2, true);
    edge(&mut g, posedge, n, 2, false);

    let n = plain(&mut g, "a_dly<=b|c");
    edge(&mut g, a_dlyblk, n, 2, false);
    edge(&mut g, n, a_dly, 2, false);
    edge(&mut g, n, bp, 2, false);
    edge(&mut g, n, cp, 2, false);
    edge(&mut g, posedge, n, 2, false);
    let n = plain(&mut g, "b_dly<=a");
    edge(&mut g, b_dlyblk, n, 2, false);
    edge(&mut g, n, b_dly, 2, false);
    edge(&mut g, n, ap, 2, false);
    edge(&mut g, posedge, n, 2, false);

    let n = plain(&mut g, "a=POST=a_dly");
    edge(&mut g, n, a, 3, false);
    edge(&mut g, a_dly, n, 3, false);
    edge(&mut g, posedge, n, 2, false);
    let n = plain(&mut g, "b=POST=b_dly");
    edge(&mut g, n, b, 3, false);
    edge(&mut g, b_dly, n, 3, false);
    edge(&mut g, posedge, n, 2, false);

    let n = plain(&mut g, "c=a|b|i");
    edge(&mut g, n, c, 1, true);
    edge(&mut g, a, n, 1, false);
    edge(&mut g, b, n, 1, false);
    edge(&mut g, i, n, 1, false);

    g.acyclic(G::follow_always_true, true, &mut no_errors);
    g.order();
    g.rank_with(G::follow_always_true); // no loops remain

    // Test debug function
    let mut s = String::new();
    g.dump_edges(&mut s, ap);
    assert!(
        s.contains("<- a_dly<PRE=a")
            || s.contains("-> a_dly<PRE=a")
            || s.contains("<- b_dly<=a")
            || s.contains("-> b_dly<=a")
    );
    let dot = g.dump_dot_file("vars", false);
    assert!(dot.starts_with("digraph v3graph {"));
}

#[test]
fn selftest_import_is_noop() {
    // V3GraphTestImport without GRAPH_IMPORT: empty graph acyclic + rank must be fine.
    let mut g = G::new();
    g.acyclic(G::follow_always_true, true, &mut no_errors);
    g.rank_with(G::follow_always_true);
}

// ----------------------------------------------------------------------
// Other algorithms

fn chain(g: &mut G, names: &[&str]) -> Vec<VertexId> {
    names.iter().map(|n| plain(g, n)).collect()
}

#[test]
fn remove_redundant_edges() {
    let mut g = G::new();
    let v = chain(&mut g, &["a", "b"]);
    edge(&mut g, v[0], v[1], 2, false);
    edge(&mut g, v[0], v[1], 5, false);
    let mut g2 = G::new();
    let w = chain(&mut g2, &["a", "b"]);
    edge(&mut g2, w[0], w[1], 2, false);
    edge(&mut g2, w[0], w[1], 5, false);
    g.remove_redundant_edges_max(G::follow_always_true);
    g2.remove_redundant_edges_sum(G::follow_always_true);
    assert_eq!(g.out_size(v[0]), 1);
    assert_eq!(g.weight(g.out_front(v[0]).unwrap()), 5);
    assert_eq!(g2.out_size(w[0]), 1);
    assert_eq!(g2.weight(g2.out_front(w[0]).unwrap()), 7);
    // cutable loses to non-cutable
    let mut g3 = G::new();
    let x = chain(&mut g3, &["a", "b"]);
    edge(&mut g3, x[0], x[1], 1, true);
    edge(&mut g3, x[0], x[1], 1, false);
    g3.remove_redundant_edges_max(G::follow_always_true);
    assert_eq!(g3.out_size(x[0]), 1);
    assert!(!g3.cutable(g3.out_front(x[0]).unwrap()));
}

#[test]
fn transitive_edges() {
    let mut g = G::new();
    let v = chain(&mut g, &["a", "b", "c", "d"]);
    edge(&mut g, v[0], v[1], 1, false);
    edge(&mut g, v[1], v[2], 1, false);
    edge(&mut g, v[0], v[2], 1, false); // transitive
    edge(&mut g, v[2], v[3], 1, false);
    edge(&mut g, v[0], v[3], 1, false); // transitive
    g.remove_transitive_edges();
    assert_eq!(g.out_size(v[0]), 1);
    assert_eq!(g.out_size(v[1]), 1);
    assert_eq!(g.out_size(v[2]), 1);
}

#[test]
fn weakly_connected_colors() {
    let mut g = G::new();
    let v = chain(&mut g, &["a", "b", "c", "d", "e"]);
    edge(&mut g, v[0], v[1], 1, false);
    edge(&mut g, v[2], v[1], 1, false);
    edge(&mut g, v[3], v[4], 1, false);
    let n = g.weakly_connected(G::follow_always_true);
    assert_eq!(n, 2);
    assert_eq!(g.color(v[0]), 0);
    assert_eq!(g.color(v[1]), 0);
    assert_eq!(g.color(v[2]), 0);
    assert_eq!(g.color(v[3]), 1);
    assert_eq!(g.color(v[4]), 1);
}

#[test]
fn rank_and_rank_min() {
    let mut g = G::new();
    let v = chain(&mut g, &["a", "b", "c", "d"]);
    edge(&mut g, v[0], v[1], 1, false);
    edge(&mut g, v[1], v[2], 1, false);
    edge(&mut g, v[0], v[2], 1, false);
    edge(&mut g, v[2], v[3], 1, false);
    g.rank_all();
    assert_eq!(
        v.iter().map(|&x| g.rank(x)).collect::<Vec<_>>(),
        vec![1, 2, 3, 4]
    );
    g.rank_min_all();
    assert_eq!(
        v.iter().map(|&x| g.rank(x)).collect::<Vec<_>>(),
        vec![1, 2, 2, 3]
    );
}

#[test]
fn report_loops_and_subtree() {
    let mut g = G::new();
    let v = chain(&mut g, &["a", "b", "c"]);
    edge(&mut g, v[0], v[1], 1, false);
    edge(&mut g, v[1], v[2], 1, false);
    edge(&mut g, v[2], v[1], 1, false);
    g.loops_vertex_cb = Some(std::rc::Rc::new(|g: &G, v| format!("{} ", g.v(v).name())));
    let s = g.report_loops(G::follow_always_true, v[0]);
    // callTrace[0..currentRank) at the repeated vertex: a b c b
    assert_eq!(s, "a b c b ");
    let mut lg = G::new();
    g.subtree_loops(
        G::follow_always_true,
        v[1],
        &mut lg,
        &|v: &TestV| TestV {
            name: v.name.clone(),
            var: v.var,
        },
        &|_| (),
    );
    assert_eq!(lg.vertex_count(), 2);
}

#[test]
#[should_panic(expected = "Loops detected in graph")]
fn rank_panics_on_loop() {
    let mut g = G::new();
    let v = chain(&mut g, &["a", "b"]);
    edge(&mut g, v[0], v[1], 1, false);
    edge(&mut g, v[1], v[0], 1, false);
    g.rank_all();
}

#[test]
fn acyclic_reports_noncutable_loop() {
    let mut g = G::new();
    let v = chain(&mut g, &["a", "b"]);
    edge(&mut g, v[0], v[1], 1, false);
    edge(&mut g, v[1], v[0], 1, false);
    let mut errs = Vec::new();
    g.acyclic(G::follow_always_true, true, &mut |s| errs.push(s));
    assert!(
        errs.iter()
            .any(|e| e.starts_with("Circular logic when ordering code (non-cutable edge loop)"))
    );
}

#[test]
fn stream_orders_dag() {
    let mut g = G::new();
    let v = chain(&mut g, &["a", "b", "c", "d"]);
    edge(&mut g, v[0], v[2], 1, false);
    edge(&mut g, v[1], v[2], 1, false);
    edge(&mut g, v[2], v[3], 1, false);
    let mut s = GraphStream::new(&g, GraphWay::Forward, Box::new(|_g: &G, _a, _b| false));
    let mut got = Vec::new();
    while let Some(x) = s.nextp(&g) {
        got.push(x);
    }
    assert_eq!(got, vec![v[0], v[1], v[2], v[3]]);
    let mut u = GraphStreamUnordered::new(&mut g, GraphWay::Reverse);
    let mut got = Vec::new();
    while let Some(x) = u.nextp(&mut g) {
        got.push(x);
    }
    assert_eq!(got, vec![v[3], v[2], v[0], v[1]]);
}

#[test]
fn parallelism() {
    let mut g = G::new();
    let v = chain(&mut g, &["a", "b", "c", "d"]);
    edge(&mut g, v[0], v[1], 1, false);
    edge(&mut g, v[0], v[2], 1, false);
    edge(&mut g, v[1], v[3], 1, false);
    edge(&mut g, v[2], v[3], 1, false);
    let r: ParallelismReport = g.parallelism_report(&|_g, _v| 10);
    assert_eq!(r.vertex_count(), 4);
    assert_eq!(r.edge_count(), 4);
    assert_eq!(r.total_graph_cost(), 40);
    assert_eq!(r.critical_path_cost(), 30);
}

#[test]
fn stable_sort_matches_std_on_strict_orders() {
    let mut seed = 12345u64;
    let mut next = || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as u32
    };
    for n in 0..200usize {
        let v: Vec<(u32, u32)> = (0..n).map(|i| (next() % 10, i as u32)).collect();
        let mut a = v.clone();
        let mut b = v;
        stable_sort_by(&mut a, |x, y| x.0 < y.0);
        b.sort_by_key(|x| x.0); // std stable sort
        assert_eq!(a, b, "n={n}");
    }
}

// ----------------------------------------------------------------------
// Pairing heap

#[derive(Default, PartialEq, PartialOrd, Clone, Copy)]
struct K(u32);
impl HeapKey for K {
    type Update = u32;
    fn increase(&mut self, u: u32) {
        assert!(u >= self.0);
        self.0 = u;
    }
}

#[test]
fn pairing_heap_random_ops() {
    let mut seed = 99u64;
    let mut next = || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as u32
    };
    let mut nodes: HeapNodes<K> = HeapNodes::new();
    let mut heap = PairingHeap::new();
    let mut live: Vec<(carc_util::graph::pairing_heap::NodeId, u32)> = Vec::new();
    for _ in 0..4000 {
        match next() % 5 {
            0 | 1 => {
                let n = nodes.new_node();
                let k = next() % 1000;
                heap.insert_with_key(&mut nodes, n, K(k));
                live.push((n, k));
            }
            2 if !live.is_empty() => {
                let i = next() as usize % live.len();
                let (n, _) = live.swap_remove(i);
                heap.remove(&mut nodes, n);
            }
            3 if !live.is_empty() => {
                let i = next() as usize % live.len();
                let nk = live[i].1 + next() % 50;
                heap.increase_key(&mut nodes, live[i].0, nk);
                live[i].1 = nk;
            }
            _ => {}
        }
        let want = live.iter().map(|x| x.1).max();
        let got = heap.max(&mut nodes).map(|n| nodes.key(n).0);
        assert_eq!(got, want);
        if live.len() >= 2 {
            let mut ks: Vec<u32> = live.iter().map(|x| x.1).collect();
            ks.sort_unstable();
            let second = heap.second_max(&mut nodes).map(|n| nodes.key(n).0);
            assert_eq!(second, Some(ks[ks.len() - 2]));
        }
    }
    assert_eq!(heap.empty(), live.is_empty());
}

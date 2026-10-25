//! Golden test: replays `tests/golden/graph.tsv` (written by `tools/graph-golden/gen.py` from the
//! UNMODIFIED reference V3Graph*.cpp) on the Rust graph library and compares the resulting
//! graph state (rank, color, fanout, vertex order, edge order, edge weights/cutability) exactly.

use carc_util::graph::pairing_heap::{HeapKey, HeapNodes, NodeId, PairingHeap};
use carc_util::graph::stream::{GraphStream, GraphStreamUnordered};
use carc_util::graph::{Graph, GraphWay, VertexId};
use std::panic::{AssertUnwindSafe, catch_unwind};

type G = Graph<(), ()>;

fn build(n: usize, edges: &str) -> (G, Vec<VertexId>) {
    let mut g = G::new();
    let vs: Vec<VertexId> = (0..n).map(|_| g.add_vertex(())).collect();
    for e in edges.split(';').filter(|s| !s.is_empty()) {
        let f: Vec<&str> = e.split('>').collect();
        let a: usize = f[0].parse().unwrap();
        let b: usize = f[1].parse().unwrap();
        g.add_edge(vs[a], vs[b], f[2].parse().unwrap(), f[3] != "0", ());
    }
    (g, vs)
}

/// `%.17g` for the (integral) fanout values the algorithms produce.
fn fmt_fanout(x: f64) -> String {
    assert!(
        x.fract() == 0.0 && x.abs() < 1e15,
        "non-integral fanout {x}"
    );
    format!("{}", x as i64)
}

fn state(g: &G) -> String {
    let mut out = Vec::new();
    for v in g.vertices() {
        let mut s = format!(
            "{}:{}:{}:{}|",
            v.0,
            g.rank(v),
            g.color(v),
            fmt_fanout(g.fanout(v))
        );
        let es: Vec<String> = g
            .out_edges(v)
            .map(|e| format!("{}.{}.{}", g.to(e).0, g.weight(e), g.cutable(e) as u8))
            .collect();
        s.push_str(&es.join(","));
        out.push(s);
    }
    out.join(";")
}

fn order_str(v: &[VertexId]) -> String {
    v.iter().map(|x| format!("{},", x.0)).collect()
}

#[derive(Default, PartialEq, PartialOrd, Clone, Copy)]
struct K(u64);
impl HeapKey for K {
    type Update = u64;
    fn increase(&mut self, u: u64) {
        self.0 = u;
    }
}

fn run_heap(script: &str) -> String {
    let mut nodes: HeapNodes<K> = HeapNodes::new();
    let mut heap = PairingHeap::new();
    let mut ids: Vec<NodeId> = Vec::new();
    let mut out = String::new();
    for op in script.split(';') {
        let f: Vec<&str> = op.split(':').collect();
        match f[0] {
            "i" => {
                let n = nodes.new_node();
                ids.push(n);
                heap.insert_with_key(&mut nodes, n, K(f[1].parse().unwrap()));
            }
            "r" => heap.remove(&mut nodes, ids[f[1].parse::<usize>().unwrap()]),
            _ => heap.increase_key(
                &mut nodes,
                ids[f[1].parse::<usize>().unwrap()],
                f[2].parse().unwrap(),
            ),
        }
        match heap.max(&mut nodes) {
            None => out.push('-'),
            Some(m) => {
                out.push_str(&ids.iter().position(|x| *x == m).unwrap().to_string());
                out.push('/');
                match heap.second_max(&mut nodes) {
                    None => out.push('-'),
                    Some(s) => out.push_str(&ids.iter().position(|x| *x == s).unwrap().to_string()),
                }
            }
        }
        out.push(',');
    }
    out
}

fn run(op: &str, simp: bool, n: usize, edges: &str) -> String {
    if op == "heap" {
        return run_heap(edges);
    }
    let (mut g, vs) = build(n, edges);
    let r = catch_unwind(AssertUnwindSafe(|| -> String {
        match op {
            "acyc" => {
                let mut errs = String::new();
                g.acyclic(G::follow_always_true, simp, &mut |s| errs.push_str(&s));
                if !errs.is_empty() {
                    return format!("ERR {}", errs.replace('\n', "\\n"));
                }
                let mut r = state(&g);
                r.push_str(" || ");
                g.order();
                r.push_str(&state(&g));
                r
            }
            "strong" => {
                g.strongly_connected(G::follow_always_true);
                state(&g)
            }
            "weak" => {
                let nc = g.weakly_connected(G::follow_always_true);
                format!("{nc} {}", state(&g))
            }
            "redmax" => {
                g.remove_redundant_edges_max(G::follow_always_true);
                state(&g)
            }
            "redsum" => {
                g.remove_redundant_edges_sum(G::follow_always_true);
                state(&g)
            }
            "trans" => {
                g.remove_transitive_edges();
                state(&g)
            }
            "rank" => {
                g.rank_all();
                let mut r = state(&g);
                r.push_str(" || ");
                g.rank_min_all();
                r.push_str(&state(&g));
                r
            }
            "order" => {
                g.order();
                state(&g)
            }
            "stream" => {
                for (i, v) in vs.iter().enumerate() {
                    g.set_rank(*v, (i % 3) as u32);
                }
                let mut r = String::new();
                for way in [GraphWay::Forward, GraphWay::Reverse] {
                    let mut s =
                        GraphStream::new(&g, way, Box::new(|g: &G, a, b| g.rank(a) < g.rank(b)));
                    let mut o = Vec::new();
                    while let Some(v) = s.nextp(&g) {
                        o.push(v);
                    }
                    r.push_str(&order_str(&o));
                    r.push_str(" | ");
                }
                for way in [GraphWay::Forward, GraphWay::Reverse] {
                    let mut s = GraphStreamUnordered::new(&mut g, way);
                    let mut o = Vec::new();
                    while let Some(v) = s.nextp(&mut g) {
                        o.push(v);
                    }
                    r.push_str(&order_str(&o));
                    r.push_str(" | ");
                }
                r
            }
            "par" => {
                let rep = g.parallelism_report(&|_g, v| u64::from(v.0) + 1);
                format!(
                    "{} {} {} {}",
                    rep.vertex_count(),
                    rep.edge_count(),
                    rep.total_graph_cost(),
                    rep.critical_path_cost()
                )
            }
            other => panic!("unknown op {other}"),
        }
    }));
    r.unwrap_or_else(|_| "FATAL".to_string())
}

#[test]
fn graph_matches_reference_cpp() {
    // Rust-side loop-detection panics are expected for the FATAL rows.
    std::panic::set_hook(Box::new(|_| {}));
    let text = include_str!("golden/graph.tsv");
    let mut bad = Vec::new();
    let mut total = 0;
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let c: Vec<&str> = line.split('\t').collect();
        let (op, simp, n) = (c[0], c[1] != "0", c[2].parse::<usize>().unwrap());
        let (edges, want) = if c.len() == 5 {
            (c[3], c[4])
        } else {
            ("", c[3])
        };
        total += 1;
        let got = run(op, simp, n, edges);
        if got != want {
            bad.push(format!(
                "{op} simp={} n={n} edges={edges}\n  want {want}\n  got  {got}",
                simp as u8
            ));
        }
    }
    let _ = std::panic::take_hook();
    assert!(total > 2000, "golden file too small: {total}");
    assert!(
        bad.is_empty(),
        "{} of {total} golden cases differ; first:\n{}",
        bad.len(),
        bad[..bad.len().min(3)].join("\n")
    );
}

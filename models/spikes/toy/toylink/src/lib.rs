//! Toy link partner: each lane outputs (what it read on that lane) + 1, per node, mod 1024.
use std::sync::Mutex;
static NODES: Mutex<Vec<[u16; 16]>> = Mutex::new(Vec::new());
pub fn clock(node: usize, link_in: &[u16; 16]) -> [u16; 16] {
    let mut g = NODES.lock().unwrap();
    if g.len() <= node { g.resize(node + 1, [0; 16]); }
    let mut out = [0u16; 16];
    for (o, i) in out.iter_mut().zip(link_in) { *o = (i + 1 + node as u16 * 0) & 0x3ff; }
    g[node] = out;
    out
}

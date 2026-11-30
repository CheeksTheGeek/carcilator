mod common;
use common::*;
#[test]
fn dbg() {
    let mut e = Env::new();
    let t0 = e.next;
    e.h.act(1, t0, 0, 0, 3, 0x123, false);
    e.next = t0 + 8;
    e.settle();
    eprintln!("open={:?} next={} t0={}", e.q.channel(1).bank_open(0, 3), e.next, t0);
    eprintln!("{:?}", e.viol().iter().map(|v| v.to_string()).collect::<Vec<_>>());
}

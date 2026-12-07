use carcilator_rt::native::bitvec::BitVec;
pub fn toy_clock(node: i32, link_in: &BitVec, link_out: &mut BitVec) {
    let mut lanes = [0u16; 16];
    for (k, l) in lanes.iter_mut().enumerate() { *l = link_in.sel(10 * k as i64, 10).low_u64() as u16; }
    let out = toylink::clock(node as usize, &lanes);
    let mut v = BitVec::zero(160);
    for (k, o) in out.iter().enumerate() { v.set_slice(10 * k as i64, &BitVec::from_u64(10, *o as u64)); }
    *link_out = v;
}

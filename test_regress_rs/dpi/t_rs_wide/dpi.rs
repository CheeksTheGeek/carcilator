use carcilator_rt::native::bitvec::{Bit, BitVec};
pub fn popc(v: &BitVec) -> i32 {
    (0..100).filter(|&i| v.bit(i) == Bit::One).count() as i32
}
pub fn rot(v: &BitVec, o: &mut BitVec) {
    let mut r = BitVec::zero(70);
    for i in 0..70 {
        r.set_bit((i + 1) % 70, v.bit(i));
    }
    *o = r;
}
pub fn bump(v: &mut BitVec) {
    let one = BitVec::from_u64(130, 1);
    *v = v.add(&one);
}

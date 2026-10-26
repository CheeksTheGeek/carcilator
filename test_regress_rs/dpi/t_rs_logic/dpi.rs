use carcilator_rt::native::bitvec::{Bit, BitVec};
pub fn inv(a: Bit) -> Bit {
    match a {
        Bit::Zero => Bit::One,
        Bit::One => Bit::Zero,
        _ => Bit::X,
    }
}
pub fn flip(a: &BitVec, o: &mut BitVec) {
    let val = !a.val_plane()[0] & 0xff;
    *o = BitVec::from_planes(8, &[val], a.unk_plane());
}

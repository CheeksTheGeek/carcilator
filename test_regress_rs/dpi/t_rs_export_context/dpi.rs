use carcilator_rt::native::bitvec::BitVec;
pub fn call_back(cx: &mut crate::DpiCx<'_>, x: i32) -> i32 {
    let i = BitVec::from_planes(70, &[(2u64 << 32) | 1, 3], &[0, 0]);
    let mut o = BitVec::zero(70);
    cx.sv_task(&i, &mut o);
    let v = o.val_plane();
    println!("task {:08x} {:08x} {:08x} scope={}", (v[1] & 0xffff_ffff) as u32, (v[0] >> 32) as u32, v[0] as u32, cx.scope());
    cx.sv_add(x, 100)
}
pub fn out_only(a: i32, o: &mut i32, io: &mut i32) { *o = a * 2; *io += a; }

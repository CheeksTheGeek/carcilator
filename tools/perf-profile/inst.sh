#!/bin/bash
# inst.sh <name> : copy nat-<name>'s generated crate, add unit/dc/dw/loop counters, build into target/inst-<name>
N=$1; P=/mnt/bulk/carc-scratch-ia/prof
rm -rf $P/inst-$N; cp -r $P/nat-$N/nat/.Vsim_rsn $P/inst-$N
python3 - $P/inst-$N/c/n_top/src/main.rs <<'PY'
import re,sys
f=sys.argv[1]; s=open(f).read()
s=re.sub(r'^(pub(?:\(crate\))? fn u0_(\d+)\(s: &mut D0\) \{)',r'\1 unsafe{UC[\2]+=1;}',s,flags=re.M)
s=re.sub(r'^(pub\(crate\) fn (dc|dw)(\d+)\(s: &mut D0, k: &mut Kernel<World>\) \{)',lambda m:m.group(1)+' unsafe{%s[%s]+=1;}'%(m.group(2).upper(),m.group(3)),s,flags=re.M)
s=re.sub(r'^(\s+)r \+= 1;',r'\1r += 1; unsafe{LI+=1;}',s,flags=re.M)
s=re.sub(r'^(pub\(crate\) fn (dc\d+_loop\d+)\(s: &mut D0, k: &mut Kernel<World>\) \{)',lambda m:m.group(1)+' unsafe{LC+=1;}',s,flags=re.M)
s=s.replace('fn real_main() -> i32 {','''static mut UC: [u64;65536]=[0;65536];
static mut DC: [u64;65536]=[0;65536];
static mut DW: [u64;256]=[0;256];
static mut LI: u64=0;
static mut LC: u64=0;
unsafe extern "C" { fn atexit(f: extern "C" fn()) -> i32; }
#[allow(static_mut_refs)]
extern "C" fn dump_counts(){ unsafe{
 let mut o=String::new();
 let tu:u64=UC.iter().sum(); let td:u64=DC.iter().sum(); let tw:u64=DW.iter().sum();
 o+=&format!("TOTAL u0_calls={} dc_calls={} dw_calls={} loop_iters={} loop_calls={}\\n",tu,td,tw,LI,LC);
 for (i,c) in UC.iter().enumerate(){ if *c>0 {o+=&format!("u0 {} {}\\n",i,c);} }
 for (i,c) in DC.iter().enumerate(){ if *c>0 {o+=&format!("dc {} {}\\n",i,c);} }
 for (i,c) in DW.iter().enumerate(){ if *c>0 {o+=&format!("dw {} {}\\n",i,c);} }
 let _=std::fs::write(std::env::var("COUNTS_OUT").unwrap_or("/dev/null".into()),o);
}}
fn real_main() -> i32 { unsafe{atexit(dump_counts);}''',1)
open(f,'w').write(s)
PY
cd $P/inst-$N && export RUST_MIN_STACK=2147483648 CARGO_TARGET_DIR=/mnt/bulk/carc-target/v8-prof/inst-$N TMPDIR=/mnt/bulk/carc-tmp/v8-prof CARGO_BUILD_JOBS=8 RUSTFLAGS="-C force-frame-pointers=yes" && systemd-run --scope -q --slice=carc-lanes.slice -p MemorySwapMax=0 -p MemoryMax=16G -p OOMPolicy=continue taskset -c 0-15 cargo build --release 2>&1 | grep -E "^error" | head
ls $CARGO_TARGET_DIR/release/n_top_*[0-9a-f]

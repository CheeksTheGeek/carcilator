import re,glob,os,subprocess
R='/mnt/bulk/carc-bench/src/opentitan'
os.chdir(R)
out=subprocess.check_output("find hw -type d -name rtl -not -path '*/dv/*' -not -path '*pre_dv*' -not -path '*top_darjeeling*' -not -path '*englishbreakfast*' -not -path '*/prim_asap7/*' -not -path '*xilinx*' -not -path '*lowrisc_ibex/syn*' -not -path '*lowrisc_ibex/shared*' -not -path '*ip_templates*'",shell=True,text=True).split()
# prefer generic prim variants last? put prim, prim_generic
ydirs=[R+'/'+d for d in out]
ydirs+= [R+'/hw/vendor/pulp_riscv_dbg/src',R+'/hw/vendor/pulp_riscv_dbg/debug_rom',R+'/hw/vendor/lowrisc_ibex/shared/rtl',R+'/hw/ip/otp_macro/prim_generic/rtl',R+'/hw/ip/rram_macro/prim_generic/rtl']
ydirs+=[R+'/hw/top_earlgrey/rtl/autogen',R+'/hw/top_earlgrey/rtl/autogen/testing',R+'/hw/top_earlgrey/rtl',R+'/hw/ip/i3c/rtl/io_sep',R+'/hw/top_earlgrey/ip/xbar_peri/rtl/autogen',R+'/hw/top_earlgrey/ip/xbar_main/rtl/autogen']
ydirs=[d for d in ydirs if os.path.isdir(d)]
with open('/mnt/bulk/carc-bench/ot.f','w') as f:
    for d in ydirs: f.write(f'-y {d}\n+incdir+{d}\n')
    f.write(f'+incdir+{R}/hw/dv/sv/dv_utils\n{R}/hw/ip/prim/rtl/prim_assert.sv\n')
pk={}
for d in ydirs:
    for p in sorted(glob.glob(d+'/*_pkg.sv')):
        n=os.path.basename(p)[:-3]
        pk.setdefault(n,p)
pk['prim_pkg']=R+'/hw/ip/prim_generic/rtl/prim_pkg.sv'
pk['dm']=R+'/hw/vendor/pulp_riscv_dbg/src/dm_pkg.sv'
deps={}
for n,p in pk.items():
    s=re.sub(r'//.*','',open(p).read())
    deps[n]={m for m in re.findall(r'\b(\w+_pkg)::',s)+re.findall(r'import\s+(\w+_pkg)',s) if m!=n and m in pk}
order=[];seen=set()
def visit(n):
    if n in seen: return
    seen.add(n)
    for d in sorted(deps[n]): visit(d)
    order.append(n)
for n in sorted(pk): visit(n)
open('/mnt/bulk/carc-bench/ot_pkgs.f','w').write('\n'.join(pk[n] for n in order)+'\n')
print(len(order))

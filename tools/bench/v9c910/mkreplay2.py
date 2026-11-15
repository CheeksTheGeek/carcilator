#!/usr/bin/env python3
"""mkreplay2.py <native.log with PRI lines> <out prefix>: open-loop replay TB for ct_idu_top. Needs /mnt/.../red/ports_idu.json = {"ins": [[name, width], ...]} (inputs of ct_idu_top without cpurst_b/forever_cpuclk)."""
import json,sys
src=sys.argv[1]; out=sys.argv[2]
P=json.load(open('/mnt/ssd/carc-lanes/v9-c910/red/ports_idu.json'))
ins=P['ins']; IW=sum(w for n,w in ins)
tin={}
for l in open(src):
    if l.startswith('PRI '):
        p=l.split()
        if len(p)>=3: tin[int(p[1])]=p[2]
N=max(tin)+1
open(out+'.in.hex','w').write('\n'.join(tin.get(i,'0') for i in range(N))+'\n')
v=['module t5;','  reg clk=0; always #5 clk=~clk; reg rst_b=1;']
for n,w in ins: v.append('  reg [%d:0] %s;'%(w-1,n))
# all outputs of ct_idu_top: leave unconnected (implicit)
conn=['.cpurst_b(rst_b)','.forever_cpuclk(clk)']+['.%s(%s)'%(n,n) for n,w in ins]
v.append('  ct_idu_top dut(%s);'%','.join(conn))
v.append('  reg [%d:0] tin [0:%d];'%(IW-1,N-1))
v.append('  integer i=0, bad=0;')
v.append('  initial begin $readmemh("%s.in.hex",tin); #100 rst_b=0; #100 rst_b=1; end'%out)
# offsets
off=IW; sl={}
for n,w in ins:
    off-=w; sl[n]=(off+w-1,off)
v.append('  initial begin '+' '.join('%s = tin[0][%d:%d];'%(n,sl[n][0],sl[n][1]) for n,w in ins)+' end')
v.append('  always @(posedge clk) begin')
v.append('    '+' '.join('%s <= tin[i+1][%d:%d];'%(n,sl[n][0],sl[n][1]) for n,w in ins))
v.append('    i <= i + 1; if (i == %d) begin $display("bad=%%0d", bad); $finish; end'%(N-3))
v.append('  end')
ss='dut.x_ct_idu_id_dp.x_ct_idu_id_split_short0'
v.append('  always @(negedge clk) if (i>=30) begin')
v.append('    if (%s.split_short_dp_inst0_data[31:0] !== %s.split_short_inst0_data[31:0] && !(^%s.split_short_inst0_data[31:0] === 1\'bx)) begin bad=bad+1; if (bad<6) $display("STALE cyc %%0d dp0=%%h mux=%%h", i, %s.split_short_dp_inst0_data[63:0], %s.split_short_inst0_data[63:0]); end'%(ss,ss,ss,ss,ss))
v.append('  end\nendmodule')
open(out+'.sv','w').write('\n'.join(v)+'\n')
print(N,IW)

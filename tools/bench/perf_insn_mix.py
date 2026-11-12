#!/usr/bin/env python3
# ipmix.py <perf.data> <binary>: share of the samples (IBS or PMC, IP only) by instruction category at the sampled IP and at the instruction before it (objdump of the whole text);
# the binary is a line-tables build without the huge-text remap (CARC_NO_HUGE_TEXT=1). Lane v9-xtop, docs/spikes/v9-xtop.md
import subprocess,sys,re,collections
data,binp=sys.argv[1:3]; t=ev=''
txt=subprocess.run(['perf','script','-i',data,'--show-mmap-events','-F','ip'],capture_output=True,text=True).stdout
start=None; ips=collections.Counter()
for l in txt.splitlines():
    if 'PERF_RECORD_MMAP2' in l and binp.split('/')[-1] in l and 'r-xp' in l:
        m=re.search(r'\[0x([0-9a-f]+)\(0x[0-9a-f]+\) @ 0x([0-9a-f]+)',l); start=int(m.group(1),16); pgoff=int(m.group(2),16)
    elif l.strip() and 'PERF_RECORD' not in l:
        try: ips[int(l.strip(),16)]+=1
        except: pass
h={ip-start+pgoff+0x1000:c for ip,c in ips.items() if start<=ip<start+0x1000000}
dis=subprocess.run(['objdump','-d','--no-show-raw-insn','-M','intel',binp],capture_output=True,text=True).stdout.splitlines()
ins={}; prev=None; prevof={}
for l in dis:
    m=re.match(r'\s*([0-9a-f]+):\s+(.*)',l)
    if m:
        a=int(m.group(1),16); ins[a]=m.group(2)
        if prev is not None: prevof[a]=prev
        prev=a
cat=collections.Counter(); catp=collections.Counter(); tot=0
def classify(s):
    if s and s.split()[0] in ('pxor','pcmpeqb','por','vpxor','vpcmpeqb','vpor','pandn','movmskpd') : return 'vector cmp op (pxor/pcmpeqb/por)'
    mn=s.split()[0] if s else ''
    if re.match(r'(or|and|xor|add|sub|inc|dec|not|neg)\s+(BYTE|WORD|DWORD|QWORD) PTR \[[^\]]+\],',s) : return 'RMW mem (or/and/..  [mem], reg|imm)'
    if mn in('call',): return 'call'
    if mn=='ret': return 'ret'
    if mn.startswith('j'): return 'jcc/jmp'
    if mn in('test','cmp','bt'): return 'test/cmp'+(' mem' if 'PTR' in s else ' reg')
    if mn.startswith('mov') and re.search(r'PTR \[[^\]]+\],',s): return 'store'
    if mn.startswith('mov') and 'PTR' in s: return 'load'
    return 'other alu/mov'
for a,c in h.items():
    s=ins.get(a,'?'); cat[classify(s)]+=c
    p=ins.get(prevof.get(a),'?'); catp[classify(p)]+=c; tot+=c
print(t,ev,'total',tot)
print(f'{"category":40s} {"at IP %":>8s} {"instr before IP %":>18s}')
for k,v in cat.most_common(): print(f'{k:40s} {100*v/tot:8.1f} {100*catp[k]/tot:18.1f}')

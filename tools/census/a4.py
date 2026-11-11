import pickle,collections,re,sys,bisect,os
M=os.environ.get('MAINRS','rm/dbg/BlackParrot/1x1/nat/.Vsim_rsn/c/n_top/src/main.rs')
L=open(M,errors='replace').read().split('\n')
# enclosing top-level fn per line (col-0 'fn'/'pub fn'/'pub(crate) fn'/'unsafe fn')
starts=[];names=[]
fre=re.compile(r'^(?:pub(?:\(crate\))? )?(?:unsafe )?(?:const )?fn (\w+)')
for i,l in enumerate(L):
    m=fre.match(l)
    if m: starts.append(i+1); names.append(m.group(1))
def encl(ln):
    j=bisect.bisect_right(starts,ln)-1
    return names[j] if j>=0 else '?'
o=pickle.load(open(sys.argv[1],'rb')); W=int(sys.argv[2])

def kindof(n):
    for k in ('dc','crun','ccm','dw','u0_','icochunk','setchunk','static_eval'):
        if re.fullmatch(k+r'\d*',n) or (k=='u0_' and n.startswith('u0_')): return k.rstrip('_')
    return 'helper:'+n if n.startswith('w_') else ('rt:'+n)
def cls(t,kind,leaf_nonmain):
    if t.startswith('@@DIFF'): return 'change-detect: snapshot/diff + reader flags'
    if t.startswith('@@MARK'): return 'change-detect: wake masks (neg/and/or into dm,cm)'
    if leaf_nonmain:
        if leaf_nonmain=='track.rs': return 'change-compare/snapshot (track.rs, inlined)'
        if leaf_nonmain in ('mod.rs','mut_ptr.rs','const_ptr.rs','cmp.rs','sse2.rs','uint_macros.rs','num.rs','vec','raw_vec'): return 'std/ptr/simd generic (copy/compare/memcpy)'
        return 'runtime:'+leaf_nonmain
    if kind.startswith('helper'): return 'wide-op helper body (inlined w_*)'
    if kind.startswith('rt:'): return 'runtime fn in main.rs'
    if 'track::diff' in t or 'track::snap' in t or 'ne_range' in t or 'diff_t' in t or t.startswith('let rb') or re.match(r'.*pub\(crate\) fn dc\d+\(.*let rb',t): return 'change-compare/snapshot (rm/rb/diff)'
    if re.search(r's\.dm\[|s\.cm\[|s\.qp\[|s\.rn\[|s\.om\[',t) and 'dc' in t: return 'dirty-word dispatch / mark'
    if re.search(r's\.dm\[\d+\] \|=',t): return 'dirty-word dispatch / mark'
    if 'checked_sub' in t or 'and_then' in t: return 'dynamic index/bit-select (checked arith)'
    if re.search(r'\& !0x[0-9a-f]+u?\d*\) \| \(\(',t): return 'packed-field insert (read-modify-write)'
    if re.search(r"break 'l\d+",t) or re.search(r"^'u\d+",t): return 'control flow (case/if chains)'
    if re.search(r'^(pub\(crate\) )?fn ',t): return 'cluster header'
    if re.search(r'^s\.g\d+\.v\d+ = v\d+;$|^fv\d+ = v\d+;$|^v\d+ = s\.g|^let v\d+: \w+ = s\.g\d+\.v\d+;|^let v\d+: \w+ = fv',t): return 'plain load/store/copy'
    if t=='?LINE0': return 'no line info'
    return 'other ALU / expression'
rep=pickle.load(open(os.environ.get('UNITS','units-base.pkl'),'rb'))
repb=collections.Counter()
tabs={'all':collections.Counter(),'le0.5':collections.Counter(),'le0.1':collections.Counter()}
kinds=collections.defaultdict(collections.Counter)
u0c=collections.defaultdict(lambda:[set(),0])
DYN=os.environ.get('WEIGHT')=='dyn'
for a,r,fr in o:
    W_=W*r if DYN else W
    leaf_nm=None;t=None;lnn=None;encl_n=None
    # leaf main.rs frame
    p0=fr[0][1]
    f0=p0.split('/')[-1]
    mainfr=None
    for fn,*fl in fr:
        p,ln,col=fl[0],fl[1],fl[2]
        if p.endswith('main.rs'): mainfr=(fn,p,ln,col); break
    outer=fr[-1][0]
    ok=outer if not outer.startswith('_R') else re.sub(r'^.*?\d+n_top_[0-9a-f]+\d+','',outer)
    ok=re.sub(r'^m?\d*','',ok) if False else ok
    kind=None
    if mainfr is None:
        leaf_nm=f0 if f0!='mod.rs' else 'mod.rs'
        if '/vec/' in p0: leaf_nm='vec'
        if 'raw_vec' in p0: leaf_nm='raw_vec'
        t=''
        # kind by outer symbol
        m=re.search(r'\d+(crun|ccm|dc|dw)(\d+)$',outer); kind=m.group(1) if m else 'other'
        c=cls(t,kind,leaf_nm)
    else:
        fn,p,ln,col=mainfr
        if ln in('?','0'): t='?LINE0'; en=''
        else:
            raw=L[int(ln)-1]; t=raw.strip(); en=encl(int(ln))
            if len(raw)>150 and col!='0' and col!='?' and ('track::diff' in raw or 'wrapping_neg' in raw):
                seg=raw[:max(0,int(col)-1)]
                best=None;bi=-1
                for nm,rx in (('diffsnap',r'track::(diff|snap|diff_t|ne_range)'),('flag',r'\bf\d+ \|= '),('cexp',r'wrapping_neg'),('mark',r's\.(dm|cm|qp|rn|om)\['),('ifrm',r'if rm\d+ != 0')):
                    for mm in re.finditer(rx,seg):
                        if mm.start()>bi: bi=mm.start(); best=nm
                if best in ('flag','diffsnap') and 'rm' in t[:60]: t='@@DIFF '+t
                elif best in ('cexp','mark','ifrm'): t='@@MARK '+t
        # kind: enclosing fn of line ('dc123' etc) but fall back to outer symbol
        m=re.search(r'\d+(crun|ccm|dc|dw)(\d+)$',outer); okind=m.group(1) if m else ('u0' if outer.startswith('u0_') else 'other')
        kind=kindof(en) if en else okind
        c=cls(t,kind,None)
        # which cluster kind owns it
    ck=re.search(r'\d+(crun|ccm|dc|dw)(\d+)$',outer); own=ck.group(1) if ck else 'other'
    r_=r
    if mainfr is not None and mainfr[2] not in('?','0'):
        ln_=int(mainfr[2]) if mainfr[2] not in('?','0') else 0; rp=rep.get(ln_)
        key='unit repeated>=4x in cluster' if rp and rp[0]>=4 else ('unit in cluster (shape unique/few)' if rp else 'not in a unit (header/tail/helpers)')
    else: key='no main.rs line'
    repb[(key,'all')]+=W_
    if r_<=0.5: repb[(key,'le0.5')]+=W_
    for key,cond in (('all',True),('le0.5',r_<=0.5),('le0.1',r_<=0.1)):
        if cond: tabs[key][c]+=W_
    kinds[own][c]+=W_
    if any(fn.startswith('u0_') for fn,*_ in fr) and own in('dc','crun','ccm','dw'):
        for fn,*_ in fr:
            if fn.startswith('u0_'): u0c[fn][0].add(outer); u0c[fn][1]+=W_; break
tot={k:sum(v.values()) for k,v in tabs.items()}
print('executed bytes: all %d, rate<=0.5: %d, rate<=0.1: %d'%(tot['all'],tot['le0.5'],tot['le0.1']))
print('%-52s %9s %6s %9s %6s %9s'%('origin class','all','%','<=0.5','%','<=0.1'))
for c,v in tabs['all'].most_common():
    print('%-52s %9d %5.1f%% %9d %5.1f%% %9d'%(c,v,100*v/tot['all'],tabs['le0.5'][c],100*tabs['le0.5'][c]/max(1,tot['le0.5']),tabs['le0.1'][c]))
print('--- by owning function kind (outermost fn), all rates')
for k,cn in kinds.items():
    t=sum(cn.values()); print(k,t,[(c[:28],round(100*v/t)) for c,v in cn.most_common(6)])
# inlined u0 duplicates
multi=sum(v[1] for n,v in u0c.items() if len(v[0])>1); allu=sum(v[1] for v in u0c.values())
print('inlined u0 bodies: bytes executed %d; in u0 fns inlined in >1 outer fn: %d (%d fns)'%(allu,multi,sum(1 for v in u0c.values() if len(v[0])>1)))

print('--- by unit repetition (all / rate<=0.5)')
for key in sorted(set(k for k,_ in repb)): print('%-45s %9d %9d'%(key,repb[(key,'all')],repb[(key,'le0.5')]))

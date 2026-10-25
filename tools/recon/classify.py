import os,re,sys,glob,collections,json
T='/root/verilator-og-reference/test_regress/t'
def calls(src,name):
    out=[];i=0
    pat=re.compile(r'\btest\.'+name+r'\(')
    for m in pat.finditer(src):
        j=m.end();d=1;q=None
        while j<len(src) and d:
            c=src[j]
            if q:
                if c=='\\': j+=1
                elif c==q: q=None
            elif c in '"\'': q=c
            elif c=='(': d+=1
            elif c==')': d-=1
            j+=1
        out.append(src[m.end():j-1])
    return out
def strip_comments(s):
    return re.sub(r'(?m)^\s*#.*$','',s)
FEATS=[ # tag, regex on py(flags) text
 ('timing',r'--timing|--binary|--no-timing|-Wno-fatal.*timing|--timescale'),
 ('binary',r'--binary'),('exe_main',r'--main\b'),
 ('trace',r'--trace\b|--trace-vcd|--trace-fst|--trace-saif|--trace-structs|--trace-params|--trace-depth|--trace-max|--trace-threads|--trace-underscore'),
 ('trace_fst',r'--trace-fst'),('trace_saif',r'--trace-saif'),
 ('coverage',r'--coverage|--no-coverage|verilator_coverage'),
 ('protect_lib',r'--protect-|--lib-create|protect-lib'),
 ('lib_create',r'--lib-create'),
 ('hierarchical',r'--hierarchical|hier_block|--hierarchy|trace_hier'),
 ('systemc',r'(?<![\w-])--sc\b|--pins|--sp\b|--sc-|have_sc'),
 ('vpi',r'--vpi|pli_filename|make_pli|use_libvpi|--public-flat|--public\b'),
 ('x_assign',r'--x-assign|--x-initial|--no-x-initial|x-initial-edge|rand-reset|--x-'),
 ('threads',r'threads\s*=|--threads|vltmt|--no-threads|--hierarchical-threads'),
 ('savable',r'--savable'),
 ('xml_json',r'--xml|--json-only|--json'),
 ('debug_dump',r'--debug\b|--dump-|--debugi|--debug-|--no-skip-identical|--stats|--dumpi|--gdb|--dump'),
 ('stats',r'--stats|test\.stats'),
 ('lint_only',r'--lint-only|test\.lint\('),
 ('assertions',r'--assert|--assert-case|--no-assert|--cc-assert'),
 ('opt_flags',r'-O[0-3sdgx]|--f(no)?[a-z-]+|-fno-|-f[a-z]+|--no-opt|--inline|--flatten|--unroll|--expand|--output-split|--merge-const|--comp-limit|--reloop'),
 ('output_split',r'--output-split|--comp-limit|-fmerge|--no-merge'),
 ('language_std',r'--language|\+1800|\+1364|\+1800-20|--default-language'),
 ('coverage_toggle',r'--coverage-toggle|--coverage-line|--coverage-user|--coverage-expr|--coverage-underscore|--coverage-max|--coverage-all'),
 ('profile',r'--prof-|--profile|gantt|profcfunc'),
 ('mod_prefix',r'--prefix|--mod-prefix|--top-module|--protect-ids|--protect-key'),
 ('cmake',r'verilator_make_cmake|cmake'),
 ('make_args',r'--build\b|-j\b|--build-jobs|-MAKEFLAGS|-CFLAGS|-LDFLAGS|-LDLIBS|--exe|-CC|--cc\b|--no-std|--no-unsupported|-Mdir'),
 ('waiver_vlt',r'\.vlt|--waiver|--bbox|--timescale-override|lint_off|--no-pins64|--pins'),
 ('warnings_cfg',r'-Wall|-Wno-|-Werror|-Wwarn|-Wfuture|-Wpedantic|--Wno|--Wwarn|-Wno-fatal|-Wno-lint|-Wno-style'),
 ('preproc_only',r'-E\b|--preproc|-P\b|--no-line|--pp-only|-y\b|-v\b|\+libext|--relative|-F\b'),
 ('gdb_rr_runtime',r'\+verilator\+|plusarg|test\.run_env|run_env|all_run_flags'),
 ('runtime_opts',r'\+verilator\+'),
 ('randomize',r'--x-|rand_reset|randReset|\+verilator\+rand'),
 ('cmd_run',r'test\.run\('),
]
VFEATS=[
 ('dpi',r'import\s+"DPI(-C)?"|export\s+"DPI(-C)?"'),
 ('dpi_export',r'export\s+"DPI'),
 ('vpi_dollar',r'\$(?:vpi|test_plusargs)|vpi_'),
 ('class_oop',r'\bclass\b'),
 ('constrained_random',r'\brandomize\b|\bconstraint\b|\brandc?\b\s'),
 ('sva',r'\bassert\s+property|\bproperty\b|\bsequence\b|\bcover\s+property|\bexpect\b'),
 ('delays_timing_ctl',r'#\s*\d|@\s*\(|\bwait\s*\(|\bfork\b|\bevent\b'),
 ('fork',r'\bfork\b'),
 ('interface',r'\binterface\b'),
 ('generate',r'\bgenerate\b|\bgenvar\b'),
 ('string_real',r'\bstring\b|\breal\b|\bshortreal\b'),
 ('queue_assoc',r'\[\$\]|\[\*\]|\bassociativ'),
 ('dollar_c',r'\$c\b|\$c\('),
 ('four_state_x',r"\b\d*'[bB][01xXzZ_]*[xXzZ]|\bz\b"),
 ('system_funcs_file',r'\$fopen|\$fgets|\$fscanf|\$readmem|\$fwrite|\$fdisplay|\$sscanf'),
 ('uvm',r'uvm_'),
 ('udp_gate',r'\bprimitive\b|\bnmos\b|\bpmos\b|\bcmos\b|\btran\b'),
 ('specify',r'\bspecify\b|\$setup'),
 ('config_lib',r'\bconfig\b|\bliblist\b'),
 ('covergroup',r'\bcovergroup\b'),
 ('verilator_pragma',r'/\*\s*verilator|//\s*verilator|\bverilator_|`ifdef\s+VERILATOR|`verilator'),
 ('stop_display_finish',r'\$finish|\$stop|\$write|\$display'),
 ('time_funcs',r'\$time|\$realtime|\$timeformat|\$printtimescale'),
 ('wave_dump',r'\$dumpvars|\$dumpfile'),
]
rows=[];
for py in sorted(glob.glob(T+'/t_*.py')):
    n=os.path.basename(py)[:-3]
    raw=open(py,encoding='latin-1').read()
    src=strip_comments(raw)
    for cm in set(re.findall(r'import\s+(\w+_common)',raw)):
        cp=T+'/'+cm+'.py'
        if os.path.exists(cp): src+='\n'+strip_comments(open(cp,encoding='latin-1').read())
    if re.search(r'_sc(_|$)',n): src+='\n--sc\n'
    sc=re.findall(r'^\s*test\.scenarios\((.*?)\)',src,re.M)
    scen=sorted(set(x for s in sc for x in re.findall(r'["\']([^,"\']+)["\']',s)))
    vsrc=''
    vfiles=[f for f in glob.glob(T+'/'+n+'.*') if f.endswith(('.v','.sv','.vh','.vlt'))]
    # also top_filename redirect
    for m in re.finditer(r'top_filename\s*=\s*["\']([^"\']+)',src):
        p=os.path.join(T,'..',m.group(1))
        if os.path.exists(p) and p not in vfiles: vfiles.append(p)
    for f in vfiles:
        try: vsrc+=open(f,encoding='latin-1').read()
        except: pass
    comp=calls(src,'compile'); lint=calls(src,'lint'); ex=calls(src,'execute')
    runs=calls(src,'run')
    golden_exists=os.path.exists(T+'/'+n+'.out')
    n_out=len(glob.glob(T+'/'+n+'*.out'))
    cf=[]
    def failinfo(cs):
        r=set()
        for a in cs:
            m=re.search(r'fails\s*=\s*([^,)]+)',a)
            if m:
                v=m.group(1).strip()
                r.add('T' if v=='True' else 'any' if "any" in v else 'cond:'+v[:20])
        return r
    fc=failinfo(comp+lint); fe=failinfo(ex)
    exp_file=any('expect_filename' in a for a in comp+lint)
    exp_inline=any(re.search(r'\bexpect\s*=',a) for a in comp+lint+ex)
    ex_exp_file=any('expect_filename' in a for a in ex)
    is_dist = 'dist' in scen and len(scen)==1
    feats=set()
    for t,rx in FEATS:
        if re.search(rx,src): feats.add(t)
    for t,rx in VFEATS:
        if re.search(rx,vsrc): feats.add(t)
    if re.search(r'verilated_std|--timing|--binary',src) : pass
    # inspect generated artifacts
    inspect = bool(re.search(r'file_grep(_not|_count|_any)?\(\s*(test\.(stats|main_filename|obj_dir)|test\.obj_dir|test\.compile_log|[^,]*(obj_dir|\.stats|\.cpp|\.h\b|\.xml|\.json|\.tree|\.dot|_stats|\.sv\b))',src))
    uses_stats='test.stats' in src
    dumps=bool(re.search(r'--debug\b|--dump|--stats|--xml|--json|--debugi|--dumpi|--debug-|--no-skip-identical|\.tree|--cc-assert',src))
    ident_nonlog = bool(re.search(r'files_identical(_sorted)?\(',src))
    uses_extract='test.extract(' in src
    # classify
    if is_dist or 'dist' in scen:
        klass='dist'
    elif (fc or exp_file) and comp+lint:
        klass='diag_text' if (exp_file or exp_inline) else 'diag_fail_nogold'
    elif uses_stats or uses_extract or dumps or inspect:
        klass='internal_inspect'
    elif lint and not comp:
        klass='lint_accept' + ('_golden' if exp_file else '')
    elif ex or comp:
        klass='semantic_sim'
    else:
        klass='other'
    # sub-flag: sim with output golden / custom run
    sub=[]
    if ex_exp_file: sub.append('exec_golden')
    if fe: sub.append('exec_fails')
    if runs: sub.append('custom_run')
    if klass=='semantic_sim' and not ex: sub.append('compile_only')
    if re.search(r'verilator_coverage|verilator_gantt|verilator_profcfunc|verilator_ccache|verilator_includer',src): sub.append('aux_tool')
    if exp_file and lint and not fc: sub.append('lint_warn_golden')
    tcount=0
    rows.append(dict(test=n,scen=','.join(scen),kind=('lint' if lint and not comp else 'compile' if comp else 'none')+('+exec' if ex else ''),
        cfails=','.join(sorted(fc)),efails=','.join(sorted(fe)),golden_out=int(golden_exists),n_out=n_out,expect_file=int(exp_file),expect_inline=int(exp_inline),
        klass=klass,sub=','.join(sub),feats=','.join(sorted(feats)),nv=len(vfiles)))
cols=['test','scen','kind','cfails','efails','golden_out','n_out','expect_file','expect_inline','klass','sub','feats','nv']
with open('/root/carcilator/docs/recon/tests.tsv','w') as f:
    f.write('\t'.join(cols)+'\n')
    for r in rows: f.write('\t'.join(str(r[c]) for c in cols)+'\n')
json.dump(rows,open('/tmp/claude-0/-root/ab60323b-a8a9-4332-b33b-cff714a325e2/scratchpad/rows.json','w'))
print(len(rows))

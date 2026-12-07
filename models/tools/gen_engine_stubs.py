"""Engine function stubs: one `impl Engine` block per engine C file, every function with its Rust signature and a
`todo!()` body. The signatures of exported (non-static) functions are the contract between the engine agents; static
functions are private to their file and the owning agent may reshape them.

Usage: python3 tools/gen_engine_stubs.py [--check]   (writes crates/pcievhost/src/{utils,pcie,ltssm,displink,mem}.rs)
"""
import re, sys, subprocess

SRC = '/root/lab/pcievhost-oracle/src/'
FILES = {'pcie_utils.c': 'utils', 'pcie.c': 'pcie', 'ltssm.c': 'ltssm', 'displink.c': 'displink', 'mem.c': 'mem'}
ASYNC = set()
out = subprocess.run(['python3', '-I', 'tools/async_set.py', SRC], capture_output=True, text=True).stdout
for line in out.split('ASYNC')[1].splitlines()[1:]:
    if ':' in line:
        ASYNC.update(line.split(':', 1)[1].split())
# the receive path is synchronous (PORTING.md section 6)
RX_SYNC = {'ExtractPhyInput', 'ProcessInput', 'PcieSendErrMsg', 'UpdateConsumedFC', 'CheckContDisp'}
ASYNC -= RX_SYNC


KEYWORDS = {'type', 'ref', 'match', 'loop', 'move', 'fn', 'impl', 'self', 'mod', 'use', 'where', 'in', 'box', 'crate', 'dyn',
            'super', 'trait', 'unsafe', 'yield', 'async', 'await', 'final', 'override', 'priv', 'abstract', 'become', 'do',
            'macro', 'typeof', 'unsized', 'virtual', 'try', 'gen'}


def snake(n):
    s = re.sub(r'([a-z0-9])([A-Z])', r'\1_\2', n)
    s = re.sub(r'([A-Z]+)([A-Z][a-z])', r'\1_\2', s)
    s = s.lower()
    return s + '_' if s in KEYWORDS else s


SCALAR = {'int': 'i32', 'signed': 'i32', 'long': 'i64', 'short': 'i16', 'unsigned': 'u32', 'unsigned int': 'u32',
          'uint32_t': 'u32', 'int32_t': 'i32', 'uint64_t': 'u64', 'int64_t': 'i64', 'uint16_t': 'u16', 'int16_t': 'i16',
          'uint8_t': 'u8', 'int8_t': 'i8', 'unsigned char': 'u8', 'char': 'i8', 'bool': 'bool', 'double': 'f64',
          'config_t': 'i32', 'unsigned long': 'u64', 'long long': 'i64', 'PktData_t': 'PktData', 'TS_t': 'Ts',
          'ConfigLinkInit_t': 'crate::ltssm::ConfigLinkInit'}


def rust_param(p):
    """(name or None to drop, type, note)"""
    p = re.sub(r'\bregister\b', '', p).strip()
    if p in ('void', ''):
        return None
    m = re.match(r'(.*?)([A-Za-z_]\w*)\s*(\[[^\]]*\])*$', p)
    ty, name, arr = m.group(1), m.group(2), m.group(3)
    const_target = bool(re.match(r'\s*const\b', ty))
    ty = re.sub(r'\bconst\b', '', ty)
    ptr = ty.count('*') + (1 if arr else 0)
    base = ' '.join(ty.replace('*', ' ').split())
    if base in ('pPcieModelState_t', 'PcieModelState_t'):
        return ('', '', 'the node state is self')
    if name == 'node' and base in ('int', 'uint32_t', 'unsigned', 'unsigned int') and ptr == 0:
        return ('', '', 'node is self')
    if base in ('pFlowControl_t', 'pUserConfig_t', 'FlowControl_t', 'UserConfig_t', 'pLinkEventCount_t'):
        return ('', '', f'{name} is a field of self')
    if base in ('void',) and ptr:
        return ('', '', f'{name}: the user pointer (closures capture their state)')
    rn = snake(name)
    if base == 'pPkt_t' or (base in ('sPkt_t',) and ptr):
        return (rn, 'PktId', '')
    if base == 'pTS_t' or (base == 'TS_t' and ptr):
        return (rn, 'Option<&Ts>', '')
    if base == 'callback_t':
        return (rn, 'Option<PktCallback>', '')
    if base == 'os_callback_t':
        return (rn, 'Option<OsCallback>', '')
    if base == 'flit_callback_t':
        return (rn, 'Option<FlitCallback>', '')
    if base == 'pPktData_t':
        return (rn, '&mut [PktData]' if not const_target else '&[PktData]', '')
    if base == 'PktData_t' and ptr == 2:
        return (rn, '&mut usize', 'out-pointer into the new packet\'s data: the index of that position')
    if base == 'char' and ptr == 1:
        return (rn, '&str' if const_target else '&mut String', '')
    if base == 'char' and ptr == 2:
        return (rn, '&mut Vec<String>', 'C char**')
    t = SCALAR.get(base)
    if t is None:
        return (rn, f'/* C: {p} */ ()', 'UNMAPPED')
    if ptr == 0:
        return (rn, t, '')
    if ptr == 1:
        return (rn, f'&[{t}]' if const_target else f'&mut [{t}]', 'pointer: slice (C length implicit); a single out-value is a one-element slice')
    return (rn, f'/* C: {p} */ ()', 'UNMAPPED')


def rust_ret(t):
    t = ' '.join(re.sub(r'\b(static|inline|extern|EXTERN|const)\b', '', t).split())
    if t in ('void', ''):
        return ''
    if t in ('pPktData_t', 'PktData_t *', 'PktData_t*'):
        return ' -> Option<PktId>'
    if t == 'pPkt_t':
        return ' -> Option<PktId>'
    if t in SCALAR:
        return f' -> {SCALAR[t]}'
    if t in ('char *', 'char*', 'const char *'):
        return ' -> String'
    if t in ('int *', 'int*'):
        # (GetRawTsSymbols: a pointer to a TS's TS_LENGTH raw symbols)
        return ' -> [i32; TS_LENGTH]'
    return f' -> /* C: {t} */ ()'


def strip(t):
    t = re.sub(r'/\*.*?\*/', ' ', t, flags=re.S)
    t = re.sub(r'//[^\n]*', ' ', t)
    return t


report = []
for cfile, mod in FILES.items():
    t = strip(open(SRC + cfile, errors='replace').read())
    fns = []
    for m in re.finditer(r'^((?:static\s+|inline\s+|EXTERN\s+|extern\s+)*)([A-Za-z_][\w\s\*]*?)\b([A-Za-z_]\w*)\s*\(([^;{]*?)\)\s*\{', t, flags=re.M):
        quals, ret, name, params = m.group(1), m.group(2), m.group(3), m.group(4)
        if name in ('if', 'while', 'for', 'switch', 'else'):
            continue
        is_static = 'static' in quals or 'static' in ret
        ps = [x.strip() for x in re.split(r',(?![^()]*\))', ' '.join(params.split()))] if params.strip() else []
        args, notes = [], []
        for p in ps:
            r = rust_param(p)
            if r is None:
                continue
            n, ty, note = r
            if note:
                notes.append(note if n == '' else f'{n}: {note}')
            if n:
                args.append(f'{n}: {ty}')
        rs = ', '.join(['&mut self'] + args)
        a = 'async ' if name in ASYNC else ''
        vis = 'pub(crate) ' if is_static else 'pub '
        unm = any('UNMAPPED' in x for x in notes)
        fns.append((name, f"    /// C: {cfile}:{name}{' (static: the owner may reshape it)' if is_static else ''}\n"
                          + ''.join(f'    // SIG: {x}\n' for x in notes if 'UNMAPPED' in x or 'slice' in x)
                          + f"    #[allow(unused_variables)]\n    {vis}{a}fn {snake(name)}({rs}){rust_ret(ret)} {{\n        todo!(\"C: {cfile}:{name}\")\n    }}\n"))
        report.append(f'{cfile}:{name} {"static " if is_static else ""}{"async " if a else ""}{"UNMAPPED" if unm else ""}')
    ext = {'utils': 'UtilsState', 'pcie': 'PcieState', 'ltssm': 'LtssmState', 'displink': 'DispState'}.get(mod)
    ext_decl = (f'/// Per-node state of {cfile} that `node::Engine` does not already hold (`Engine::{mod}_x`). The owning engine group adds\n'
                f'/// fields here instead of editing `node.rs`; `Default` must equal the C initial values.\n'
                f'#[derive(Clone, Debug, Default)]\npub struct {ext} {{}}\n\n') if ext else ''
    extra = ext_decl + {
        'mem': '/// mem.c per-node state (`PrimaryTable[node]` and what hangs off it). Group E3 fills in the fields.\n'
               '#[derive(Clone, Debug, Default)]\npub struct MemState {}\n\n',
        'ltssm': '/// `ConfigLinkInit_t` (ltssm.h): `LINK_INIT_NO_CHANGE` (-1) leaves a setting as it is.\n'
                 '#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub struct ConfigLinkInit {\n'
                 '    pub ltssm_linknum: i32,\n    pub ltssm_n_fts: i32,\n    pub ltssm_ts_ctl: i32,\n    pub ltssm_detect_quiet_to: i32,\n'
                 '    pub ltssm_enable_tests: i32,\n    pub ltssm_force_tests: i32,\n    pub ltssm_poll_active_tx_count: i32,\n'
                 '    pub ltssm_disable_disp_state: i32,\n}\n\n/// `LINK_INIT_NO_CHANGE`.\npub const LINK_INIT_NO_CHANGE: i32 = -1;\n\n'
                 'impl Default for ConfigLinkInit {\n    /// `INIT_CFG_LINK_STRUCT`: every field `LINK_INIT_NO_CHANGE`.\n    fn default() -> Self {\n'
                 '        let n = LINK_INIT_NO_CHANGE;\n        ConfigLinkInit { ltssm_linknum: n, ltssm_n_fts: n, ltssm_ts_ctl: n, ltssm_detect_quiet_to: n,'
                 ' ltssm_enable_tests: n, ltssm_force_tests: n, ltssm_poll_active_tx_count: n, ltssm_disable_disp_state: n }\n    }\n}\n\n',
    }.get(mod, '')
    hdr = (f'// SPDX-License-Identifier: GPL-3.0-or-later\n//! C: {cfile}. Engine port (PORTING.md sections 5 and 6). Generated stubs by '
           f'tools/gen_engine_stubs.py: replace each `todo!()` with the port; keep exported signatures.\n\n'
           '#![allow(clippy::needless_return, clippy::collapsible_if, clippy::collapsible_else_if)]\n\n'
           'use crate::node::Engine;\n#[allow(unused_imports)]\nuse crate::types::*;\n\n' + extra + 'impl Engine {\n')
    body = '\n'.join(f for _, f in fns)
    if __name__ == '__main__' and '--check' not in sys.argv:
        dst = f'crates/pcievhost/src/{mod}.rs'
        prev = open(dst).read()
        keep = prev.split('// ---- engine stubs')[0] if '// ---- engine stubs' in prev else ''
        open(dst, 'w').write(hdr + body + '}\n')
if __name__ == '__main__':
    print('\n'.join(report))
if __name__ == '__main__':
    print(f'{len(report)} functions; async {sum(1 for r in report if "async" in r)}; unmapped {sum(1 for r in report if "UNMAPPED" in r)}', file=sys.stderr)

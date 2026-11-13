#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#include <stdio.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static vpiHandle V(const char *n) { return vpi_handle_by_name((char *)n, 0); }
static int ty(vpiHandle h) { return h ? vpi_get(vpiType, h) : -99; }
static int nameis(vpiHandle h, const char *n) { const char *s = h ? vpi_get_str(vpiName, h) : NULL; return n ? (s && !strcmp(s, n)) : (s == NULL || *s == 0); }
static int fullis(vpiHandle h, const char *n) { const char *s = h ? vpi_get_str(vpiFullName, h) : NULL; return s && !strcmp(s, n); }
static int cnt(vpiHandle it) { int n = 0; vpiHandle c; if (!it) return 0; while ((c = vpi_scan(it))) { n++; vpi_release_handle(c); } return n; }
static int has(vpiHandle it, const char *name, int type) { int f = 0; vpiHandle c; if (!it) return 0; while ((c = vpi_scan(it))) { const char *n = vpi_get_str(vpiName, c); if (n && !strcmp(n, name) && (type < 0 || vpi_get(vpiType, c) == type)) f = 1; vpi_release_handle(c); } return f; }
static int lrv(vpiHandle h, int which) { vpiHandle c = h ? vpi_handle(which, h) : NULL; if (!c) return -999; s_vpi_value v; v.format = vpiIntVal; vpi_get_value(c, &v); vpi_release_handle(c); return v.value.integer; }
static vpiHandle nth(vpiHandle it, int k) { vpiHandle c, r = NULL; int i = 0; if (!it) return NULL; while ((c = vpi_scan(it))) { if (i++ == k) r = c; else vpi_release_handle(c); } return r; }
static PLI_INT32 probe(p_cb_data d) {
  vpiHandle t = V("t");
  // 37.11 instance arrays (vpiModuleArray)
  vpiHandle ls = V("t.ls");
  CHK("37.11.module-array-type", ty(ls) == vpiModuleArray);
  CHK("37.11.array-name", nameis(ls, "ls") && fullis(ls, "t.ls"));
  CHK("37.11.array-size", ls && vpi_get(vpiSize, ls) == 2);
  vpiHandle e0 = ls ? vpi_handle_by_index(ls, 0) : NULL, e1 = ls ? vpi_handle_by_index(ls, 1) : NULL;
  CHK("37.11.access-by-index", ty(e0) == vpiModule && fullis(e0, "t.ls[0]") && fullis(e1, "t.ls[1]"));
  CHK("37.11.array-range", lrv(ls, vpiLeftRange) == 0 && lrv(ls, vpiRightRange) == 1 && cnt(vpi_iterate(vpiRange, ls)) == 1);
  CHK("37.11.iterate-module-array", cnt(vpi_iterate(vpiModuleArray, t)) == 1 && has(vpi_iterate(vpiModuleArray, t), "ls", vpiModuleArray));
  CHK("37.11.array-elements-iteration", cnt(vpi_iterate(vpiModule, ls)) == 2);
  CHK("37.11.element-parent-is-array", ty(e0 ? vpi_handle(vpiParent, e0) : NULL) == vpiModuleArray);
  CHK("37.11.not-a-gen-scope-array", vpi_iterate(vpiGenScopeArray, t) == NULL);
  // 37.12 scope: named block, task, function, clocking block
  vpiHandle nb = V("t.named_blk"), tk = V("t.tk"), fn = V("t.fn"), cb = V("t.cb");
  CHK("37.12.named-begin-scope", ty(nb) == vpiNamedBegin && nameis(nb, "named_blk") && fullis(nb, "t.named_blk"));
  CHK("37.12.task-scope", ty(tk) == vpiTask && fullis(tk, "t.tk"));
  CHK("37.12.function-scope", ty(fn) == vpiFunction && fullis(fn, "t.fn"));
  CHK("37.12.clocking-block-scope", ty(cb) == vpiClockingBlock && fullis(cb, "t.cb"));
  CHK("37.12.internal-scope-lists-them", has(vpi_iterate(vpiInternalScope, t), "named_blk", vpiNamedBegin) && has(vpi_iterate(vpiInternalScope, t), "tk", vpiTask) && has(vpi_iterate(vpiInternalScope, t), "cb", vpiClockingBlock));
  CHK("37.12.task-func-iteration", cnt(vpi_iterate(vpiTaskFunc, t)) == 2 && has(vpi_iterate(vpiTaskFunc, t), "tk", vpiTask) && has(vpi_iterate(vpiTaskFunc, t), "fn", vpiFunction));
  CHK("37.12.clocking-block-iteration", cnt(vpi_iterate(vpiClockingBlock, t)) == 1 && has(vpi_iterate(vpiClockingBlock, t), "cb", vpiClockingBlock));
  CHK("37.12.no-gen-scope-among-them", vpi_iterate(vpiGenScope, t) == NULL);
  CHK("37.12.scope-of-task-is-module", ty(tk ? vpi_handle(vpiScope, tk) : NULL) == vpiModule);
  // 37.13/37.41 io decl of a task
  vpiHandle ti = tk ? vpi_iterate(vpiIODecl, tk) : NULL, a = nth(ti, 0);
  ti = tk ? vpi_iterate(vpiIODecl, tk) : NULL; vpiHandle b = nth(ti, 1);
  CHK("37.13.task-io-decl-names", nameis(a, "a") && nameis(b, "b") && ty(a) == vpiIODecl);
  CHK("37.13.task-io-decl-direction", a && b && vpi_get(vpiDirection, a) == vpiInput && vpi_get(vpiDirection, b) == vpiOutput);
  CHK("37.13.task-io-decl-size", a && vpi_get(vpiSize, a) == 32);
  CHK("37.13.task-io-decl-typespec", ty(a ? vpi_handle(vpiTypespec, a) : NULL) == vpiIntTypespec);
  vpiHandle lf = V("t.ls[0]"); vpiHandle li = lf ? vpi_iterate(vpiIODecl, lf) : NULL, ia = nth(li, 0);
  CHK("37.13.module-io-decl-typespec-range", ia && nameis(ia, "i") && ty(vpi_handle(vpiTypespec, ia)) == vpiLogicTypespec && lrv(ia, vpiLeftRange) == 4 && lrv(ia, vpiRightRange) == 0);
  // 37.27 named events
  vpiHandle ei = vpi_iterate(vpiNamedEvent, t);
  CHK("37.27.named-event-iteration", cnt(ei) == 1 && has(vpi_iterate(vpiNamedEvent, t), "ev", vpiNamedEvent));
  vpiHandle ev = nth(vpi_iterate(vpiNamedEvent, t), 0);
  CHK("37.27.named-event-names", nameis(ev, "ev") && fullis(ev, "t.ev"));
  CHK("37.27.named-event-typespec", ty(ev ? vpi_handle(vpiTypespec, ev) : NULL) == vpiEventTypespec);
  vpiHandle ea = nth(vpi_iterate(vpiNamedEventArray, t), 0);
  CHK("37.27.named-event-array", ty(ea) == vpiNamedEventArray && nameis(ea, "evs") && cnt(vpi_iterate(vpiRange, ea)) == 1 && lrv(ea, vpiLeftRange) == 0 && lrv(ea, vpiRightRange) == 1);
  CHK("37.27.event-array-typespec", ty(ea ? vpi_handle(vpiTypespec, ea) : NULL) == vpiArrayTypespec);
  // 37.28 parameters
  vpiHandle P = V("t.P"), LP = V("t.LP");
  CHK("37.28.local-param-property", P && LP && vpi_get(vpiLocalParam, P) == 0 && vpi_get(vpiLocalParam, LP) == 1);
  CHK("37.28.param-typespec", ty(P ? vpi_handle(vpiTypespec, P) : NULL) == vpiIntTypespec && ty(LP ? vpi_handle(vpiTypespec, LP) : NULL) == vpiLogicTypespec);
  CHK("37.28.param-range", lrv(LP, vpiLeftRange) == 3 && lrv(LP, vpiRightRange) == 0 && lrv(P, vpiLeftRange) == -999 && lrv(P, vpiRightRange) == -999);
  vpiHandle pa = nth(vpi_iterate(vpiParamAssign, V("t")), 0);
  CHK("37.28.param-assign", cnt(vpi_iterate(vpiParamAssign, V("t"))) == 2 && ty(pa) == vpiParamAssign && nameis(vpi_handle(vpiLhs, pa), "P") && lrv(pa, vpiRhs) == 7);
  // 37.6/37.7/37.8 interface: modport, interface tf decl
  vpiHandle bi = V("t.bi");
  CHK("37.6.interface-type", ty(bi) == vpiInterface);
  vpiHandle mp = nth(vpi_iterate(vpiModport, bi), 0);
  CHK("37.7.modport", ty(mp) == vpiModport && nameis(mp, "mp"));
  vpiHandle mi = mp ? vpi_iterate(vpiIODecl, mp) : NULL, md = nth(mi, 0);
  mi = mp ? vpi_iterate(vpiIODecl, mp) : NULL; vpiHandle mv = nth(mi, 1);
  CHK("37.7.modport-io-decls", cnt(mp ? vpi_iterate(vpiIODecl, mp) : NULL) == 3 && nameis(md, "data") && nameis(mv, "vld"));
  CHK("37.7.modport-directions", md && mv && vpi_get(vpiDirection, md) == vpiInput && vpi_get(vpiDirection, mv) == vpiOutput);
  vpiHandle tf = bi ? vpi_iterate(vpiInterfaceTfDecl, bi) : NULL;
  CHK("37.8.interface-tf-decl", cnt(bi ? vpi_iterate(vpiInterfaceTfDecl, bi) : NULL) == 2 && has(tf, "itk", vpiInterfaceTfDecl));
  vpiHandle tfd = nth(bi ? vpi_iterate(vpiInterfaceTfDecl, bi) : NULL, 0);
  CHK("37.8.access-type", tfd && vpi_get(vpiAccessType, tfd) == vpiForkJoinAcc);
  vpi_control(vpiFinish, 0);
  return 0;
}
static void reg(void) { s_cb_data cb = {0}; cb.reason = cbStartOfSimulation; cb.cb_rtn = probe; vpi_register_cb(&cb); }
void (*vlog_startup_routines[])(void) = {reg, 0};

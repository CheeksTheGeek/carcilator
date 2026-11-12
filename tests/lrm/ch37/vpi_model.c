#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#include <stdio.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static int has(vpiHandle it, const char *name) {
  int found = 0; vpiHandle h;
  if (!it) return 0;
  while ((h = vpi_scan(it))) { if (strcmp(vpi_get_str(vpiName, h), name) == 0) found = 1; vpi_free_object(h); }
  return found;
}
static int count(vpiHandle it) { int n = 0; vpiHandle h; if (!it) return 0; while ((h = vpi_scan(it))) { n++; vpi_free_object(h); } return n; }
static vpiHandle H2(const char *n) { return vpi_handle_by_name((char *)n, 0); }
static int ty(const char *n) { vpiHandle h = vpi_handle_by_name((char *)n, 0); return h ? vpi_get(vpiType, h) : -99; }
static PLI_INT32 dummy(p_cb_data d) { return 0; }
static PLI_INT32 probe(p_cb_data d) {
  vpiHandle t = vpi_handle_by_name("t", 0);
  CHK("37.5.module-type", t && vpi_get(vpiType, t) == vpiModule);
  CHK("37.5.module-name", t && strcmp(vpi_get_str(vpiName, t), "t") == 0 && strcmp(vpi_get_str(vpiFullName, t), "t") == 0);
  CHK("37.5.module-defname", t && strcmp(vpi_get_str(vpiDefName, t), "t") == 0);
  vpiHandle u1 = vpi_handle_by_name("t.u1", 0);
  CHK("37.5.submodule-defname", u1 && strcmp(vpi_get_str(vpiDefName, u1), "sub") == 0 && strcmp(vpi_get_str(vpiFullName, u1), "t.u1") == 0);
  vpiHandle top = vpi_iterate(vpiModule, NULL); vpiHandle m = top ? vpi_scan(top) : NULL;
  CHK("37.10.top-module-iteration", m && strcmp(vpi_get_str(vpiName, m), "t") == 0);
  CHK("37.5.module-iterates-submodules", has(vpi_iterate(vpiModule, t), "u1"));
  CHK("37.16.net-type", ty("t.w4") == vpiNet && ty("t.y5") == vpiNet);
  CHK("37.16.net-iteration", has(vpi_iterate(vpiNet, t), "w4") && !has(vpi_iterate(vpiNet, t), "r8"));
  CHK("37.17.reg-type", ty("t.r8") == vpiReg && ty("t.l4") == vpiReg);
  CHK("37.17.bit-var", ty("t.b2") == vpiBitVar);
  CHK("37.17.int-var", ty("t.i32") == vpiIntVar);
  CHK("37.17.integer-var", ty("t.ig") == vpiIntegerVar);
  CHK("37.17.byte-var", ty("t.by") == vpiByteVar);
  CHK("37.17.shortint-var", ty("t.si") == vpiShortIntVar);
  CHK("37.17.longint-var", ty("t.li") == vpiLongIntVar);
  CHK("37.17.time-var", ty("t.tm") == vpiTimeVar);
  CHK("37.17.real-var", ty("t.rl") == vpiRealVar);
  CHK("37.17.string-var", ty("t.str") == vpiStringVar);
  CHK("37.17.enum-var", ty("t.en") == vpiEnumVar);
  CHK("37.17.reg-iteration-class", has(vpi_iterate(vpiReg, t), "r8") && !has(vpi_iterate(vpiReg, t), "i32") && !has(vpi_iterate(vpiReg, t), "w4"));
  CHK("37.17.int-iteration-class", has(vpi_iterate(vpiIntVar, t), "i32") && !has(vpi_iterate(vpiIntVar, t), "r8"));
  vpiHandle r8 = vpi_handle_by_name("t.r8", 0);
  CHK("37.17.vector-props", r8 && vpi_get(vpiSize, r8) == 8 && vpi_get(vpiVector, r8) == 1 && vpi_get(vpiScalar, r8) == 0 && vpi_get(vpiSigned, r8) == 0);
  CHK("37.17.signed-prop", vpi_get(vpiSigned, vpi_handle_by_name("t.i32", 0)) == 1);
  vpiHandle l = vpi_handle(vpiLeftRange, r8), rr = vpi_handle(vpiRightRange, r8);
  s_vpi_value v; v.format = vpiIntVal;
  vpi_get_value(l, &v); int lv = v.value.integer; vpi_get_value(rr, &v);
  CHK("37.22.object-range", l && rr && lv == 7 && v.value.integer == 0);
  vpiHandle mem = vpi_handle_by_name("t.mem", 0);
  CHK("37.20.memory-type-size", mem && vpi_get(vpiType, mem) == vpiRegArray && vpi_get(vpiSize, mem) == 4);
  vpiHandle w2 = mem ? vpi_handle_by_index(mem, 2) : NULL;
  v.format = vpiIntVal; if (w2) vpi_get_value(w2, &v);
  CHK("37.20.memory-word-by-index", w2 && v.value.integer == 0x12 && vpi_get(vpiSize, w2) == 8);
  CHK("37.20.memory-iteration", mem && count(vpi_iterate(vpiReg, mem)) == 4);
  CHK("37.28.parameter-type", ty("t.P") == vpiParameter);
  vpiHandle p = vpi_handle_by_name("t.P", 0);
  v.format = vpiIntVal; if (p) vpi_get_value(p, &v);
  CHK("37.28.parameter-value", p && v.value.integer == 7);
  CHK("37.28.parameter-iteration", has(vpi_iterate(vpiParameter, t), "P") && has(vpi_iterate(vpiParameter, t), "LS"));
  CHK("37.28.sub-parameter-override", u1 && ({ vpiHandle q = vpi_handle_by_name("N", u1); s_vpi_value x; x.format = vpiIntVal; if (q) vpi_get_value(q, &x); q && x.value.integer == 5; }));
  vpiHandle ga = vpi_handle_by_name("t.gen", 0);
  CHK("37.85.gen-scope-array", ga && vpi_get(vpiType, ga) == vpiGenScopeArray && vpi_get(vpiSize, ga) == 3);
  vpiHandle g1 = ga ? vpi_handle_by_index(ga, 1) : NULL;
  CHK("37.85.gen-scope-by-index", g1 && vpi_get(vpiType, g1) == vpiGenScope && strcmp(vpi_get_str(vpiFullName, g1), "t.gen[1]") == 0);
  vpiHandle gv = vpi_handle_by_name("t.gen[2].gv", 0);
  v.format = vpiIntVal; if (gv) vpi_get_value(gv, &v);
  CHK("37.85.gen-scope-variable", gv && vpi_get(vpiSize, gv) == 2 && v.value.integer == 3);
  CHK("37.85.gen-scope-array-iteration", count(vpi_iterate(vpiGenScopeArray, t)) == 1 && ({ vpiHandle it = vpi_iterate(vpiGenScopeArray, t), x = it ? vpi_scan(it) : NULL; x && strcmp(vpi_get_str(vpiName, x), "gen") == 0; }));
  CHK("37.85.gen-scope-iteration", ga && count(vpi_iterate(vpiGenScope, ga)) == 3);
  CHK("37.85.if-generate-scope", ty("t.cond") == vpiGenScope && ty("t.cond.cq") == vpiReg);
  CHK("37.12.internal-scope-iteration", has(vpi_iterate(vpiInternalScope, t), "u1") && has(vpi_iterate(vpiInternalScope, t), "gen") && has(vpi_iterate(vpiInternalScope, t), "cond"));
  CHK("37.12.scope-of-variable", gv && ({ vpiHandle sc = vpi_handle(vpiScope, gv); sc && strcmp(vpi_get_str(vpiFullName, sc), "t.gen[2]") == 0; }));
  CHK("37.12.enclosing-module", gv && ({ vpiHandle md = vpi_handle(vpiModule, gv); md && strcmp(vpi_get_str(vpiFullName, md), "t") == 0; }));
  CHK("37.14.port-iteration", u1 && count(vpi_iterate(vpiPort, u1)) == 2);
  CHK("37.13.port-direction", ({ vpiHandle a = vpi_handle_by_name("t.u1.a", 0), y = vpi_handle_by_name("t.u1.y", 0); a && y && vpi_get(vpiDirection, a) == vpiInput && vpi_get(vpiDirection, y) == vpiOutput; }));
  CHK("37.13.iodecl-iteration", u1 && count(vpi_iterate(vpiIODecl, u1)) == 2 && has(vpi_iterate(vpiIODecl, u1), "a") && has(vpi_iterate(vpiIODecl, u1), "y"));
  { vpiHandle it = u1 ? vpi_iterate(vpiIODecl, u1) : NULL, io = it ? vpi_scan(it) : NULL;
    CHK("37.13.iodecl-properties", io && vpi_get(vpiType, io) == vpiIODecl && vpi_get(vpiSize, io) == 5 && vpi_get(vpiVector, io) == 1 && vpi_get(vpiDirection, io) == vpiInput && !strcmp(vpi_get_str(vpiName, io), "a")); }
  { vpiHandle it = u1 ? vpi_iterate(vpiPort, u1) : NULL, p = it ? vpi_scan(it) : NULL;
    CHK("37.14.port-type", p && vpi_get(vpiPortType, p) == vpiPort); }
  vpiHandle us = H2("t.us");
  CHK("37.26.struct-var", us && vpi_get(vpiType, us) == vpiStructVar);
  CHK("37.26.struct-members", us && has(vpi_iterate(vpiMember, us), "a") && has(vpi_iterate(vpiMember, us), "b"));
  { vpiHandle b = H2("t.us.b"); s_vpi_value x; x.format = vpiIntVal; if (b) vpi_get_value(b, &x); CHK("37.26.struct-member-value", b && x.value.integer == 77); }
  { vpiHandle bs = H2("t.r8[1]"); s_vpi_value x; x.format = vpiIntVal; if (bs) vpi_get_value(bs, &x);
    CHK("37.19.bit-select", bs && vpi_get(vpiType, bs) == vpiBitSelect && x.value.integer == 1); }
  { vpiHandle ps = H2("t.r8[7:4]"); s_vpi_value x; x.format = vpiIntVal; if (ps) vpi_get_value(ps, &x);
    CHK("37.19.part-select", ps && vpi_get(vpiType, ps) == vpiPartSelect && x.value.integer == 5 && vpi_get(vpiSize, ps) == 4); }
  s_cb_data cb; memset(&cb, 0, sizeof cb); cb.reason = cbAfterDelay;   s_vpi_time tm; tm.type = vpiSimTime; tm.high = 0; tm.low = 5; cb.time = &tm; cb.cb_rtn = dummy;
  vpiHandle cbh = vpi_register_cb(&cb);
  CHK("37.80.callback-handle", cbh && vpi_get(vpiType, cbh) == vpiCallback);
  CHK("37.80.remove-callback", cbh && vpi_remove_cb(cbh) == 1);
  CHK("37.2.free-object", vpi_free_object(vpi_handle_by_name("t.r8", 0)) == 1);
  return 0;
}
static void reg(void) { s_cb_data cb; memset(&cb, 0, sizeof cb); cb.reason = cbStartOfSimulation; cb.cb_rtn = probe; vpi_register_cb(&cb); }
void (*vlog_startup_routines[])(void) = {reg, 0};

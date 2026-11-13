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
static int hastype(vpiHandle it, int type) { int f = 0; vpiHandle c; if (!it) return 0; while ((c = vpi_scan(it))) { if (vpi_get(vpiType, c) == type) f++; vpi_release_handle(c); } return f; }
static vpiHandle nth0(vpiHandle it) { return it ? vpi_scan(it) : NULL; }
static PLI_INT32 probe(p_cb_data d) {
  vpiHandle t = V("t");
  // 37.9 program
  vpiHandle p = V("t.p1");
  CHK("37.9.program-type", ty(p) == vpiProgram && nameis(p, "p1") && fullis(p, "t.p1"));
  CHK("37.9.program-iteration", cnt(vpi_iterate(vpiProgram, t)) == 1 && has(vpi_iterate(vpiProgram, t), "p1", vpiProgram));
  CHK("37.9.program-not-a-module", cnt(vpi_iterate(vpiModule, t)) == 0);
  CHK("37.9.program-defname", p && !strcmp(vpi_get_str(vpiDefName, p), "prg"));
  CHK("37.9.program-variables", p && has(vpi_iterate(vpiVariables, p), "pv", -1));
  // 37.6 interface instance and 37.29 virtual interface variable
  CHK("37.6.interface-iteration", cnt(vpi_iterate(vpiInterface, t)) == 1 && has(vpi_iterate(vpiInterface, t), "sb", vpiInterface));
  vpiHandle vi = vpi_iterate(vpiVirtualInterfaceVar, t);
  CHK("37.29.virtual-interface-var", has(vpi_iterate(vpiVirtualInterfaceVar, t), "vif", vpiVirtualInterfaceVar) && cnt(vi) == 1);
  // 37.47 continuous assignment, 37.35 primitives, 37.36 UDP
  CHK("37.47.cont-assign-iteration", cnt(vpi_iterate(vpiContAssign, t)) == 1 && hastype(vpi_iterate(vpiContAssign, t), vpiContAssign) == 1);
  CHK("37.35.primitive-iteration", cnt(vpi_iterate(vpiPrimitive, t)) == 2 && has(vpi_iterate(vpiPrimitive, t), "g1", vpiGate));
  CHK("37.36.udp-type", has(vpi_iterate(vpiPrimitive, t), "u1", vpiUdp));
  // 37.31 class definition, 37.33 class variable
  vpiHandle cd = vpi_iterate(vpiClassDefn, t);
  CHK("37.31.class-defn-iteration", cnt(vpi_iterate(vpiClassDefn, t)) == 1 && has(cd, "cls", vpiClassDefn));
  CHK("37.33.class-var", V("t.c1") && ty(V("t.c1")) == vpiClassVar);
  // 37.51 property decl, 37.53 sequence decl, 37.57 let decl
  CHK("37.51.property-decl", cnt(vpi_iterate(vpiPropertyDecl, t)) == 1 && has(vpi_iterate(vpiPropertyDecl, t), "pp", vpiPropertyDecl));
  CHK("37.53.sequence-decl", cnt(vpi_iterate(vpiSequenceDecl, t)) == 1 && has(vpi_iterate(vpiSequenceDecl, t), "sq", vpiSequenceDecl));
  CHK("37.57.let-decl", cnt(vpi_iterate(vpiLetDecl, t)) == 1 && has(vpi_iterate(vpiLetDecl, t), "lt", vpiLetDecl));
  // 37.49/37.50 assertions
  CHK("37.49.assertion-iteration", cnt(vpi_iterate(vpiAssertion, t)) >= 3);
  CHK("37.49.assert-type-name", has(vpi_iterate(vpiAssertion, t), "as1", vpiAssert));
  CHK("37.49.cover-type-name", has(vpi_iterate(vpiAssertion, t), "cv1", vpiCover));
  CHK("37.49.assume-type", hastype(vpi_iterate(vpiAssertion, t), vpiAssume) == 1);
  CHK("37.49.assertion-not-a-scope", V("t.as1") == NULL || ty(V("t.as1")) != vpiNamedBegin);
  CHK("37.12.named-block-around-immediate-assert", ty(V("t.ac")) == vpiNamedBegin);
  // 37.32 class typespec, 37.30 interface typespec of a virtual interface
  vpiHandle cts = V("t.c1") ? vpi_handle(vpiTypespec, V("t.c1")) : NULL, its = V("t.vif") ? vpi_handle(vpiTypespec, V("t.vif")) : NULL;
  CHK("37.32.class-typespec", ty(cts) == vpiClassTypespec && nameis(cts, "cls"));
  CHK("37.30.interface-typespec", ty(its) == vpiInterfaceTypespec);
  // 37.46 net drivers: the continuous assignment of w_and; 37.47 vpiLhs and vpiParent
  vpiHandle wand = V("t.w_and"), dr = wand ? vpi_iterate(vpiDriver, wand) : NULL, ca = nth0(dr);
  CHK("37.46.net-driver-cont-assign", ty(ca) == vpiContAssign);
  CHK("37.47.cont-assign-lhs", ca && fullis(vpi_handle(vpiLhs, ca), "t.w_and"));
  CHK("37.47.cont-assign-parent", ca && ty(vpi_handle(vpiParent, ca)) == vpiModule && fullis(vpi_handle(vpiParent, ca), "t"));
  CHK("37.46.net-driver-prim-term", V("t.w_inv") && cnt(vpi_iterate(vpiDriver, V("t.w_inv"))) == 1 && hastype(vpi_iterate(vpiDriver, V("t.w_inv")), vpiPrimTerm) == 1);
  CHK("37.21.variable-no-driver-is-null", V("t.b") && vpi_iterate(vpiDriver, V("t.b")) == NULL);
  vpi_control(vpiFinish, 0);
  return 0;
}
static void reg(void) { s_cb_data cb = {0}; cb.reason = cbStartOfSimulation; cb.cb_rtn = probe; vpi_register_cb(&cb); }
void (*vlog_startup_routines[])(void) = {reg, 0};

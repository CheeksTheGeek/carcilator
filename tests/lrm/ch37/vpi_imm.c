#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#include <stdio.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static int ty(vpiHandle h) { return h ? vpi_get(vpiType, h) : -99; }
static int fullis(vpiHandle h, const char *n) { const char *s = h ? vpi_get_str(vpiFullName, h) : NULL; return s && !strcmp(s, n); }
static int nameis(vpiHandle h, const char *n) { const char *s = h ? vpi_get_str(vpiName, h) : NULL; return s && !strcmp(s, n); }
static vpiHandle by(const char *n) { return vpi_handle_by_name((char *)n, 0); }
static vpiHandle nth(int type, vpiHandle ref, int k) { vpiHandle it = vpi_iterate(type, ref), c, r = NULL; int i = 0; while (it && (c = vpi_scan(it))) { if (i++ == k) r = c; } return r; }
static PLI_INT32 probe(p_cb_data d) {
  vpiHandle ia = by("t.ia"), ib = by("t.ib"), ic = by("t.ic"), id = by("t.id");
  CHK("37.55.immediate-assert-type", ty(ia) == vpiImmediateAssert && ty(ib) == vpiImmediateAssert);
  CHK("37.55.immediate-assume-cover", ty(ic) == vpiImmediateAssume && ty(id) == vpiImmediateCover);
  vpiHandle e = ia ? vpi_handle(vpiExpr, ia) : NULL;
  CHK("37.55.expression", ty(e) == vpiOperation && vpi_get(vpiOpType, e) == vpiEqOp);
  CHK("37.55.not-deferred", ia && vpi_get(vpiIsDeferred, ia) == 0 && vpi_get(vpiIsFinal, ia) == 0);
  CHK("37.55.deferred", ib && vpi_get(vpiIsDeferred, ib) == 1 && vpi_get(vpiIsFinal, ib) == 0);
  CHK("37.55.final", ic && vpi_get(vpiIsDeferred, ic) == 1 && vpi_get(vpiIsFinal, ic) == 1);
  CHK("37.55.expression-variable", fullis(vpi_handle(vpiExpr, ic), "t.en"));
  vpiHandle pd = nth(vpiPropertyDecl, by("t"), 0), f0 = nth(vpiPropFormalDecl, pd, 0), f1 = nth(vpiPropFormalDecl, pd, 1);
  CHK("37.51.property-decl-name", nameis(pd, "pp"));
  CHK("37.51.formal-names-order", ty(f0) == vpiPropFormalDecl && nameis(f0, "x") && nameis(f1, "y"));
  CHK("37.51.formal-direction", f0 && f1 && vpi_get(vpiDirection, f0) == vpiNoDirection && vpi_get(vpiDirection, f1) == vpiInput);
  CHK("37.51.untyped-formal-no-typespec", f0 && vpi_handle(vpiTypespec, f0) == NULL);
  CHK("37.51.typed-formal-typespec", f1 && ty(vpi_handle(vpiTypespec, f1)) == vpiLogicTypespec);
  vpiHandle sd = nth(vpiSequenceDecl, by("t"), 0), s1 = nth(vpiSeqFormalDecl, sd, 1);
  CHK("37.53.sequence-formals", ty(s1) == vpiSeqFormalDecl && nameis(s1, "y") && vpi_get(vpiDirection, s1) == vpiNoDirection);
  vpi_control(vpiFinish, 0);
  return 0;
}
static void reg(void) { s_cb_data cb = {0}; cb.reason = cbStartOfSimulation; cb.cb_rtn = probe; vpi_register_cb(&cb); }
void (*vlog_startup_routines[])(void) = { reg, 0 };

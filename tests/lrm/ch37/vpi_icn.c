#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#include <stdio.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static int ty(vpiHandle h) { return h ? vpi_get(vpiType, h) : -99; }
static int nameis(vpiHandle h, const char *n) { const char *s = h ? vpi_get_str(vpiName, h) : NULL; return s && !strcmp(s, n); }
static PLI_INT32 probe(p_cb_data d) {
  vpiHandle ic = vpi_handle_by_name("t.ic", 0), y = vpi_handle_by_name("t.y", 0);
  CHK("37.24.interconnect-net-type", ty(ic) == vpiInterconnectNet);
  CHK("37.24.ordinary-net-type", ty(y) == vpiNet);
  vpiHandle it = vpi_iterate(vpiInterconnectNet, vpi_handle_by_name("t", 0)), n = it ? vpi_scan(it) : NULL;
  CHK("37.24.iteration", nameis(n, "ic") && it && vpi_scan(it) == NULL);
  CHK("37.24.size-scalar", ic && vpi_get(vpiSize, ic) == 1 && vpi_get(vpiScalar, ic) == 1);
  CHK("37.24.full-name", ic && !strcmp(vpi_get_str(vpiFullName, ic), "t.ic"));
  vpiHandle nd = vpi_iterate(vpiNettypeDecl, vpi_handle_by_name("t", 0)), nt = nd ? vpi_scan(nd) : NULL;
  CHK("37.23.nettype-decl", ty(nt) == vpiNettypeDecl && nameis(nt, "nt4"));
  CHK("37.23.nettype-typespec", nt && ty(vpi_handle(vpiTypespec, nt)) == vpiLogicTypespec);
  vpiHandle nv = vpi_handle_by_name("t.nv", 0);
  CHK("37.23.user-net-value", nv && vpi_get(vpiSize, nv) == 4);
  vpi_control(vpiFinish, 0);
  return 0;
}
static void reg(void) { s_cb_data cb = {0}; cb.reason = cbStartOfSimulation; cb.cb_rtn = probe; vpi_register_cb(&cb); }
void (*vlog_startup_routines[])(void) = { reg, 0 };

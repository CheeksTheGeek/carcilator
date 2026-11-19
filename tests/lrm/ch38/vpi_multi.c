#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#include <stdio.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static vpiHandle V(const char *n) { return vpi_handle_by_name((char *)n, 0); }
static vpiHandle port(vpiHandle inst, int k) { vpiHandle it = vpi_iterate(vpiPort, inst), c, r = NULL; int i = 0; while (it && (c = vpi_scan(it))) { if (i++ == k) r = c; else vpi_release_handle(c); } return r; }
static PLI_INT32 probe(p_cb_data d) {
  vpiHandle u = V("t.u"), m = V("t.m");
  vpiHandle uy = port(u, 1), ma = port(m, 0), ua = port(u, 0), uen = port(u, 2);
  vpiHandle p = vpi_handle_multi(vpiInterModPath, uy, ma);
  CHK("38.22.handle-multi-intermodpath", p != NULL && vpi_get(vpiType, p) == vpiInterModPath);
  vpiHandle it = p ? vpi_iterate(vpiPort, p) : NULL, a = it ? vpi_scan(it) : NULL, b = it ? vpi_scan(it) : NULL;
  CHK("38.22.path-ports-output-first", a && b && vpi_get(vpiDirection, a) == vpiOutput && vpi_get(vpiDirection, b) == vpiInput);
  CHK("38.22.path-port-names", a && b && !strcmp(vpi_get_str(vpiName, a), "y") && !strcmp(vpi_get_str(vpiName, b), "a"));
  CHK("38.22.path-iteration-ends", it && vpi_scan(it) == NULL);
  vpiHandle p2 = vpi_handle_multi(vpiInterModPath, ma, uy);
  CHK("38.22.argument-order-free", p2 != NULL && vpi_get(vpiType, p2) == vpiInterModPath);
  CHK("38.22.size-mismatch-null", vpi_handle_multi(vpiInterModPath, uy, port(m, 2)) == NULL);
  CHK("38.22.two-inputs-null", vpi_handle_multi(vpiInterModPath, ua, ma) == NULL);
  CHK("38.22.non-port-null", vpi_handle_multi(vpiInterModPath, u, m) == NULL);
  CHK("38.22.other-type-null", vpi_handle_multi(vpiModule, uy, ma) == NULL);
  vpi_control(vpiFinish, 0);
  return 0;
}
static void reg(void) { s_cb_data cb = {0}; cb.reason = cbStartOfSimulation; cb.cb_rtn = probe; vpi_register_cb(&cb); }
void (*vlog_startup_routines[])(void) = { reg, 0 };

#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#include <stdio.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static vpiHandle V(const char *n) { return vpi_handle_by_name((char *)n, 0); }
static int ty(vpiHandle h) { return h ? vpi_get(vpiType, h) : -99; }
static int nameis(vpiHandle h, const char *n) { const char *s = h ? vpi_get_str(vpiName, h) : NULL; return n ? (s && !strcmp(s, n)) : (s == NULL || *s == 0); }
static int cnt(vpiHandle it) { int n = 0; vpiHandle c; if (!it) return 0; while ((c = vpi_scan(it))) { n++; vpi_release_handle(c); } return n; }
static int has(vpiHandle it, const char *name, int type) { int f = 0; vpiHandle c; if (!it) return 0; while ((c = vpi_scan(it))) { const char *n = vpi_get_str(vpiName, c); if (n && !strcmp(n, name) && (type < 0 || vpi_get(vpiType, c) == type)) f = 1; vpi_release_handle(c); } return f; }
static int fails = 0, starts = 0;
static PLI_INT32 on_fail(p_cb_data d) { fails++; return 0; }
static PLI_INT32 on_start(p_cb_data d) { starts++; return 0; }
static PLI_INT32 probe(p_cb_data d) {
  vpiHandle t = V("t");
  // 39.3.1 a, b, c, d
  CHK("39.3.iterate-null-all-assertions", cnt(vpi_iterate(vpiAssertion, NULL)) == 3 && has(vpi_iterate(vpiAssertion, NULL), "as1", vpiAssert));
  CHK("39.3.iterate-instance", cnt(vpi_iterate(vpiAssertion, t)) == 3);
  vpiHandle as1 = V("t.as1"), cv1 = V("t.cv1");
  CHK("39.3.by-name", ty(as1) == vpiAssert && ty(cv1) == vpiCover);
  vpiHandle it = vpi_iterate(vpiAssertion, NULL), c; int covers = 0;
  while (it && (c = vpi_scan(it))) { if (vpi_get(vpiType, c) == vpiCover) covers++; vpi_release_handle(c); }
  CHK("39.3.filter-by-type", covers == 1);
  // 39.3.2 static information
  CHK("39.3.static-name-and-instance", nameis(as1, "as1") && as1 && ty(vpi_handle(vpiInstance, as1)) == vpiModule && nameis(vpi_handle(vpiInstance, as1), "t"));
  CHK("39.3.static-module-definition", as1 && vpi_handle(vpiInstance, as1) && !strcmp(vpi_get_str(vpiDefName, vpi_handle(vpiInstance, as1)), "t"));
  CHK("39.3.static-source-line", as1 && vpi_get(vpiLineNo, as1) == 3);
  CHK("39.3.unnamed-not-by-name", V("t.") == NULL);
  // 39.4 dynamic: attempt callbacks on as1 (a is 1, b stays 0: the assertion fails at the first clock edge)
  s_cb_data cb; memset(&cb, 0, sizeof cb);
  cb.reason = cbAssertionFailure; cb.cb_rtn = on_fail; cb.obj = as1;
  vpiHandle h1 = as1 ? vpi_register_cb(&cb) : NULL;
  cb.reason = cbAssertionStart; cb.cb_rtn = on_start;
  vpiHandle h2 = as1 ? vpi_register_cb(&cb) : NULL;
  CHK("39.4.assertion-callbacks-registered", h1 != NULL && h2 != NULL);
  // 39.5 control
  CHK("39.5.control-enable-disable", as1 && vpi_control(vpiAssertionDisable, as1) == 1 && vpi_control(vpiAssertionEnable, as1) == 1);
  return 0;
}
static PLI_INT32 fin(p_cb_data d) { CHK("39.4.failure-callback-fired", fails >= 1); CHK("39.4.start-callback-fired", starts >= 1); return 0; }
static void reg(void) { s_cb_data cb = {0}; cb.reason = cbStartOfSimulation; cb.cb_rtn = probe; vpi_register_cb(&cb); s_cb_data e = {0}; e.reason = cbEndOfSimulation; e.cb_rtn = fin; vpi_register_cb(&e); }
void (*vlog_startup_routines[])(void) = {reg, 0};

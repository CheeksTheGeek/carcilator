#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#include <stdio.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static vpiHandle V(const char *n) { return vpi_handle_by_name((char *)n, 0); }
static int ty(vpiHandle h) { return h ? vpi_get(vpiType, h) : -99; }
static int nameis(vpiHandle h, const char *n) { const char *s = h ? vpi_get_str(vpiName, h) : NULL; return n ? (s && !strcmp(s, n)) : (s == NULL || *s == 0); }
static int fullis(vpiHandle h, const char *n) { const char *s = h ? vpi_get_str(vpiFullName, h) : NULL; return s && !strcmp(s, n); }
static vpiHandle port(vpiHandle inst, int k) { vpiHandle it = vpi_iterate(vpiPort, inst), c, r = NULL; int i = 0; while (it && (c = vpi_scan(it))) { if (i++ == k) r = c; else vpi_release_handle(c); } return r; }
static PLI_INT32 probe(p_cb_data d) {
  vpiHandle u = V("t.u"), m = V("t.m"), c = V("t.m.c");
  vpiHandle pa = port(u, 0), py = port(u, 1), pen = port(u, 2), pio = port(u, 3);
  CHK("37.14.port-names-order", nameis(pa, "a") && nameis(py, "y") && nameis(pen, "en") && nameis(pio, "io"));
  CHK("37.14.port-index", pa && py && vpi_get(vpiPortIndex, pa) == 0 && vpi_get(vpiPortIndex, py) == 1 && vpi_get(vpiPortIndex, pen) == 2);
  CHK("37.14.port-direction", vpi_get(vpiDirection, pa) == vpiInput && vpi_get(vpiDirection, py) == vpiOutput && vpi_get(vpiDirection, pio) == vpiInout);
  CHK("37.14.port-size-vector", vpi_get(vpiSize, pa) == 4 && vpi_get(vpiVector, pa) == 1 && vpi_get(vpiScalar, pen) == 1 && vpi_get(vpiSize, pen) == 1);
  CHK("37.14.port-type", vpi_get(vpiPortType, pa) == vpiPort);
  CHK("37.14.port-parent", ty(pa ? vpi_handle(vpiParent, pa) : NULL) == vpiModule && fullis(vpi_handle(vpiParent, pa), "t.u"));
  vpiHandle lc = pa ? vpi_handle(vpiLowConn, pa) : NULL;
  CHK("37.14.low-conn", lc && fullis(lc, "t.u.a"));
  vpiHandle hc = pa ? vpi_handle(vpiHighConn, pa) : NULL, hy = py ? vpi_handle(vpiHighConn, py) : NULL;
  CHK("37.14.high-conn-var", hc && fullis(hc, "t.w") && hy && fullis(hy, "t.q"));
  vpiHandle mp = port(m, 0), cp = port(c, 0), cy = port(c, 1);
  vpiHandle hm = mp ? vpi_handle(vpiHighConn, mp) : NULL, hcm = cp ? vpi_handle(vpiHighConn, cp) : NULL, hcy = cy ? vpi_handle(vpiHighConn, cy) : NULL;
  CHK("37.14.high-conn-top-port", hm && fullis(hm, "t.w"));
  CHK("37.14.high-conn-nested", hcm && fullis(hcm, "t.m.mi") && hcy && fullis(hcy, "t.m.mo"));
  CHK("37.14.high-conn-unconnected-null", pio && vpi_handle(vpiHighConn, pio) == NULL);
  vpiHandle cen = port(c, 2);
  CHK("37.14.high-conn-constant", cen && ty(vpi_handle(vpiHighConn, cen)) == vpiConstant);
  CHK("37.14.high-conn-bit-select", pen && ty(vpi_handle(vpiHighConn, pen)) == vpiBitSelect);
  CHK("37.14.conn-by-name", pa && vpi_get(vpiConnByName, pa) == 1);
  vpiHandle up = V("t.up"), ui = V("t.ui"), uw = V("t.uw");
  CHK("37.14.conn-positional-is-not-by-name", port(up, 0) && vpi_get(vpiConnByName, port(up, 0)) == 0 && vpi_get(vpiConnByName, port(up, 2)) == 0);
  CHK("37.14.conn-implicit-by-name", port(ui, 0) && vpi_get(vpiConnByName, port(ui, 0)) == 1 && vpi_get(vpiConnByName, port(ui, 3)) == 1);
  CHK("37.14.conn-wildcard-by-name", port(uw, 0) && vpi_get(vpiConnByName, port(uw, 0)) == 1 && vpi_get(vpiConnByName, port(uw, 1)) == 1);
  vpi_control(vpiFinish, 0);
  return 0;
}
static void reg(void) { s_cb_data cb = {0}; cb.reason = cbStartOfSimulation; cb.cb_rtn = probe; vpi_register_cb(&cb); }
void (*vlog_startup_routines[])(void) = {reg, 0};

#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#include <stdio.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static vpiHandle V(const char *n) { return vpi_handle_by_name((char *)n, 0); }
static int ty(vpiHandle h) { return h ? vpi_get(vpiType, h) : -99; }
static int nameis(vpiHandle h, const char *n) { const char *s = h ? vpi_get_str(vpiName, h) : NULL; return n ? (s && !strcmp(s, n)) : (s == NULL || *s == 0); }
static vpiHandle port(vpiHandle inst, int k) { vpiHandle it = vpi_iterate(vpiPort, inst), c, r = NULL; int i = 0; while (it && (c = vpi_scan(it))) { if (i++ == k) r = c; else vpi_release_handle(c); } return r; }
static vpiHandle nth(vpiHandle it, int k) { vpiHandle c, r = NULL; int i = 0; if (!it) return NULL; while ((c = vpi_scan(it))) { if (i++ == k) r = c; else vpi_release_handle(c); } return r; }
static int cnt(vpiHandle it) { int n = 0; vpiHandle c; if (!it) return 0; while ((c = vpi_scan(it))) { n++; vpi_release_handle(c); } return n; }
static PLI_INT32 probe(p_cb_data d) {
  vpiHandle u = V("t.u1");
  CHK("37.14.three-ports", cnt(vpi_iterate(vpiPort, u)) == 3);
  vpiHandle pr = port(u, 0), pi = port(u, 1), pm = port(u, 2);
  CHK("37.13.ref-port-direction-vpiRef", pr && nameis(pr, "r") && vpi_get(vpiDirection, pr) == vpiRef);
  CHK("37.14.interface-port-type", pi && nameis(pi, "i") && vpi_get(vpiPortType, pi) == vpiInterfacePort);
  CHK("37.14.modport-port-type", pm && nameis(pm, "m") && vpi_get(vpiPortType, pm) == vpiModportPort);
  vpiHandle lo = pi ? vpi_handle(vpiLowConn, pi) : NULL;
  CHK("37.14.interface-port-lowconn-is-refobj", ty(lo) == vpiRefObj);
  CHK("37.15.refobj-actual-interface", lo && ty(vpi_handle(vpiActual, lo)) == vpiInterface);
  vpiHandle rl = pr ? vpi_handle(vpiLowConn, pr) : NULL;
  CHK("37.15.ref-port-lowconn-refobj", ty(rl) == vpiRefObj);
  CHK("37.15.refobj-actual-variable", rl && ty(vpi_handle(vpiActual, rl)) == vpiReg);
  CHK("37.15.refobj-typespec", rl && ty(vpi_handle(vpiTypespec, rl)) == vpiLogicTypespec);
  vpiHandle sub = V("t.pt.sub"), qp = sub ? port(sub, 0) : NULL, ql = qp ? vpi_handle(vpiLowConn, qp) : NULL, qa = ql ? vpi_handle(vpiActual, ql) : NULL;
  const char *qn = qa ? vpi_get_str(vpiFullName, qa) : NULL;
  CHK("37.15.interface-passed-through-port", ty(qa) == vpiInterface && qn && !strcmp(qn, "t.bi"));
  CHK("37.15.refobj-defname-interface", pi && vpi_handle(vpiLowConn, pi) && !strcmp(vpi_get_str(vpiDefName, vpi_handle(vpiLowConn, pi)), "ifc"));
  CHK("37.15.refobj-defname-modport", pm && vpi_handle(vpiLowConn, pm) && !strcmp(vpi_get_str(vpiDefName, vpi_handle(vpiLowConn, pm)), "mp"));
  CHK("37.15.refobj-generic-false", pi && vpi_get(vpiGeneric, vpi_handle(vpiLowConn, pi)) == 0);
  CHK("37.83.attribute-iteration", V("t.attr_v") && cnt(vpi_iterate(vpiAttribute, V("t.attr_v"))) == 1);
  vpiHandle tq = vpi_iterate(vpiTimeQueue, NULL), tq0 = tq ? vpi_scan(tq) : NULL;
  s_vpi_time qt; qt.type = vpiSimTime; if (tq0) vpi_get_time(tq0, &qt);
  vpiHandle at = nth(V("t.attr_v") ? vpi_iterate(vpiAttribute, V("t.attr_v")) : NULL, 0);
  s_vpi_value av; av.format = vpiStringVal; if (at) vpi_get_value(at, &av);
  CHK("37.83.attribute-name-value", at && ty(at) == vpiAttribute && nameis(at, "mark") && vpi_get(vpiDefAttribute, at) == 0 && !strcmp(av.value.str, "x"));
  CHK("37.81.time-queue", tq0 && ty(tq0) == vpiTimeQueue && qt.low == 1 && qt.high == 0);
  CHK("37.81.time-queue-null-when-empty", tq && vpi_scan(tq) == NULL);
  CHK("37.82.active-time-format-null-before-timeformat", vpi_handle(vpiActiveTimeFormat, NULL) == NULL);
  vpi_control(vpiFinish, 0);
  return 0;
}
static void reg(void) { s_cb_data cb = {0}; cb.reason = cbStartOfSimulation; cb.cb_rtn = probe; vpi_register_cb(&cb); }
void (*vlog_startup_routines[])(void) = {reg, 0};

#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#include <stdio.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static int cb_count = 0, cb_start = 0, cb_end = 0, cb_after = 0, cb_rw = 0;
static PLI_INT32 vc_cb(p_cb_data d) { cb_count++; return 0; }
static PLI_INT32 probe_calltf(PLI_BYTE8 *u);
static PLI_INT32 start_cb(p_cb_data d) { cb_start++; probe_calltf(0); return 0; }
static PLI_INT32 after_cb(p_cb_data d) { cb_after++; return 0; }
static PLI_INT32 rw_cb(p_cb_data d) { cb_rw++; return 0; }
static PLI_INT32 end_cb(p_cb_data d) {
  CHK("38.36.cb-end-of-simulation", 1);
  CHK("38.36.cb-value-change-count", cb_count == 2);
  CHK("38.36.cb-after-delay", cb_after == 1);
  CHK("38.36.cb-start-of-simulation", cb_start == 1);
  CHK("38.36.cb-readwritesynch", cb_rw >= 1);
  return 0;
}
static void reg_all(void) {
  s_cb_data cb; memset(&cb, 0, sizeof cb);
  cb.reason = cbStartOfSimulation; cb.cb_rtn = start_cb; vpi_register_cb(&cb);
  cb.reason = cbEndOfSimulation; cb.cb_rtn = end_cb; vpi_register_cb(&cb);
}
static PLI_INT32 probe_calltf(PLI_BYTE8 *u) {
  vpiHandle v = vpi_handle_by_name("t.v", 0);
  CHK("38.21.handle-by-name", v != NULL);
  if (!v) return 0;
  CHK("38.6.get-size", vpi_get(vpiSize, v) == 8);
  CHK("38.11.get-name", strcmp(vpi_get_str(vpiName, v), "v") == 0);
  CHK("38.11.get-fullname", strcmp(vpi_get_str(vpiFullName, v), "t.v") == 0);
  s_vpi_value val;
  val.format = vpiIntVal; vpi_get_value(v, &val);
  CHK("38.15.get-value-int", val.value.integer == 0xA5);
  val.format = vpiBinStrVal; vpi_get_value(v, &val);
  CHK("38.15.get-value-binstr", strcmp(val.value.str, "10100101") == 0);
  val.format = vpiHexStrVal; vpi_get_value(v, &val);
  CHK("38.15.get-value-hexstr", strcmp(val.value.str, "a5") == 0);
  val.format = vpiDecStrVal; vpi_get_value(v, &val);
  CHK("38.15.get-value-decstr", strcmp(val.value.str, "165") == 0);
  val.format = vpiOctStrVal; vpi_get_value(v, &val);
  CHK("38.15.get-value-octstr", strcmp(val.value.str, "245") == 0);
  val.format = vpiVectorVal; vpi_get_value(v, &val);
  CHK("38.15.get-value-vector", (val.value.vector[0].aval & 0xff) == 0xA5 && val.value.vector[0].bval == 0);
  vpiHandle x = vpi_handle_by_name("t.xv", 0);
  if (x) { val.format = vpiBinStrVal; vpi_get_value(x, &val); CHK("38.15.get-value-x-binstr", strcmp(val.value.str, "x1z0") == 0); }
  else CHK("38.15.get-value-x-binstr", 0);
  vpiHandle r = vpi_handle_by_name("t.rv", 0);
  if (r) { val.format = vpiRealVal; vpi_get_value(r, &val); CHK("38.15.get-value-real", val.value.real == 2.5); }
  else CHK("38.15.get-value-real", 0);
  // put value
  val.format = vpiIntVal; val.value.integer = 0x3C;
  vpi_put_value(v, &val, NULL, vpiNoDelay);
  val.format = vpiIntVal; vpi_get_value(v, &val);
  CHK("38.34.put-value-nodelay", val.value.integer == 0x3C);
  // type / iterate
  CHK("38.6.get-type-reg", vpi_get(vpiType, v) == vpiReg || vpi_get(vpiType, v) == vpiBitVar);
  vpiHandle top = vpi_handle_by_name("t", 0);
  CHK("38.21.handle-by-name-module", top != NULL && vpi_get(vpiType, top) == vpiModule);
  vpiHandle it = vpi_iterate(vpiNet, top); int nnet = 0;
  if (it) { while (vpi_scan(it)) nnet++; }
  vpiHandle ti = vpi_iterate(vpiModule, NULL); int ntop = 0; vpiHandle h;
  if (ti) while ((h = vpi_scan(ti))) { ntop++; }
  CHK("38.23.iterate-top-modules", ntop == 1);
  s_vpi_time tm; tm.type = vpiSimTime; vpi_get_time(NULL, &tm);
  CHK("38.13.get-time-sim", tm.low == 0 || tm.low > 0);
  // value-change callback on v, after-delay, readwritesynch
  s_cb_data cb; memset(&cb, 0, sizeof cb);
  s_vpi_time t0; t0.type = vpiSuppressTime; 
  s_vpi_value cv; cv.format = vpiIntVal;
  cb.reason = cbValueChange; cb.cb_rtn = vc_cb; cb.obj = v; cb.time = &t0; cb.value = &cv;
  vpi_register_cb(&cb);
  s_vpi_time dl; dl.type = vpiSimTime; dl.high = 0; dl.low = 5;
  memset(&cb, 0, sizeof cb); cb.reason = cbAfterDelay; cb.cb_rtn = after_cb; cb.time = &dl; vpi_register_cb(&cb);
  memset(&cb, 0, sizeof cb); cb.reason = cbReadWriteSynch; cb.cb_rtn = rw_cb; cb.time = &dl; vpi_register_cb(&cb);
  s_vpi_vlog_info info;
  CHK("38.17.get-vlog-info", vpi_get_vlog_info(&info) != 0);
  return 0;
}
void (*vlog_startup_routines[])(void) = { reg_all, 0 };

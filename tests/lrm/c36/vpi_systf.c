#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static PLI_INT32 sizetf(PLI_BYTE8 *u) { return 32; }
static PLI_INT32 comp(PLI_BYTE8 *u) {
  vpiHandle call = vpi_handle(vpiSysTfCall, 0);
  vpiHandle it = vpi_iterate(vpiArgument, call);
  CHK("36.8.compiletf-has-args", it != NULL);
  if (it) vpi_free_object(it);
  return 0;
}
static PLI_INT32 calltf(PLI_BYTE8 *u) {
  vpiHandle call = vpi_handle(vpiSysTfCall, 0);
  vpiHandle it = vpi_iterate(vpiArgument, call);
  vpiHandle a = vpi_scan(it), b = vpi_scan(it);
  s_vpi_value va, vb, vr;
  va.format = vpiIntVal; vb.format = vpiIntVal;
  vpi_get_value(a, &va); vpi_get_value(b, &vb);
  vr.format = vpiIntVal; vr.value.integer = va.value.integer + vb.value.integer;
  vpi_put_value(call, &vr, NULL, vpiNoDelay);
  vpi_free_object(it);
  return 0;
}
static PLI_INT32 calltf_hello(PLI_BYTE8 *u) { vpi_printf("PASS 36.4.user-systask-called\n"); return 0; }
static void reg_sys(void) {
  s_vpi_systf_data t;
  memset(&t, 0, sizeof t);
  t.type = vpiSysFunc; t.sysfunctype = vpiIntFunc; t.tfname = "$pli_add"; t.calltf = calltf; t.compiletf = comp; t.sizetf = sizetf;
  vpi_register_systf(&t);
  memset(&t, 0, sizeof t);
  t.type = vpiSysTask; t.tfname = "$pli_hello"; t.calltf = calltf_hello;
  vpi_register_systf(&t);
}
void (*vlog_startup_routines[])(void) = { reg_sys, 0 };

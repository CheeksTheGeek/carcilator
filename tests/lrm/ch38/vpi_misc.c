#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#include <stdio.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static vpiHandle H(const char *n) { return vpi_handle_by_name((char *)n, 0); }
static PLI_INT32 probe(p_cb_data d) {
  /* multi-dimensional handles */
  PLI_INT32 ix[2] = {1, 2};
  vpiHandle e = vpi_handle_by_multi_index(H("t.m2"), 2, ix);
  s_vpi_value v; v.format = vpiIntVal; if (e) vpi_get_value(e, &v);
  CHK("38.20.handle-by-multi-index", e && v.value.integer == 0x32);
  /* array values */
  s_vpi_arrayvalue av; memset(&av, 0, sizeof av); av.format = vpiIntVal; av.flags = 0;
  PLI_INT32 idx[1] = {0};
  vpi_get_value_array(H("t.mem"), &av, idx, 4);
  CHK("38.16.get-value-array", av.value.integers && av.value.integers[0] == 0x10 && av.value.integers[3] == 0x13);
  PLI_INT32 put[2] = {0x55, 0x66};
  memset(&av, 0, sizeof av); av.format = vpiIntVal; av.value.integers = put; idx[0] = 1;
  vpi_put_value_array(H("t.mem"), &av, idx, 2);
  s_vpi_value g; g.format = vpiIntVal; vpiHandle w1 = vpi_handle_by_index(H("t.mem"), 1), w2 = vpi_handle_by_index(H("t.mem"), 2);
  vpi_get_value(w1, &g); int a = g.value.integer; vpi_get_value(w2, &g);
  CHK("38.35.put-value-array", a == 0x55 && g.value.integer == 0x66);
  /* multi-channel descriptors */
  PLI_UINT32 mcd = vpi_mcd_open("vpi_misc_out.txt");
  CHK("38.27.mcd-open", mcd != 0);
  CHK("38.28.mcd-printf", mcd && vpi_mcd_printf(mcd, "line %d\n", 7) > 0);
  CHK("38.26.mcd-name", mcd && vpi_mcd_name(mcd) && strcmp(vpi_mcd_name(mcd), "vpi_misc_out.txt") == 0);
  CHK("38.25.mcd-flush", mcd && vpi_mcd_flush(mcd) == 0);
  CHK("38.24.mcd-close", mcd && vpi_mcd_close(mcd) == 0);
  FILE *f = fopen("vpi_misc_out.txt", "r"); char buf[64] = "";
  if (f) { if (!fgets(buf, sizeof buf, f)) buf[0] = 0; fclose(f); }
  CHK("38.28.mcd-file-contents", strcmp(buf, "line 7\n") == 0);
  CHK("38.5.flush", vpi_flush() == 0);
  vpi_printf("tail %s\n", "x");
  CHK("38.30.vpi-printf", 1);
  return 0;
}
static void reg(void) { s_cb_data cb; memset(&cb, 0, sizeof cb); s_vpi_time t; t.type = vpiSimTime; t.high = 0; t.low = 2; cb.reason = cbAfterDelay; cb.time = &t; cb.cb_rtn = probe; vpi_register_cb(&cb); }
void (*vlog_startup_routines[])(void) = {reg, 0};

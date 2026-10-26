// Port of t/t_dpi_shortcircuit_c.cpp to C. SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
#define COUNTERS 16
static int global_count[COUNTERS];

void dpii_clear(void) {
    for (int i = 0; i < COUNTERS; ++i) global_count[i] = 0;
}
int dpii_count(int idx) { return (idx >= 0 && idx < COUNTERS) ? global_count[idx] : -1; }
unsigned char dpii_incx(int idx, unsigned char value) {
    if (idx >= 0 && idx < COUNTERS) ++global_count[idx];
    return value;
}
unsigned char dpii_inc0(int idx) { return dpii_incx(idx, 0); }
unsigned char dpii_inc1(int idx) { return dpii_incx(idx, 1); }

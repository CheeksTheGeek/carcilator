// Port of t/t_dpi_binary_c.cpp to C. SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
#include <stdio.h>
#include "svdpi.h"

void dpic_final(void) {
    printf("%s:\n", __func__);
    printf("*-* All Finished *-*\n");
}

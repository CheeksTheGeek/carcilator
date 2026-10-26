// Port of t/t_dpi_imp_gen_c.cpp to C. SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
#include <stdio.h>
#include "svdpi.h"

void dpi_genvarTest(void) {
    const char* scopeName = svGetNameFromScope(svGetScope());
    printf("scope name : %s\n", scopeName);
}

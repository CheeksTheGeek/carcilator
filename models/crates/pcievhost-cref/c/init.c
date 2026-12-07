// SPDX-License-Identifier: GPL-3.0-or-later
// Builds the lazily initialised, constant lookup tables of the C oracle before main() (and so before any test thread exists).
// The upstream sources build them on first use with an unsynchronised `if (!ready) init();`, which is a data race when threads
// make the first call together. The tables are constants, so building them early changes no result. The upstream C stays
// byte-identical; this file is linked whole-archive (build.rs) so the constructor always runs.
#include <stdint.h>
#include "codec_gen3.h"
#include "fec.h"
#include "flit6_codec.h"

__attribute__((constructor)) static void cref_init_tables(void)
{
    uint8_t flit[256] = {0};
    uint8_t msg[FLIT6_CRC_MSG_LEN] = {0};
    uint8_t crc[FLIT6_CRC_LEN];

    (void)Gen3LaneSeedValue(0);      // codec_gen3.c  Gen3SeedTableReady
    FecEncode(flit, 256);            // fec.c         gf_ready
    Flit6CrcCalc(msg, crc);          // flit6_codec.c gf_crc.init
    Flit6EccEncode(flit);            // flit6_codec.c gf_ecc.init
    (void)Flit6EccLog(1);
}

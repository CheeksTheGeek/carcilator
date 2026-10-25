// Golden generator for tests/rng.rs. Built against the REAL Verilator 5.053-devel runtime
// (/root/verilator-og-reference/include, read-only; copied to a scratch dir with a hand-made
// verilated_config.h) because the installed 5.032 uses a different RNG algorithm.
//   g++ -std=c++20 -O1 -Iinclude -Iinclude/vltstd -DVM_COVERAGE=0 -DVM_SC=0 -DVM_TIMING=0 \
//       -DVM_TRACE=0 -DVM_TRACE_FST=0 -DVM_TRACE_VCD=0 -DVM_TRACE_SAIF=0 -DVM_VPI=0 -pthread \
//       rng_ref.cpp include/verilated.cpp include/verilated_threads.cpp -o rng_ref
//   ./rng_ref +verilator+seed+<S> [+verilator+rand+reset+2] > rng_<S>.out
#include "verilated.h"
#include <cstdio>
int main(int argc, char** argv) {
    VerilatedContext ctx;
    ctx.commandArgs(argc, argv);
    printf("seed %d\n", ctx.randSeed());
    printf("rand_i");
    for (int i = 0; i < 16; ++i) printf(" %u", (unsigned)VL_RANDOM_I());
    printf("\nrand_q");
    for (int i = 0; i < 4; ++i) printf(" %llu", (unsigned long long)VL_RANDOM_Q());
    printf("\nurandom_range");
    for (int i = 0; i < 6; ++i) printf(" %u", (unsigned)VL_URANDOM_RANGE_I(100, 0));
    {   // sequenced explicitly: printf argument evaluation order is unspecified
        const unsigned full = VL_URANDOM_RANGE_I(0, 0xffffffffu);
        const unsigned one = VL_URANDOM_RANGE_I(5, 5);
        printf(" %u %u", full, one);
    }
    printf("\nrand_reset_i");
    for (int i = 0; i < 4; ++i) printf(" %u", (unsigned)VL_RAND_RESET_I(i == 0 ? 8 : (i == 1 ? 32 : (i == 2 ? 1 : 17))));
    {
        VlRNG r{12345};
        printf("\nrng12345");
        for (int i = 0; i < 4; ++i) printf(" %llu", (unsigned long long)r.rand64());
        printf("\nrandstate %s", r.get_randstate().c_str());
        r.srandom(777);
        printf("\nrng_srandom777");
        for (int i = 0; i < 3; ++i) printf(" %llu", (unsigned long long)r.rand64());
        printf("\nrandstate2 %s", r.get_randstate().c_str());
        VlRNG r2{1};
        r2.set_randstate(r.get_randstate());
        printf("\nrng_setstate");
        for (int i = 0; i < 2; ++i) printf(" %llu", (unsigned long long)r2.rand64());
    }
    {
        // Default-constructed VlRNG seeds from the thread RNG (two draws)
        VlRNG d;
        printf("\nrng_default");
        for (int i = 0; i < 3; ++i) printf(" %llu", (unsigned long long)d.rand64());
        printf("\nafter_default %u", (unsigned)VL_RANDOM_I());
    }
    {
        IData seed = 4242;
        const IData a = VL_RANDOM_SEEDED_II(seed);
        printf("\nrandom_seeded %u %u", (unsigned)a, (unsigned)seed);
        printf("\nurandom_seeded %u", (unsigned)VL_URANDOM_SEEDED_II(99));
        printf(" %u", (unsigned)VL_RANDOM_I());
    }
    printf("\nscoped_reset %u %llu %u %u",
           (unsigned)VL_SCOPED_RAND_RESET_I(32, 0x1234, 0x55),
           (unsigned long long)VL_SCOPED_RAND_RESET_Q(64, 0x1234, 0x56),
           (unsigned)VL_SCOPED_RAND_RESET_ASSIGN_I(16, 0xabcd, 0x1),
           (unsigned)VL_SCOPED_RAND_RESET_ASSIGN_I(16, 0xabcd, 0x2));
    printf("\n");
    return 0;
}

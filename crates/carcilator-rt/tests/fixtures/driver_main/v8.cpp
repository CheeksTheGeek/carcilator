// Test defines
#define MAIN_TIME_MULTIPLIER 1
#include <memory>
// OS header
#include "verilatedos.h"
// Generated header
#include "Vt_property_nfa_counts.h"
// General headers
#include "verilated.h"
std::unique_ptr<Vt_property_nfa_counts> topp;
int main(int argc, char** argv) {
    uint64_t sim_time = 1100;
    const std::unique_ptr<VerilatedContext> contextp{new VerilatedContext};
    contextp->threads(1);
    contextp->commandArgs(argc, argv);
    contextp->debug(0);
    srand48(5);
    topp.reset(new Vt_property_nfa_counts{"top"});
    topp->eval();
    {
        topp->clk = false;
    }
    while ((contextp->time() < sim_time * MAIN_TIME_MULTIPLIER) && !contextp->gotFinish()) {
        topp->eval();
        const uint64_t cycles = contextp->time() / MAIN_TIME_MULTIPLIER;
        uint64_t new_time = (cycles + 1) * MAIN_TIME_MULTIPLIER;
        if (topp->eventsPending() &&
            topp->nextTimeSlot() / MAIN_TIME_MULTIPLIER <= cycles) {
            new_time = topp->nextTimeSlot();
        } else {
            topp->clk = !topp->clk;
        }
        contextp->time(new_time);
    }
    if (!contextp->gotFinish()) {
        vl_fatal(__FILE__, __LINE__, "main", "%Error: Timeout; never got a $finish");
    }
    topp->final();

#if VM_COVERAGE
    contextp->coveragep()->write("obj_vlt/t_property_nfa_counts/coverage.dat");
#endif  // VM_COVERAGE
    topp.reset();
    return 0;
}

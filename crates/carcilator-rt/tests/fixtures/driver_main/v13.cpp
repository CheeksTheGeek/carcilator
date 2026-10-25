// Test defines
#define MAIN_TIME_MULTIPLIER 1
#include <memory>
// OS header
#include "verilatedos.h"
// Generated header
#include "Vt_covergroup_binsof_ops.h"
// General headers
#include "verilated.h"
std::unique_ptr<Vt_covergroup_binsof_ops> topp;
int main(int argc, char** argv) {
    uint64_t sim_time = 1100;
    const std::unique_ptr<VerilatedContext> contextp{new VerilatedContext};
    contextp->threads(1);
    contextp->commandArgs(argc, argv);
    contextp->debug(0);
    srand48(5);
    topp.reset(new Vt_covergroup_binsof_ops{"top"});
    topp->eval();
    {
    }
    while (!contextp->gotFinish()) {
        topp->eval();
        if (!topp->eventsPending()) break;
        contextp->time(topp->nextTimeSlot());
    }
    if (!contextp->gotFinish()) {
        vl_fatal(__FILE__, __LINE__, "main", "%Error: Timeout; never got a $finish");
    }
    topp->final();

#if VM_COVERAGE
    contextp->coveragep()->write("obj_vlt/t_covergroup_binsof_ops/coverage.dat");
#endif  // VM_COVERAGE
    topp.reset();
    return 0;
}

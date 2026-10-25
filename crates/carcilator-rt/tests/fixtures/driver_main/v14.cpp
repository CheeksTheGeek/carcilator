// Test defines
#define MAIN_TIME_MULTIPLIER 1
#include <memory>
// OS header
#include "verilatedos.h"
// Generated header
#include "Vt_cover_line_trace.h"
// General headers
#include "verilated.h"
#include "verilated_vcd_c.h"
std::unique_ptr<Vt_cover_line_trace> topp;
int main(int argc, char** argv) {
    uint64_t sim_time = 1100;
    const std::unique_ptr<VerilatedContext> contextp{new VerilatedContext};

#if VM_TRACE
    contextp->traceEverOn(true);
#endif
    contextp->threads(1);
    contextp->commandArgs(argc, argv);
    contextp->debug(0);
    srand48(5);
    topp.reset(new Vt_cover_line_trace{"top"});

#if VM_TRACE
    std::unique_ptr<VerilatedVcdC> tfp{new VerilatedVcdC};
    topp->trace(tfp.get(), 99);
    tfp->open("obj_vlt/t_cover_line_trace/simx.vcd");
#endif
    topp->eval();
#if VM_TRACE
    if (tfp) tfp->dump(contextp->time());
#endif
    {
        topp->clk = false;
        contextp->timeInc(10 * MAIN_TIME_MULTIPLIER);
    }
    while ((contextp->time() < sim_time * MAIN_TIME_MULTIPLIER) && !contextp->gotFinish()) {
        topp->clk = !topp->clk;
        topp->eval();
#if VM_TRACE
        if (tfp) tfp->dump(contextp->time());
#endif  // VM_TRACE
        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);
        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);
        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);
        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);
        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);
    }
    if (!contextp->gotFinish()) {
        vl_fatal(__FILE__, __LINE__, "main", "%Error: Timeout; never got a $finish");
    }
    topp->final();

#if VM_COVERAGE
    contextp->coveragep()->write("obj_vlt/t_cover_line_trace/coverage.dat");
#endif  // VM_COVERAGE
#if VM_TRACE
    if (tfp) tfp->close();
    tfp.reset();
#endif  // VM_TRACE
    topp.reset();
    return 0;
}

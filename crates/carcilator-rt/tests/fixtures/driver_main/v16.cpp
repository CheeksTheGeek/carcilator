// Test defines
#define MAIN_TIME_MULTIPLIER 1
#include <memory>
// OS header
#include "verilatedos.h"
// Generated header
#include "Vt_always_chg_first.h"
// General headers
#include "verilated.h"
std::unique_ptr<Vt_always_chg_first> topp;
int main(int argc, char** argv) {
    uint64_t sim_time = 1100;
    const std::unique_ptr<VerilatedContext> contextp{new VerilatedContext};
    contextp->threads(1);
    contextp->commandArgs(argc, argv);
    contextp->debug(0);
    srand48(5);
    topp.reset(new Vt_always_chg_first{"top"});
    topp->eval();
    {
        topp->fastclk = false;
        topp->clk = false;
        contextp->timeInc(10 * MAIN_TIME_MULTIPLIER);
    }
    while ((contextp->time() < sim_time * MAIN_TIME_MULTIPLIER) && !contextp->gotFinish()) {
        topp->fastclk = !topp->fastclk;
        topp->clk = !topp->clk;
        topp->eval();
        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);
        topp->fastclk = !topp->fastclk;
        topp->eval();
        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);
        topp->fastclk = !topp->fastclk;
        topp->eval();
        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);
        topp->fastclk = !topp->fastclk;
        topp->eval();
        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);
        topp->fastclk = !topp->fastclk;
        topp->eval();
        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);
    }
    if (!contextp->gotFinish()) {
        vl_fatal(__FILE__, __LINE__, "main", "%Error: Timeout; never got a $finish");
    }
    topp->final();

    topp.reset();
    return 0;
}

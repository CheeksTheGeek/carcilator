// Test defines
#define MAIN_TIME_MULTIPLIER 1
#include <memory>
// OS header
#include "verilatedos.h"
// Generated header
#include "Vt_trace_interface_ref_cc_saif.h"
// General headers
#include "verilated.h"
#include "verilated_saif_c.h"
std::unique_ptr<Vt_trace_interface_ref_cc_saif> topp;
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
    topp.reset(new Vt_trace_interface_ref_cc_saif{"top"});

#if VM_TRACE
    std::unique_ptr<VerilatedSaifC> tfp{new VerilatedSaifC};
    topp->trace(tfp.get(), 99);
    tfp->open("obj_vlt/t_trace_interface_ref_cc_saif/simx.saif");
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

#if VM_TRACE
    if (tfp) tfp->close();
    tfp.reset();
#endif  // VM_TRACE
    topp.reset();
    return 0;
}

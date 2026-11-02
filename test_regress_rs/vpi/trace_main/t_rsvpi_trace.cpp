// The C++ twin of test_regress_rs/t/rsvpi_trace.rs (see vpi/values/t_rsvpi_values.cpp).
#include "verilated.h"
#include "verilated_vcd_c.h"

#include VM_PREFIX_INCLUDE

int main(int argc, char** argv) {
    const std::unique_ptr<VerilatedContext> contextp{new VerilatedContext};
    contextp->commandArgs(argc, argv);
    contextp->traceEverOn(true);
    const std::unique_ptr<VM_PREFIX> topp{new VM_PREFIX{contextp.get(), ""}};

    VerilatedVcdC* tfp = new VerilatedVcdC;
    topp->trace(tfp, 99);
    tfp->open(VL_STRINGIFY(TEST_OBJ_DIR) "/trace.vcd");

    topp->clk = 0;
    topp->eval();
    tfp->dump(contextp->time());
    while (!contextp->gotFinish() && contextp->time() < 100) {
        contextp->timeInc(5);
        topp->clk = !topp->clk;
        topp->eval();
        tfp->dump(contextp->time());
    }
    topp->final();
    tfp->close();
    delete tfp;
    return 0;
}

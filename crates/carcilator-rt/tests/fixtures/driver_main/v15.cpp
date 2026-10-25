// Test defines
#define MAIN_TIME_MULTIPLIER 1
#include <memory>
// OS header
#include "verilatedos.h"
// Generated header
#include "Vt_savable_format2_bad.h"
// General headers
#include "verilated.h"
#include "verilated_save.h"
std::unique_ptr<Vt_savable_format2_bad> topp;

void save_model(const char* filenamep) {
    VL_PRINTF("Saving model to '%s'\n", filenamep);
    VerilatedSave os;
    os.open(filenamep);
    os << *topp;
    os.close();
}

void restore_model(const char* filenamep) {
    VL_PRINTF("Restoring model from '%s'\n", filenamep);
    VerilatedRestore os;
    os.open(filenamep);
    os >> *topp;
    os.close();
}
int main(int argc, char** argv) {
    uint64_t sim_time = 1100;
    const std::unique_ptr<VerilatedContext> contextp{new VerilatedContext};
    contextp->threads(1);
    contextp->commandArgs(argc, argv);
    contextp->debug(0);
    srand48(5);
    topp.reset(new Vt_savable_format2_bad{"top"});
    topp->eval();
    const char* save_time_strp = contextp->commandArgsPlusMatch("save_time=");
    unsigned int save_time = !save_time_strp[0] ? 0 : std::atoi(save_time_strp + std::strlen("+save_time="));
    const char* save_restore_strp = contextp->commandArgsPlusMatch("save_restore=");
    unsigned int save_restore = !save_restore_strp[0] ? 0 : 1;
    if (save_restore) {
        restore_model("obj_vlt/t_savable_format2_bad/saved.vltsv");
    } else {
        topp->clk = false;
        contextp->timeInc(10 * MAIN_TIME_MULTIPLIER);
    }
    while ((contextp->time() < sim_time * MAIN_TIME_MULTIPLIER) && !contextp->gotFinish()) {
        topp->clk = !topp->clk;
        if (save_time && contextp->time() == save_time) {
            save_model("obj_vlt/t_savable_format2_bad/saved.vltsv");
            printf("Exiting after save_model\n");
            topp.reset(nullptr);
            return 0;
        }
        topp->eval();
        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);
        if (save_time && contextp->time() == save_time) {
            save_model("obj_vlt/t_savable_format2_bad/saved.vltsv");
            printf("Exiting after save_model\n");
            topp.reset(nullptr);
            return 0;
        }
        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);
        if (save_time && contextp->time() == save_time) {
            save_model("obj_vlt/t_savable_format2_bad/saved.vltsv");
            printf("Exiting after save_model\n");
            topp.reset(nullptr);
            return 0;
        }
        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);
        if (save_time && contextp->time() == save_time) {
            save_model("obj_vlt/t_savable_format2_bad/saved.vltsv");
            printf("Exiting after save_model\n");
            topp.reset(nullptr);
            return 0;
        }
        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);
        if (save_time && contextp->time() == save_time) {
            save_model("obj_vlt/t_savable_format2_bad/saved.vltsv");
            printf("Exiting after save_model\n");
            topp.reset(nullptr);
            return 0;
        }
        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);
    }
    if (!contextp->gotFinish()) {
        vl_fatal(__FILE__, __LINE__, "main", "%Error: Timeout; never got a $finish");
    }
    topp->final();

    topp.reset();
    return 0;
}

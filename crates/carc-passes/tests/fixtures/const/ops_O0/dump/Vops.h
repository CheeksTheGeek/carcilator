// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Primary model header
//
// This header should be included by all source files instantiating the design.
// The class here is then constructed to instantiate the design.
// See the Verilator manual for examples.

#ifndef VERILATED_VOPS_H_
#define VERILATED_VOPS_H_  // guard

#include "verilated.h"

class Vops__Syms;
class Vops___024root;
class Vops___024unit;
class Vops_t;


// This class is the main interface to the Verilated model
class alignas(VL_CACHE_LINE_BYTES) Vops VL_NOT_FINAL : public VerilatedModel {
    friend class Vops__Syms;
  private:
    // Symbol table holding complete model state (owned by this class)
    Vops__Syms* const vlSymsp;
    // Evaluation loop
    VerilatedEvalLoop m_evalLoop;

  public:

    // CONSTEXPR CAPABILITIES
    // Verilated with --trace?
    static constexpr bool traceCapable = false;

    // PORTS
    // The application code writes and reads these signals to
    // propagate new values into/out from the Verilated model.
    VL_IN8(&a,7,0);
    VL_IN8(&b,7,0);
    VL_IN8(&sa,7,0);
    VL_IN8(&sb,7,0);
    VL_IN(&w,31,0);
    VL_IN8(&c,0,0);
    VL_IN8(&d,0,0);
    VL_INW(&x65,64,0,3);
    VL_OUT8(&y0,7,0);
    VL_OUT8(&y1,7,0);
    VL_OUT8(&y2,7,0);
    VL_OUT8(&y3,7,0);
    VL_OUT8(&y4,7,0);
    VL_OUT8(&y5,7,0);
    VL_OUT8(&y6,7,0);
    VL_OUT8(&y7,7,0);
    VL_OUT16(&y8,15,0);
    VL_OUT8(&o0,0,0);
    VL_OUT8(&o1,0,0);
    VL_OUT8(&o2,0,0);
    VL_OUT8(&o3,0,0);
    VL_OUT8(&o4,0,0);
    VL_OUT8(&o5,0,0);
    VL_OUT8(&o6,0,0);
    VL_OUT8(&o7,0,0);
    VL_OUT8(&o8,0,0);
    VL_OUT8(&o9,0,0);
    VL_OUT16(&ys0,15,0);
    VL_OUTW(&y65,64,0,3);

    // CELLS
    // Public to allow access to /* verilator public */ items.
    // Otherwise the application code can consider these internals.
    Vops_t* const __PVT__t;
    Vops___024unit* const __PVT____024unit;

    // Root instance pointer to allow access to model internals,
    // including inlined /* verilator public_flat_* */ items.
    Vops___024root* const rootp;

    // CONSTRUCTORS
    /// Construct the model; called by application code
    /// If contextp is null, then the model will use the default global context
    /// If name is "", then makes a wrapper with a
    /// single model invisible with respect to DPI scope names.
    explicit Vops(VerilatedContext* contextp, const char* name = "TOP");
    explicit Vops(const char* name = "TOP");
    /// Destroy the model; called (often implicitly) by application code
    virtual ~Vops();
  private:
    VL_UNCOPYABLE(Vops);  ///< Copying not allowed

  protected:
    Vops(VerilatedContext* contextp, const char* name, bool isRoot);

  public:
    // API METHODS
    /// Evaluate the model.  Application must call when inputs change.
    void eval() { eval_step(); }
    /// Evaluate when calling multiple units/models per time step.
    void eval_step();
    /// Evaluate at end of a timestep for tracing, when using eval_step().
    /// Application must call after all eval() and before time changes.
    void eval_end_step() {}
    /// Simulation complete, run final blocks.  Application must call on completion.
    void final();
    /// Are there scheduled events to handle?
    bool eventsPending();
    /// Returns time at next time slot. Aborts if !eventsPending()
    uint64_t nextTimeSlot();
    /// Trace signals in the model; called by application code
    void trace(VerilatedTraceBaseC* tfp, int levels, int options = 0) { contextp()->trace(tfp, levels, options); }
    /// Retrieve name of this model instance (as passed to constructor).
    const char* name() const;

    // Abstract methods from VerilatedModel
    const char* hierName() const override final;
    const char* modelName() const override final;
    unsigned threads() const override final;
    /// Prepare for cloning the model at the process level (e.g. fork in Linux)
    /// Release necessary resources. Called before cloning.
    void prepareClone() const;
    /// Re-init after cloning the model at the process level (e.g. fork in Linux)
    /// Re-allocate necessary resources. Called after cloning.
    void atClone() const;
  private:

    // Internal functions - the model's evaluation entry points
    void evalBegin() override final;
    void evalEnd() override final;
    void evalStatic() override final;
    void evalInitial() override final;
    bool evalStl(bool firstIteration) override final;
    void evalSample() override final;
    bool evalIco(bool firstIteration) override final;
    bool evalAct() override final;
    bool evalInact() override final;
    bool evalNba() override final;
    bool evalObs() override final;
    bool evalReact() override final;
    void evalPostponed() override final;
    void evalFinal() override final;
    void dumpTriggersStl() override final;
    void dumpTriggersIco() override final;
    void dumpTriggersAct() override final;
    void dumpTriggersNba() override final;
    void dumpTriggersObs() override final;
    void dumpTriggersReact() override final;

    // Internal functions - trace registration
    void traceBaseModel(VerilatedTraceBaseC* tfp, int levels, int options);
};

#endif  // guard

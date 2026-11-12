import cocotb
from cocotb.triggers import Timer, RisingEdge
from cocotb.clock import Clock

@cocotb.test()
async def t1(dut):
    cocotb.start_soon(Clock(dut.clk, 10, unit="ns").start())
    dut.d.value = 0x5a
    await RisingEdge(dut.clk)
    await RisingEdge(dut.clk)
    await Timer(1, unit="ns")
    assert dut.q.value == 0x5a, f"q={dut.q.value}"
    dut._log.info("cnt=%s W=%s", dut.cnt.value, dut.W.value)

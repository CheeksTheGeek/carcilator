import cocotb
from cocotb.triggers import Timer, RisingEdge, FallingEdge, ReadOnly, ReadWrite, NextTimeStep, Edge
from cocotb.clock import Clock
from cocotb.types import LogicArray, Logic
from cocotb.handle import Force, Release, Deposit

def names(h):
    return sorted(x._name for x in h)

@cocotb.test()
async def tree(dut):
    dut._log.info("top children: %s", names(dut))
    dut._log.info("sub: %s", names(dut.u_sub))
    dut._log.info("gen0: %s", names(dut.gen[0]))
    dut._log.info("mem len %d", len(dut.mem))
    assert dut.u_sub.N.value == 3
    assert dut.u_sub.S.value == b"hi" or dut.u_sub.S.value == "hi", repr(dut.u_sub.S.value)

@cocotb.test()
async def values(dut):
    await Timer(1, unit="ns")
    assert dut.r.value == 1.5, dut.r.value
    assert dut.i32.value == -5, dut.i32.value
    assert dut.b64.value == 0xdeadbeefcafef00d
    assert dut.w128.value == int("12345678"*4, 16)
    assert dut.sb.value == -3
    assert dut.str.value == b"hello" or dut.str.value == "hello", repr(dut.str.value)
    assert dut.ps.value == 0xA5
    assert dut.pa.value == 0x04030201, dut.pa.value
    assert dut.mem[2].value == 3
    assert dut.sa.value == 5
    assert dut.sy.value == 2, dut.sy.value
    assert dut.gen[1].gv.value == 2
    dut.sd.value = -7
    await Timer(1, unit="ns")
    assert dut.sd.value.to_signed() == -7 if hasattr(dut.sd.value,'to_signed') else dut.sd.value == -7

@cocotb.test()
async def xz(dut):
    dut.d.value = LogicArray("xz01xz01")
    await Timer(1, unit="ns")
    dut._log.info("d=%s", dut.d.value)
    assert str(dut.d.value) == "XZ01XZ01", str(dut.d.value)
    dut.d.value = 3
    await Timer(1, unit="ns")
    assert dut.oh.value == 8, dut.oh.value

@cocotb.test()
async def seq(dut):
    cocotb.start_soon(Clock(dut.clk, 10, unit="ns").start())
    dut.rst_n.value = 0
    dut.d.value = 0x11
    await Timer(25, unit="ns")
    dut.rst_n.value = 1
    await RisingEdge(dut.clk)
    await ReadOnly()
    await NextTimeStep()
    await RisingEdge(dut.clk)
    await ReadOnly()
    assert dut.q.value == 0x11, dut.q.value
    dut._log.info("st=%s", dut.st.value)
    await FallingEdge(dut.clk)
    dut.d.value = 0x22
    await RisingEdge(dut.clk)
    await ReadWrite()
    await Timer(1, unit="ns")
    assert dut.q.value == 0x22

@cocotb.test()
async def forcing(dut):
    dut.d.value = 1
    await Timer(1, unit="ns")
    dut.oh.value = Force(0xf)
    await Timer(1, unit="ns")
    assert dut.oh.value == 0xf, dut.oh.value
    dut.d.value = 2
    await Timer(1, unit="ns")
    assert dut.oh.value == 0xf
    dut.oh.value = Release()
    dut.d.value = 3
    await Timer(1, unit="ns")
    assert dut.oh.value == 8, dut.oh.value
    dut.q.value = Deposit(0x77)
    await Timer(1, unit="ns")
    assert dut.q.value == 0x77

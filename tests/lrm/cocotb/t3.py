import cocotb
from cocotb.triggers import Timer

@cocotb.test()
async def gen_iter(dut):
    n = [x._name for x in dut.gen]
    dut._log.info("iterate gen: %s", n)
    assert n == ["gen[0]", "gen[1]"] or n == ["0", "1"] or len(n) == 2, n
    assert len(dut.gen) == 2, len(dut.gen)
    await Timer(1, unit="ns")
    for i, g in enumerate(dut.gen):
        assert g.gv.value == i + 1, (i, g.gv.value)
    assert dut.gen[1].gv.value == 2

@cocotb.test()
async def top_children(dut):
    names = sorted(x._name for x in dut)
    dut._log.info("top children: %s", names)
    for want in ("gen", "u_sub", "mem", "d", "q"):
        assert want in names, (want, names)

//=============================================================
//
// Copyright (c) 2026 Simon Southwell. All rights reserved.
//
// This file is part of the pcieVHost package.
//
// pcieVHost is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// pcieVHost is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with pcieVHost. If not, see <http://www.gnu.org/licenses/>.
//
//=============================================================

//=============================================================
// VUserMain0.cpp  (Gate G5 -- Gen7 closed-loop integration test)
//
// Root-complex side of a back-to-back 16-lane PCIe link trained to Gen7
// (8 GT/s, 128b/130b). After link-up it runs a representative transaction
// set: the headline memory-write -> memory-read -> Completion-with-data
// round-trip to a single address, plus a config write/read. The complement
// endpoint (VUserMain1.c) auto-generates the completions.
//=============================================================

#include <stdio.h>
#include <stdlib.h>

#include "pcieModelClass.h"
#include "../pcie_check.h"

#define RST_DEASSERT_INT 4

static unsigned int Interrupt = 0;

//-------------------------------------------------------------
// ResetDeasserted() : ISR for reset de-assertion.
//-------------------------------------------------------------

static int ResetDeasserted(int irq)
{
    Interrupt |= irq & RST_DEASSERT_INT;
    return 0;
}

//-------------------------------------------------------------
// VUserInput_0() : consumes unhandled input packets and, for
// completions, dumps the returned payload so the round-trip
// data is visible in the log.
//-------------------------------------------------------------

static void VUserInput_0(pPkt_t pkt, int status, void* usrptr)
{
    int idx;

    if (pkt->seq == DLLP_SEQ_ID)
    {
        DebugVPrint("---> VUserInput_0 received DLLP\n");
        free(pkt->data);
        free(pkt);
    }
    else
    {
        DebugVPrint("---> VUserInput_0 received TLP sequence %d of %d bytes at %d\n", pkt->seq, GET_TLP_LENGTH(pkt->data), pkt->TimeStamp);

        // Verify status + payload against what was written.
        chkCompletion(pkt, status);

        if (pkt->ByteCount)
        {
            pPktData_t payload = GET_TLP_PAYLOAD_PTR(pkt->data);

            VPrint("---> GEN7 completion payload (%d bytes):\n---> ", pkt->ByteCount);
            for (idx = 0; idx < pkt->ByteCount; idx++)
            {
                VPrint("%02x ", payload[idx]);
                if ((idx % 16) == 15)
                {
                    VPrint("\n---> ");
                }
            }
            if ((idx % 16) != 0)
            {
                VPrint("\n");
            }
        }

        DISCARD_PACKET(pkt);
    }
}

//-------------------------------------------------------------
// VUserMain0()
//-------------------------------------------------------------

extern "C" void VUserMain0(int node)
{
    PktData_t buff[4096];
    char      sbuf[128];
    int       rid = node+1, tag = 0;
    uint64_t  addr;
    bool      gen_ecrc = DIGEST;

    // Create an API object for this node
    pcieModelClass* pcie = new pcieModelClass(node);

    // Initialise PCIe VHost, with input callback function and no user pointer.
    pcie->initialisePcie(VUserInput_0, NULL);

    pcie->getPcieVersionStr(sbuf, 128);
    VPrint("  %s\n", sbuf);

    // Make sure the link is out of electrical idle
    VWrite(LINK_STATE, 0, 0, node);

    pcie->configurePcie(CONFIG_ENABLE_SKIPS, 20000);

    // Select a Gen7 (128 GT/s) target data rate.
    pcie->configurePcie(CONFIG_DATA_RATE_GEN7, 0);

    DebugVPrint("VUserMain: in node %d\n", node);

    VRegIrq(ResetDeasserted, node);

    // Use node number as seed
    pcie->pcieSeed(node);

    // Send out idles until we recieve an interrupt
    do
    {
        pcie->sendOs(IDL);
    }
    while (!Interrupt);

    Interrupt &= ~RST_DEASSERT_INT;

    // Gen6 flit mode: carry the TLP/DLLP payload in 256B FEC-protected flits.
    // Gated -- with flit mode off the framing path is byte-identical. Enabled on
    // both ends before link init so both TX directions wrap into flits.
    pcie->enableFlitMode();

    // Initialise the link for 16 lanes at Gen7. This drives
    // Detect->Polling->Config->Recovery.Equalization(0..3)->L0, committing
    // the 128 GT/s rate and switching the datapath to 128b/130b.
    pcie->initLink(16, TS_DATA_RATE_GEN7);

    // Initialise flow control
    pcie->initFc();

    VPrint("---> GEN7 link up: starting transactions (128b/130b)\n");

    // Initialise BAR0/BAR1 so the endpoint decodes the memory regions
    buff[0] = 0x78; buff[1] = 0x56; buff[2] = 0x34; buff[3] = 0x12;
    pcie->cfgWrite (CFG_BAR_HDR_OFFSET, buff, 4, tag++, rid, SEND, gen_ecrc);

    buff[0] = 0x00; buff[1] = 0x00; buff[2] = 0x00; buff[3] = 0xa0;
    pcie->cfgWrite (CFG_BAR_HDR_OFFSET + 4, buff, 4, tag++, rid, SEND, gen_ecrc);

    //---------------------------------------------
    // Headline round-trip: memory write then memory read to the SAME
    // address. The endpoint returns an auto-generated completion carrying
    // the written payload, all under Gen7 128b/130b.
    //---------------------------------------------
    addr    = 0x12345679;
    buff[0] = 0x76; buff[1] = 0xa5; buff[2] = 0x70;
    pcie->memWrite (addr, buff, 3, 0, rid, SEND, gen_ecrc);
    VPrint("---> GEN7 sent mem write {76 a5 70} to 0x%08llx\n", (unsigned long long)addr);

    // Completion for this read must return the first byte written to `addr`.

    chkExpectRead(tag, addr, buff, 1);

    pcie->memRead  (addr, 1, tag++, rid, SEND, gen_ecrc);
    VPrint("---> GEN7 sent mem read of 0x%08llx (expect completion {76})\n", (unsigned long long)addr);

    //---------------------------------------------
    // A larger block write/read round-trip into the BAR1 region.
    //---------------------------------------------
    for (int idx = 0; idx < 64; idx++)
    {
        buff[idx] = (PktData_t)(0x40 + idx);
    }
    pcie->memWrite (0xa0000001ULL, buff, 64, 0, rid, SEND, gen_ecrc);
    pcie->memRead  (0xa0000001ULL, 16, tag++, rid, SEND, gen_ecrc);

    //---------------------------------------------
    // Config write/read round-trip.
    //---------------------------------------------
    buff[0] = 0x00; buff[1] = 0xf0; buff[2] = 0xaa; buff[3] = 0x55;
    pcie->cfgWrite (0x30, buff, 4, tag++, rid, SEND, gen_ecrc);
    pcie->cfgRead  (0x30, 4, tag++, rid, SEND, gen_ecrc);

    // Go quiet for a while so completions drain, before finishing
    pcie->sendIdle(200);

    // Halt the simulation
    chkSummary("usercodeGen7Flit");

    VWrite(PVH_FINISH, 0, 0, node);
}

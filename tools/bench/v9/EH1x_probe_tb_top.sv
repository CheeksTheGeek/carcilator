// SPDX-License-Identifier: Apache-2.0
// Copyright 2020 Western Digital Corporation or its affiliates.
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
// http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
//
module tb_top;
  logic trst_pulse; initial begin trst_pulse = 1'b1; #1 trst_pulse = 1'b0; end

    bit                         core_clk;

    logic                       rst_l;
    logic                       porst_l;
    logic                       nmi_int;

    logic        [31:0]         reset_vector;
    logic        [31:0]         nmi_vector;
    logic        [31:1]         jtag_id;

    logic        [31:0]         ic_haddr;
    logic        [2:0]          ic_hburst;
    logic                       ic_hmastlock;
    logic        [3:0]          ic_hprot;
    logic        [2:0]          ic_hsize;
    logic        [1:0]          ic_htrans;
    logic                       ic_hwrite;
    logic        [63:0]         ic_hrdata;
    logic                       ic_hready;
    logic                       ic_hresp;

    logic        [31:0]         lsu_haddr;
    logic        [2:0]          lsu_hburst;
    logic                       lsu_hmastlock;
    logic        [3:0]          lsu_hprot;
    logic        [2:0]          lsu_hsize;
    logic        [1:0]          lsu_htrans;
    logic                       lsu_hwrite;
    logic        [63:0]         lsu_hrdata;
    logic        [63:0]         lsu_hwdata;
    logic                       lsu_hready;
    logic                       lsu_hresp;

    logic        [31:0]         sb_haddr;
    logic        [2:0]          sb_hburst;
    logic                       sb_hmastlock;
    logic        [3:0]          sb_hprot;
    logic        [2:0]          sb_hsize;
    logic        [1:0]          sb_htrans;
    logic                       sb_hwrite;

    logic        [63:0]         sb_hrdata;
    logic        [63:0]         sb_hwdata;
    logic                       sb_hready;
    logic                       sb_hresp;

    logic        [63:0]         trace_rv_i_insn_ip;
    logic        [63:0]         trace_rv_i_address_ip;
    logic        [2:0]          trace_rv_i_valid_ip;
    logic        [2:0]          trace_rv_i_exception_ip;
    logic        [4:0]          trace_rv_i_ecause_ip;
    logic        [2:0]          trace_rv_i_interrupt_ip;
    logic        [31:0]         trace_rv_i_tval_ip;

    logic                       o_debug_mode_status;
    logic        [1:0]          dec_tlu_perfcnt0;
    logic        [1:0]          dec_tlu_perfcnt1;
    logic        [1:0]          dec_tlu_perfcnt2;
    logic        [1:0]          dec_tlu_perfcnt3;


    logic                       jtag_tdo;
    logic                       o_cpu_halt_ack;
    logic                       o_cpu_halt_status;
    logic                       o_cpu_run_ack;

    logic                       mailbox_write;
    logic        [63:0]         dma_hrdata;
    logic        [63:0]         dma_hwdata;
    logic                       dma_hready;
    logic                       dma_hresp;

    logic                       mpc_debug_halt_req;
    logic                       mpc_debug_run_req;
    logic                       mpc_reset_run_req;
    logic                       mpc_debug_halt_ack;
    logic                       mpc_debug_run_ack;
    logic                       debug_brkpt_status;

    bit        [31:0]           cycleCnt;
    logic                       mailbox_data_val;

    wire                        dma_hready_out;
    int                         commit_count;

    logic                       wb_valid[1:0];
    logic [4:0]                 wb_dest[1:0];
    logic [31:0]                wb_data[1:0];

`ifdef RV_BUILD_AXI4
   //-------------------------- LSU AXI signals--------------------------
   // AXI Write Channels
    wire                        lsu_axi_awvalid;
    wire                        lsu_axi_awready;
    wire [`RV_LSU_BUS_TAG-1:0]  lsu_axi_awid;
    wire [31:0]                 lsu_axi_awaddr;
    wire [3:0]                  lsu_axi_awregion;
    wire [7:0]                  lsu_axi_awlen;
    wire [2:0]                  lsu_axi_awsize;
    wire [1:0]                  lsu_axi_awburst;
    wire                        lsu_axi_awlock;
    wire [3:0]                  lsu_axi_awcache;
    wire [2:0]                  lsu_axi_awprot;
    wire [3:0]                  lsu_axi_awqos;

    wire                        lsu_axi_wvalid;
    wire                        lsu_axi_wready;
    wire [63:0]                 lsu_axi_wdata;
    wire [7:0]                  lsu_axi_wstrb;
    wire                        lsu_axi_wlast;

    wire                        lsu_axi_bvalid;
    wire                        lsu_axi_bready;
    wire [1:0]                  lsu_axi_bresp;
    wire [`RV_LSU_BUS_TAG-1:0]  lsu_axi_bid;

    // AXI Read Channels
    wire                        lsu_axi_arvalid;
    wire                        lsu_axi_arready;
    wire [`RV_LSU_BUS_TAG-1:0]  lsu_axi_arid;
    wire [31:0]                 lsu_axi_araddr;
    wire [3:0]                  lsu_axi_arregion;
    wire [7:0]                  lsu_axi_arlen;
    wire [2:0]                  lsu_axi_arsize;
    wire [1:0]                  lsu_axi_arburst;
    wire                        lsu_axi_arlock;
    wire [3:0]                  lsu_axi_arcache;
    wire [2:0]                  lsu_axi_arprot;
    wire [3:0]                  lsu_axi_arqos;

    wire                        lsu_axi_rvalid;
    wire                        lsu_axi_rready;
    wire [`RV_LSU_BUS_TAG-1:0]  lsu_axi_rid;
    wire [63:0]                 lsu_axi_rdata;
    wire [1:0]                  lsu_axi_rresp;
    wire                        lsu_axi_rlast;

    //-------------------------- IFU AXI signals--------------------------
    // AXI Write Channels
    wire                        ifu_axi_awvalid;
    wire                        ifu_axi_awready;
    wire [`RV_IFU_BUS_TAG-1:0]  ifu_axi_awid;
    wire [31:0]                 ifu_axi_awaddr;
    wire [3:0]                  ifu_axi_awregion;
    wire [7:0]                  ifu_axi_awlen;
    wire [2:0]                  ifu_axi_awsize;
    wire [1:0]                  ifu_axi_awburst;
    wire                        ifu_axi_awlock;
    wire [3:0]                  ifu_axi_awcache;
    wire [2:0]                  ifu_axi_awprot;
    wire [3:0]                  ifu_axi_awqos;

    wire                        ifu_axi_wvalid;
    wire                        ifu_axi_wready;
    wire [63:0]                 ifu_axi_wdata;
    wire [7:0]                  ifu_axi_wstrb;
    wire                        ifu_axi_wlast;

    wire                        ifu_axi_bvalid;
    wire                        ifu_axi_bready;
    wire [1:0]                  ifu_axi_bresp;
    wire [`RV_IFU_BUS_TAG-1:0]  ifu_axi_bid;

    // AXI Read Channels
    wire                        ifu_axi_arvalid;
    wire                        ifu_axi_arready;
    wire [`RV_IFU_BUS_TAG-1:0]  ifu_axi_arid;
    wire [31:0]                 ifu_axi_araddr;
    wire [3:0]                  ifu_axi_arregion;
    wire [7:0]                  ifu_axi_arlen;
    wire [2:0]                  ifu_axi_arsize;
    wire [1:0]                  ifu_axi_arburst;
    wire                        ifu_axi_arlock;
    wire [3:0]                  ifu_axi_arcache;
    wire [2:0]                  ifu_axi_arprot;
    wire [3:0]                  ifu_axi_arqos;

    wire                        ifu_axi_rvalid;
    wire                        ifu_axi_rready;
    wire [`RV_IFU_BUS_TAG-1:0]  ifu_axi_rid;
    wire [63:0]                 ifu_axi_rdata;
    wire [1:0]                  ifu_axi_rresp;
    wire                        ifu_axi_rlast;

    //-------------------------- SB AXI signals--------------------------
    // AXI Write Channels
    wire                        sb_axi_awvalid;
    wire                        sb_axi_awready;
    wire [`RV_SB_BUS_TAG-1:0]   sb_axi_awid;
    wire [31:0]                 sb_axi_awaddr;
    wire [3:0]                  sb_axi_awregion;
    wire [7:0]                  sb_axi_awlen;
    wire [2:0]                  sb_axi_awsize;
    wire [1:0]                  sb_axi_awburst;
    wire                        sb_axi_awlock;
    wire [3:0]                  sb_axi_awcache;
    wire [2:0]                  sb_axi_awprot;
    wire [3:0]                  sb_axi_awqos;

    wire                        sb_axi_wvalid;
    wire                        sb_axi_wready;
    wire [63:0]                 sb_axi_wdata;
    wire [7:0]                  sb_axi_wstrb;
    wire                        sb_axi_wlast;

    wire                        sb_axi_bvalid;
    wire                        sb_axi_bready;
    wire [1:0]                  sb_axi_bresp;
    wire [`RV_SB_BUS_TAG-1:0]   sb_axi_bid;

    // AXI Read Channels
    wire                        sb_axi_arvalid;
    wire                        sb_axi_arready;
    wire [`RV_SB_BUS_TAG-1:0]   sb_axi_arid;
    wire [31:0]                 sb_axi_araddr;
    wire [3:0]                  sb_axi_arregion;
    wire [7:0]                  sb_axi_arlen;
    wire [2:0]                  sb_axi_arsize;
    wire [1:0]                  sb_axi_arburst;
    wire                        sb_axi_arlock;
    wire [3:0]                  sb_axi_arcache;
    wire [2:0]                  sb_axi_arprot;
    wire [3:0]                  sb_axi_arqos;

    wire                        sb_axi_rvalid;
    wire                        sb_axi_rready;
    wire [`RV_SB_BUS_TAG-1:0]   sb_axi_rid;
    wire [63:0]                 sb_axi_rdata;
    wire [1:0]                  sb_axi_rresp;
    wire                        sb_axi_rlast;

   //-------------------------- DMA AXI signals--------------------------
   // AXI Write Channels
    wire                        dma_axi_awvalid;
    wire                        dma_axi_awready;
    wire [`RV_DMA_BUS_TAG-1:0]  dma_axi_awid;
    wire [31:0]                 dma_axi_awaddr;
    wire [2:0]                  dma_axi_awsize;
    wire [2:0]                  dma_axi_awprot;
    wire [7:0]                  dma_axi_awlen;
    wire [1:0]                  dma_axi_awburst;


    wire                        dma_axi_wvalid;
    wire                        dma_axi_wready;
    wire [63:0]                 dma_axi_wdata;
    wire [7:0]                  dma_axi_wstrb;
    wire                        dma_axi_wlast;

    wire                        dma_axi_bvalid;
    wire                        dma_axi_bready;
    wire [1:0]                  dma_axi_bresp;
    wire [`RV_DMA_BUS_TAG-1:0]  dma_axi_bid;

    // AXI Read Channels
    wire                        dma_axi_arvalid;
    wire                        dma_axi_arready;
    wire [`RV_DMA_BUS_TAG-1:0]  dma_axi_arid;
    wire [31:0]                 dma_axi_araddr;
    wire [2:0]                  dma_axi_arsize;
    wire [2:0]                  dma_axi_arprot;
    wire [7:0]                  dma_axi_arlen;
    wire [1:0]                  dma_axi_arburst;

    wire                        dma_axi_rvalid;
    wire                        dma_axi_rready;
    wire [`RV_DMA_BUS_TAG-1:0]  dma_axi_rid;
    wire [63:0]                 dma_axi_rdata;
    wire [1:0]                  dma_axi_rresp;
    wire                        dma_axi_rlast;

    wire                        lmem_axi_arvalid;
    wire                        lmem_axi_arready;

    wire                        lmem_axi_rvalid;
    wire [`RV_LSU_BUS_TAG-1:0]  lmem_axi_rid;
    wire [1:0]                  lmem_axi_rresp;
    wire [63:0]                 lmem_axi_rdata;
    wire                        lmem_axi_rlast;
    wire                        lmem_axi_rready;

    wire                        lmem_axi_awvalid;
    wire                        lmem_axi_awready;

    wire                        lmem_axi_wvalid;
    wire                        lmem_axi_wready;

    wire [1:0]                  lmem_axi_bresp;
    wire                        lmem_axi_bvalid;
    wire [`RV_LSU_BUS_TAG-1:0]  lmem_axi_bid;
    wire                        lmem_axi_bready;


`endif
    wire[63:0]                  WriteData;
    string                      abi_reg[32]; // ABI register names

`define DEC rvtop.veer.dec

    assign mailbox_write = lmem.mailbox_write;
    assign WriteData = lmem.WriteData;
    assign mailbox_data_val = WriteData[7:0] > 8'h5 && WriteData[7:0] < 8'h7f;

    always @(negedge core_clk) begin
        cycleCnt <= cycleCnt+1;
        // cansol Monitor
        if( mailbox_data_val & mailbox_write) begin
            $write("%c", WriteData[7:0]);
        end
        // End Of test monitor
        if(mailbox_write && WriteData[7:0] == 8'hff) begin
            $display("\nFinished : minstret = %0d, mcycle = %0d", `DEC.tlu.minstretl[31:0],`DEC.tlu.mcyclel[31:0]);
            $display("TEST_PASSED");
            $finish;
        end
        else if(mailbox_write && WriteData[7:0] == 8'h1) begin
            $display("TEST_FAILED");
            $finish;
        end
    end



    // v9-eh1x probe: the fetch-request cone of ifu_ifc_ctl over the last cycles of cmark_iccm (+probe_lo / +probe_hi, cycles)
    integer pr_lo, pr_hi, pr2_lo, pr2_hi;
    initial begin
        if (!$value$plusargs("probe_lo=%d", pr_lo)) pr_lo = -1;
        if (!$value$plusargs("probe_hi=%d", pr_hi)) pr_hi = -1;
        if (!$value$plusargs("probe2_lo=%d", pr2_lo)) pr2_lo = -1;
        if (!$value$plusargs("probe2_hi=%d", pr2_hi)) pr2_hi = -1;
    end
`define IFC rvtop.veer.ifu.ifc
`define MEMC rvtop.veer.ifu.mem_ctl
    always @(posedge core_clk) if (cycleCnt >= pr_lo && cycleCnt <= pr_hi && pr_lo >= 0) begin
        $display("P %0d st=%b ns=%b rd=%b%b req1raw=%b req1=%b req2raw=%b req2=%b flush=%b kill=%b hit2=%b miss2=%b missa=%b fbfull=%b wr=%b cons=%b%b noredir=%b wstall=%b dmaact=%b dmastall=%b dmaf=%b mbe=%b crit=%b%b%b%b rdy=%b addr1=%h addr2=%h mstate=%b tagv=%b tagvu=%b",
          cycleCnt, `IFC.state, `IFC.next_state, `IFC.reset_detect, `IFC.reset_detected, `IFC.ifc_fetch_req_f1_raw, `IFC.ifc_fetch_req_f1,
          `IFC.ifc_fetch_req_f2_raw, `IFC.ifc_fetch_req_f2, `IFC.exu_flush_final, `IFC.ifu_bp_kill_next_f2, `IFC.ic_hit_f2, `IFC.miss_f2, `IFC.miss_a,
          `IFC.fb_full_f1, `IFC.fb_write_f1, `IFC.ifu_fb_consume1, `IFC.ifu_fb_consume2, `IFC.dec_tlu_flush_noredir_wb, `IFC.ic_write_stall,
          `IFC.ic_dma_active, `IFC.dma_stall, `IFC.dma_iccm_stall_any_f, `IFC.ifu_ic_mb_empty, `IFC.fetch_crit_word, `IFC.ic_crit_wd_rdy_d1, `IFC.fetch_crit_word_d1, `IFC.fetch_crit_word_d2,
          `IFC.ic_crit_wd_rdy, `IFC.ifc_fetch_addr_f1, `IFC.ifc_fetch_addr_f2, `MEMC.miss_state, `MEMC.ic_tag_valid, `MEMC.ic_tag_valid_unq);
    end
`define ALN rvtop.veer.ifu.aln
    always @(posedge core_clk) if (cycleCnt >= pr_lo && cycleCnt <= pr_hi && pr_lo >= 0) begin
        $display("A %0d f0v=%b f1v=%b f2v=%b sf0v=%b sf1v=%b ifv=%b fetchv=%b sh=%b%b%b%b f1sh=%b%b%b i0s=%b i1s=%b i0v=%b i1v=%b room=%b%b rd=%b wr=%b f4=%b%b%b ald=%h alv=%b q0f=%h",
          cycleCnt, `ALN.f0val, `ALN.f1val, `ALN.f2val, `ALN.sf0val, `ALN.sf1val, `ALN.ifvalid, `ALN.ifu_fetch_val,
          `ALN.shift_2B, `ALN.shift_4B, `ALN.shift_6B, `ALN.shift_8B, `ALN.f1_shift_2B, `ALN.f1_shift_4B, `ALN.f1_shift_6B,
          `ALN.i0_shift, `ALN.i1_shift, `ALN.ifu_i0_valid, `ALN.ifu_i1_valid, `ALN.ibuffer_room1_more, `ALN.ibuffer_room2_more,
          `ALN.rdptr, `ALN.wrptr, `ALN.first4B, `ALN.second4B, `ALN.third4B, `ALN.aligndata, `ALN.alignval, `ALN.q0final);
    end
    // first cycle where any fetch-control flop of ifu_ifc_ctl / ifu_aln_ctl is X
    bit pr_first_done;
    always @(posedge core_clk) if (!pr_first_done && cycleCnt > 10 && (^{`IFC.state, `IFC.ifc_fetch_req_f2_raw, `IFC.ifc_fetch_req_f1_raw, `IFC.fb_write_f1, `IFC.fb_full_f1, `ALN.f0val, `ALN.f1val, `ALN.f2val} === 1'bx)) begin
        pr_first_done = 1; $display("PFIRST %0d", cycleCnt);
    end
`define DD rvtop.veer.dec.decode
    always @(posedge core_clk) if (cycleCnt >= pr_lo && cycleCnt <= pr_hi && pr_lo >= 0) begin
        $display("D %0d i0_valid_d=%b i1_valid_d=%b dec_i0_decode_d=%b dec_i1_decode_d=%b i0_block_d=%b i1_block_d=%b flush_lower_wb=%b flush_final_e3=%b freeze=%b lsu_freeze_dc3=%b lsu_idle=%b prior_csr_write=%b pause_stall=%b leak1_i0_stall=%b leak1_i1_stall=%b dec_tlu_debug_stall=%b postsync_stall=%b presync_stall=%b ps_stall=%b div_stall=%b i0_nonblock_load_stall=%b i0_load_block_d=%b i0_mul_block_d=%b i0_store_stall_d=%b i0_load_stall_d=%b i0_secondary_stall_d=%b i0_secondary_block_d=%b debug_fence=%b i0_legal=%b i0_presync=%b prior_inflight_eff=%b lsu_load_stall_any=%b lsu_store_stall_any=%b dma_dccm_stall_any=%b i0_jal=%b i0_secondary_d=%b i1_rs1_depend_i0_d=%b i0_rs1_match_e1=%b i0_rs1_match_e1_e2=%b i0_rs1_match_e1_e3=%b i0_not_alu_eff=%b dec_csr_legal_d=%b any_csr_d=%b", cycleCnt, `DD.i0_valid_d, `DD.i1_valid_d, `DD.dec_i0_decode_d, `DD.dec_i1_decode_d, `DD.i0_block_d, `DD.i1_block_d, `DD.flush_lower_wb, `DD.flush_final_e3, `DD.freeze, `DD.lsu_freeze_dc3, `DD.lsu_idle, `DD.prior_csr_write, `DD.pause_stall, `DD.leak1_i0_stall, `DD.leak1_i1_stall, `DD.dec_tlu_debug_stall, `DD.postsync_stall, `DD.presync_stall, `DD.ps_stall, `DD.div_stall, `DD.i0_nonblock_load_stall, `DD.i0_load_block_d, `DD.i0_mul_block_d, `DD.i0_store_stall_d, `DD.i0_load_stall_d, `DD.i0_secondary_stall_d, `DD.i0_secondary_block_d, `DD.debug_fence, `DD.i0_legal, `DD.i0_presync, `DD.prior_inflight_eff, `DD.lsu_load_stall_any, `DD.lsu_store_stall_any, `DD.dma_dccm_stall_any, `DD.i0_jal, `DD.i0_secondary_d, `DD.i1_rs1_depend_i0_d, `DD.i0_rs1_match_e1, `DD.i0_rs1_match_e1_e2, `DD.i0_rs1_match_e1_e3, `DD.i0_not_alu_eff, `DD.dec_csr_legal_d, `DD.any_csr_d);
    end
    always @(posedge core_clk) if (cycleCnt >= pr2_lo && cycleCnt <= pr2_hi && pr2_lo >= 0) begin
        $display("E %0d i0_valid_d=%b i1_valid_d=%b dec_i0_decode_d=%b dec_i1_decode_d=%b i0_block_d=%b i1_block_d=%b flush_lower_wb=%b flush_final_e3=%b freeze=%b lsu_freeze_dc3=%b lsu_idle=%b prior_csr_write=%b pause_stall=%b leak1_i0_stall=%b leak1_i1_stall=%b dec_tlu_debug_stall=%b postsync_stall=%b presync_stall=%b ps_stall=%b div_stall=%b i0_nonblock_load_stall=%b i0_load_block_d=%b i0_mul_block_d=%b i0_store_stall_d=%b i0_load_stall_d=%b i0_secondary_stall_d=%b i0_secondary_block_d=%b debug_fence=%b i0_legal=%b i0_presync=%b prior_inflight_eff=%b lsu_load_stall_any=%b lsu_store_stall_any=%b dma_dccm_stall_any=%b i0_jal=%b i0_secondary_d=%b i1_rs1_depend_i0_d=%b i0_rs1_match_e1=%b i0_rs1_match_e1_e2=%b i0_rs1_match_e1_e3=%b i0_not_alu_eff=%b dec_csr_legal_d=%b any_csr_d=%b", cycleCnt, `DD.i0_valid_d, `DD.i1_valid_d, `DD.dec_i0_decode_d, `DD.dec_i1_decode_d, `DD.i0_block_d, `DD.i1_block_d, `DD.flush_lower_wb, `DD.flush_final_e3, `DD.freeze, `DD.lsu_freeze_dc3, `DD.lsu_idle, `DD.prior_csr_write, `DD.pause_stall, `DD.leak1_i0_stall, `DD.leak1_i1_stall, `DD.dec_tlu_debug_stall, `DD.postsync_stall, `DD.presync_stall, `DD.ps_stall, `DD.div_stall, `DD.i0_nonblock_load_stall, `DD.i0_load_block_d, `DD.i0_mul_block_d, `DD.i0_store_stall_d, `DD.i0_load_stall_d, `DD.i0_secondary_stall_d, `DD.i0_secondary_block_d, `DD.debug_fence, `DD.i0_legal, `DD.i0_presync, `DD.prior_inflight_eff, `DD.lsu_load_stall_any, `DD.lsu_store_stall_any, `DD.dma_dccm_stall_any, `DD.i0_jal, `DD.i0_secondary_d, `DD.i1_rs1_depend_i0_d, `DD.i0_rs1_match_e1, `DD.i0_rs1_match_e1_e2, `DD.i0_rs1_match_e1_e3, `DD.i0_not_alu_eff, `DD.dec_csr_legal_d, `DD.any_csr_d);
    end
    always @(posedge core_clk) if (cycleCnt >= pr_lo && cycleCnt <= pr_hi && pr_lo >= 0) begin
        $display("F %0d dec_ib0_valid_d=%b dec_ib1_valid_d=%b i0_dp=%b i1_dp=%b e1d=%b e2d=%b e3d=%b e4d=%b wbd=%b i0_rs1_class_d=%b i0_rs2_class_d=%b i0_rs1_depth_d=%b i0_rs2_depth_d=%b disable_secondary=%b exu_div_stall=%b div_stall_ff=%b prior_inflight=%b prior_inflight_e1e3=%b prior_inflight_e1e4=%b i0_postsync=%b i0_csr_write=%b dec_tlu_presync_d=%b dec_tlu_pipelining_disable=%b debug_fence_i=%b debug_fence_raw=%b dec_tlu_wr_pause_wb=%b clear_pause=%b dec_tlu_flush_leak_one_wb=%b dec_tlu_flush_lower_wb=%b div_wen_wb=%b pause_state=%b ps_stall_in=%b leak1_i0_stall_in=%b i1_rs1_depend_i0_d=%b i1_rs2_depend_i0_d=%b dec_i0_instr_d=%b", cycleCnt, `DD.dec_ib0_valid_d, `DD.dec_ib1_valid_d, `DD.i0_dp, `DD.i1_dp, `DD.e1d.csrwonly, `DD.e2d.csrwonly, `DD.e3d.csrwonly, `DD.e4d.csrwonly, `DD.wbd.csrwonly, `DD.i0_rs1_class_d, `DD.i0_rs2_class_d, `DD.i0_rs1_depth_d, `DD.i0_rs2_depth_d, `DD.disable_secondary, `DD.exu_div_stall, `DD.div_stall_ff, `DD.prior_inflight, `DD.prior_inflight_e1e3, `DD.prior_inflight_e1e4, `DD.i0_postsync, `DD.i0_csr_write, `DD.dec_tlu_presync_d, `DD.dec_tlu_pipelining_disable, `DD.debug_fence_i, `DD.debug_fence_raw, `DD.dec_tlu_wr_pause_wb, `DD.clear_pause, `DD.dec_tlu_flush_leak_one_wb, `DD.dec_tlu_flush_lower_wb, `DD.div_wen_wb, `DD.pause_state, `DD.ps_stall_in, `DD.leak1_i0_stall_in, `DD.i1_rs1_depend_i0_d, `DD.i1_rs2_depend_i0_d, `DD.dec_i0_instr_d);
    end
    always @(posedge core_clk) if (cycleCnt >= pr2_lo && cycleCnt <= pr2_hi && pr2_lo >= 0) begin
        $display("F %0d dec_ib0_valid_d=%b dec_ib1_valid_d=%b i0_dp=%b i1_dp=%b e1d=%b e2d=%b e3d=%b e4d=%b wbd=%b i0_rs1_class_d=%b i0_rs2_class_d=%b i0_rs1_depth_d=%b i0_rs2_depth_d=%b disable_secondary=%b exu_div_stall=%b div_stall_ff=%b prior_inflight=%b prior_inflight_e1e3=%b prior_inflight_e1e4=%b i0_postsync=%b i0_csr_write=%b dec_tlu_presync_d=%b dec_tlu_pipelining_disable=%b debug_fence_i=%b debug_fence_raw=%b dec_tlu_wr_pause_wb=%b clear_pause=%b dec_tlu_flush_leak_one_wb=%b dec_tlu_flush_lower_wb=%b div_wen_wb=%b pause_state=%b ps_stall_in=%b leak1_i0_stall_in=%b i1_rs1_depend_i0_d=%b i1_rs2_depend_i0_d=%b dec_i0_instr_d=%b", cycleCnt, `DD.dec_ib0_valid_d, `DD.dec_ib1_valid_d, `DD.i0_dp, `DD.i1_dp, `DD.e1d.csrwonly, `DD.e2d.csrwonly, `DD.e3d.csrwonly, `DD.e4d.csrwonly, `DD.wbd.csrwonly, `DD.i0_rs1_class_d, `DD.i0_rs2_class_d, `DD.i0_rs1_depth_d, `DD.i0_rs2_depth_d, `DD.disable_secondary, `DD.exu_div_stall, `DD.div_stall_ff, `DD.prior_inflight, `DD.prior_inflight_e1e3, `DD.prior_inflight_e1e4, `DD.i0_postsync, `DD.i0_csr_write, `DD.dec_tlu_presync_d, `DD.dec_tlu_pipelining_disable, `DD.debug_fence_i, `DD.debug_fence_raw, `DD.dec_tlu_wr_pause_wb, `DD.clear_pause, `DD.dec_tlu_flush_leak_one_wb, `DD.dec_tlu_flush_lower_wb, `DD.div_wen_wb, `DD.pause_state, `DD.ps_stall_in, `DD.leak1_i0_stall_in, `DD.i1_rs1_depend_i0_d, `DD.i1_rs2_depend_i0_d, `DD.dec_i0_instr_d);
    end
    always @(posedge core_clk) if (cycleCnt >= pr_lo && cycleCnt <= pr_hi && pr_lo >= 0) begin
        $display("L %0d lsu_pkt_dc1=%b lsu_pkt_dc2=%b lsu_pkt_dc3=%b lsu_pkt_dc4=%b lsu_pkt_dc5=%b lsu_addr_dc1=%b lsu_addr_dc2=%b lsu_addr_dc3=%b end_addr_dc1=%b end_addr_dc2=%b end_addr_dc3=%b lsu_stbuf_full_any=%b lsu_bus_buffer_full_any=%b lsu_stbuf_empty_any=%b lsu_bus_buffer_empty_any=%b isldst_dc1=%b dccm_ldst_dc2=%b dccm_ldst_dc3=%b lsu_axi_awvalid=%b lsu_axi_awaddr=%b lsu_axi_awready=%b lsu_axi_wvalid=%b lsu_axi_wready=%b lsu_axi_wdata=%b lsu_axi_bvalid=%b lsu_axi_arvalid=%b stbuf_specvld_any=%b stbuf_numvld_any=%b stbuf_specvld_dc1=%b stbuf_specvld_dc2=%b stbuf_specvld_dc3=%b stbuf_data_vld=%b ldst_dual_dc1=%b ldst_dual_dc2=%b ldst_dual_dc3=%b buf_state=%b buf_numvld_any=%b ibuf_valid=%b obuf_valid=%b buf_dualhi=%b gpr_out_0_3=%b gpr_out_1_3=%b gpr_out_0_5=%b gpr_out_1_5=%b gpr_out_0_6=%b gpr_out_1_6=%b gpr_out_0_1=%b gpr_out_1_1=%b mbw=%b wd=%b", cycleCnt, rvtop.veer.lsu.lsu_pkt_dc1, rvtop.veer.lsu.lsu_pkt_dc2, rvtop.veer.lsu.lsu_pkt_dc3, rvtop.veer.lsu.lsu_pkt_dc4, rvtop.veer.lsu.lsu_pkt_dc5, rvtop.veer.lsu.lsu_addr_dc1, rvtop.veer.lsu.lsu_addr_dc2, rvtop.veer.lsu.lsu_addr_dc3, rvtop.veer.lsu.end_addr_dc1, rvtop.veer.lsu.end_addr_dc2, rvtop.veer.lsu.end_addr_dc3, rvtop.veer.lsu.lsu_stbuf_full_any, rvtop.veer.lsu.lsu_bus_buffer_full_any, rvtop.veer.lsu.lsu_stbuf_empty_any, rvtop.veer.lsu.lsu_bus_buffer_empty_any, rvtop.veer.lsu.isldst_dc1, rvtop.veer.lsu.dccm_ldst_dc2, rvtop.veer.lsu.dccm_ldst_dc3, rvtop.veer.lsu.lsu_axi_awvalid, rvtop.veer.lsu.lsu_axi_awaddr, rvtop.veer.lsu.lsu_axi_awready, rvtop.veer.lsu.lsu_axi_wvalid, rvtop.veer.lsu.lsu_axi_wready, rvtop.veer.lsu.lsu_axi_wdata, rvtop.veer.lsu.lsu_axi_bvalid, rvtop.veer.lsu.lsu_axi_arvalid, rvtop.veer.lsu.stbuf.stbuf_specvld_any, rvtop.veer.lsu.stbuf.stbuf_numvld_any, rvtop.veer.lsu.stbuf.stbuf_specvld_dc1, rvtop.veer.lsu.stbuf.stbuf_specvld_dc2, rvtop.veer.lsu.stbuf.stbuf_specvld_dc3, rvtop.veer.lsu.stbuf.stbuf_data_vld, rvtop.veer.lsu.stbuf.ldst_dual_dc1, rvtop.veer.lsu.stbuf.ldst_dual_dc2, rvtop.veer.lsu.stbuf.ldst_dual_dc3, rvtop.veer.lsu.bus_intf.bus_buffer.buf_state, rvtop.veer.lsu.bus_intf.bus_buffer.buf_numvld_any, rvtop.veer.lsu.bus_intf.bus_buffer.ibuf_valid, rvtop.veer.lsu.bus_intf.bus_buffer.obuf_valid, rvtop.veer.lsu.bus_intf.bus_buffer.buf_dualhi, rvtop.veer.dec.arf.gpr_out[0][3], rvtop.veer.dec.arf.gpr_out[1][3], rvtop.veer.dec.arf.gpr_out[0][5], rvtop.veer.dec.arf.gpr_out[1][5], rvtop.veer.dec.arf.gpr_out[0][6], rvtop.veer.dec.arf.gpr_out[1][6], rvtop.veer.dec.arf.gpr_out[0][1], rvtop.veer.dec.arf.gpr_out[1][1], mailbox_write, WriteData[7:0]);
    end
    always @(posedge core_clk) if (cycleCnt >= pr2_lo && cycleCnt <= pr2_hi && pr2_lo >= 0) begin
        $display("L %0d lsu_pkt_dc1=%b lsu_pkt_dc2=%b lsu_pkt_dc3=%b lsu_pkt_dc4=%b lsu_pkt_dc5=%b lsu_addr_dc1=%b lsu_addr_dc2=%b lsu_addr_dc3=%b end_addr_dc1=%b end_addr_dc2=%b end_addr_dc3=%b lsu_stbuf_full_any=%b lsu_bus_buffer_full_any=%b lsu_stbuf_empty_any=%b lsu_bus_buffer_empty_any=%b isldst_dc1=%b dccm_ldst_dc2=%b dccm_ldst_dc3=%b lsu_axi_awvalid=%b lsu_axi_awaddr=%b lsu_axi_awready=%b lsu_axi_wvalid=%b lsu_axi_wready=%b lsu_axi_wdata=%b lsu_axi_bvalid=%b lsu_axi_arvalid=%b stbuf_specvld_any=%b stbuf_numvld_any=%b stbuf_specvld_dc1=%b stbuf_specvld_dc2=%b stbuf_specvld_dc3=%b stbuf_data_vld=%b ldst_dual_dc1=%b ldst_dual_dc2=%b ldst_dual_dc3=%b buf_state=%b buf_numvld_any=%b ibuf_valid=%b obuf_valid=%b buf_dualhi=%b gpr_out_0_3=%b gpr_out_1_3=%b gpr_out_0_5=%b gpr_out_1_5=%b gpr_out_0_6=%b gpr_out_1_6=%b gpr_out_0_1=%b gpr_out_1_1=%b mbw=%b wd=%b", cycleCnt, rvtop.veer.lsu.lsu_pkt_dc1, rvtop.veer.lsu.lsu_pkt_dc2, rvtop.veer.lsu.lsu_pkt_dc3, rvtop.veer.lsu.lsu_pkt_dc4, rvtop.veer.lsu.lsu_pkt_dc5, rvtop.veer.lsu.lsu_addr_dc1, rvtop.veer.lsu.lsu_addr_dc2, rvtop.veer.lsu.lsu_addr_dc3, rvtop.veer.lsu.end_addr_dc1, rvtop.veer.lsu.end_addr_dc2, rvtop.veer.lsu.end_addr_dc3, rvtop.veer.lsu.lsu_stbuf_full_any, rvtop.veer.lsu.lsu_bus_buffer_full_any, rvtop.veer.lsu.lsu_stbuf_empty_any, rvtop.veer.lsu.lsu_bus_buffer_empty_any, rvtop.veer.lsu.isldst_dc1, rvtop.veer.lsu.dccm_ldst_dc2, rvtop.veer.lsu.dccm_ldst_dc3, rvtop.veer.lsu.lsu_axi_awvalid, rvtop.veer.lsu.lsu_axi_awaddr, rvtop.veer.lsu.lsu_axi_awready, rvtop.veer.lsu.lsu_axi_wvalid, rvtop.veer.lsu.lsu_axi_wready, rvtop.veer.lsu.lsu_axi_wdata, rvtop.veer.lsu.lsu_axi_bvalid, rvtop.veer.lsu.lsu_axi_arvalid, rvtop.veer.lsu.stbuf.stbuf_specvld_any, rvtop.veer.lsu.stbuf.stbuf_numvld_any, rvtop.veer.lsu.stbuf.stbuf_specvld_dc1, rvtop.veer.lsu.stbuf.stbuf_specvld_dc2, rvtop.veer.lsu.stbuf.stbuf_specvld_dc3, rvtop.veer.lsu.stbuf.stbuf_data_vld, rvtop.veer.lsu.stbuf.ldst_dual_dc1, rvtop.veer.lsu.stbuf.ldst_dual_dc2, rvtop.veer.lsu.stbuf.ldst_dual_dc3, rvtop.veer.lsu.bus_intf.bus_buffer.buf_state, rvtop.veer.lsu.bus_intf.bus_buffer.buf_numvld_any, rvtop.veer.lsu.bus_intf.bus_buffer.ibuf_valid, rvtop.veer.lsu.bus_intf.bus_buffer.obuf_valid, rvtop.veer.lsu.bus_intf.bus_buffer.buf_dualhi, rvtop.veer.dec.arf.gpr_out[0][3], rvtop.veer.dec.arf.gpr_out[1][3], rvtop.veer.dec.arf.gpr_out[0][5], rvtop.veer.dec.arf.gpr_out[1][5], rvtop.veer.dec.arf.gpr_out[0][6], rvtop.veer.dec.arf.gpr_out[1][6], rvtop.veer.dec.arf.gpr_out[0][1], rvtop.veer.dec.arf.gpr_out[1][1], mailbox_write, WriteData[7:0]);
    end
    always @(posedge core_clk) if (cycleCnt >= pr_lo && cycleCnt <= pr_hi && pr_lo >= 0) begin
        $display("M %0d stbuf_wr_en=%b stbuf_reset=%b stbuf_drain_vld=%b stbuf_flush_vld=%b stbuf_data_vld=%b WrPtr=%b RdPtr=%b WrPtrPlus1=%b WrPtr_dc3=%b WrPtr_dc4=%b WrPtr_dc5=%b ldst_stbuf_reqvld_dc3=%b ldst_stbuf_reqvld_dc4=%b ldst_stbuf_reqvld_dc5=%b store_stbuf_reqvld_dc3=%b load_stbuf_reqvld_dc3=%b dual_stbuf_write_dc3=%b dual_stbuf_write_dc4=%b dual_stbuf_write_dc5=%b dual_ecc_error_dc3=%b single_ecc_error_hi_dc3=%b single_ecc_error_lo_dc3=%b lsu_stbuf_commit_any=%b stbuf_reqvld_flushed_any=%b stbuf_drain_or_flush_en=%b stbuf_drain_en=%b stbuf_flush_en=%b stbuf_twoavl_any=%b stbuf_oneavl_any=%b lsu_commit_dc5=%b stbuf_reqvld_any=%b", cycleCnt, rvtop.veer.lsu.stbuf.stbuf_wr_en, rvtop.veer.lsu.stbuf.stbuf_reset, rvtop.veer.lsu.stbuf.stbuf_drain_vld, rvtop.veer.lsu.stbuf.stbuf_flush_vld, rvtop.veer.lsu.stbuf.stbuf_data_vld, rvtop.veer.lsu.stbuf.WrPtr, rvtop.veer.lsu.stbuf.RdPtr, rvtop.veer.lsu.stbuf.WrPtrPlus1, rvtop.veer.lsu.stbuf.WrPtr_dc3, rvtop.veer.lsu.stbuf.WrPtr_dc4, rvtop.veer.lsu.stbuf.WrPtr_dc5, rvtop.veer.lsu.stbuf.ldst_stbuf_reqvld_dc3, rvtop.veer.lsu.stbuf.ldst_stbuf_reqvld_dc4, rvtop.veer.lsu.stbuf.ldst_stbuf_reqvld_dc5, rvtop.veer.lsu.stbuf.store_stbuf_reqvld_dc3, rvtop.veer.lsu.stbuf.load_stbuf_reqvld_dc3, rvtop.veer.lsu.stbuf.dual_stbuf_write_dc3, rvtop.veer.lsu.stbuf.dual_stbuf_write_dc4, rvtop.veer.lsu.stbuf.dual_stbuf_write_dc5, rvtop.veer.lsu.stbuf.dual_ecc_error_dc3, rvtop.veer.lsu.stbuf.single_ecc_error_hi_dc3, rvtop.veer.lsu.stbuf.single_ecc_error_lo_dc3, rvtop.veer.lsu.stbuf.lsu_stbuf_commit_any, rvtop.veer.lsu.stbuf.stbuf_reqvld_flushed_any, rvtop.veer.lsu.stbuf.stbuf_drain_or_flush_en, rvtop.veer.lsu.stbuf.stbuf_drain_en, rvtop.veer.lsu.stbuf.stbuf_flush_en, rvtop.veer.lsu.stbuf.stbuf_twoavl_any, rvtop.veer.lsu.stbuf.stbuf_oneavl_any, rvtop.veer.lsu.stbuf.lsu_commit_dc5, rvtop.veer.lsu.stbuf.stbuf_reqvld_any);
    end
    always @(posedge core_clk) if (cycleCnt >= pr2_lo && cycleCnt <= pr2_hi && pr2_lo >= 0) begin
        $display("M %0d stbuf_wr_en=%b stbuf_reset=%b stbuf_drain_vld=%b stbuf_flush_vld=%b stbuf_data_vld=%b WrPtr=%b RdPtr=%b WrPtrPlus1=%b WrPtr_dc3=%b WrPtr_dc4=%b WrPtr_dc5=%b ldst_stbuf_reqvld_dc3=%b ldst_stbuf_reqvld_dc4=%b ldst_stbuf_reqvld_dc5=%b store_stbuf_reqvld_dc3=%b load_stbuf_reqvld_dc3=%b dual_stbuf_write_dc3=%b dual_stbuf_write_dc4=%b dual_stbuf_write_dc5=%b dual_ecc_error_dc3=%b single_ecc_error_hi_dc3=%b single_ecc_error_lo_dc3=%b lsu_stbuf_commit_any=%b stbuf_reqvld_flushed_any=%b stbuf_drain_or_flush_en=%b stbuf_drain_en=%b stbuf_flush_en=%b stbuf_twoavl_any=%b stbuf_oneavl_any=%b lsu_commit_dc5=%b stbuf_reqvld_any=%b", cycleCnt, rvtop.veer.lsu.stbuf.stbuf_wr_en, rvtop.veer.lsu.stbuf.stbuf_reset, rvtop.veer.lsu.stbuf.stbuf_drain_vld, rvtop.veer.lsu.stbuf.stbuf_flush_vld, rvtop.veer.lsu.stbuf.stbuf_data_vld, rvtop.veer.lsu.stbuf.WrPtr, rvtop.veer.lsu.stbuf.RdPtr, rvtop.veer.lsu.stbuf.WrPtrPlus1, rvtop.veer.lsu.stbuf.WrPtr_dc3, rvtop.veer.lsu.stbuf.WrPtr_dc4, rvtop.veer.lsu.stbuf.WrPtr_dc5, rvtop.veer.lsu.stbuf.ldst_stbuf_reqvld_dc3, rvtop.veer.lsu.stbuf.ldst_stbuf_reqvld_dc4, rvtop.veer.lsu.stbuf.ldst_stbuf_reqvld_dc5, rvtop.veer.lsu.stbuf.store_stbuf_reqvld_dc3, rvtop.veer.lsu.stbuf.load_stbuf_reqvld_dc3, rvtop.veer.lsu.stbuf.dual_stbuf_write_dc3, rvtop.veer.lsu.stbuf.dual_stbuf_write_dc4, rvtop.veer.lsu.stbuf.dual_stbuf_write_dc5, rvtop.veer.lsu.stbuf.dual_ecc_error_dc3, rvtop.veer.lsu.stbuf.single_ecc_error_hi_dc3, rvtop.veer.lsu.stbuf.single_ecc_error_lo_dc3, rvtop.veer.lsu.stbuf.lsu_stbuf_commit_any, rvtop.veer.lsu.stbuf.stbuf_reqvld_flushed_any, rvtop.veer.lsu.stbuf.stbuf_drain_or_flush_en, rvtop.veer.lsu.stbuf.stbuf_drain_en, rvtop.veer.lsu.stbuf.stbuf_flush_en, rvtop.veer.lsu.stbuf.stbuf_twoavl_any, rvtop.veer.lsu.stbuf.stbuf_oneavl_any, rvtop.veer.lsu.stbuf.lsu_commit_dc5, rvtop.veer.lsu.stbuf.stbuf_reqvld_any);
    end
    always @(posedge core_clk) if (cycleCnt >= pr_lo && cycleCnt <= pr_hi && pr_lo >= 0) begin
        $display("N %0d dccm_rden=%h dccm_wren=%h dccm_rd_addr_lo=%h dccm_rd_addr_hi=%h dccm_wr_addr=%h rd_unaligned=%h dccm_rd_data_lo=%h dccm_rd_data_hi=%h lsu_freeze_dc3=%h lsu_freeze_dc3_q=%h dccm_rd_addr_lo_q=%h dccm_rd_addr_hi_q=%h wren_bank=%h rden_bank=%h dccm_clken=%h dccm_bank_dout=%h ab0=%h ab1=%h ab2=%h ab3=%h ab4=%h ab5=%h ab6=%h ab7=%h core0=%h core1=%h core2=%h core3=%h core4=%h core5=%h core6=%h core7=%h lsu_pkt_dc1=%b lsu_pkt_dc2=%b lsu_pkt_dc3=%b lsu_addr_dc2=%h lsu_addr_dc3=%h dccm_data_lo_dc3=%h dccm_data_ecc_lo_dc3=%h dccm_data_hi_dc3=%h dccm_data_ecc_hi_dc3=%h addr_in_dccm_dc3=%h lsu_single_ecc_error_dc3=%h", cycleCnt, rvtop.mem.Gen_dccm_enable.dccm.dccm_rden, rvtop.mem.Gen_dccm_enable.dccm.dccm_wren, rvtop.mem.Gen_dccm_enable.dccm.dccm_rd_addr_lo, rvtop.mem.Gen_dccm_enable.dccm.dccm_rd_addr_hi, rvtop.mem.Gen_dccm_enable.dccm.dccm_wr_addr, rvtop.mem.Gen_dccm_enable.dccm.rd_unaligned, rvtop.mem.Gen_dccm_enable.dccm.dccm_rd_data_lo, rvtop.mem.Gen_dccm_enable.dccm.dccm_rd_data_hi, rvtop.mem.Gen_dccm_enable.dccm.lsu_freeze_dc3, rvtop.mem.Gen_dccm_enable.dccm.lsu_freeze_dc3_q, rvtop.mem.Gen_dccm_enable.dccm.dccm_rd_addr_lo_q, rvtop.mem.Gen_dccm_enable.dccm.dccm_rd_addr_hi_q, rvtop.mem.Gen_dccm_enable.dccm.wren_bank, rvtop.mem.Gen_dccm_enable.dccm.rden_bank, rvtop.mem.Gen_dccm_enable.dccm.dccm_clken, rvtop.mem.Gen_dccm_enable.dccm.dccm_bank_dout, rvtop.mem.Gen_dccm_enable.dccm.addr_bank[0], rvtop.mem.Gen_dccm_enable.dccm.addr_bank[1], rvtop.mem.Gen_dccm_enable.dccm.addr_bank[2], rvtop.mem.Gen_dccm_enable.dccm.addr_bank[3], rvtop.mem.Gen_dccm_enable.dccm.addr_bank[4], rvtop.mem.Gen_dccm_enable.dccm.addr_bank[5], rvtop.mem.Gen_dccm_enable.dccm.addr_bank[6], rvtop.mem.Gen_dccm_enable.dccm.addr_bank[7], rvtop.mem.Gen_dccm_enable.dccm.mem_bank[0].dccm_bank.ram_core[rvtop.mem.Gen_dccm_enable.dccm.addr_bank[0]], rvtop.mem.Gen_dccm_enable.dccm.mem_bank[1].dccm_bank.ram_core[rvtop.mem.Gen_dccm_enable.dccm.addr_bank[1]], rvtop.mem.Gen_dccm_enable.dccm.mem_bank[2].dccm_bank.ram_core[rvtop.mem.Gen_dccm_enable.dccm.addr_bank[2]], rvtop.mem.Gen_dccm_enable.dccm.mem_bank[3].dccm_bank.ram_core[rvtop.mem.Gen_dccm_enable.dccm.addr_bank[3]], rvtop.mem.Gen_dccm_enable.dccm.mem_bank[4].dccm_bank.ram_core[rvtop.mem.Gen_dccm_enable.dccm.addr_bank[4]], rvtop.mem.Gen_dccm_enable.dccm.mem_bank[5].dccm_bank.ram_core[rvtop.mem.Gen_dccm_enable.dccm.addr_bank[5]], rvtop.mem.Gen_dccm_enable.dccm.mem_bank[6].dccm_bank.ram_core[rvtop.mem.Gen_dccm_enable.dccm.addr_bank[6]], rvtop.mem.Gen_dccm_enable.dccm.mem_bank[7].dccm_bank.ram_core[rvtop.mem.Gen_dccm_enable.dccm.addr_bank[7]], rvtop.veer.lsu.lsu_pkt_dc1, rvtop.veer.lsu.lsu_pkt_dc2, rvtop.veer.lsu.lsu_pkt_dc3, rvtop.veer.lsu.lsu_addr_dc2, rvtop.veer.lsu.lsu_addr_dc3, rvtop.veer.lsu.dccm_data_lo_dc3, rvtop.veer.lsu.dccm_data_ecc_lo_dc3, rvtop.veer.lsu.dccm_data_hi_dc3, rvtop.veer.lsu.dccm_data_ecc_hi_dc3, rvtop.veer.lsu.addr_in_dccm_dc3, rvtop.veer.lsu.lsu_single_ecc_error_dc3);
    end
`ifdef EXECUTION_TRACE
    integer tp, el;

    initial begin
        tp = $fopen("trace_port.csv","w");
        el = $fopen("exec.log","w");
        $fwrite (el, "//   Cycle : #inst  hart   pc    opcode    reg=value   ; mnemonic\n");
        $fwrite (el, "//---------------------------------------------------------------\n");
    end

    // trace monitor
    always @(posedge core_clk) begin
        wb_valid[1:0]  <= '{`DEC.dec_i1_wen_wb, `DEC.dec_i0_wen_wb};
        wb_dest[1:0]   <= '{`DEC.dec_i1_waddr_wb, `DEC.dec_i0_waddr_wb};
        wb_data[1:0]   <= '{`DEC.dec_i1_wdata_wb, `DEC.dec_i0_wdata_wb};
        if (trace_rv_i_valid_ip !== 0) begin
           $fwrite(tp,"%b,%h,%h,%0h,%0h,3,%b,%h,%h,%b\n", trace_rv_i_valid_ip, trace_rv_i_address_ip[63:32], trace_rv_i_address_ip[31:0],
                  trace_rv_i_insn_ip[63:32], trace_rv_i_insn_ip[31:0],trace_rv_i_exception_ip,trace_rv_i_ecause_ip,
                  trace_rv_i_tval_ip,trace_rv_i_interrupt_ip);
           // Basic trace - no exception register updates
           // #1 0 ee000000 b0201073 c 0b02       00000000
           for (int i=0; i<2; i++)
               if (trace_rv_i_valid_ip[i]==1) begin
                   commit_count++;
                   $fwrite (el, "%10d : %8s %0d %h %h%13s ; %s\n",cycleCnt, $sformatf("#%0d",commit_count), 0,
                           trace_rv_i_address_ip[31+i*32 -:32], trace_rv_i_insn_ip[31+i*32-:32],
                           (wb_dest[i] !=0 && wb_valid[i]) ?  $sformatf("%s=%h", abi_reg[wb_dest[i]], wb_data[i]) : "             ",
                           dasm(trace_rv_i_insn_ip[31+i*32 -:32], trace_rv_i_address_ip[31+i*32-:32], wb_dest[i] & {5{wb_valid[i]}}, wb_data[i])
                           );
               end
        end
        if(`DEC.dec_nonblock_load_wen) begin
            $fwrite (el, "%10d : %10d%22s=%h ; nbL\n", cycleCnt, 0, abi_reg[`DEC.dec_nonblock_load_waddr], `DEC.lsu_nonblock_load_data);
            tb_top.gpr[0][`DEC.dec_nonblock_load_waddr] = `DEC.lsu_nonblock_load_data;
        end
    end
`endif

    initial begin
        abi_reg[0] = "zero";
        abi_reg[1] = "ra";
        abi_reg[2] = "sp";
        abi_reg[3] = "gp";
        abi_reg[4] = "tp";
        abi_reg[5] = "t0";
        abi_reg[6] = "t1";
        abi_reg[7] = "t2";
        abi_reg[8] = "s0";
        abi_reg[9] = "s1";
        abi_reg[10] = "a0";
        abi_reg[11] = "a1";
        abi_reg[12] = "a2";
        abi_reg[13] = "a3";
        abi_reg[14] = "a4";
        abi_reg[15] = "a5";
        abi_reg[16] = "a6";
        abi_reg[17] = "a7";
        abi_reg[18] = "s2";
        abi_reg[19] = "s3";
        abi_reg[20] = "s4";
        abi_reg[21] = "s5";
        abi_reg[22] = "s6";
        abi_reg[23] = "s7";
        abi_reg[24] = "s8";
        abi_reg[25] = "s9";
        abi_reg[26] = "s10";
        abi_reg[27] = "s11";
        abi_reg[28] = "t3";
        abi_reg[29] = "t4";
        abi_reg[30] = "t5";
        abi_reg[31] = "t6";
    // tie offs
        jtag_id[31:28] = 4'b1;
        jtag_id[27:12] = '0;
        jtag_id[11:1]  = 11'h45;
        reset_vector = 32'h0;
        nmi_vector   = 32'hee000000;
        nmi_int   = 0;

        $readmemh("program.hex",  lmem.mem);
        $readmemh("program.hex",  imem.mem);
        begin
          int unsigned iterations;
          if ($value$plusargs("iterations=%d", iterations)) begin
            $display("Iterations: %0d", iterations);
            {
              lmem.mem[32'h10003],
              lmem.mem[32'h10002],
              lmem.mem[32'h10001],
              lmem.mem[32'h10000]
            } = iterations;
          end
        end
        commit_count = 0;
        preload_dccm();
        preload_iccm();
    end

    always #5 core_clk = ~core_clk;

    assign rst_l = cycleCnt > 5;
    assign porst_l = cycleCnt >2;

   //=========================================================================-
   // RTL instance
   //=========================================================================-
veer_wrapper rvtop (
    .rst_l                  ( rst_l         ),
    .dbg_rst_l              ( porst_l       ),
    .clk                    ( core_clk      ),
    .rst_vec                ( reset_vector[31:1]),
    .nmi_int                ( nmi_int       ),
    .nmi_vec                ( nmi_vector[31:1]),
    .jtag_id                ( jtag_id[31:1]),

`ifdef RV_BUILD_AHB_LITE
    .haddr                  ( ic_haddr      ),
    .hburst                 ( ic_hburst     ),
    .hmastlock              ( ic_hmastlock  ),
    .hprot                  ( ic_hprot      ),
    .hsize                  ( ic_hsize      ),
    .htrans                 ( ic_htrans     ),
    .hwrite                 ( ic_hwrite     ),

    .hrdata                 ( ic_hrdata[63:0]),
    .hready                 ( ic_hready     ),
    .hresp                  ( ic_hresp      ),

    //---------------------------------------------------------------
    // Debug AHB Master
    //---------------------------------------------------------------
    .sb_haddr               ( sb_haddr      ),
    .sb_hburst              ( sb_hburst     ),
    .sb_hmastlock           ( sb_hmastlock  ),
    .sb_hprot               ( sb_hprot      ),
    .sb_hsize               ( sb_hsize      ),
    .sb_htrans              ( sb_htrans     ),
    .sb_hwrite              ( sb_hwrite     ),
    .sb_hwdata              ( sb_hwdata     ),

    .sb_hrdata              ( sb_hrdata     ),
    .sb_hready              ( sb_hready     ),
    .sb_hresp               ( sb_hresp      ),

    //---------------------------------------------------------------
    // LSU AHB Master
    //---------------------------------------------------------------
    .lsu_haddr              ( lsu_haddr       ),
    .lsu_hburst             ( lsu_hburst      ),
    .lsu_hmastlock          ( lsu_hmastlock   ),
    .lsu_hprot              ( lsu_hprot       ),
    .lsu_hsize              ( lsu_hsize       ),
    .lsu_htrans             ( lsu_htrans      ),
    .lsu_hwrite             ( lsu_hwrite      ),
    .lsu_hwdata             ( lsu_hwdata      ),

    .lsu_hrdata             ( lsu_hrdata[63:0]),
    .lsu_hready             ( lsu_hready      ),
    .lsu_hresp              ( lsu_hresp       ),

    //---------------------------------------------------------------
    // DMA Slave
    //---------------------------------------------------------------
    .dma_haddr              ( '0 ),
    .dma_hburst             ( '0 ),
    .dma_hmastlock          ( '0 ),
    .dma_hprot              ( '0 ),
    .dma_hsize              ( '0 ),
    .dma_htrans             ( '0 ),
    .dma_hwrite             ( '0 ),
    .dma_hwdata             ( '0 ),

    .dma_hrdata             ( dma_hrdata    ),
    .dma_hresp              ( dma_hresp     ),
    .dma_hsel               ( 1'b1            ),
    .dma_hreadyin           ( dma_hready_out  ),
    .dma_hreadyout          ( dma_hready_out  ),
`endif
`ifdef RV_BUILD_AXI4
    //-------------------------- LSU AXI signals--------------------------
    // AXI Write Channels
    .lsu_axi_awvalid        (lsu_axi_awvalid),
    .lsu_axi_awready        (lsu_axi_awready),
    .lsu_axi_awid           (lsu_axi_awid),
    .lsu_axi_awaddr         (lsu_axi_awaddr),
    .lsu_axi_awregion       (lsu_axi_awregion),
    .lsu_axi_awlen          (lsu_axi_awlen),
    .lsu_axi_awsize         (lsu_axi_awsize),
    .lsu_axi_awburst        (lsu_axi_awburst),
    .lsu_axi_awlock         (lsu_axi_awlock),
    .lsu_axi_awcache        (lsu_axi_awcache),
    .lsu_axi_awprot         (lsu_axi_awprot),
    .lsu_axi_awqos          (lsu_axi_awqos),

    .lsu_axi_wvalid         (lsu_axi_wvalid),
    .lsu_axi_wready         (lsu_axi_wready),
    .lsu_axi_wdata          (lsu_axi_wdata),
    .lsu_axi_wstrb          (lsu_axi_wstrb),
    .lsu_axi_wlast          (lsu_axi_wlast),

    .lsu_axi_bvalid         (lsu_axi_bvalid),
    .lsu_axi_bready         (lsu_axi_bready),
    .lsu_axi_bresp          (lsu_axi_bresp),
    .lsu_axi_bid            (lsu_axi_bid),


    .lsu_axi_arvalid        (lsu_axi_arvalid),
    .lsu_axi_arready        (lsu_axi_arready),
    .lsu_axi_arid           (lsu_axi_arid),
    .lsu_axi_araddr         (lsu_axi_araddr),
    .lsu_axi_arregion       (lsu_axi_arregion),
    .lsu_axi_arlen          (lsu_axi_arlen),
    .lsu_axi_arsize         (lsu_axi_arsize),
    .lsu_axi_arburst        (lsu_axi_arburst),
    .lsu_axi_arlock         (lsu_axi_arlock),
    .lsu_axi_arcache        (lsu_axi_arcache),
    .lsu_axi_arprot         (lsu_axi_arprot),
    .lsu_axi_arqos          (lsu_axi_arqos),

    .lsu_axi_rvalid         (lsu_axi_rvalid),
    .lsu_axi_rready         (lsu_axi_rready),
    .lsu_axi_rid            (lsu_axi_rid),
    .lsu_axi_rdata          (lsu_axi_rdata),
    .lsu_axi_rresp          (lsu_axi_rresp),
    .lsu_axi_rlast          (lsu_axi_rlast),

    //-------------------------- IFU AXI signals--------------------------
    // AXI Write Channels
    .ifu_axi_awvalid        (ifu_axi_awvalid),
    .ifu_axi_awready        (ifu_axi_awready),
    .ifu_axi_awid           (ifu_axi_awid),
    .ifu_axi_awaddr         (ifu_axi_awaddr),
    .ifu_axi_awregion       (ifu_axi_awregion),
    .ifu_axi_awlen          (ifu_axi_awlen),
    .ifu_axi_awsize         (ifu_axi_awsize),
    .ifu_axi_awburst        (ifu_axi_awburst),
    .ifu_axi_awlock         (ifu_axi_awlock),
    .ifu_axi_awcache        (ifu_axi_awcache),
    .ifu_axi_awprot         (ifu_axi_awprot),
    .ifu_axi_awqos          (ifu_axi_awqos),

    .ifu_axi_wvalid         (ifu_axi_wvalid),
    .ifu_axi_wready         (ifu_axi_wready),
    .ifu_axi_wdata          (ifu_axi_wdata),
    .ifu_axi_wstrb          (ifu_axi_wstrb),
    .ifu_axi_wlast          (ifu_axi_wlast),

    .ifu_axi_bvalid         (ifu_axi_bvalid),
    .ifu_axi_bready         (ifu_axi_bready),
    .ifu_axi_bresp          (ifu_axi_bresp),
    .ifu_axi_bid            (ifu_axi_bid),

    .ifu_axi_arvalid        (ifu_axi_arvalid),
    .ifu_axi_arready        (ifu_axi_arready),
    .ifu_axi_arid           (ifu_axi_arid),
    .ifu_axi_araddr         (ifu_axi_araddr),
    .ifu_axi_arregion       (ifu_axi_arregion),
    .ifu_axi_arlen          (ifu_axi_arlen),
    .ifu_axi_arsize         (ifu_axi_arsize),
    .ifu_axi_arburst        (ifu_axi_arburst),
    .ifu_axi_arlock         (ifu_axi_arlock),
    .ifu_axi_arcache        (ifu_axi_arcache),
    .ifu_axi_arprot         (ifu_axi_arprot),
    .ifu_axi_arqos          (ifu_axi_arqos),

    .ifu_axi_rvalid         (ifu_axi_rvalid),
    .ifu_axi_rready         (ifu_axi_rready),
    .ifu_axi_rid            (ifu_axi_rid),
    .ifu_axi_rdata          (ifu_axi_rdata),
    .ifu_axi_rresp          (ifu_axi_rresp),
    .ifu_axi_rlast          (ifu_axi_rlast),

    //-------------------------- SB AXI signals--------------------------
    // AXI Write Channels
    .sb_axi_awvalid         (sb_axi_awvalid),
    .sb_axi_awready         (sb_axi_awready),
    .sb_axi_awid            (sb_axi_awid),
    .sb_axi_awaddr          (sb_axi_awaddr),
    .sb_axi_awregion        (sb_axi_awregion),
    .sb_axi_awlen           (sb_axi_awlen),
    .sb_axi_awsize          (sb_axi_awsize),
    .sb_axi_awburst         (sb_axi_awburst),
    .sb_axi_awlock          (sb_axi_awlock),
    .sb_axi_awcache         (sb_axi_awcache),
    .sb_axi_awprot          (sb_axi_awprot),
    .sb_axi_awqos           (sb_axi_awqos),

    .sb_axi_wvalid          (sb_axi_wvalid),
    .sb_axi_wready          (sb_axi_wready),
    .sb_axi_wdata           (sb_axi_wdata),
    .sb_axi_wstrb           (sb_axi_wstrb),
    .sb_axi_wlast           (sb_axi_wlast),

    .sb_axi_bvalid          (sb_axi_bvalid),
    .sb_axi_bready          (sb_axi_bready),
    .sb_axi_bresp           (sb_axi_bresp),
    .sb_axi_bid             (sb_axi_bid),


    .sb_axi_arvalid         (sb_axi_arvalid),
    .sb_axi_arready         (sb_axi_arready),
    .sb_axi_arid            (sb_axi_arid),
    .sb_axi_araddr          (sb_axi_araddr),
    .sb_axi_arregion        (sb_axi_arregion),
    .sb_axi_arlen           (sb_axi_arlen),
    .sb_axi_arsize          (sb_axi_arsize),
    .sb_axi_arburst         (sb_axi_arburst),
    .sb_axi_arlock          (sb_axi_arlock),
    .sb_axi_arcache         (sb_axi_arcache),
    .sb_axi_arprot          (sb_axi_arprot),
    .sb_axi_arqos           (sb_axi_arqos),

    .sb_axi_rvalid          (sb_axi_rvalid),
    .sb_axi_rready          (sb_axi_rready),
    .sb_axi_rid             (sb_axi_rid),
    .sb_axi_rdata           (sb_axi_rdata),
    .sb_axi_rresp           (sb_axi_rresp),
    .sb_axi_rlast           (sb_axi_rlast),

    //-------------------------- DMA AXI signals--------------------------
    // AXI Write Channels
    .dma_axi_awvalid        (dma_axi_awvalid),
    .dma_axi_awready        (dma_axi_awready),
    .dma_axi_awid           ('0),               // ids are not used on DMA since it always responses in order
    .dma_axi_awaddr         (lsu_axi_awaddr),
    .dma_axi_awsize         (lsu_axi_awsize),
    .dma_axi_awprot         ('0),
    .dma_axi_awlen          ('0),
    .dma_axi_awburst        ('0),


    .dma_axi_wvalid         (dma_axi_wvalid),
    .dma_axi_wready         (dma_axi_wready),
    .dma_axi_wdata          (lsu_axi_wdata),
    .dma_axi_wstrb          (lsu_axi_wstrb),
    .dma_axi_wlast          (1'b1),

    .dma_axi_bvalid         (dma_axi_bvalid),
    .dma_axi_bready         (dma_axi_bready),
    .dma_axi_bresp          (dma_axi_bresp),
    .dma_axi_bid            (),


    .dma_axi_arvalid        (dma_axi_arvalid),
    .dma_axi_arready        (dma_axi_arready),
    .dma_axi_arid           ('0),
    .dma_axi_araddr         (lsu_axi_araddr),
    .dma_axi_arsize         (lsu_axi_arsize),
    .dma_axi_arprot         ('0),
    .dma_axi_arlen          ('0),
    .dma_axi_arburst        ('0),

    .dma_axi_rvalid         (dma_axi_rvalid),
    .dma_axi_rready         (dma_axi_rready),
    .dma_axi_rid            (),
    .dma_axi_rdata          (dma_axi_rdata),
    .dma_axi_rresp          (dma_axi_rresp),
    .dma_axi_rlast          (dma_axi_rlast),
`endif
    .timer_int              ( 1'b0     ),
    .extintsrc_req          ( '0  ),

    .lsu_bus_clk_en         ( 1'b1  ),
    .ifu_bus_clk_en         ( 1'b1  ),
    .dbg_bus_clk_en         ( 1'b1  ),
    .dma_bus_clk_en         ( 1'b1  ),

    .trace_rv_i_insn_ip     (trace_rv_i_insn_ip),
    .trace_rv_i_address_ip  (trace_rv_i_address_ip),
    .trace_rv_i_valid_ip    (trace_rv_i_valid_ip),
    .trace_rv_i_exception_ip(trace_rv_i_exception_ip),
    .trace_rv_i_ecause_ip   (trace_rv_i_ecause_ip),
    .trace_rv_i_interrupt_ip(trace_rv_i_interrupt_ip),
    .trace_rv_i_tval_ip     (trace_rv_i_tval_ip),

    .jtag_tck               ( 1'b0  ),
    .jtag_tms               ( 1'b0  ),
    .jtag_tdi               ( 1'b0  ),
    .jtag_trst_n            ( trst_pulse  ),
    .jtag_tdo               ( jtag_tdo ),

    .mpc_debug_halt_ack     ( mpc_debug_halt_ack),
    .mpc_debug_halt_req     ( 1'b0),
    .mpc_debug_run_ack      ( mpc_debug_run_ack),
    .mpc_debug_run_req      ( 1'b1),
    .mpc_reset_run_req      ( 1'b1),
     .debug_brkpt_status    (debug_brkpt_status),

    .i_cpu_halt_req         ( 1'b0  ),
    .o_cpu_halt_ack         ( o_cpu_halt_ack ),
    .o_cpu_halt_status      ( o_cpu_halt_status ),
    .i_cpu_run_req          ( 1'b0  ),
    .o_debug_mode_status    (o_debug_mode_status),
    .o_cpu_run_ack          ( o_cpu_run_ack ),

    .dec_tlu_perfcnt0       (dec_tlu_perfcnt0),
    .dec_tlu_perfcnt1       (dec_tlu_perfcnt1),
    .dec_tlu_perfcnt2       (dec_tlu_perfcnt2),
    .dec_tlu_perfcnt3       (dec_tlu_perfcnt3),

    .scan_mode              ( 1'b0 ),
    .mbist_mode             ( 1'b0 )

);


   //=========================================================================-
   // AHB I$ instance
   //=========================================================================-
`ifdef RV_BUILD_AHB_LITE

ahb_sif imem (
     // Inputs
     .HWDATA(64'h0),
     .HCLK(core_clk),
     .HSEL(1'b1),
     .HPROT(ic_hprot),
     .HWRITE(ic_hwrite),
     .HTRANS(ic_htrans),
     .HSIZE(ic_hsize),
     .HREADY(ic_hready),
     .HRESETn(rst_l),
     .HADDR(ic_haddr),
     .HBURST(ic_hburst),

     // Outputs
     .HREADYOUT(ic_hready),
     .HRESP(ic_hresp),
     .HRDATA(ic_hrdata[63:0])
);


ahb_sif lmem (
     // Inputs
     .HWDATA(lsu_hwdata),
     .HCLK(core_clk),
     .HSEL(1'b1),
     .HPROT(lsu_hprot),
     .HWRITE(lsu_hwrite),
     .HTRANS(lsu_htrans),
     .HSIZE(lsu_hsize),
     .HREADY(lsu_hready),
     .HRESETn(rst_l),
     .HADDR(lsu_haddr),
     .HBURST(lsu_hburst),

     // Outputs
     .HREADYOUT(lsu_hready),
     .HRESP(lsu_hresp),
     .HRDATA(lsu_hrdata[63:0])
);

`endif
`ifdef RV_BUILD_AXI4
axi_slv #(.TAGW(`RV_IFU_BUS_TAG)) imem(
    .aclk(core_clk),
    .rst_l(rst_l),
    .arvalid(ifu_axi_arvalid),
    .arready(ifu_axi_arready),
    .araddr(ifu_axi_araddr),
    .arid(ifu_axi_arid),
    .arlen(ifu_axi_arlen),
    .arburst(ifu_axi_arburst),
    .arsize(ifu_axi_arsize),

    .rvalid(ifu_axi_rvalid),
    .rready(ifu_axi_rready),
    .rdata(ifu_axi_rdata),
    .rresp(ifu_axi_rresp),
    .rid(ifu_axi_rid),
    .rlast(ifu_axi_rlast),

    .awvalid(1'b0),
    .awready(),
    .awaddr('0),
    .awid('0),
    .awlen('0),
    .awburst('0),
    .awsize('0),

    .wdata('0),
    .wstrb('0),
    .wvalid(1'b0),
    .wready(),

    .bvalid(),
    .bready(1'b0),
    .bresp(),
    .bid()
);

defparam lmem.TAGW =`RV_LSU_BUS_TAG;

//axi_slv #(.TAGW(`RV_LSU_BUS_TAG)) lmem(
axi_slv  lmem(
    .aclk(core_clk),
    .rst_l(rst_l),
    .arvalid(lmem_axi_arvalid),
    .arready(lmem_axi_arready),
    .araddr(lsu_axi_araddr),
    .arid(lsu_axi_arid),
    .arlen(lsu_axi_arlen),
    .arburst(lsu_axi_arburst),
    .arsize(lsu_axi_arsize),

    .rvalid(lmem_axi_rvalid),
    .rready(lmem_axi_rready),
    .rdata(lmem_axi_rdata),
    .rresp(lmem_axi_rresp),
    .rid(lmem_axi_rid),
    .rlast(lmem_axi_rlast),

    .awvalid(lmem_axi_awvalid),
    .awready(lmem_axi_awready),
    .awaddr(lsu_axi_awaddr),
    .awid(lsu_axi_awid),
    .awlen(lsu_axi_awlen),
    .awburst(lsu_axi_awburst),
    .awsize(lsu_axi_awsize),

    .wdata(lsu_axi_wdata),
    .wstrb(lsu_axi_wstrb),
    .wvalid(lmem_axi_wvalid),
    .wready(lmem_axi_wready),

    .bvalid(lmem_axi_bvalid),
    .bready(lmem_axi_bready),
    .bresp(lmem_axi_bresp),
    .bid(lmem_axi_bid)
);

axi_lsu_dma_bridge # (`RV_LSU_BUS_TAG,`RV_LSU_BUS_TAG ) bridge(
    .clk(core_clk),
    .reset_l(rst_l),

    .m_arvalid(lsu_axi_arvalid),
    .m_arid(lsu_axi_arid),
    .m_araddr(lsu_axi_araddr),
    .m_arready(lsu_axi_arready),

    .m_rvalid(lsu_axi_rvalid),
    .m_rready(lsu_axi_rready),
    .m_rdata(lsu_axi_rdata),
    .m_rid(lsu_axi_rid),
    .m_rresp(lsu_axi_rresp),
    .m_rlast(lsu_axi_rlast),

    .m_awvalid(lsu_axi_awvalid),
    .m_awid(lsu_axi_awid),
    .m_awaddr(lsu_axi_awaddr),
    .m_awready(lsu_axi_awready),

    .m_wvalid(lsu_axi_wvalid),
    .m_wready(lsu_axi_wready),

    .m_bresp(lsu_axi_bresp),
    .m_bvalid(lsu_axi_bvalid),
    .m_bid(lsu_axi_bid),
    .m_bready(lsu_axi_bready),

    .s0_arvalid(lmem_axi_arvalid),
    .s0_arready(lmem_axi_arready),

    .s0_rvalid(lmem_axi_rvalid),
    .s0_rid(lmem_axi_rid),
    .s0_rresp(lmem_axi_rresp),
    .s0_rdata(lmem_axi_rdata),
    .s0_rlast(lmem_axi_rlast),
    .s0_rready(lmem_axi_rready),

    .s0_awvalid(lmem_axi_awvalid),
    .s0_awready(lmem_axi_awready),

    .s0_wvalid(lmem_axi_wvalid),
    .s0_wready(lmem_axi_wready),
    .s0_bresp(lmem_axi_bresp),
    .s0_bvalid(lmem_axi_bvalid),
    .s0_bid(lmem_axi_bid),
    .s0_bready(lmem_axi_bready),


    .s1_arvalid(dma_axi_arvalid),
    .s1_arready(dma_axi_arready),

    .s1_rvalid(dma_axi_rvalid),
    .s1_rresp(dma_axi_rresp),
    .s1_rdata(dma_axi_rdata),
    .s1_rlast(dma_axi_rlast),
    .s1_rready(dma_axi_rready),

    .s1_awvalid(dma_axi_awvalid),
    .s1_awready(dma_axi_awready),

    .s1_wvalid(dma_axi_wvalid),
    .s1_wready(dma_axi_wready),

    .s1_bresp(dma_axi_bresp),
    .s1_bvalid(dma_axi_bvalid),
    .s1_bready(dma_axi_bready)

);

`endif

task preload_iccm;
bit[31:0] data;
bit[31:0] addr, eaddr, saddr;

/*
addresses:
 0xfffffff0 - ICCM start address to load
 0xfffffff4 - ICCM end address to load
*/

addr = 'hffff_fff0;
saddr = {lmem.mem[addr+3],lmem.mem[addr+2],lmem.mem[addr+1],lmem.mem[addr]};
if ( (saddr < `RV_ICCM_SADR) || (saddr > `RV_ICCM_EADR)) return;
`ifndef RV_ICCM_ENABLE
    $display("********************************************************");
    $display("ICCM preload: there is no ICCM in VeeR, terminating !!!");
    $display("********************************************************");
    $finish;
`endif
addr += 4;
eaddr = {lmem.mem[addr+3],lmem.mem[addr+2],lmem.mem[addr+1],lmem.mem[addr]};
$display("ICCM pre-load from %h to %h", saddr, eaddr);

for(addr= saddr; addr <= eaddr; addr+=4) begin
    data = {imem.mem[addr+3],imem.mem[addr+2],imem.mem[addr+1],imem.mem[addr]};
    slam_iccm_ram(addr, data == 0 ? 0 : {riscv_ecc32(data),data});
end

endtask


task preload_dccm;
bit[31:0] data;
bit[31:0] addr, saddr, eaddr;

/*
addresses:
 0xffff_fff8 - DCCM start address to load
 0xffff_fffc - DCCM end address to load
*/

addr = 'hffff_fff8;
saddr = {lmem.mem[addr+3],lmem.mem[addr+2],lmem.mem[addr+1],lmem.mem[addr]};
if (saddr < `RV_DCCM_SADR || saddr > `RV_DCCM_EADR) return;
`ifndef RV_DCCM_ENABLE
    $display("********************************************************");
    $display("DCCM preload: there is no DCCM in VeeR, terminating !!!");
    $display("********************************************************");
    $finish;
`endif
addr += 4;
eaddr = {lmem.mem[addr+3],lmem.mem[addr+2],lmem.mem[addr+1],lmem.mem[addr]};
$display("DCCM pre-load from %h to %h", saddr, eaddr);

for(addr=saddr; addr <= eaddr; addr+=4) begin
    data = {lmem.mem[addr+3],lmem.mem[addr+2],lmem.mem[addr+1],lmem.mem[addr]};
    slam_dccm_ram(addr, data == 0 ? 0 : {riscv_ecc32(data),data});
end

endtask

`define DRAM(bank) \
    rvtop.mem.Gen_dccm_enable.dccm.mem_bank[bank].dccm_bank.ram_core

`define ICCM_PATH `RV_TOP.mem.iccm
`define IRAM0(bk) `ICCM_PATH.mem_bank[bk].iccm_bank_lo0.ram_core
`define IRAM1(bk) `ICCM_PATH.mem_bank[bk].iccm_bank_lo1.ram_core
`define IRAM2(bk) `ICCM_PATH.mem_bank[bk].iccm_bank_hi0.ram_core
`define IRAM3(bk) `ICCM_PATH.mem_bank[bk].iccm_bank_hi1.ram_core


task slam_iccm_ram(input [31:0] addr, input[38:0] data);
int bank, indx;
`ifdef RV_ICCM_ENABLE
bank = get_iccm_bank(addr, indx);
case(bank)
0: `IRAM0(0)[indx] = data;
1: `IRAM1(0)[indx] = data;
2: `IRAM2(0)[indx] = data;
3: `IRAM3(0)[indx] = data;
`ifdef RV_ICCM_NUM_BANKS_8
4: `IRAM0(1)[indx] = data;
5: `IRAM1(1)[indx] = data;
6: `IRAM2(1)[indx] = data;
7: `IRAM3(1)[indx] = data;
`endif
`ifdef RV_ICCM_NUM_BANKS_16
8: `IRAM0(2)[indx] = data;
9: `IRAM1(2)[indx] = data;
10: `IRAM2(2)[indx] = data;
11: `IRAM3(2)[indx] = data;
12: `IRAM0(3)[indx] = data;
13: `IRAM1(3)[indx] = data;
14: `IRAM2(3)[indx] = data;
15: `IRAM3(3)[indx] = data;
`endif
endcase
`endif
endtask

task slam_dccm_ram(input [31:0] addr, input[38:0] data);
int bank, indx;
`ifdef RV_DCCM_ENABLE
bank = get_dccm_bank(addr, indx);
case(bank)
0: `DRAM(0)[indx] = data;
1: `DRAM(1)[indx] = data;
`ifdef RV_DCCM_NUM_BANKS_4
2: `DRAM(2)[indx] = data;
3: `DRAM(3)[indx] = data;
`endif
`ifdef RV_DCCM_NUM_BANKS_8
2: `DRAM(2)[indx] = data;
3: `DRAM(3)[indx] = data;
4: `DRAM(4)[indx] = data;
5: `DRAM(5)[indx] = data;
6: `DRAM(6)[indx] = data;
7: `DRAM(7)[indx] = data;
`endif
endcase
`endif
endtask

function[6:0] riscv_ecc32(input[31:0] data);
reg[6:0] synd;
synd[0] = ^(data & 32'h56aa_ad5b);
synd[1] = ^(data & 32'h9b33_366d);
synd[2] = ^(data & 32'he3c3_c78e);
synd[3] = ^(data & 32'h03fc_07f0);
synd[4] = ^(data & 32'h03ff_f800);
synd[5] = ^(data & 32'hfc00_0000);
synd[6] = ^{data, synd[5:0]};
return synd;
endfunction

function int get_dccm_bank(input int addr,  output int bank_idx);
`ifdef RV_DCCM_NUM_BANKS_2
    bank_idx = int'(addr[`RV_DCCM_BITS-1:3]);
    return int'( addr[2]);
`elsif RV_DCCM_NUM_BANKS_4
    bank_idx = int'(addr[`RV_DCCM_BITS-1:4]);
    return int'(addr[3:2]);
`elsif RV_DCCM_NUM_BANKS_8
    bank_idx = int'(addr[`RV_DCCM_BITS-1:5]);
    return int'( addr[4:2]);
`endif
endfunction

function int get_iccm_bank(input int addr,  output int bank_idx);
`ifdef RV_ICCM_NUM_BANKS_4
    bank_idx = int'(addr[`RV_ICCM_BITS-1:4]);
    return int'( addr[3:2]);
`elsif RV_ICCM_NUM_BANKS_8
    bank_idx = int'(addr[`RV_ICCM_BITS-1:5]);
    return int'(addr[4:2]);
`else
    bank_idx = int'(addr[`RV_ICCM_BITS-1:6]);
    return int'( addr[5:2]);
`endif
endfunction

/* verilator lint_off WIDTH */
/* verilator lint_off CASEINCOMPLETE */
`include "dasm.svi"
/* verilator lint_on CASEINCOMPLETE */
/* verilator lint_on WIDTH */

`include "__rtlmeter_top_include.vh"

endmodule
`ifdef RV_BUILD_AXI4
`include "axi_lsu_dma_bridge.sv"
`endif

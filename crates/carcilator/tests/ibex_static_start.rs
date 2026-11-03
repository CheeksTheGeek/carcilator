// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! OpenTitan's Ibex core on the native static path (needs the RTLMeter OpenTitan sources:
//! `OPENTITAN_SRC=<rtlmeter>/designs/OpenTitan`; the test is skipped without them).
//!
//! `start` ran the pass-1 continuous assignments of the event kernel before the first static
//! evaluation. The assignment `alu_op_b_mux_sel = lsu_addr_incr_req ? OP_B_IMM : ..._dec` read the
//! decoder's output before it was computed and kept the stale 0: `auipc` lost its immediate (the
//! boot ROM then trapped at its first U-type instruction and OpenTitan `hello` printed nothing).
//! The first static evaluation takes the snapshot the waiters are told changes against, so the
//! thread was never told. Reference: Verilator 5.053 on the same testbench.
use std::process::Command;

const TB: &str = r#"module t;
  import ibex_pkg::*;
  logic clk = 0; always #5 clk = ~clk;
  logic rst_n = 0;
  logic instr_req, instr_gnt = 0, instr_rvalid = 0;
  logic [31:0] instr_addr, instr_rdata = 0;
  logic [6:0] instr_rdata_intg;
  logic data_req, data_gnt = 0, data_rvalid = 0, data_we;
  logic [3:0] data_be; logic [31:0] data_addr, data_wdata, data_rdata = 0;
  logic [6:0] data_wdata_intg, data_rdata_intg;
  prim_ram_1p_pkg::ram_1p_cfg_t cfg0 = '0;
  logic [31:0] mem [64];
  logic [31:0] rd;
  logic [31:0] ia_q;
  initial begin
    for (int i = 0; i < 64; i++) mem[i] = 32'h00000013;
    // 0x8080 is word 0 of the model
    mem[0] = 32'h10018117; // auipc sp, 0x10018
    mem[1] = 32'heb810113; // addi sp, sp, -328
    mem[2] = 32'h40131537; // lui a0, 0x40131
    mem[3] = 32'h80050513; // addi a0, a0, -2048
    mem[4] = 32'h00a12023; // sw a0, 0(sp)
    mem[5] = 32'h00012583; // lw a1, 0(sp)
    mem[6] = 32'h00b12223; // sw a1, 4(sp)
  end
  assign rd = mem[ia_q[7:2]];
  prim_secded_inv_39_32_enc u_enc (.data_i(rd), .data_o({instr_rdata_intg, instr_rdata_unused}));
  logic [31:0] instr_rdata_unused;
  always_ff @(posedge clk) begin
    instr_gnt <= instr_req && !instr_gnt;
    instr_rvalid <= instr_gnt;
    if (instr_req && !instr_gnt) ia_q <= instr_addr - 32'h8080;
    instr_rdata <= rd;
    data_gnt <= data_req && !data_gnt;
    data_rvalid <= data_gnt;
    if (data_gnt && data_we) $display("%0t ST addr=%h data=%h", $time, data_addr, data_wdata);
    if (data_gnt && !data_we) $display("%0t LD addr=%h", $time, data_addr);
  end
  assign data_rdata_intg = '0;
  logic scr_req;
  ibex_top #(
    .PMPEnable(1'b1), .PMPGranularity(0), .PMPNumRegions(16), .MHPMCounterNum(10), .MHPMCounterWidth(32),
    .RV32E(1'b0), .RV32M(RV32MSingleCycle), .RV32B(RV32BOTEarlGrey), .RegFile(RegFileFF),
    .BranchTargetALU(1'b1), .WritebackStage(1'b1), .ICache(1'b1), .ICacheECC(1'b1), .ICacheScramble(1'b1),
    .ICacheScrNumPrinceRoundsHalf(2), .BranchPredictor(1'b0), .DbgTriggerEn(1'b1), .DbgHwBreakNum(4),
    .SecureIbex(1'b1), .DmBaseAddr(32'h1A110000), .DmAddrMask(32'h00000FFF), .DmHaltAddr(32'h1A110800), .DmExceptionAddr(32'h1A110808)
  ) dut (
    .clk_i(clk), .rst_ni(rst_n), .test_en_i(1'b0), .scan_rst_ni(1'b1),
    .ram_cfg_icache_tag_i(cfg0), .ram_cfg_rsp_icache_tag_o(), .ram_cfg_icache_data_i(cfg0), .ram_cfg_rsp_icache_data_o(),
    .hart_id_i(32'h0), .boot_addr_i(32'h00008000),
    .instr_req_o(instr_req), .instr_gnt_i(instr_gnt), .instr_rvalid_i(instr_rvalid), .instr_addr_o(instr_addr),
    .instr_rdata_i(instr_rdata), .instr_rdata_intg_i(instr_rdata_intg), .instr_err_i(1'b0),
    .data_req_o(data_req), .data_gnt_i(data_gnt), .data_rvalid_i(data_rvalid), .data_we_o(data_we), .data_be_o(data_be),
    .data_addr_o(data_addr), .data_wdata_o(data_wdata), .data_wdata_intg_o(data_wdata_intg),
    .data_rdata_i(data_rdata), .data_rdata_intg_i(data_rdata_intg), .data_err_i(1'b0),
    .irq_software_i(1'b0), .irq_timer_i(1'b0), .irq_external_i(1'b0), .irq_fast_i('0), .irq_nm_i(1'b0),
    .debug_req_i(1'b0), .crash_dump_o(), .scramble_key_valid_i(1'b1), .scramble_key_i('0), .scramble_nonce_i('0), .scramble_req_o(scr_req),
    .double_fault_seen_o(),
    .fetch_enable_i(ibex_pkg::IbexMuBiOn), .alert_minor_o(), .alert_major_internal_o(), .alert_major_bus_o(), .core_sleep_o());
  initial begin
    #52 rst_n = 1;
    #3000 $finish;
  end
endmodule
"#;

const WANT: &str = "195 ST addr=1001ff38 data=40130800\n215 LD addr=1001ff38\n375 ST addr=1001ff38 data=40130800\n395 LD addr=1001ff38\n425 ST addr=1001ff3c data=00000000\n1655 ST addr=10020038 data=40130800\n1675 LD addr=10020038\n1705 ST addr=1002003c data=00000000\n2935 ST addr=10020138 data=40130800\n2955 LD addr=10020138\n2985 ST addr=1002013c data=00000000\n";

#[test]
fn ibex_auipc_keeps_its_immediate_on_the_static_path() {
    let Some(root) = std::env::var_os("OPENTITAN_SRC").map(std::path::PathBuf::from) else {
        eprintln!("OPENTITAN_SRC not set: skipped");
        return;
    };
    let desc = std::fs::read_to_string(root.join("descriptor.yaml")).expect("descriptor.yaml");
    let mut files = Vec::new();
    let mut inside = false;
    for l in desc.lines() {
        if l.trim_end() == "  verilogSourceFiles:" {
            inside = true;
        } else if inside && l.trim_start().starts_with("- ") {
            let f = l.trim_start().trim_start_matches("- ").trim();
            let skip = [
                "chip_sim_tb",
                "__rtlmeter_utils",
                "sw_test_status_if",
                "chip_earlgrey_verilator",
            ];
            if !skip.iter().any(|s| f.contains(s)) {
                files.push(root.join(f));
            }
        } else if inside && !l.starts_with("    ") {
            break;
        }
    }
    assert!(files.len() > 400, "{} files", files.len());
    let tmp = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("ibex-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("tb.sv"), TB).unwrap();
    let list: String = files.iter().map(|f| format!("{}\n", f.display())).collect();
    std::fs::write(tmp.join("files.f"), list).unwrap();
    let b = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&tmp)
        .env("CARCILATOR_CODEGEN", "native-only")
        .env("CARCILATOR_TARGET_DIR", tmp.join("rt"))
        .args([
            "--binary",
            "--timing",
            "-Wno-fatal",
            "--top-module",
            "t",
            "-Mdir",
            "obj",
        ])
        .arg(format!("+incdir+{}", root.join("src").display()))
        .args([
            "+define+PRIM_DEFAULT_IMPL=prim_pkg::ImplGeneric",
            "+define+AST_BYPASS_CLK=1",
            "-f",
            "files.f",
            "tb.sv",
        ])
        .output()
        .unwrap();
    assert!(b.status.success(), "{}", String::from_utf8_lossy(&b.stderr));
    let r = Command::new(tmp.join("obj/Vt")).output().unwrap();
    let out = String::from_utf8_lossy(&r.stdout);
    let got: Vec<&str> = out.lines().take(11).collect();
    let _ = std::fs::remove_dir_all(&tmp);
    assert_eq!(got.join("\n") + "\n", WANT);
}

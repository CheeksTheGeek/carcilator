// A sequence-detector / vending FSM with enum states, case statements, a counter and a
// timeout, driven by a pseudo-random input stream.
module fsm;
  typedef enum logic [2:0] {IDLE, GOT5, GOT10, GOT15, DISPENSE, REFUND, WAITING} state_t;
  state_t state, nstate;
  logic clk = 0, rst = 1;
  logic [1:0] coin;     // 0 none, 1 = 5c, 2 = 10c, 3 = 25c
  logic dispense, refund;
  logic [7:0] timer;
  logic [15:0] lfsr = 16'hACE1;
  integer cycles, sold, refunded;

  always #5 clk = ~clk;

  always_comb begin
    nstate = state; dispense = 0; refund = 0;
    case (state)
      IDLE:     case (coin) 1: nstate = GOT5; 2: nstate = GOT10; 3: nstate = REFUND; default: ; endcase
      GOT5:     case (coin) 1: nstate = GOT10; 2: nstate = GOT15; 3: nstate = REFUND; default: if (timer == 8'd6) nstate = REFUND; endcase
      GOT10:    case (coin) 1: nstate = GOT15; 2: nstate = DISPENSE; 3: nstate = REFUND; default: if (timer == 8'd6) nstate = REFUND; endcase
      GOT15:    case (coin) 0: if (timer == 8'd6) nstate = REFUND; default: nstate = DISPENSE; endcase
      DISPENSE: begin dispense = 1; nstate = WAITING; end
      REFUND:   begin refund = 1; nstate = WAITING; end
      WAITING:  nstate = IDLE;
      default:  nstate = IDLE;
    endcase
  end

  always_ff @(posedge clk) begin
    if (rst) begin state <= IDLE; timer <= 0; end
    else begin
      state <= nstate;
      timer <= (state == nstate) ? timer + 8'd1 : 8'd0;
    end
    lfsr <= {lfsr[14:0], lfsr[15] ^ lfsr[13] ^ lfsr[12] ^ lfsr[10]};
    coin <= (lfsr[3:2] == 2'b11 && lfsr[0]) ? 2'd0 : lfsr[1:0];
  end

  always @(posedge clk) begin
    if (dispense) sold <= sold + 1;
    if (refund) refunded <= refunded + 1;
    cycles <= cycles + 1;
  end

  initial begin
    sold = 0; refunded = 0; cycles = 0;
    #22 rst = 0;
    repeat (80) begin
      @(posedge clk);
      #1 $display("c=%0d state=%0d coin=%0d timer=%0d d=%b r=%b", cycles, state, coin, timer, dispense, refund);
    end
    $display("sold=%0d refunded=%0d", sold, refunded);
    $finish;
  end
endmodule

`timescale 1ns / 1ps

// Blink template: LED0 toggles at 1 Hz from the 100 MHz board clock.
module top #(
  parameter int CLK_HZ = 100_000_000
) (
  input  logic clk,
  input  logic rst,
  output logic led
);

  localparam int TOGGLE_HZ = CLK_HZ / 2;
  localparam int COUNT_W   = $clog2(TOGGLE_HZ);
  localparam logic [COUNT_W-1:0] TOGGLE_LAST = COUNT_W'(TOGGLE_HZ - 1);

  logic [COUNT_W-1:0] count;
  logic rst_meta;
  logic rst_sync;

  // Synchronize the active-high reset button into the clock domain.
  always_ff @(posedge clk) begin
    rst_meta <= rst;
    rst_sync <= rst_meta;
  end

  always_ff @(posedge clk) begin
    if (rst_sync) begin
      count <= '0;
      led   <= 1'b0;
    end else if (count == TOGGLE_LAST) begin
      count <= '0;
      led   <= ~led;
    end else begin
      count <= count + 1'b1;
    end
  end

endmodule

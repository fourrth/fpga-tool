`timescale 1ns / 1ps

// Self-checking test: the LED must toggle after reset.
module top_tb;

  logic clk;
  logic rst;
  logic led;

  // Short period so the simulation finishes quickly.
  top #(.CLK_HZ(10)) dut (
    .clk (clk),
    .rst (rst),
    .led (led)
  );

  initial clk = 1'b0;
  always #5 clk = ~clk;

  initial begin
    $dumpfile("target/wave.vcd");
    $dumpvars(0, top_tb);

    rst = 1'b1;
    repeat (3) @(posedge clk);
    rst = 1'b0;
    @(posedge clk);  // let reset deassertion settle in all simulators

    if (led !== 1'b0) $fatal(1, "led must be low after reset");

    @(posedge led);
    if (led !== 1'b1) $fatal(1, "led did not toggle high");

    @(negedge led);
    if (led !== 1'b0) $fatal(1, "led did not toggle low");

    $display("PASS: top_tb");
    $finish;
  end

endmodule

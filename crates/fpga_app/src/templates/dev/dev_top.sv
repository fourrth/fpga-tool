`timescale 1ns / 1ps
module dev_top #(
  parameter int CLK_HZ = 100_000_000,
  parameter int BAUD   = 115200
) (
  input  logic       clk,
  input  logic       rst,
  input  logic       uart_rx,
  output logic       uart_tx,
  output logic [3:0] led
);
  dev_shell #(.CLK_HZ(CLK_HZ), .BAUD(BAUD)) shell (
    .clk, .rst, .uart_rx, .uart_tx, .led
  );
endmodule

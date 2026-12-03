`timescale 1ns / 1ps
module cmd_echo (
  input  logic clk,
  input  logic rst,
  input  logic start,
  input  logic [7:0] req_data [0:63],
  input  logic [7:0] req_data_len,
  output logic [7:0] resp_data [0:63],
  output logic [7:0] resp_data_len,
  output logic done,
  output logic [7:0] status
);
  always_comb begin
    for (int i = 0; i < 64; i++) resp_data[i] = req_data[i];
    resp_data_len = req_data_len;
  end
  assign done = start;
  assign status = 8'h00;
endmodule

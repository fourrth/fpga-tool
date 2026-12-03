`timescale 1ns / 1ps

// Synchronous byte FIFO, first-word-fall-through (combinational read).
module dev_byte_fifo #(
  parameter int DEPTH = 128
) (
  input  logic clk,
  input  logic rst,
  input  logic wr_en,
  input  logic [7:0] din,
  input  logic rd_en,
  output logic [7:0] dout,
  output logic empty,
  output logic full
);

  localparam int AW = $clog2(DEPTH);
  localparam int CW = AW + 1;

  logic [7:0]          mem [DEPTH];
  logic [AW-1:0]       wr_ptr, rd_ptr;
  logic [CW-1:0]       count;
  logic                do_wr, do_rd;

  assign do_wr  = wr_en && !full;
  assign do_rd  = rd_en && !empty;
  assign empty  = (count == '0);
  assign full   = (count == CW'(DEPTH));
  assign dout   = mem[rd_ptr];

  always_ff @(posedge clk) begin
    if (rst) begin
      wr_ptr <= '0;
      rd_ptr <= '0;
      count  <= '0;
    end else begin
      if (do_wr) begin
        mem[wr_ptr] <= din;
        wr_ptr      <= wr_ptr + 1'b1;
      end
      if (do_rd) begin
        rd_ptr <= rd_ptr + 1'b1;
      end
      case ({do_wr, do_rd})
        2'b10:   count <= count + 1'b1;
        2'b01:   count <= count - 1'b1;
        default: count <= count;
      endcase
    end
  end

endmodule

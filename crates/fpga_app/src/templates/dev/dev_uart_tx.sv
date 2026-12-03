`timescale 1ns / 1ps

// 8N1 UART transmitter. tx idles high; start is accepted only while !busy.
module dev_uart_tx #(
  parameter int CLK_HZ = 100_000_000,
  parameter int BAUD   = 115200
) (
  input  logic       clk,
  input  logic       rst,
  input  logic       start,
  input  logic [7:0] data,
  output logic       busy,
  output logic       tx
);

  localparam int DIV = CLK_HZ / BAUD;
  localparam int CW  = (DIV > 1) ? $clog2(DIV) : 1;

  logic [CW-1:0] cnt;
  logic [3:0]    bits_left;
  logic [9:0]    shift;  // {stop, data[7:0], start}

  always_ff @(posedge clk) begin
    if (rst) begin
      cnt       <= '0;
      bits_left <= '0;
      shift     <= '1;
      busy      <= 1'b0;
      tx        <= 1'b1;
    end else if (busy) begin
      if (cnt == '0) begin
        tx        <= shift[0];
        shift     <= {1'b1, shift[9:1]};
        cnt       <= CW'(DIV - 1);
        if (bits_left == 4'd1) begin
          busy <= 1'b0;
        end else begin
          bits_left <= bits_left - 1'b1;
        end
      end else begin
        cnt <= cnt - 1'b1;
      end
    end else begin
      tx <= 1'b1;
      if (start) begin
        shift     <= {1'b1, data, 1'b0};
        bits_left <= 4'd10;
        cnt       <= CW'(DIV - 1);
        busy      <= 1'b1;
      end
    end
  end

endmodule

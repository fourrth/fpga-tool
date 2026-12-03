`timescale 1ns / 1ps

// 8N1 UART receiver: 2-FF input synchronizer, mid-bit sampling.
module dev_uart_rx #(
  parameter int CLK_HZ = 100_000_000,
  parameter int BAUD   = 115200
) (
  input  logic       clk,
  input  logic       rst,
  input  logic       rx,
  output logic       valid,
  output logic [7:0] data
);

  localparam int DIV  = CLK_HZ / BAUD;
  localparam int HALF = DIV / 2;
  localparam int CW   = (DIV > 1) ? $clog2(DIV) : 1;

  logic rx_meta, rx_sync;
  always_ff @(posedge clk) begin
    rx_meta <= rx;
    rx_sync <= rx_meta;
  end

  typedef enum logic [1:0] {IDLE, START, DATA, STOP} state_t;
  state_t state;

  logic [CW-1:0] cnt;
  logic [2:0] bit_idx;
  logic [7:0] shift;

  always_ff @(posedge clk) begin
    if (rst) begin
      state   <= IDLE;
      cnt     <= '0;
      bit_idx <= '0;
      shift   <= '0;
      valid   <= 1'b0;
      data    <= '0;
    end else begin
      valid <= 1'b0;
      case (state)
        IDLE: begin
          if (!rx_sync) begin
            state <= START;
            cnt   <= CW'(HALF - 1);
          end
        end
        START: begin
          if (cnt == '0) begin
            if (!rx_sync) begin
              state   <= DATA;
              cnt     <= CW'(DIV - 1);
              bit_idx <= '0;
            end else begin
              state <= IDLE;  // false start
            end
          end else begin
            cnt <= cnt - 1'b1;
          end
        end
        DATA: begin
          if (cnt == '0) begin
            shift <= {rx_sync, shift[7:1]};  // LSB first
            cnt   <= CW'(DIV - 1);
            if (bit_idx == 3'd7) begin
              state <= STOP;
            end else begin
              bit_idx <= bit_idx + 1'b1;
            end
          end else begin
            cnt <= cnt - 1'b1;
          end
        end
        STOP: begin
          if (cnt == '0) begin
            if (rx_sync) begin  // valid stop bit
              valid <= 1'b1;
              data  <= shift;
            end
            state <= IDLE;
          end else begin
            cnt <= cnt - 1'b1;
          end
        end
        default: state <= IDLE;
      endcase
    end
  end

endmodule

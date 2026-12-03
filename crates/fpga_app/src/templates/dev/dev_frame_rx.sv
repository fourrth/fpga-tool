`timescale 1ns / 1ps

// Request frame parser.
//
// Wire format: 0xAA | opcode | length | payload[length] | crc_lo | crc_hi
// The CRC-16/CCITT-FALSE covers opcode, length and payload.
//
// Payload bytes are written to an external RAM through payload_we/waddr/wdata.
// frame_valid pulses for one cycle when a frame has been fully consumed;
// crc_ok / length_ok say whether it may be executed.
module dev_frame_rx #(
  parameter int MAX_PAYLOAD = 64,
  parameter int CLK_HZ      = 100_000_000
) (
  input  logic clk,
  input  logic rst,
  input  logic rx_valid,
  input  logic [7:0] rx_data,
  output logic rx_ready,
  output logic frame_valid,
  output logic [7:0] opcode,
  output logic [7:0] length,
  output logic crc_ok,
  output logic length_ok,
  output logic payload_we,
  output logic [$clog2(MAX_PAYLOAD)-1:0] payload_waddr,
  output logic [7:0] payload_wdata
);

  localparam int AW      = $clog2(MAX_PAYLOAD);
  localparam int TIMEOUT = (CLK_HZ / 100) > 16 ? (CLK_HZ / 100) : 16;  // 10 ms

  typedef enum logic [2:0] {HUNT, OP, LEN, PAY, CRC0, CRC1, SKIP} state_t;
  state_t state;

  logic [15:0] crc;
  logic [7:0]  crc_rx;
  logic [8:0]  byte_idx;
  logic [8:0]  skip_cnt;
  logic [31:0] idle_cnt;

  function automatic logic [15:0] crc16(input logic [15:0] c_in, input logic [7:0] d);
    logic [15:0] c;
    c = c_in ^ {d, 8'h00};
    for (int i = 0; i < 8; i++) begin
      c = c[15] ? ((c << 1) ^ 16'h1021) : (c << 1);
    end
    return c;
  endfunction

  assign rx_ready = 1'b1;

  always_ff @(posedge clk) begin
    if (rst) begin
      state        <= HUNT;
      crc          <= 16'hFFFF;
      crc_rx       <= '0;
      byte_idx     <= '0;
      skip_cnt     <= '0;
      idle_cnt     <= '0;
      opcode       <= '0;
      length       <= '0;
      crc_ok       <= 1'b0;
      length_ok    <= 1'b0;
      frame_valid  <= 1'b0;
      payload_we   <= 1'b0;
      payload_waddr <= '0;
      payload_wdata <= '0;
    end else begin
      frame_valid <= 1'b0;
      payload_we  <= 1'b0;

      if (state == HUNT) begin
        idle_cnt <= '0;
      end else if (rx_valid) begin
        idle_cnt <= '0;
      end else begin
        idle_cnt <= idle_cnt + 1'b1;
      end

      if (state != HUNT && idle_cnt >= TIMEOUT) begin
        state <= HUNT;  // truncated frame: resynchronise on the next 0xAA
      end else begin
        case (state)
          HUNT: begin
            if (rx_valid && rx_data == 8'hAA) begin
              crc   <= 16'hFFFF;
              state <= OP;
            end
          end
          OP: begin
            if (rx_valid) begin
              opcode <= rx_data;
              crc    <= crc16(crc, rx_data);
              state  <= LEN;
            end
          end
          LEN: begin
            if (rx_valid) begin
              length <= rx_data;
              crc    <= crc16(crc, rx_data);
              if (rx_data > 8'(MAX_PAYLOAD)) begin
                length_ok <= 1'b0;
                skip_cnt  <= {1'b0, rx_data} + 9'd2;
                state     <= SKIP;
              end else begin
                length_ok <= 1'b1;
                byte_idx  <= '0;
                state     <= (rx_data == 0) ? CRC0 : PAY;
              end
            end
          end
          PAY: begin
            if (rx_valid) begin
              payload_we    <= 1'b1;
              payload_waddr <= byte_idx[AW-1:0];
              payload_wdata <= rx_data;
              crc           <= crc16(crc, rx_data);
              if (byte_idx == ({1'b0, length} - 9'd1)) begin
                state <= CRC0;
              end else begin
                byte_idx <= byte_idx + 1'b1;
              end
            end
          end
          CRC0: begin
            if (rx_valid) begin
              crc_rx <= rx_data;
              state       <= CRC1;
            end
          end
          CRC1: begin
            if (rx_valid) begin
              frame_valid  <= 1'b1;
              crc_ok       <= (crc_rx == crc[7:0]) && (rx_data == crc[15:8]);
              state        <= HUNT;
            end
          end
          SKIP: begin
            if (rx_valid) begin
              if (skip_cnt == 9'd1) begin
                frame_valid <= 1'b1;
                crc_ok      <= 1'b0;
                state       <= HUNT;
              end else begin
                skip_cnt <= skip_cnt - 1'b1;
              end
            end
          end
          default: state <= HUNT;
        endcase
      end
    end
  end

endmodule

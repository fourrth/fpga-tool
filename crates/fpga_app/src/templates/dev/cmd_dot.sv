`timescale 1ns / 1ps
module cmd_dot (
  input  logic clk,
  input  logic rst,
  input  logic start,
  input  logic [3:0] req_count,
  input  logic signed [31:0] req_a [0:15],
  input  logic signed [31:0] req_b [0:15],
  output logic signed [63:0] resp_result,
  output logic done,
  output logic [7:0] status
);
  typedef enum logic [1:0] {IDLE, LOAD, MUL, ADD} state_t;
  state_t state;
  logic signed [63:0] acc, prod, result;
  logic signed [31:0] a_reg, b_reg;
  logic [3:0] idx, count;
  always_ff @(posedge clk) begin
    if (rst) begin
      state <= IDLE; acc <= '0; prod <= '0; result <= '0; a_reg <= '0; b_reg <= '0;
      idx <= '0; count <= '0; done <= 1'b0;
    end else begin
      done <= 1'b0;
      case (state)
        IDLE: if (start) begin
          acc <= '0; idx <= '0; count <= req_count; state <= LOAD;
        end
        LOAD: begin
          a_reg <= req_a[idx];
          b_reg <= req_b[idx];
          state <= MUL;
        end
        MUL: begin
          prod <= a_reg * b_reg;
          state <= ADD;
        end
        ADD: begin
          if (idx == count - 1'b1) begin
            result <= acc + prod;
            done <= 1'b1;
            state <= IDLE;
          end else begin
            acc <= acc + prod;
            idx <= idx + 1'b1;
            state <= LOAD;
          end
        end
        default: state <= IDLE;
      endcase
    end
  end
  assign resp_result = result;
  assign status = 8'h00;
endmodule

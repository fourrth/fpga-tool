`timescale 1ns / 1ps

module dev_top_tb;
  localparam int CLK_HZ = 100_000_000;
  localparam int BAUD = 10_000_000;
  localparam int BIT_CYCLES = CLK_HZ / BAUD;

  logic clk, rst, uart_rx, uart_tx;
  logic [3:0] led;

  dev_top #(.CLK_HZ(CLK_HZ), .BAUD(BAUD)) dut (
    .clk, .rst, .uart_rx, .uart_tx, .led
  );

  initial clk = 0;
  always #5 clk = ~clk;

  logic [7:0] mon_fifo [4096];
  int mon_wr = 0, mon_rd = 0;
  logic [7:0] mon_byte;
  logic mon_en = 0;

  initial begin
    forever begin
      @(posedge clk);
      if (mon_en && uart_tx === 1'b0) begin
        repeat (BIT_CYCLES / 2) @(posedge clk);
        for (int i = 0; i < 8; i++) begin
          repeat (BIT_CYCLES) @(posedge clk);
          mon_byte[i] = uart_tx;
        end
        repeat (BIT_CYCLES) @(posedge clk);
        if (uart_tx === 1'b1) begin mon_fifo[mon_wr] = mon_byte; mon_wr++; end
      end
    end
  end

  task automatic send_byte(input logic [7:0] b);
    uart_rx = 0;
    repeat (BIT_CYCLES) @(posedge clk);
    for (int i = 0; i < 8; i++) begin
      uart_rx = b[i];
      repeat (BIT_CYCLES) @(posedge clk);
    end
    uart_rx = 1;
    repeat (BIT_CYCLES) @(posedge clk);
  endtask

  function automatic logic [15:0] crc16(input logic [15:0] c_in, input logic [7:0] d);
    logic [15:0] c;
    c = c_in ^ {d, 8'h00};
    for (int i = 0; i < 8; i++) c = c[15] ? ((c << 1) ^ 16'h1021) : (c << 1);
    return c;
  endfunction

  logic [7:0] tx_payload [256];
  logic [7:0] rx_payload [256];
  logic [7:0] rx_status, rx_len, rb;
  logic [15:0] crc_calc, crc_rx;

  task automatic send_frame(input logic [7:0] op, input logic [7:0] len);
    logic [15:0] c;
    c = 16'hFFFF;
    send_byte(8'hAA); send_byte(op); c = crc16(c, op);
    send_byte(len); c = crc16(c, len);
    for (int i = 0; i < len; i++) begin send_byte(tx_payload[i]); c = crc16(c, tx_payload[i]); end
    send_byte(c[7:0]); send_byte(c[15:8]);
  endtask

  task automatic recv_byte;
    int guard = 0;
    while (mon_rd == mon_wr) begin
      @(posedge clk); guard++;
      if (guard > 500000) $fatal(1, "timeout waiting for response");
    end
    rb = mon_fifo[mon_rd]; mon_rd++;
  endtask

  task automatic recv_frame;
    recv_byte();
    if (rb !== 8'h55) $fatal(1, "bad magic %02x", rb);
    recv_byte(); rx_status = rb; crc_calc = crc16(16'hFFFF, rb);
    recv_byte(); rx_len = rb; crc_calc = crc16(crc_calc, rb);
    for (int i = 0; i < rx_len; i++) begin recv_byte(); rx_payload[i] = rb; crc_calc = crc16(crc_calc, rb); end
    recv_byte(); crc_rx[7:0] = rb;
    recv_byte(); crc_rx[15:8] = rb;
    if (crc_rx !== crc_calc) $fatal(1, "bad crc %04x vs %04x", crc_rx, crc_calc);
  endtask

  function automatic logic [63:0] result64;
    logic [63:0] v = '0;
    for (int i = 0; i < 8; i++) v |= 64'(rx_payload[i]) << (8*i);
    return v;
  endfunction

  task automatic test_ping;
    send_frame(8'h01, 0); recv_frame();
    if (rx_status !== 0 || rx_len !== 0) $fatal(1, "ping status=%02x len=%0d", rx_status, rx_len);
    $display("PASS ping");
  endtask

  task automatic test_echo;
    tx_payload[0]=8'hDE; tx_payload[1]=8'hAD; tx_payload[2]=8'hBE; tx_payload[3]=8'hEF;
    send_frame(8'h02, 4); recv_frame();
    if (rx_status !== 0 || rx_len !== 4) $fatal(1, "echo status=%02x len=%0d", rx_status, rx_len);
    for (int i=0;i<4;i++) if (rx_payload[i] !== tx_payload[i]) $fatal(1, "echo byte %0d", i);
    $display("PASS echo");
  endtask

  task automatic test_sumsq;
    tx_payload[0]=3; tx_payload[1]=0; tx_payload[2]=0; tx_payload[3]=0;
    tx_payload[4]=8'hFC; tx_payload[5]=8'hFF; tx_payload[6]=8'hFF; tx_payload[7]=8'hFF;
    tx_payload[8]=5; tx_payload[9]=0; tx_payload[10]=0; tx_payload[11]=0;
    send_frame(8'h03, 12); recv_frame();
    if (rx_status !== 0 || rx_len !== 8) $fatal(1, "sumsq status=%02x len=%0d", rx_status, rx_len);
    if (result64() !== 50) $fatal(1, "sumsq got %0d", result64());
    $display("PASS sumsq");
  endtask

  task automatic test_dot;
    // Sequential field layout: all a[] values, then all b[] values.
    tx_payload[0]=2; tx_payload[1]=0; tx_payload[2]=0; tx_payload[3]=0;
    tx_payload[4]=4; tx_payload[5]=0; tx_payload[6]=0; tx_payload[7]=0;
    tx_payload[8]=3; tx_payload[9]=0; tx_payload[10]=0; tx_payload[11]=0;
    tx_payload[12]=5; tx_payload[13]=0; tx_payload[14]=0; tx_payload[15]=0;
    send_frame(8'h04, 16); recv_frame();
    if (rx_status !== 0 || rx_len !== 8) $fatal(1, "dot status=%02x len=%0d", rx_status, rx_len);
    if (result64() !== 26) $fatal(1, "dot got %0d", result64());
    $display("PASS dot");
  endtask

  initial begin
    $dumpfile("build/wave.vcd");
    $dumpvars(0, dev_top_tb);
    rst = 1; uart_rx = 1;
    repeat (10) @(posedge clk);
    rst = 0;
    repeat (20) @(posedge clk);
    mon_en = 1;
    test_ping();
    test_echo();
    test_sumsq();
    test_dot();
    $display("PASS: all dev shell tests");
    $finish;
  end
endmodule

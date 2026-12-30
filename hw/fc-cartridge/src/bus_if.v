// 5 V Famicom CPU bus <-> 3.3 V RP2350B level translation (spec section 1).
// U_ADDR_LO/U_ADDR_HI/U_CTRL: 74LVC245A, DIR high (A=Famicom -> B=GPIO), /OE low.
// U_DATA: 74CB3T3245 bus switch, always on. It needs no direction control: the
// cartridge side only drives while PIO0 SM1 enables D0-D7, so GPIO 26/27 stay
// free of transceiver duty.
// U_CTRL also carries PPU A10-A12 (PPU_AH) to GPIO 28-30 (PPU_AH_G) for
// mapper emulation: CHR bank decode and the MMC3 A12 scanline counter.
// U_IRQ: 74LVC1G07 open drain, GPIO 26 low => /IRQ asserted.
// Buffers and channels follow the RP2350B pin order (GPIO 0-7, 8-15, 16-23,
// then 24, 25, 28-30), so the 3.3 V side needs no crossings and the bottom
// GND between them and the RP2350B stays whole; the crossings are on the 5 V
// side. GPIO <-> signal is fixed (spec section 3).
module bus_if (
    (* etype = "power_in" *) inout V3_D,
    (* etype = "power_in" *) inout GND,
    (* etype = "input" *) inout [14:0] CPU_A,
    (* etype = "bidirectional" *) inout [7:0] CPU_D,
    (* etype = "input" *) inout ROMSEL_N,
    (* etype = "input" *) inout CPU_RW,
    (* etype = "input" *) inout M2,
    (* etype = "open_collector" *) inout IRQ_N,
    (* etype = "bidirectional" *) inout [29:0] G,
    (* etype = "input" *) inout [2:0] PPU_AH,
    (* etype = "output" *) inout [2:0] PPU_AH_G
);
    (* nearby *)
    wire v3_d_u_ctrl_vcc;
    wire U_CTRL_VCC;
    wire C_CTRL_A;
    (* nearby *)
    wire v3_d_u_addr_lo_vcc;
    wire U_ADDR_LO_VCC;
    wire C_ADDR_LO_A;
    (* nearby *)
    wire v3_d_u_data_vcc;
    wire U_DATA_VCC;
    wire C_DATA_A;
    (* nearby *)
    wire v3_d_u_addr_hi_vcc;
    wire U_ADDR_HI_VCC;
    wire C_ADDR_HI_A;
    (* nearby *)
    wire v3_d_u_irq_vcc;
    wire U_IRQ_VCC;
    wire C_IRQ_A;

    join j_v3_d_u_ctrl_vcc (.P(V3_D), .C(v3_d_u_ctrl_vcc));
    join j_U_CTRL_VCC (.P(v3_d_u_ctrl_vcc), .C(U_CTRL_VCC));
    join j_C_CTRL_A (.P(v3_d_u_ctrl_vcc), .C(C_CTRL_A));
    C0603_100N C_CTRL (
        .A(C_CTRL_A),
        .B(GND)
    );
    join j_v3_d_u_addr_lo_vcc (.P(V3_D), .C(v3_d_u_addr_lo_vcc));
    join j_U_ADDR_LO_VCC (.P(v3_d_u_addr_lo_vcc), .C(U_ADDR_LO_VCC));
    join j_C_ADDR_LO_A (.P(v3_d_u_addr_lo_vcc), .C(C_ADDR_LO_A));
    C0603_100N C_ADDR_LO (
        .A(C_ADDR_LO_A),
        .B(GND)
    );
    join j_v3_d_u_data_vcc (.P(V3_D), .C(v3_d_u_data_vcc));
    join j_U_DATA_VCC (.P(v3_d_u_data_vcc), .C(U_DATA_VCC));
    join j_C_DATA_A (.P(v3_d_u_data_vcc), .C(C_DATA_A));
    C0603_100N C_DATA (
        .A(C_DATA_A),
        .B(GND)
    );
    join j_v3_d_u_addr_hi_vcc (.P(V3_D), .C(v3_d_u_addr_hi_vcc));
    join j_U_ADDR_HI_VCC (.P(v3_d_u_addr_hi_vcc), .C(U_ADDR_HI_VCC));
    join j_C_ADDR_HI_A (.P(v3_d_u_addr_hi_vcc), .C(C_ADDR_HI_A));
    C0603_100N C_ADDR_HI (
        .A(C_ADDR_HI_A),
        .B(GND)
    );
    join j_v3_d_u_irq_vcc (.P(V3_D), .C(v3_d_u_irq_vcc));
    join j_U_IRQ_VCC (.P(v3_d_u_irq_vcc), .C(U_IRQ_VCC));
    join j_C_IRQ_A (.P(v3_d_u_irq_vcc), .C(C_IRQ_A));
    C0603_100N C_IRQ (
        .A(C_IRQ_A),
        .B(GND)
    );
    // Control inputs; unused A2..A4 tied to GND
    LVC245APW U_CTRL (
        .DIR(V3_D),
        .A0(CPU_RW),
        .A1(M2),
        .A2(GND),
        .A3(GND),
        .A4(GND),
        .A5(PPU_AH[0]),
        .A6(PPU_AH[1]),
        .A7(PPU_AH[2]),
        .GND(GND),
        .B0(G[24]),
        .B1(G[25]),
        .B2(),
        .B3(),
        .B4(),
        .B5(PPU_AH_G[0]),
        .B6(PPU_AH_G[1]),
        .B7(PPU_AH_G[2]),
        .OE_N(GND),
        .VCC(U_CTRL_VCC)
    );
    LVC245APW U_ADDR_LO (
        .DIR(V3_D),
        .A0(CPU_A[0]),
        .A1(CPU_A[1]),
        .A2(CPU_A[2]),
        .A3(CPU_A[3]),
        .A4(CPU_A[4]),
        .A5(CPU_A[5]),
        .A6(CPU_A[6]),
        .A7(CPU_A[7]),
        .GND(GND),
        .B0(G[0]),
        .B1(G[1]),
        .B2(G[2]),
        .B3(G[3]),
        .B4(G[4]),
        .B5(G[5]),
        .B6(G[6]),
        .B7(G[7]),
        .OE_N(GND),
        .VCC(U_ADDR_LO_VCC)
    );
    LVC245APW U_ADDR_HI (
        .DIR(V3_D),
        .A0(CPU_A[8]),
        .A1(CPU_A[9]),
        .A2(CPU_A[10]),
        .A3(CPU_A[11]),
        .A4(CPU_A[12]),
        .A5(CPU_A[13]),
        .A6(CPU_A[14]),
        .A7(ROMSEL_N),
        .GND(GND),
        .B0(G[8]),
        .B1(G[9]),
        .B2(G[10]),
        .B3(G[11]),
        .B4(G[12]),
        .B5(G[13]),
        .B6(G[14]),
        .B7(G[15]),
        .OE_N(GND),
        .VCC(U_ADDR_HI_VCC)
    );
    CB3T3245PW U_DATA (
        .NC(),
        .A1(CPU_D[0]),
        .A2(CPU_D[1]),
        .A3(CPU_D[2]),
        .A4(CPU_D[3]),
        .A5(CPU_D[4]),
        .A6(CPU_D[5]),
        .A7(CPU_D[6]),
        .A8(CPU_D[7]),
        .GND(GND),
        .B1(G[16]),
        .B2(G[17]),
        .B3(G[18]),
        .B4(G[19]),
        .B5(G[20]),
        .B6(G[21]),
        .B7(G[22]),
        .B8(G[23]),
        .OE_N(GND),
        .VCC(U_DATA_VCC)
    );
    LVC1G07 U_IRQ (
        .NC(),
        .A(G[26]),
        .GND(GND),
        .Y(IRQ_N),
        .VCC(U_IRQ_VCC)
    );
    // Keeps /IRQ released until firmware drives GPIO 26
    R0603_10K R_IRQ (
        .A(V3_D),
        .B(G[26])
    );
endmodule

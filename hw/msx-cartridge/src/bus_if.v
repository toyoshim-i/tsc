// 5 V MSX slot <-> 3.3 V RP2350B level translation (spec section 1.2).
// U_ADDR_LO/U_ADDR_HI/U_CTRL: 74LVC245A, DIR high (A=MSX -> B=GPIO), /OE low.
// U_DATA: 74CB3T3245 bus switch, /OE = /SLTSL & /IORQ via U_DATA_OE (74LVC1G08)
// so the switch opens during both own-slot memory cycles and Z80 I/O cycles
// (for PSG OUT $A0/$A1 snooping on GPIO 30 = /IORQ).
// U_WAIT: 74LVC1G07 open drain, GPIO 29 low => /WAIT asserted.
// Buffer channels follow the slot finger order left to right so the 5 V side
// fans in without crossings; U_ADDR_LO/HI split A0-A15 by finger position,
// not by bit number. GPIO <-> signal stays fixed (spec section 2).
module bus_if (
    (* etype = "power_in" *) inout V3_D,
    (* etype = "power_in" *) inout GND,
    (* etype = "input" *) inout [15:0] MSX_A,
    (* etype = "bidirectional" *) inout [7:0] MSX_D,
    (* etype = "input" *) inout SLTSL_N,
    (* etype = "input" *) inout IORQ_N,
    (* etype = "input" *) inout MREQ_N,
    (* etype = "input" *) inout RD_N,
    (* etype = "input" *) inout WR_N,
    (* etype = "input" *) inout RESET_N,
    (* etype = "open_collector" *) inout WAIT_N,
    (* etype = "bidirectional" *) inout [30:0] G
);
    wire DATA_OE_N;
    (* nearby *)
    wire v3_d_u_addr_lo_vcc;
    wire U_ADDR_LO_VCC;
    wire C_ADDR_LO_A;
    (* nearby *)
    wire v3_d_u_addr_hi_vcc;
    wire U_ADDR_HI_VCC;
    wire C_ADDR_HI_A;
    (* nearby *)
    wire v3_d_u_ctrl_vcc;
    wire U_CTRL_VCC;
    wire C_CTRL_A;
    (* nearby *)
    wire v3_d_u_data_vcc;
    wire U_DATA_VCC;
    wire C_DATA_A;
    (* nearby *)
    wire v3_d_u_data_oe_vcc;
    wire U_DATA_OE_VCC;
    wire C_DATA_OE_A;
    (* nearby *)
    wire v3_d_u_wait_vcc;
    wire U_WAIT_VCC;
    wire C_WAIT_A;

    join j_v3_d_u_addr_lo_vcc (.P(V3_D), .C(v3_d_u_addr_lo_vcc));
    join j_U_ADDR_LO_VCC (.P(v3_d_u_addr_lo_vcc), .C(U_ADDR_LO_VCC));
    join j_C_ADDR_LO_A (.P(v3_d_u_addr_lo_vcc), .C(C_ADDR_LO_A));
    join j_v3_d_u_addr_hi_vcc (.P(V3_D), .C(v3_d_u_addr_hi_vcc));
    join j_U_ADDR_HI_VCC (.P(v3_d_u_addr_hi_vcc), .C(U_ADDR_HI_VCC));
    join j_C_ADDR_HI_A (.P(v3_d_u_addr_hi_vcc), .C(C_ADDR_HI_A));
    join j_v3_d_u_ctrl_vcc (.P(V3_D), .C(v3_d_u_ctrl_vcc));
    join j_U_CTRL_VCC (.P(v3_d_u_ctrl_vcc), .C(U_CTRL_VCC));
    join j_C_CTRL_A (.P(v3_d_u_ctrl_vcc), .C(C_CTRL_A));
    join j_v3_d_u_data_vcc (.P(V3_D), .C(v3_d_u_data_vcc));
    join j_U_DATA_VCC (.P(v3_d_u_data_vcc), .C(U_DATA_VCC));
    join j_C_DATA_A (.P(v3_d_u_data_vcc), .C(C_DATA_A));
    join j_v3_d_u_data_oe_vcc (.P(V3_D), .C(v3_d_u_data_oe_vcc));
    join j_U_DATA_OE_VCC (.P(v3_d_u_data_oe_vcc), .C(U_DATA_OE_VCC));
    join j_C_DATA_OE_A (.P(v3_d_u_data_oe_vcc), .C(C_DATA_OE_A));
    join j_v3_d_u_wait_vcc (.P(V3_D), .C(v3_d_u_wait_vcc));
    join j_U_WAIT_VCC (.P(v3_d_u_wait_vcc), .C(U_WAIT_VCC));
    join j_C_WAIT_A (.P(v3_d_u_wait_vcc), .C(C_WAIT_A));
    C0402_100N C_ADDR_LO (
        .A(C_ADDR_LO_A),
        .B(GND)
    );
    C0402_100N C_ADDR_HI (
        .A(C_ADDR_HI_A),
        .B(GND)
    );
    C0402_100N C_CTRL (
        .A(C_CTRL_A),
        .B(GND)
    );
    C0402_100N C_DATA (
        .A(C_DATA_A),
        .B(GND)
    );
    C0402_100N C_DATA_OE (
        .A(C_DATA_OE_A),
        .B(GND)
    );
    C0402_100N C_WAIT (
        .A(C_WAIT_A),
        .B(GND)
    );
    LVC245APW U_ADDR_LO (
        .DIR(V3_D),
        .A0(MSX_A[5]),
        .A1(MSX_A[4]),
        .A2(MSX_A[3]),
        .A3(MSX_A[2]),
        .A4(MSX_A[1]),
        .A5(MSX_A[0]),
        .A6(MSX_A[14]),
        .A7(MSX_A[13]),
        .GND(GND),
        .B0(G[5]),
        .B1(G[4]),
        .B2(G[3]),
        .B3(G[2]),
        .B4(G[1]),
        .B5(G[0]),
        .B6(G[14]),
        .B7(G[13]),
        .OE_N(GND),
        .VCC(U_ADDR_LO_VCC)
    );
    LVC245APW U_ADDR_HI (
        .DIR(V3_D),
        .A0(MSX_A[12]),
        .A1(MSX_A[8]),
        .A2(MSX_A[7]),
        .A3(MSX_A[6]),
        .A4(MSX_A[11]),
        .A5(MSX_A[10]),
        .A6(MSX_A[9]),
        .A7(MSX_A[15]),
        .GND(GND),
        .B0(G[12]),
        .B1(G[8]),
        .B2(G[7]),
        .B3(G[6]),
        .B4(G[11]),
        .B5(G[10]),
        .B6(G[9]),
        .B7(G[15]),
        .OE_N(GND),
        .VCC(U_ADDR_HI_VCC)
    );
    // Control inputs -> GPIO 24..28 & GPIO 30 (/IORQ); unused A6..A7 tied to GND
    LVC245APW U_CTRL (
        .DIR(V3_D),
        .A0(RESET_N),
        .A1(WR_N),
        .A2(RD_N),
        .A3(MREQ_N),
        .A4(SLTSL_N),
        .A5(IORQ_N),
        .A6(GND),
        .A7(GND),
        .GND(GND),
        .B0(G[28]),
        .B1(G[27]),
        .B2(G[26]),
        .B3(G[25]),
        .B4(G[24]),
        .B5(G[30]),
        .B6(),
        .B7(),
        .OE_N(GND),
        .VCC(U_CTRL_VCC)
    );
    // Data bus switch enable: /OE = /SLTSL & /IORQ (active during own-slot memory or I/O cycles)
    LVC1G08 U_DATA_OE (
        .A(G[24]),
        .B(G[30]),
        .GND(GND),
        .Y(DATA_OE_N),
        .VCC(U_DATA_OE_VCC)
    );
    // Data bus switch, connected during own-slot memory or I/O cycles
    CB3T3245PW U_DATA (
        .NC(),
        .A1(MSX_D[7]),
        .A2(MSX_D[6]),
        .A3(MSX_D[5]),
        .A4(MSX_D[4]),
        .A5(MSX_D[3]),
        .A6(MSX_D[2]),
        .A7(MSX_D[1]),
        .A8(MSX_D[0]),
        .GND(GND),
        .B1(G[23]),
        .B2(G[22]),
        .B3(G[21]),
        .B4(G[20]),
        .B5(G[19]),
        .B6(G[18]),
        .B7(G[17]),
        .B8(G[16]),
        .OE_N(DATA_OE_N),
        .VCC(U_DATA_VCC)
    );
    LVC1G07 U_WAIT (
        .NC(),
        .A(G[29]),
        .GND(GND),
        .Y(WAIT_N),
        .VCC(U_WAIT_VCC)
    );
    // Keeps /WAIT released until firmware drives GPIO 29
    R0603_10K R_WAIT (
        .A(V3_D),
        .B(G[29])
    );
endmodule

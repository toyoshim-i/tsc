// 5 V MSX slot <-> 3.3 V RP2350B level translation (spec section 1.2).
// U_ADDR_LO/U_ADDR_HI/U_CTRL: 74LVC245A, DIR high (A=MSX -> B=GPIO), /OE low.
// U_DATA: 74CB3T3245 bus switch, /OE = buffered /SLTSL (GPIO 24).
// U_WAIT: 74LVC1G07 open drain, GPIO 29 low => /WAIT asserted.
module bus_if (
    (* etype = "power_in" *) inout V3_D,
    (* etype = "power_in" *) inout GND,
    (* etype = "input" *) inout [15:0] MSX_A,
    (* etype = "bidirectional" *) inout [7:0] MSX_D,
    (* etype = "input" *) inout SLTSL_N,
    (* etype = "input" *) inout MREQ_N,
    (* etype = "input" *) inout RD_N,
    (* etype = "input" *) inout WR_N,
    (* etype = "input" *) inout RESET_N,
    (* etype = "open_collector" *) inout WAIT_N,
    (* etype = "bidirectional" *) inout [29:0] G
);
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
    join j_v3_d_u_wait_vcc (.P(V3_D), .C(v3_d_u_wait_vcc));
    join j_U_WAIT_VCC (.P(v3_d_u_wait_vcc), .C(U_WAIT_VCC));
    join j_C_WAIT_A (.P(v3_d_u_wait_vcc), .C(C_WAIT_A));
    C0603_100N C_ADDR_LO (
        .A(C_ADDR_LO_A),
        .B(GND)
    );
    C0603_100N C_ADDR_HI (
        .A(C_ADDR_HI_A),
        .B(GND)
    );
    C0603_100N C_CTRL (
        .A(C_CTRL_A),
        .B(GND)
    );
    C0603_100N C_DATA (
        .A(C_DATA_A),
        .B(GND)
    );
    C0603_100N C_WAIT (
        .A(C_WAIT_A),
        .B(GND)
    );
    LVC245APW U_ADDR_LO (
        .DIR(V3_D),
        .A0(MSX_A[0]),
        .A1(MSX_A[1]),
        .A2(MSX_A[2]),
        .A3(MSX_A[3]),
        .A4(MSX_A[4]),
        .A5(MSX_A[5]),
        .A6(MSX_A[6]),
        .A7(MSX_A[7]),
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
        .A0(MSX_A[8]),
        .A1(MSX_A[9]),
        .A2(MSX_A[10]),
        .A3(MSX_A[11]),
        .A4(MSX_A[12]),
        .A5(MSX_A[13]),
        .A6(MSX_A[14]),
        .A7(MSX_A[15]),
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
    // Control inputs -> GPIO 24..28; unused A5..A7 tied to GND
    LVC245APW U_CTRL (
        .DIR(V3_D),
        .A0(SLTSL_N),
        .A1(MREQ_N),
        .A2(RD_N),
        .A3(WR_N),
        .A4(RESET_N),
        .A5(GND),
        .A6(GND),
        .A7(GND),
        .GND(GND),
        .B0(G[24]),
        .B1(G[25]),
        .B2(G[26]),
        .B3(G[27]),
        .B4(G[28]),
        .B5(),
        .B6(),
        .B7(),
        .OE_N(GND),
        .VCC(U_CTRL_VCC)
    );
    // Data bus switch, connected only while this slot is selected
    CB3T3245PW U_DATA (
        .NC(),
        .A1(MSX_D[0]),
        .A2(MSX_D[1]),
        .A3(MSX_D[2]),
        .A4(MSX_D[3]),
        .A5(MSX_D[4]),
        .A6(MSX_D[5]),
        .A7(MSX_D[6]),
        .A8(MSX_D[7]),
        .GND(GND),
        .B1(G[16]),
        .B2(G[17]),
        .B3(G[18]),
        .B4(G[19]),
        .B5(G[20]),
        .B6(G[21]),
        .B7(G[22]),
        .B8(G[23]),
        .OE_N(G[24]),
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

// One audio channel: 74LVC1G125 re-clock on the quiet V3_A rail, 2nd-order
// RC LPF (150 Ohm/12 nF, 220 Ohm/6.8 nF), 10 uF AC coupling (spec section 1.3).
module audio_ch (
    (* etype = "power_in" *) inout V3_A,
    (* etype = "power_in" *) inout AGND,
    (* etype = "input" *) inout PWM,
    (* etype = "passive" *) inout OUT
);
    wire BUF;
    wire LPF1;
    wire LPF2;
    (* nearby *)
    wire v3_a_u_buf_vcc;
    wire U_BUF_VCC;
    wire C_BUF_A;

    join j_v3_a_u_buf_vcc (.P(V3_A), .C(v3_a_u_buf_vcc));
    join j_U_BUF_VCC (.P(v3_a_u_buf_vcc), .C(U_BUF_VCC));
    join j_C_BUF_A (.P(v3_a_u_buf_vcc), .C(C_BUF_A));
    C0603_100N C_BUF (
        .A(C_BUF_A),
        .B(AGND)
    );
    LVC1G125 U_BUF (
        .OE_N(AGND),
        .A(PWM),
        .GND(AGND),
        .Y(BUF),
        .VCC(U_BUF_VCC)
    );
    R0603_150R R_LPF1 (
        .A(BUF),
        .B(LPF1)
    );
    C0805_12N_C0G C_LPF1 (
        .A(LPF1),
        .B(AGND)
    );
    R0603_220R R_LPF2 (
        .A(LPF1),
        .B(LPF2)
    );
    C0603_6N8_C0G C_LPF2 (
        .A(LPF2),
        .B(AGND)
    );
    C0805_10U C_AC (
        .A(LPF2),
        .B(OUT)
    );
endmodule

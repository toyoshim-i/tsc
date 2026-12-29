// Mono SOUNDIN channel matched to a Konami SCC cartridge (docs/plan.md):
// dual-supply 74LVC1T45 re-clock powered from filtered MSX +5 V (VCCB = V5_M,
// VCCA = V3_A, DIR = V3_A) so Ioff/VCC-isolation puts B in Hi-Z whenever the
// MSX is powered off while USB is connected. 2nd-order RC LPF (150 Ohm/12 nF,
// 220 Ohm/6.8 nF) followed by 120 Ohm DC-coupled series resistance (~505 Ohm
// total output resistance, 2.5 V mid-rail DC level, no 10 uF AC coupling cap).
module audio_mono (
    (* etype = "power_in" *) inout MSX_5V,
    (* etype = "power_in" *) inout V3_A,
    (* etype = "power_in" *) inout AGND,
    (* etype = "input" *) inout PWM,
    (* etype = "passive" *) inout OUT
);
    wire V5_M;
    wire BUF;
    wire LPF1;
    wire LPF2;
    (* nearby *)
    wire v3_a_u_buf_vcca;
    wire U_BUF_VCCA;
    wire C_BUF_A_A;
    (* nearby *)
    wire v5_m_u_buf_vccb;
    wire U_BUF_VCCB;
    wire C_BUF_B_A;

    join j_v3_a_u_buf_vcca (.P(V3_A), .C(v3_a_u_buf_vcca));
    join j_U_BUF_VCCA (.P(v3_a_u_buf_vcca), .C(U_BUF_VCCA));
    join j_C_BUF_A_A (.P(v3_a_u_buf_vcca), .C(C_BUF_A_A));
    join j_v5_m_u_buf_vccb (.P(V5_M), .C(v5_m_u_buf_vccb));
    join j_U_BUF_VCCB (.P(v5_m_u_buf_vccb), .C(U_BUF_VCCB));
    join j_C_BUF_B_A (.P(v5_m_u_buf_vccb), .C(C_BUF_B_A));
    // Low-drop RC filter on MSX +5 V (before D_MSX) to keep console supply clean
    // without back-feeding a powered-off MSX when USB is plugged in
    R0603_10R R_V5M (
        .A(MSX_5V),
        .B(V5_M)
    );
    C0805_10U C_V5M (
        .A(V5_M),
        .B(AGND)
    );
    C0402_100N C_BUF_A (
        .A(C_BUF_A_A),
        .B(AGND)
    );
    C0402_100N C_BUF_B (
        .A(C_BUF_B_A),
        .B(AGND)
    );
    LVC1T45 U_BUF (
        .VCCA(U_BUF_VCCA),
        .GND(AGND),
        .A(PWM),
        .B(BUF),
        .DIR(V3_A),
        .VCCB(U_BUF_VCCB)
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
    // Series match resistor (~15 Ohm buffer + 150 + 220 + 120 = ~505 Ohm)
    R0603_120R R_SER (
        .A(LPF2),
        .B(OUT)
    );
endmodule

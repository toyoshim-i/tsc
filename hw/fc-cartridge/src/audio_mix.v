// Expansion audio mixer, after Nintendo's MMC5 board HVC-ETROM-02 (NESdev
// "MMC5 audio"): console APU (pin 45) through 15 kOhm and TSC mono through
// 6.2 kOhm enter an inverting summing amplifier, 10 kOhm feedback, output to
// pin 46. The MMC5 board has 15 kOhm on both; 6.2 kOhm (plus 0.4 kOhm source)
// gives the +7.4 dB that Rev 1 made up digitally with MONO_GAIN.
// The input capacitors are 1 uF / 10 uF instead of 100 nF (corner 11 Hz).
// Without this stage the console is silent: pin 45 must reach pin 46.
module audio_mix (
    (* etype = "power_in" *) inout FC_5V,
    (* etype = "power_in" *) inout AGND,
    (* etype = "input" *) inout APU_IN,
    (* etype = "input" *) inout TSC_IN,
    (* etype = "passive" *) inout MIX_OUT
);
    wire APU_AC;
    wire SUM;
    wire VREF;
    wire AMP_OUT;
    wire VAMP;
    (* nearby *)
    wire vamp_u_mix_vp;
    wire U_MIX_VP;
    wire C_MIX_A;

    join j_vamp_u_mix_vp (.P(VAMP), .C(vamp_u_mix_vp));
    join j_U_MIX_VP (.P(vamp_u_mix_vp), .C(U_MIX_VP));
    join j_C_MIX_A (.P(vamp_u_mix_vp), .C(C_MIX_A));
    // 100 Ohm / 10 uF keeps console supply noise out of the amplifier
    R0603_100R R_VAMP (
        .A(FC_5V),
        .B(VAMP)
    );
    C0805_10U C_VAMP (
        .A(VAMP),
        .B(AGND)
    );
    C0603_100N C_MIX (
        .A(C_MIX_A),
        .B(AGND)
    );
    R0603_10K R_VREF_H (
        .A(VAMP),
        .B(VREF)
    );
    R0603_10K R_VREF_L (
        .A(VREF),
        .B(AGND)
    );
    C0603_1U C_VREF (
        .A(VREF),
        .B(AGND)
    );
    C0603_1U C_APU (
        .A(APU_IN),
        .B(APU_AC)
    );
    R0603_15K R_APU (
        .A(APU_AC),
        .B(SUM)
    );
    R0603_6K2 R_TSC (
        .A(TSC_IN),
        .B(SUM)
    );
    R0603_10K R_FB (
        .A(SUM),
        .B(AMP_OUT)
    );
    TLV9061 U_MIX (
        .OUT(AMP_OUT),
        .VM(AGND),
        .INP(VREF),
        .INN(SUM),
        .VP(U_MIX_VP)
    );
    R0603_100R R_OUT (
        .A(AMP_OUT),
        .B(MIX_OUT)
    );
endmodule

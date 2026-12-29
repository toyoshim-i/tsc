// Top level: RP2350B MSX cartridge (docs/msx-cartridge-spec.md).
module tsc_msx_cartridge (
);
    (* netclass = "Ground" *)
    wire GND;
    (* netclass = "Ground" *)
    wire AGND;
    (* netclass = "Power5V" *)
    wire MSX_5V;
    (* netclass = "Power5V" *)
    wire VBUS;
    (* netclass = "Power3V3" *)
    wire V3_D;
    (* netclass = "Power3V3" *)
    wire V3_A;
    wire [15:0] MSX_A;
    wire [7:0] MSX_D;
    wire [30:0] G;
    wire SLTSL_N;
    wire IORQ_N;
    wire MREQ_N;
    wire RD_N;
    wire WR_N;
    wire RESET_N;
    wire WAIT_N;
    wire SOUNDIN;
    wire PWM_L;
    wire PWM_R;
    wire PWM_M;
    wire LINE_L;
    wire LINE_R;
    (* diffpair = "USB_D" *)
    wire USB_D_P;
    (* diffpair = "USB_D" *)
    wire USB_D_N;

    // Cartridge edge connector
    MSX_EDGE J_SLOT (
        .CS1_N(),
        .CS2_N(),
        .CS12_N(),
        .SLTSL_N(SLTSL_N),
        .RSV5(),
        .RFSH_N(),
        .WAIT_N(WAIT_N),
        .INT_N(),
        .M1_N(),
        .BUSDIR_N(),
        .IORQ_N(IORQ_N),
        .MREQ_N(MREQ_N),
        .WR_N(WR_N),
        .RD_N(RD_N),
        .RESET_N(RESET_N),
        .RSV16(),
        .A9(MSX_A[9]),
        .A15(MSX_A[15]),
        .A11(MSX_A[11]),
        .A10(MSX_A[10]),
        .A7(MSX_A[7]),
        .A6(MSX_A[6]),
        .A12(MSX_A[12]),
        .A8(MSX_A[8]),
        .A14(MSX_A[14]),
        .A13(MSX_A[13]),
        .A1(MSX_A[1]),
        .A0(MSX_A[0]),
        .A3(MSX_A[3]),
        .A2(MSX_A[2]),
        .A5(MSX_A[5]),
        .A4(MSX_A[4]),
        .D1(MSX_D[1]),
        .D0(MSX_D[0]),
        .D3(MSX_D[3]),
        .D2(MSX_D[2]),
        .D5(MSX_D[5]),
        .D4(MSX_D[4]),
        .D7(MSX_D[7]),
        .D6(MSX_D[6]),
        .GND_41(GND),
        .CLOCK(),
        .GND_43(GND),
        .SW1(),
        .VCC5_45(MSX_5V),
        .SW2(),
        .VCC5_47(MSX_5V),
        .P12V(),
        .SOUNDIN(SOUNDIN),
        .M12V()
    );
    power PWR (
        .MSX_5V(MSX_5V),
        .VBUS(VBUS),
        .V3_D(V3_D),
        .V3_A(V3_A),
        .GND(GND),
        .AGND(AGND)
    );
    usb USB (
        .VBUS(VBUS),
        .USB_D_P(USB_D_P),
        .USB_D_N(USB_D_N),
        .GND(GND)
    );
    mcu MCU (
        .V3_D(V3_D),
        .GND(GND),
        .G(G),
        .PWM_L(PWM_L),
        .PWM_R(PWM_R),
        .PWM_M(PWM_M),
        .USB_D_P(USB_D_P),
        .USB_D_N(USB_D_N)
    );
    bus_if BUS (
        .V3_D(V3_D),
        .GND(GND),
        .MSX_A(MSX_A),
        .MSX_D(MSX_D),
        .SLTSL_N(SLTSL_N),
        .IORQ_N(IORQ_N),
        .MREQ_N(MREQ_N),
        .RD_N(RD_N),
        .WR_N(WR_N),
        .RESET_N(RESET_N),
        .WAIT_N(WAIT_N),
        .G(G)
    );
    audio_ch AUD_L (
        .V3_A(V3_A),
        .AGND(AGND),
        .PWM(PWM_L),
        .OUT(LINE_L)
    );
    audio_ch AUD_R (
        .V3_A(V3_A),
        .AGND(AGND),
        .PWM(PWM_R),
        .OUT(LINE_R)
    );
    // Mono channel drives SOUNDIN (pin 49) at Konami SCC voltage/impedance/DC
    audio_mono AUD_M (
        .MSX_5V(MSX_5V),
        .V3_A(V3_A),
        .AGND(AGND),
        .PWM(PWM_M),
        .OUT(SOUNDIN)
    );
    // Line out jack with 47 kOhm bleeders against plug-in pops
    R0603_47K R_BLEED_L (
        .A(LINE_L),
        .B(AGND)
    );
    R0603_47K R_BLEED_R (
        .A(LINE_R),
        .B(AGND)
    );
    PJ320D J_LINE (
        .A(AGND),
        .TIP(LINE_L),
        .RING(LINE_R),
        .D(AGND)
    );
    // Single-point AGND/GND tie, place next to slot GND pins 41/43
    NETTIE2 NT_AGND (
        .A(GND),
        .B(AGND)
    );
endmodule

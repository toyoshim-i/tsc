// Top level: RP2350B Famicom cartridge (docs/fc-cartridge-spec.md).
module tsc_fc_cartridge (
);
    (* netclass = "Ground" *)
    wire GND;
    (* netclass = "Ground" *)
    wire AGND;
    (* netclass = "Ground" *)
    wire AGND_J;
    (* netclass = "Power5V" *)
    wire FC_5V;
    (* netclass = "Power5V" *)
    wire VBUS;
    (* netclass = "Power3V3" *)
    wire V3_D;
    (* netclass = "Power3V3" *)
    wire V3_A;
    (* netclass = "Power3V3" *)
    wire V3_M;
    wire [14:0] CPU_A;
    wire [7:0] CPU_D;
    wire [13:0] PPU_A;
    wire [7:0] PPU_D;
    wire [29:0] G;
    wire [12:0] H;
    wire CPU_RW;
    wire ROMSEL_N;
    wire M2;
    wire IRQ_N;
    wire PPU_RD_N;
    wire PPU_WR_N;
    wire PPU_A13_N;
    wire CIRAM_A10;
    wire APU_AUDIO;
    wire MIX_AUDIO;
    wire LINE_M;
    wire PWM_L;
    wire PWM_R;
    wire PWM_M;
    wire LINE_L;
    wire LINE_R;
    (* diffpair = "USB_D" *)
    wire USB_D_P;
    (* diffpair = "USB_D" *)
    wire USB_D_N;

    // Cartridge edge connector. Pin 31 feeds the RF unit's video switch on some
    // consoles, so both supply pins are tied together. /A13 (pin 49) returns on
    // pin 48: console VRAM answers at $2000-$3FFF.
    FC_EDGE J_SLOT (
        .GND_1(GND),
        .CPU_A11(CPU_A[11]),
        .CPU_A10(CPU_A[10]),
        .CPU_A9(CPU_A[9]),
        .CPU_A8(CPU_A[8]),
        .CPU_A7(CPU_A[7]),
        .CPU_A6(CPU_A[6]),
        .CPU_A5(CPU_A[5]),
        .CPU_A4(CPU_A[4]),
        .CPU_A3(CPU_A[3]),
        .CPU_A2(CPU_A[2]),
        .CPU_A1(CPU_A[1]),
        .CPU_A0(CPU_A[0]),
        .CPU_RW(CPU_RW),
        .IRQ_N(IRQ_N),
        .GND_16(GND),
        .PPU_RD_N(PPU_RD_N),
        .CIRAM_A10(CIRAM_A10),
        .PPU_A6(PPU_A[6]),
        .PPU_A5(PPU_A[5]),
        .PPU_A4(PPU_A[4]),
        .PPU_A3(PPU_A[3]),
        .PPU_A2(PPU_A[2]),
        .PPU_A1(PPU_A[1]),
        .PPU_A0(PPU_A[0]),
        .PPU_D0(PPU_D[0]),
        .PPU_D1(PPU_D[1]),
        .PPU_D2(PPU_D[2]),
        .PPU_D3(PPU_D[3]),
        .VCC5_30(FC_5V),
        .VCC5_31(FC_5V),
        .M2(M2),
        .CPU_A12(CPU_A[12]),
        .CPU_A13(CPU_A[13]),
        .CPU_A14(CPU_A[14]),
        .CPU_D7(CPU_D[7]),
        .CPU_D6(CPU_D[6]),
        .CPU_D5(CPU_D[5]),
        .CPU_D4(CPU_D[4]),
        .CPU_D3(CPU_D[3]),
        .CPU_D2(CPU_D[2]),
        .CPU_D1(CPU_D[1]),
        .CPU_D0(CPU_D[0]),
        .ROMSEL_N(ROMSEL_N),
        .AUDIO_IN(APU_AUDIO),
        .AUDIO_OUT(MIX_AUDIO),
        .PPU_WR_N(PPU_WR_N),
        .CIRAM_CE_N(PPU_A13_N),
        .PPU_A13_N(PPU_A13_N),
        .PPU_A7(PPU_A[7]),
        .PPU_A8(PPU_A[8]),
        .PPU_A9(PPU_A[9]),
        .PPU_A10(PPU_A[10]),
        .PPU_A11(PPU_A[11]),
        .PPU_A12(PPU_A[12]),
        .PPU_A13(PPU_A[13]),
        .PPU_D7(PPU_D[7]),
        .PPU_D6(PPU_D[6]),
        .PPU_D5(PPU_D[5]),
        .PPU_D4(PPU_D[4])
    );
    power PWR (
        .FC_5V(FC_5V),
        .VBUS(VBUS),
        .V3_D(V3_D),
        .V3_A(V3_A),
        .V3_M(V3_M),
        .GND(GND),
        .AGND(AGND),
        .AGND_J(AGND_J)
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
        .H(H),
        .PWM_L(PWM_L),
        .PWM_R(PWM_R),
        .PWM_M(PWM_M),
        .USB_D_P(USB_D_P),
        .USB_D_N(USB_D_N)
    );
    bus_if BUS (
        .V3_D(V3_D),
        .GND(GND),
        .CPU_A(CPU_A),
        .CPU_D(CPU_D),
        .ROMSEL_N(ROMSEL_N),
        .CPU_RW(CPU_RW),
        .M2(M2),
        .IRQ_N(IRQ_N),
        .G(G),
        .PPU_AH(PPU_A[12:10]),
        .PPU_AH_G(H[2:0])
    );
    chr CHR (
        .FC_5V(FC_5V),
        .GND(GND),
        .PPU_A(PPU_A),
        .PPU_D(PPU_D),
        .PPU_RD_N(PPU_RD_N),
        .PPU_WR_N(PPU_WR_N),
        .CIRAM_A10(CIRAM_A10),
        .CHR_A_G(H[12:4]),
        .MIR_G(H[3])
    );
    audio_ch AUD_L (
        .V3_A(V3_A),
        .AGND(AGND_J),
        .PWM(PWM_L),
        .OUT(LINE_L)
    );
    audio_ch AUD_R (
        .V3_A(V3_A),
        .AGND(AGND_J),
        .PWM(PWM_R),
        .OUT(LINE_R)
    );
    // Mono channel joins the console's APU audio
    audio_ch AUD_M (
        .V3_A(V3_M),
        .AGND(AGND),
        .PWM(PWM_M),
        .OUT(LINE_M)
    );
    audio_mix MIX (
        .FC_5V(FC_5V),
        .AGND(AGND),
        .APU_IN(APU_AUDIO),
        .TSC_IN(LINE_M),
        .MIX_OUT(MIX_AUDIO)
    );
    // Line out jack with 47 kOhm bleeders against plug-in pops. The jack and
    // the L/R channels sit on their own analog ground (AGND_J, top right, next
    // to the RP2350B's PWM pins); the mono channel and the mixer keep AGND
    // next to the audio fingers. Each meets GND at one net tie only.
    R0603_47K R_BLEED_L (
        .A(LINE_L),
        .B(AGND_J)
    );
    R0603_47K R_BLEED_R (
        .A(LINE_R),
        .B(AGND_J)
    );
    PJ320D J_LINE (
        .A(AGND_J),
        .TIP(LINE_L),
        .RING(LINE_R),
        .D(AGND_J)
    );
    // Single-point AGND/GND tie, place next to slot GND pin 16
    NETTIE2 NT_AGND (
        .A(GND),
        .B(AGND)
    );
    // Single-point AGND_J/GND tie, place next to the line-out LDO
    NETTIE2 NT_AGND_J (
        .A(GND),
        .B(AGND_J)
    );
endmodule

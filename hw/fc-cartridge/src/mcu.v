// RP2350B core: minimal design from 'Hardware design with RP2350'.
// 12 MHz ABM8 crystal with 1 kOhm on XOUT, core SMPS with a 3.3 uH inductor
// (dot on VREG_LX), W25Q128 QSPI flash, BOOTSEL switch, SWD, RUN pull-up.
// G[26:0] are GPIO 0..26 (Famicom bus, /IRQ); PWM_L/R/M are GPIO 32/31/34
// (GPIO 31 and 32 leave on the right side towards the line-out corner).
// H[2:0] are GPIO 28..30 (PPU A10-A12 in, right side), H[12:3] GPIO 38..47
// (CIRAM A10, CHR address 10-18 out, top row); GPIO 27, 33 and 35..37 are
// unused.
module mcu (
    (* etype = "power_in" *) inout V3_D,
    (* etype = "power_in" *) inout GND,
    (* etype = "bidirectional" *) inout [29:0] G,
    (* etype = "bidirectional" *) inout [12:0] H,
    (* etype = "output" *) inout PWM_L,
    (* etype = "output" *) inout PWM_R,
    (* etype = "output" *) inout PWM_M,
    (* etype = "bidirectional" *) inout USB_D_P,
    (* etype = "bidirectional" *) inout USB_D_N
);
    (* netclass = "SMPS" *)
    wire V1_1;
    wire VREG_AVDD_F;
    (* netclass = "SMPS" *)
    wire VREG_LX;
    wire XIN;
    wire XOUT;
    wire XOUT_R;
    (* netclass = "QSPI" *)
    wire QSPI_SS;
    (* netclass = "QSPI" *)
    wire QSPI_SCLK;
    (* netclass = "QSPI" *)
    wire QSPI_SD0;
    (* netclass = "QSPI" *)
    wire QSPI_SD1;
    (* netclass = "QSPI" *)
    wire QSPI_SD2;
    (* netclass = "QSPI" *)
    wire QSPI_SD3;
    wire BOOTSEL;
    wire RUN;
    wire SWCLK;
    wire SWDIO;
    (* diffpair = "RP_USB_D" *)
    wire RP_USB_D_P;
    (* diffpair = "RP_USB_D" *)
    wire RP_USB_D_N;
    (* nearby *)
    wire v3_d_u_mcu_iovdd_5;
    wire U_MCU_IOVDD_5;
    wire C_IOVDD1_A;
    (* nearby *)
    wire v3_d_u_mcu_iovdd_15;
    wire U_MCU_IOVDD_15;
    wire C_IOVDD2_A;
    (* nearby *)
    wire v3_d_u_mcu_iovdd_24;
    wire U_MCU_IOVDD_24;
    wire C_IOVDD3_A;
    (* nearby *)
    wire v3_d_u_mcu_iovdd_29;
    wire U_MCU_IOVDD_29;
    wire C_IOVDD4_A;
    (* nearby *)
    wire v3_d_u_mcu_iovdd_41;
    wire U_MCU_IOVDD_41;
    wire C_IOVDD5_A;
    (* nearby *)
    wire v3_d_u_mcu_iovdd_50;
    wire U_MCU_IOVDD_50;
    wire C_IOVDD6_A;
    (* nearby *)
    wire v3_d_u_mcu_iovdd_60;
    wire U_MCU_IOVDD_60;
    wire C_IOVDD7_A;
    (* nearby *)
    wire v3_d_u_mcu_iovdd_76;
    wire U_MCU_IOVDD_76;
    wire C_IOVDD8_A;
    (* nearby *)
    wire v1_1_u_mcu_dvdd_10;
    wire U_MCU_DVDD_10;
    wire C_DVDD1_A;
    (* nearby *)
    wire v1_1_u_mcu_dvdd_32;
    wire U_MCU_DVDD_32;
    wire C_DVDD2_A;
    (* nearby *)
    wire v1_1_u_mcu_dvdd_51;
    wire U_MCU_DVDD_51;
    wire C_DVDD3_A;
    (* nearby *)
    wire v3_d_u_mcu_adc_avdd;
    wire U_MCU_ADC_AVDD;
    wire C_ADC_AVDD_A;
    (* nearby *)
    wire v3_d_u_mcu_usb_otp_vdd;
    wire U_MCU_USB_OTP_VDD;
    wire C_USB_OTP_A;
    (* nearby *)
    wire v3_d_u_mcu_qspi_iovdd;
    wire U_MCU_QSPI_IOVDD;
    wire C_QSPI_IOVDD_A;
    (* nearby *)
    wire v3_d_u_mcu_vreg_vin;
    wire U_MCU_VREG_VIN;
    wire C_VREG_VIN_A;
    (* nearby *)
    wire vreg_avdd_f_u_mcu_vreg_avdd;
    wire U_MCU_VREG_AVDD;
    wire C_VREG_AVDD_A;
    (* nearby *)
    wire v3_d_u_flash_vcc;
    wire U_FLASH_VCC;
    wire C_FLASH_A;

    join j_v3_d_u_mcu_iovdd_5 (.P(V3_D), .C(v3_d_u_mcu_iovdd_5));
    join j_U_MCU_IOVDD_5 (.P(v3_d_u_mcu_iovdd_5), .C(U_MCU_IOVDD_5));
    join j_C_IOVDD1_A (.P(v3_d_u_mcu_iovdd_5), .C(C_IOVDD1_A));
    join j_v3_d_u_mcu_iovdd_15 (.P(V3_D), .C(v3_d_u_mcu_iovdd_15));
    join j_U_MCU_IOVDD_15 (.P(v3_d_u_mcu_iovdd_15), .C(U_MCU_IOVDD_15));
    join j_C_IOVDD2_A (.P(v3_d_u_mcu_iovdd_15), .C(C_IOVDD2_A));
    join j_v3_d_u_mcu_iovdd_24 (.P(V3_D), .C(v3_d_u_mcu_iovdd_24));
    join j_U_MCU_IOVDD_24 (.P(v3_d_u_mcu_iovdd_24), .C(U_MCU_IOVDD_24));
    join j_C_IOVDD3_A (.P(v3_d_u_mcu_iovdd_24), .C(C_IOVDD3_A));
    join j_v3_d_u_mcu_iovdd_29 (.P(V3_D), .C(v3_d_u_mcu_iovdd_29));
    join j_U_MCU_IOVDD_29 (.P(v3_d_u_mcu_iovdd_29), .C(U_MCU_IOVDD_29));
    join j_C_IOVDD4_A (.P(v3_d_u_mcu_iovdd_29), .C(C_IOVDD4_A));
    join j_v3_d_u_mcu_iovdd_41 (.P(V3_D), .C(v3_d_u_mcu_iovdd_41));
    join j_U_MCU_IOVDD_41 (.P(v3_d_u_mcu_iovdd_41), .C(U_MCU_IOVDD_41));
    join j_C_IOVDD5_A (.P(v3_d_u_mcu_iovdd_41), .C(C_IOVDD5_A));
    join j_v3_d_u_mcu_iovdd_50 (.P(V3_D), .C(v3_d_u_mcu_iovdd_50));
    join j_U_MCU_IOVDD_50 (.P(v3_d_u_mcu_iovdd_50), .C(U_MCU_IOVDD_50));
    join j_C_IOVDD6_A (.P(v3_d_u_mcu_iovdd_50), .C(C_IOVDD6_A));
    join j_v3_d_u_mcu_iovdd_60 (.P(V3_D), .C(v3_d_u_mcu_iovdd_60));
    join j_U_MCU_IOVDD_60 (.P(v3_d_u_mcu_iovdd_60), .C(U_MCU_IOVDD_60));
    join j_C_IOVDD7_A (.P(v3_d_u_mcu_iovdd_60), .C(C_IOVDD7_A));
    join j_v3_d_u_mcu_iovdd_76 (.P(V3_D), .C(v3_d_u_mcu_iovdd_76));
    join j_U_MCU_IOVDD_76 (.P(v3_d_u_mcu_iovdd_76), .C(U_MCU_IOVDD_76));
    join j_C_IOVDD8_A (.P(v3_d_u_mcu_iovdd_76), .C(C_IOVDD8_A));
    join j_v1_1_u_mcu_dvdd_10 (.P(V1_1), .C(v1_1_u_mcu_dvdd_10));
    join j_U_MCU_DVDD_10 (.P(v1_1_u_mcu_dvdd_10), .C(U_MCU_DVDD_10));
    join j_C_DVDD1_A (.P(v1_1_u_mcu_dvdd_10), .C(C_DVDD1_A));
    join j_v1_1_u_mcu_dvdd_32 (.P(V1_1), .C(v1_1_u_mcu_dvdd_32));
    join j_U_MCU_DVDD_32 (.P(v1_1_u_mcu_dvdd_32), .C(U_MCU_DVDD_32));
    join j_C_DVDD2_A (.P(v1_1_u_mcu_dvdd_32), .C(C_DVDD2_A));
    join j_v1_1_u_mcu_dvdd_51 (.P(V1_1), .C(v1_1_u_mcu_dvdd_51));
    join j_U_MCU_DVDD_51 (.P(v1_1_u_mcu_dvdd_51), .C(U_MCU_DVDD_51));
    join j_C_DVDD3_A (.P(v1_1_u_mcu_dvdd_51), .C(C_DVDD3_A));
    join j_v3_d_u_mcu_adc_avdd (.P(V3_D), .C(v3_d_u_mcu_adc_avdd));
    join j_U_MCU_ADC_AVDD (.P(v3_d_u_mcu_adc_avdd), .C(U_MCU_ADC_AVDD));
    join j_C_ADC_AVDD_A (.P(v3_d_u_mcu_adc_avdd), .C(C_ADC_AVDD_A));
    join j_v3_d_u_mcu_usb_otp_vdd (.P(V3_D), .C(v3_d_u_mcu_usb_otp_vdd));
    join j_U_MCU_USB_OTP_VDD (.P(v3_d_u_mcu_usb_otp_vdd), .C(U_MCU_USB_OTP_VDD));
    join j_C_USB_OTP_A (.P(v3_d_u_mcu_usb_otp_vdd), .C(C_USB_OTP_A));
    join j_v3_d_u_mcu_qspi_iovdd (.P(V3_D), .C(v3_d_u_mcu_qspi_iovdd));
    join j_U_MCU_QSPI_IOVDD (.P(v3_d_u_mcu_qspi_iovdd), .C(U_MCU_QSPI_IOVDD));
    join j_C_QSPI_IOVDD_A (.P(v3_d_u_mcu_qspi_iovdd), .C(C_QSPI_IOVDD_A));
    join j_v3_d_u_mcu_vreg_vin (.P(V3_D), .C(v3_d_u_mcu_vreg_vin));
    join j_U_MCU_VREG_VIN (.P(v3_d_u_mcu_vreg_vin), .C(U_MCU_VREG_VIN));
    join j_C_VREG_VIN_A (.P(v3_d_u_mcu_vreg_vin), .C(C_VREG_VIN_A));
    join j_vreg_avdd_f_u_mcu_vreg_avdd (.P(VREG_AVDD_F), .C(vreg_avdd_f_u_mcu_vreg_avdd));
    join j_U_MCU_VREG_AVDD (.P(vreg_avdd_f_u_mcu_vreg_avdd), .C(U_MCU_VREG_AVDD));
    join j_C_VREG_AVDD_A (.P(vreg_avdd_f_u_mcu_vreg_avdd), .C(C_VREG_AVDD_A));
    join j_v3_d_u_flash_vcc (.P(V3_D), .C(v3_d_u_flash_vcc));
    join j_U_FLASH_VCC (.P(v3_d_u_flash_vcc), .C(U_FLASH_VCC));
    join j_C_FLASH_A (.P(v3_d_u_flash_vcc), .C(C_FLASH_A));
    C0402_100N C_IOVDD1 (
        .A(C_IOVDD1_A),
        .B(GND)
    );
    C0402_100N C_IOVDD2 (
        .A(C_IOVDD2_A),
        .B(GND)
    );
    C0402_100N C_IOVDD3 (
        .A(C_IOVDD3_A),
        .B(GND)
    );
    C0402_100N C_IOVDD4 (
        .A(C_IOVDD4_A),
        .B(GND)
    );
    C0402_100N C_IOVDD5 (
        .A(C_IOVDD5_A),
        .B(GND)
    );
    C0402_100N C_IOVDD6 (
        .A(C_IOVDD6_A),
        .B(GND)
    );
    C0402_100N C_IOVDD7 (
        .A(C_IOVDD7_A),
        .B(GND)
    );
    C0402_100N C_IOVDD8 (
        .A(C_IOVDD8_A),
        .B(GND)
    );
    C0402_100N C_DVDD1 (
        .A(C_DVDD1_A),
        .B(GND)
    );
    C0402_100N C_DVDD2 (
        .A(C_DVDD2_A),
        .B(GND)
    );
    C0402_100N C_DVDD3 (
        .A(C_DVDD3_A),
        .B(GND)
    );
    C0402_100N C_ADC_AVDD (
        .A(C_ADC_AVDD_A),
        .B(GND)
    );
    C0402_100N C_USB_OTP (
        .A(C_USB_OTP_A),
        .B(GND)
    );
    C0402_100N C_QSPI_IOVDD (
        .A(C_QSPI_IOVDD_A),
        .B(GND)
    );
    C0603_4U7 C_VREG_VIN (
        .A(C_VREG_VIN_A),
        .B(GND)
    );
    C0603_4U7 C_VREG_AVDD (
        .A(C_VREG_AVDD_A),
        .B(GND)
    );
    RP2350B U_MCU (
        .GPIO0(G[0]),
        .GPIO1(G[1]),
        .GPIO2(G[2]),
        .GPIO3(G[3]),
        .GPIO4(G[4]),
        .GPIO5(G[5]),
        .GPIO6(G[6]),
        .GPIO7(G[7]),
        .GPIO8(G[8]),
        .GPIO9(G[9]),
        .GPIO10(G[10]),
        .GPIO11(G[11]),
        .GPIO12(G[12]),
        .GPIO13(G[13]),
        .GPIO14(G[14]),
        .GPIO15(G[15]),
        .GPIO16(G[16]),
        .GPIO17(G[17]),
        .GPIO18(G[18]),
        .GPIO19(G[19]),
        .GPIO20(G[20]),
        .GPIO21(G[21]),
        .GPIO22(G[22]),
        .GPIO23(G[23]),
        .GPIO24(G[24]),
        .GPIO25(G[25]),
        .GPIO26(G[26]),
        .GPIO27(),
        .GPIO28(H[0]),
        .GPIO29(H[1]),
        .GPIO30(H[2]),
        .GPIO31(PWM_R),
        .GPIO32(PWM_L),
        .GPIO33(),
        .GPIO34(PWM_M),
        .GPIO35(),
        .GPIO36(),
        .GPIO37(),
        .GPIO38(H[3]),
        .GPIO39(H[4]),
        .GPIO40(H[5]),
        .GPIO41(H[6]),
        .GPIO42(H[7]),
        .GPIO43(H[8]),
        .GPIO44(H[9]),
        .GPIO45(H[10]),
        .GPIO46(H[11]),
        .GPIO47(H[12]),
        .IOVDD_5(U_MCU_IOVDD_5),
        .IOVDD_15(U_MCU_IOVDD_15),
        .IOVDD_24(U_MCU_IOVDD_24),
        .IOVDD_29(U_MCU_IOVDD_29),
        .IOVDD_41(U_MCU_IOVDD_41),
        .IOVDD_50(U_MCU_IOVDD_50),
        .IOVDD_60(U_MCU_IOVDD_60),
        .IOVDD_76(U_MCU_IOVDD_76),
        .DVDD_10(U_MCU_DVDD_10),
        .DVDD_32(U_MCU_DVDD_32),
        .DVDD_51(U_MCU_DVDD_51),
        .ADC_AVDD(U_MCU_ADC_AVDD),
        .USB_OTP_VDD(U_MCU_USB_OTP_VDD),
        .QSPI_IOVDD(U_MCU_QSPI_IOVDD),
        .VREG_VIN(U_MCU_VREG_VIN),
        .VREG_AVDD(U_MCU_VREG_AVDD),
        .XIN(XIN),
        .XOUT(XOUT),
        .SWCLK(SWCLK),
        .SWDIO(SWDIO),
        .RUN(RUN),
        .VREG_PGND(GND),
        .VREG_LX(VREG_LX),
        .VREG_FB(V1_1),
        .USB_DM(RP_USB_D_N),
        .USB_DP(RP_USB_D_P),
        .QSPI_SD3(QSPI_SD3),
        .QSPI_SCLK(QSPI_SCLK),
        .QSPI_SD0(QSPI_SD0),
        .QSPI_SD2(QSPI_SD2),
        .QSPI_SD1(QSPI_SD1),
        .QSPI_SS(QSPI_SS),
        .GND(GND)
    );
    // Core SMPS: inductor pad 1 (dot, if marked) on VREG_LX, 4.7 uF output cap, VREG_FB senses V1_1
    L2016_3U3 L_VREG (
        .LX(VREG_LX),
        .OUT(V1_1)
    );
    C0603_4U7 C_V1_1 (
        .A(V1_1),
        .B(GND)
    );
    // VREG_AVDD RC filter (33 Ohm + 4.7 uF)
    R0603_33R R_VREG_AVDD (
        .A(V3_D),
        .B(VREG_AVDD_F)
    );
    // 12 MHz crystal
    ABM8_272_T3 Y_XO (
        .X1(XIN),
        .GND2(GND),
        .X2(XOUT_R),
        .GND4(GND)
    );
    R0603_1K R_XOUT (
        .A(XOUT),
        .B(XOUT_R)
    );
    C0603_15P C_XIN (
        .A(XIN),
        .B(GND)
    );
    C0603_15P C_XOUT (
        .A(XOUT_R),
        .B(GND)
    );
    C0402_100N C_FLASH (
        .A(C_FLASH_A),
        .B(GND)
    );
    // 16 MiB QSPI flash
    W25Q128JVSIQ U_FLASH (
        .CS_N(QSPI_SS),
        .IO1(QSPI_SD1),
        .IO2(QSPI_SD2),
        .GND(GND),
        .IO0(QSPI_SD0),
        .CLK(QSPI_SCLK),
        .IO3(QSPI_SD3),
        .VCC(U_FLASH_VCC)
    );
    // QSPI_SS pull-up footprint, DNP as in the minimal design
    (* dnp *)
    R0603_10K R_QSPI_SS (
        .A(V3_D),
        .B(QSPI_SS)
    );
    // BOOTSEL: pull QSPI_SS low through 1 kOhm
    R0603_1K R_BOOTSEL (
        .A(QSPI_SS),
        .B(BOOTSEL)
    );
    TS1187A SW_BOOTSEL (
        .A(BOOTSEL),
        .B(GND)
    );
    // RUN pull-up; the cartridge slot has no reset signal
    R0603_10K R_RUN (
        .A(V3_D),
        .B(RUN)
    );
    TESTPAD TP_RUN (
        .P(RUN)
    );
    // SWD bare copper test pads on the label side (Raspberry Pi Debug Probe order)
    SWD_PADS_3 TP_SWD (
        .P1(SWCLK),
        .P2(GND),
        .P3(SWDIO)
    );
    // USB series termination
    R0603_27R R_USB_DP (
        .A(RP_USB_D_P),
        .B(USB_D_P)
    );
    R0603_27R R_USB_DM (
        .A(RP_USB_D_N),
        .B(USB_D_N)
    );
endmodule

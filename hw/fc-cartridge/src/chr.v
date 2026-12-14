// CHR-RAM on the PPU bus (spec section 1): a 512K x 8 5 V SRAM. PPU A0-A9
// go straight to it, on address pins permuted to follow the finger order
// (invisible to a RAM). Pattern tables are $0000-$1FFF, so PPU A13 is the
// active-low chip enable.
//
// CHR address bits 10..18 (B[0..8]) and CIRAM A10 (the nametable select)
// come from GPIO 39..47 and GPIO 38. A PIO state machine on the RP2350B maps
// PPU A10-A12 (GPIO 28-30) through an 8-entry table: plain CHR-RAM (identity
// plus a bank), MMC1/MMC3/VRC6 style 1-4 KiB banks, or an original mapper.
// The 1 kOhm series arrays limit the current into the SRAM and the console
// when only USB powers the board; 10 kOhm pull-downs hold B13-B18 low.
// Fallback without firmware support: remove RN_SER0 and fit the DNP 0 Ohm
// parts from PPU A10-A12 to B10-B12 (B13 then rests on its pull-down, which
// gives the low 8 KiB); for mirroring, remove RN_SER2 and bridge JP_MIRROR
// 1-2 (PPU A10, vertical) or 2-3 (PPU A11, horizontal). Both arrays also
// carry other lines (RN_SER2: B18), which then stay low.
module chr (
    (* etype = "power_in" *) inout FC_5V,
    (* etype = "power_in" *) inout GND,
    (* etype = "input" *) inout [13:0] PPU_A,
    (* etype = "bidirectional" *) inout [7:0] PPU_D,
    (* etype = "input" *) inout PPU_RD_N,
    (* etype = "input" *) inout PPU_WR_N,
    (* etype = "passive" *) inout CIRAM_A10,
    (* etype = "input" *) inout [8:0] CHR_A_G,
    (* etype = "input" *) inout MIR_G
);
    wire [8:0] B;

    RN4_1K RN_SER0 (
        .A1(CHR_A_G[0]),
        .B1(B[0]),
        .A2(CHR_A_G[1]),
        .B2(B[1]),
        .A3(CHR_A_G[2]),
        .B3(B[2]),
        .A4(CHR_A_G[3]),
        .B4(B[3])
    );
    RN4_1K RN_SER1 (
        .A1(CHR_A_G[4]),
        .B1(B[4]),
        .A2(CHR_A_G[5]),
        .B2(B[5]),
        .A3(CHR_A_G[6]),
        .B3(B[6]),
        .A4(CHR_A_G[7]),
        .B4(B[7])
    );
    RN4_1K RN_SER2 (
        .A1(CHR_A_G[8]),
        .B1(B[8]),
        .A2(MIR_G),
        .B2(CIRAM_A10),
        .A3(),
        .B3(),
        .A4(),
        .B4()
    );
    RN4_10K RN_PD0 (
        .A1(B[3]),
        .B1(GND),
        .A2(B[4]),
        .B2(GND),
        .A3(B[5]),
        .B3(GND),
        .A4(B[6]),
        .B4(GND)
    );
    RN4_10K RN_PD1 (
        .A1(B[7]),
        .B1(GND),
        .A2(B[8]),
        .B2(GND),
        .A3(),
        .B3(),
        .A4(),
        .B4()
    );
    (* dnp *)
    R0603_0R R_B10 (
        .A(PPU_A[10]),
        .B(B[0])
    );
    (* dnp *)
    R0603_0R R_B11 (
        .A(PPU_A[11]),
        .B(B[1])
    );
    (* dnp *)
    R0603_0R R_B12 (
        .A(PPU_A[12]),
        .B(B[2])
    );
    (* nearby *)
    wire fc_5v_u_chr_vcc;
    wire U_CHR_VCC;
    wire C_CHR_A;

    join j_fc_5v_u_chr_vcc (.P(FC_5V), .C(fc_5v_u_chr_vcc));
    join j_U_CHR_VCC (.P(fc_5v_u_chr_vcc), .C(U_CHR_VCC));
    join j_C_CHR_A (.P(fc_5v_u_chr_vcc), .C(C_CHR_A));
    C0603_100N C_CHR (
        .A(C_CHR_A),
        .B(GND)
    );
    CY62148E U_CHR (
        .A5(B[0]),
        .A6(B[1]),
        .A7(B[2]),
        .A12(B[3]),
        .A14(B[4]),
        .A16(B[5]),
        .A17(B[6]),
        .A15(PPU_A[3]),
        .A18(PPU_A[4]),
        .A0(PPU_A[0]),
        .A1(PPU_A[1]),
        .A2(PPU_A[2]),
        .A3(B[7]),
        .A4(B[8]),
        .A9(PPU_A[5]),
        .A11(PPU_A[6]),
        .A10(PPU_A[7]),
        .A13(PPU_A[8]),
        .A8(PPU_A[9]),
        .IO0(PPU_D[0]),
        .IO1(PPU_D[1]),
        .IO2(PPU_D[2]),
        .IO3(PPU_D[3]),
        .IO4(PPU_D[4]),
        .IO5(PPU_D[5]),
        .IO6(PPU_D[6]),
        .IO7(PPU_D[7]),
        .CE_N(PPU_A[13]),
        .OE_N(PPU_RD_N),
        .WE_N(PPU_WR_N),
        .VSS(GND),
        .VCC(U_CHR_VCC)
    );
    // Fallback nametable layout, open as built: bridge 1-2 for PPU A10
    // (vertical mirroring) or 2-3 for PPU A11 (horizontal)
    JUMPER3_OPEN JP_MIRROR (
        .A(PPU_A[10]),
        .C(CIRAM_A10),
        .B(PPU_A[11])
    );
endmodule

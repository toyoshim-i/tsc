// 8 KiB CHR-RAM on the PPU bus, independent of the RP2350B (spec section 1).
// A 32K x 8 5 V SRAM with A13/A14 low. Its address inputs are permuted to
// follow the finger order, which is invisible to a RAM. Pattern tables are
// $0000-$1FFF, so PPU A13 is the active-low chip enable.
module chr (
    (* etype = "power_in" *) inout FC_5V,
    (* etype = "power_in" *) inout GND,
    (* etype = "input" *) inout [13:0] PPU_A,
    (* etype = "bidirectional" *) inout [7:0] PPU_D,
    (* etype = "input" *) inout PPU_RD_N,
    (* etype = "input" *) inout PPU_WR_N,
    (* etype = "passive" *) inout CIRAM_A10
);
    (* nearby *)
    wire fc_5v_u_chr_vdd;
    wire U_CHR_VDD;
    wire C_CHR_A;

    join j_fc_5v_u_chr_vdd (.P(FC_5V), .C(fc_5v_u_chr_vdd));
    join j_U_CHR_VDD (.P(fc_5v_u_chr_vdd), .C(U_CHR_VDD));
    join j_C_CHR_A (.P(fc_5v_u_chr_vdd), .C(C_CHR_A));
    C0603_100N C_CHR (
        .A(C_CHR_A),
        .B(GND)
    );
    IS62C256AL U_CHR (
        .A14(GND),
        .A12(GND),
        .A7(PPU_A[7]),
        .A6(PPU_A[6]),
        .A5(PPU_A[5]),
        .A4(PPU_A[4]),
        .A3(PPU_A[3]),
        .A2(PPU_A[2]),
        .A1(PPU_A[1]),
        .A0(PPU_A[0]),
        .IO0(PPU_D[0]),
        .IO1(PPU_D[1]),
        .IO2(PPU_D[2]),
        .GND(GND),
        .IO3(PPU_D[3]),
        .IO4(PPU_D[4]),
        .IO5(PPU_D[5]),
        .IO6(PPU_D[6]),
        .IO7(PPU_D[7]),
        .CE_N(PPU_A[13]),
        .A10(PPU_A[12]),
        .OE_N(PPU_RD_N),
        .A11(PPU_A[11]),
        .A9(PPU_A[10]),
        .A8(PPU_A[9]),
        .A13(PPU_A[8]),
        .WE_N(PPU_WR_N),
        .VDD(U_CHR_VDD)
    );
    // Nametable layout: 1-2 bridged = PPU A10 (vertical mirroring); cut and
    // bridge 2-3 for PPU A11 (horizontal mirroring)
    JUMPER3_B12 JP_MIRROR (
        .A(PPU_A[10]),
        .C(CIRAM_A10),
        .B(PPU_A[11])
    );
endmodule

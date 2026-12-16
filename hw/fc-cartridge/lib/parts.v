// tsc Famicom cartridge leaf parts. JLCPCB/LCSC numbers verified 2026-12-11.
// Generated layout: one module per part; see docs/fc-cartridge-spec.md.
// Raspberry Pi RP2350B, QFN-80. EP (pad 81) is the only GND connection.
(* footprint = "tsc_fc:RP2350B_QFN-80_10x10mm_P0.4mm_EP3.4mm", mpn = "RP2350B", prefix = "U", property = "LCSC PN=C42415655" *)
module RP2350B (
    (* pad = "1", etype = "bidirectional" *) inout GPIO4,
    (* pad = "2", etype = "bidirectional" *) inout GPIO5,
    (* pad = "3", etype = "bidirectional" *) inout GPIO6,
    (* pad = "4", etype = "bidirectional" *) inout GPIO7,
    (* pad = "6", etype = "bidirectional" *) inout GPIO8,
    (* pad = "7", etype = "bidirectional" *) inout GPIO9,
    (* pad = "8", etype = "bidirectional" *) inout GPIO10,
    (* pad = "9", etype = "bidirectional" *) inout GPIO11,
    (* pad = "11", etype = "bidirectional" *) inout GPIO12,
    (* pad = "12", etype = "bidirectional" *) inout GPIO13,
    (* pad = "13", etype = "bidirectional" *) inout GPIO14,
    (* pad = "14", etype = "bidirectional" *) inout GPIO15,
    (* pad = "16", etype = "bidirectional" *) inout GPIO16,
    (* pad = "17", etype = "bidirectional" *) inout GPIO17,
    (* pad = "18", etype = "bidirectional" *) inout GPIO18,
    (* pad = "19", etype = "bidirectional" *) inout GPIO19,
    (* pad = "20", etype = "bidirectional" *) inout GPIO20,
    (* pad = "21", etype = "bidirectional" *) inout GPIO21,
    (* pad = "22", etype = "bidirectional" *) inout GPIO22,
    (* pad = "23", etype = "bidirectional" *) inout GPIO23,
    (* pad = "25", etype = "bidirectional" *) inout GPIO24,
    (* pad = "26", etype = "bidirectional" *) inout GPIO25,
    (* pad = "27", etype = "bidirectional" *) inout GPIO26,
    (* pad = "28", etype = "bidirectional" *) inout GPIO27,
    (* pad = "36", etype = "bidirectional" *) inout GPIO28,
    (* pad = "37", etype = "bidirectional" *) inout GPIO29,
    (* pad = "38", etype = "bidirectional" *) inout GPIO30,
    (* pad = "39", etype = "bidirectional" *) inout GPIO31,
    (* pad = "40", etype = "bidirectional" *) inout GPIO32,
    (* pad = "42", etype = "bidirectional" *) inout GPIO33,
    (* pad = "43", etype = "bidirectional" *) inout GPIO34,
    (* pad = "44", etype = "bidirectional" *) inout GPIO35,
    (* pad = "45", etype = "bidirectional" *) inout GPIO36,
    (* pad = "46", etype = "bidirectional" *) inout GPIO37,
    (* pad = "47", etype = "bidirectional" *) inout GPIO38,
    (* pad = "48", etype = "bidirectional" *) inout GPIO39,
    (* pad = "49", etype = "bidirectional" *) inout GPIO40,
    (* pad = "52", etype = "bidirectional" *) inout GPIO41,
    (* pad = "53", etype = "bidirectional" *) inout GPIO42,
    (* pad = "54", etype = "bidirectional" *) inout GPIO43,
    (* pad = "55", etype = "bidirectional" *) inout GPIO44,
    (* pad = "56", etype = "bidirectional" *) inout GPIO45,
    (* pad = "57", etype = "bidirectional" *) inout GPIO46,
    (* pad = "58", etype = "bidirectional" *) inout GPIO47,
    (* pad = "77", etype = "bidirectional" *) inout GPIO0,
    (* pad = "78", etype = "bidirectional" *) inout GPIO1,
    (* pad = "79", etype = "bidirectional" *) inout GPIO2,
    (* pad = "80", etype = "bidirectional" *) inout GPIO3,
    (* pad = "5", etype = "power_in", decouple = "required" *) inout IOVDD_5,
    (* pad = "15", etype = "power_in", decouple = "required" *) inout IOVDD_15,
    (* pad = "24", etype = "power_in", decouple = "required" *) inout IOVDD_24,
    (* pad = "29", etype = "power_in", decouple = "required" *) inout IOVDD_29,
    (* pad = "41", etype = "power_in", decouple = "required" *) inout IOVDD_41,
    (* pad = "50", etype = "power_in", decouple = "required" *) inout IOVDD_50,
    (* pad = "60", etype = "power_in", decouple = "required" *) inout IOVDD_60,
    (* pad = "76", etype = "power_in", decouple = "required" *) inout IOVDD_76,
    (* pad = "10", etype = "power_in", decouple = "required" *) inout DVDD_10,
    (* pad = "32", etype = "power_in", decouple = "required" *) inout DVDD_32,
    (* pad = "51", etype = "power_in", decouple = "required" *) inout DVDD_51,
    (* pad = "30", etype = "input" *) inout XIN,
    (* pad = "31", etype = "output" *) inout XOUT,
    (* pad = "33", etype = "input" *) inout SWCLK,
    (* pad = "34", etype = "bidirectional" *) inout SWDIO,
    (* pad = "35", etype = "input" *) inout RUN,
    (* pad = "59", etype = "power_in", decouple = "required" *) inout ADC_AVDD,
    (* pad = "61", etype = "power_in", decouple = "required" *) inout VREG_AVDD,
    (* pad = "62", etype = "power_in" *) inout VREG_PGND,
    (* pad = "63", etype = "power_out" *) inout VREG_LX,
    (* pad = "64", etype = "power_in", decouple = "required" *) inout VREG_VIN,
    (* pad = "65", etype = "input" *) inout VREG_FB,
    (* pad = "66", etype = "bidirectional" *) inout USB_DM,
    (* pad = "67", etype = "bidirectional" *) inout USB_DP,
    (* pad = "68", etype = "power_in", decouple = "required" *) inout USB_OTP_VDD,
    (* pad = "69", etype = "power_in", decouple = "required" *) inout QSPI_IOVDD,
    (* pad = "70", etype = "bidirectional" *) inout QSPI_SD3,
    (* pad = "71", etype = "output" *) inout QSPI_SCLK,
    (* pad = "72", etype = "bidirectional" *) inout QSPI_SD0,
    (* pad = "73", etype = "bidirectional" *) inout QSPI_SD2,
    (* pad = "74", etype = "bidirectional" *) inout QSPI_SD1,
    (* pad = "75", etype = "bidirectional" *) inout QSPI_SS,
    (* pad = "81", etype = "power_in" *) inout GND
);
endmodule

// Winbond W25Q128JV 16 MiB QSPI NOR, SOIC-8 208-mil (E1 5.23, H 7.90, L 0.65), JLCPCB Basic
(* footprint = "tsc_jlcpcb:SOIC-8_5.3x5.3mm_P1.27mm_C97521", mpn = "W25Q128JVSIQ", prefix = "U", property = "LCSC PN=C97521" *)
module W25Q128JVSIQ (
    (* pad = "1", etype = "input" *) inout CS_N,
    (* pad = "2", etype = "bidirectional" *) inout IO1,
    (* pad = "3", etype = "bidirectional" *) inout IO2,
    (* pad = "4", etype = "power_in" *) inout GND,
    (* pad = "5", etype = "bidirectional" *) inout IO0,
    (* pad = "6", etype = "input" *) inout CLK,
    (* pad = "7", etype = "bidirectional" *) inout IO3,
    (* pad = "8", etype = "power_in", decouple = "required" *) inout VCC
);
endmodule

// Nexperia 74LVC245APW octal transceiver, 5 V tolerant I/O at VCC=3.3 V, TSSOP-20 (SOT360-1)
(* footprint = "tsc_jlcpcb:TSSOP-20_4.4x6.5mm_P0.65mm_C6082", mpn = "74LVC245APW,118", prefix = "U", property = "LCSC PN=C6082" *)
module LVC245APW (
    (* pad = "1", etype = "input" *) inout DIR,
    (* pad = "2", etype = "bidirectional" *) inout A0,
    (* pad = "3", etype = "bidirectional" *) inout A1,
    (* pad = "4", etype = "bidirectional" *) inout A2,
    (* pad = "5", etype = "bidirectional" *) inout A3,
    (* pad = "6", etype = "bidirectional" *) inout A4,
    (* pad = "7", etype = "bidirectional" *) inout A5,
    (* pad = "8", etype = "bidirectional" *) inout A6,
    (* pad = "9", etype = "bidirectional" *) inout A7,
    (* pad = "10", etype = "power_in" *) inout GND,
    (* pad = "18", etype = "bidirectional" *) inout B0,
    (* pad = "17", etype = "bidirectional" *) inout B1,
    (* pad = "16", etype = "bidirectional" *) inout B2,
    (* pad = "15", etype = "bidirectional" *) inout B3,
    (* pad = "14", etype = "bidirectional" *) inout B4,
    (* pad = "13", etype = "bidirectional" *) inout B5,
    (* pad = "12", etype = "bidirectional" *) inout B6,
    (* pad = "11", etype = "bidirectional" *) inout B7,
    (* pad = "19", etype = "input" *) inout OE_N,
    (* pad = "20", etype = "power_in", decouple = "required" *) inout VCC
);
endmodule

// TI SN74CB3T3245 8-bit 5 V-tolerant bus switch, TSSOP-20 (PW)
(* footprint = "tsc_jlcpcb:TSSOP-20_4.4x6.5mm_P0.65mm_C15298", mpn = "SN74CB3T3245PWR", prefix = "U", property = "LCSC PN=C15298" *)
module CB3T3245PW (
    (* pad = "1", etype = "no_connect" *) inout NC,
    (* pad = "2", etype = "bidirectional" *) inout A1,
    (* pad = "3", etype = "bidirectional" *) inout A2,
    (* pad = "4", etype = "bidirectional" *) inout A3,
    (* pad = "5", etype = "bidirectional" *) inout A4,
    (* pad = "6", etype = "bidirectional" *) inout A5,
    (* pad = "7", etype = "bidirectional" *) inout A6,
    (* pad = "8", etype = "bidirectional" *) inout A7,
    (* pad = "9", etype = "bidirectional" *) inout A8,
    (* pad = "10", etype = "power_in" *) inout GND,
    (* pad = "18", etype = "bidirectional" *) inout B1,
    (* pad = "17", etype = "bidirectional" *) inout B2,
    (* pad = "16", etype = "bidirectional" *) inout B3,
    (* pad = "15", etype = "bidirectional" *) inout B4,
    (* pad = "14", etype = "bidirectional" *) inout B5,
    (* pad = "13", etype = "bidirectional" *) inout B6,
    (* pad = "12", etype = "bidirectional" *) inout B7,
    (* pad = "11", etype = "bidirectional" *) inout B8,
    (* pad = "19", etype = "input" *) inout OE_N,
    (* pad = "20", etype = "power_in", decouple = "required" *) inout VCC
);
endmodule

// TI SN74LVC1G07 open-drain buffer, SOT-23-5 (DBV)
(* footprint = "tsc_jlcpcb:SOT-23-5_C7829", mpn = "SN74LVC1G07DBVR", prefix = "U", property = "LCSC PN=C7829" *)
module LVC1G07 (
    (* pad = "1", etype = "no_connect" *) inout NC,
    (* pad = "2", etype = "input" *) inout A,
    (* pad = "3", etype = "power_in" *) inout GND,
    (* pad = "4", etype = "open_collector" *) inout Y,
    (* pad = "5", etype = "power_in", decouple = "required" *) inout VCC
);
endmodule

// TI SN74LVC1G125 3-state buffer, SOT-23-5 (DBV)
(* footprint = "tsc_jlcpcb:SOT-23-5_C23654", mpn = "SN74LVC1G125DBVR", prefix = "U", property = "LCSC PN=C23654" *)
module LVC1G125 (
    (* pad = "1", etype = "input" *) inout OE_N,
    (* pad = "2", etype = "input" *) inout A,
    (* pad = "3", etype = "power_in" *) inout GND,
    (* pad = "4", etype = "tri_state" *) inout Y,
    (* pad = "5", etype = "power_in", decouple = "required" *) inout VCC
);
endmodule

// Diodes AP2112K 3.3 V 600 mA LDO, SOT-25
(* footprint = "tsc_jlcpcb:SOT-23-5_C51118", mpn = "AP2112K-3.3TRG1", prefix = "U", property = "LCSC PN=C51118" *)
module AP2112K_3V3 (
    (* pad = "1", etype = "power_in", decouple = "required" *) inout VIN,
    (* pad = "2", etype = "power_in" *) inout GND,
    (* pad = "3", etype = "input" *) inout EN,
    (* pad = "4", etype = "no_connect" *) inout NC,
    (* pad = "5", etype = "power_out" *) inout VOUT
);
endmodule

// TI TPS7A2033 3.3 V 300 mA low-noise LDO, SOT-23-5 (DBV)
(* footprint = "tsc_jlcpcb:SOT-23-5_C2862740", mpn = "TPS7A2033PDBVR", prefix = "U", property = "LCSC PN=C2862740" *)
module TPS7A2033 (
    (* pad = "1", etype = "power_in", decouple = "required" *) inout IN,
    (* pad = "2", etype = "power_in" *) inout GND,
    (* pad = "3", etype = "input" *) inout EN,
    (* pad = "4", etype = "no_connect" *) inout NC,
    (* pad = "5", etype = "power_out" *) inout OUT
);
endmodule

// JSCJ B5819W 40 V 1 A Schottky, SOD-123, JLCPCB Basic. Pad 1 = cathode (KiCad Diode_* convention, same as kinema std D)
(* footprint = "Diode_SMD:D_SOD-123", mpn = "B5819W SL", prefix = "D", property = "LCSC PN=C8598", value = "B5819W" *)
module B5819W (
    (* pad = "1", etype = "passive" *) inout K,
    (* pad = "2", etype = "passive" *) inout A
);
endmodule

// Abracon ABM8-272-T3 12 MHz, CL 10 pF, ESR 50 ohm max (RP2350 recommended crystal)
(* footprint = "tsc_fc:Crystal_Abracon_ABM8_3.2x2.5mm", mpn = "ABM8-272-T3", prefix = "Y", property = "LCSC PN=C20625731", value = "12MHz" *)
module ABM8_272_T3 (
    (* pad = "1", etype = "passive" *) inout X1,
    (* pad = "2", etype = "passive" *) inout GND2,
    (* pad = "3", etype = "passive" *) inout X2,
    (* pad = "4", etype = "passive" *) inout GND4
);
endmodule

// Fenghua PIM201610-3R3MTS00 3.3 uH 2.0x1.6 molded inductor (Isat 2.0 A, Irms 1.5 A, 140 mOhm max),
// unmarked. The land also takes the RP2350 reference part, Abracon AOTA-B201610S3R3-101-T (C42411119,
// out of stock at LCSC/JLCPCB in 2026-12), whose polarity dot goes to pad 1 = RP2350 VREG_LX.
(* footprint = "tsc_fc:L_2.0x1.6mm_Molded_VREG", mpn = "PIM201610-3R3MTS00", prefix = "L", property = "LCSC PN=C5137211", value = "3.3uH" *)
module L2016_3U3 (
    (* pad = "1", etype = "passive" *) inout LX,
    (* pad = "2", etype = "passive" *) inout OUT
);
endmodule

// HRO TYPE-C-31-M-12 USB 2.0 Type-C receptacle (KiCad footprint drawn from the same HRO drawing)
(* footprint = "tsc_jlcpcb:USB_C_Receptacle_HRO_TYPE-C-31-M-12_FC_C165948", mpn = "TYPE-C-31-M-12", prefix = "J", property = "LCSC PN=C165948" *)
module USB_C_HRO_31M12 (
    (* pad = "A1", etype = "passive" *) inout GND_A1,
    (* pad = "A4", etype = "power_out" *) inout VBUS_A4,
    (* pad = "A5", etype = "bidirectional" *) inout CC1,
    (* pad = "A6", etype = "bidirectional" *) inout DP1,
    (* pad = "A7", etype = "bidirectional" *) inout DN1,
    (* pad = "A8", etype = "bidirectional" *) inout SBU1,
    (* pad = "A9", etype = "passive" *) inout VBUS_A9,
    (* pad = "A12", etype = "passive" *) inout GND_A12,
    (* pad = "B1", etype = "passive" *) inout GND_B1,
    (* pad = "B4", etype = "passive" *) inout VBUS_B4,
    (* pad = "B5", etype = "bidirectional" *) inout CC2,
    (* pad = "B6", etype = "bidirectional" *) inout DP2,
    (* pad = "B7", etype = "bidirectional" *) inout DN2,
    (* pad = "B8", etype = "bidirectional" *) inout SBU2,
    (* pad = "B9", etype = "passive" *) inout VBUS_B9,
    (* pad = "B12", etype = "passive" *) inout GND_B12,
    (* pad = "SH", etype = "passive" *) inout SHIELD
);
endmodule

// JST SH 3-pin side entry; Raspberry Pi Debug Probe order 1=SWCLK 2=GND 3=SWDIO
(* footprint = "Connector_JST:JST_SH_SM03B-SRSS-TB_1x03-1MP_P1.00mm_Horizontal", mpn = "SM03B-SRSS-TB(LF)(SN)", prefix = "J", property = "LCSC PN=C160403" *)
module JST_SH3_SWD (
    (* pad = "1", etype = "output" *) inout P1,
    (* pad = "2", etype = "passive" *) inout P2,
    (* pad = "3", etype = "bidirectional" *) inout P3,
    (* pad = "MP", etype = "passive" *) inout MP
);
endmodule

// XKB TS-1187A 5.1x5.1 mm tact switch, JLCPCB Basic (KiCad footprint matches XKB P.C.B LAYOUT exactly)
(* footprint = "Button_Switch_SMD:SW_Push_1P1T_XKB_TS-1187A", mpn = "TS-1187A-B-A-B", prefix = "SW", property = "LCSC PN=C318884" *)
module TS1187A (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout B
);
endmodule

// SHOU HAN PJ-320D 3.5 mm 4-contact jack. For a TRS line out tie A and D (sleeve region) to AGND
(* footprint = "tsc_jlcpcb:Jack_3.5mm_SHOUHAN_PJ-320D_Horizontal_C431535", mpn = "PJ-320D", prefix = "J", property = "LCSC PN=C431535" *)
module PJ320D (
    (* pad = "A", etype = "passive" *) inout A,
    (* pad = "B", etype = "passive" *) inout TIP,
    (* pad = "C", etype = "passive" *) inout RING,
    (* pad = "D", etype = "passive" *) inout D
);
endmodule

// Famicom 60-pin cartridge edge (PCB fingers, not a purchased part). Pin names per
// NESdev "Cartridge connector"; pins 1-30 are the label side (B.Cu here), 31-60 the
// component side (F.Cu). etype is seen from the cartridge: console-driven signals are
// outputs. Only one pin per paralleled supply carries the power etype.
(* footprint = "tsc_fc:Famicom_Cartridge_Edge_2x30_P2.54mm", prefix = "J" *)
module FC_EDGE (
    (* pad = "1", etype = "power_in" *) inout GND_1,
    (* pad = "2", etype = "output" *) inout CPU_A11,
    (* pad = "3", etype = "output" *) inout CPU_A10,
    (* pad = "4", etype = "output" *) inout CPU_A9,
    (* pad = "5", etype = "output" *) inout CPU_A8,
    (* pad = "6", etype = "output" *) inout CPU_A7,
    (* pad = "7", etype = "output" *) inout CPU_A6,
    (* pad = "8", etype = "output" *) inout CPU_A5,
    (* pad = "9", etype = "output" *) inout CPU_A4,
    (* pad = "10", etype = "output" *) inout CPU_A3,
    (* pad = "11", etype = "output" *) inout CPU_A2,
    (* pad = "12", etype = "output" *) inout CPU_A1,
    (* pad = "13", etype = "output" *) inout CPU_A0,
    (* pad = "14", etype = "output" *) inout CPU_RW,
    (* pad = "15", etype = "input" *) inout IRQ_N,
    (* pad = "16", etype = "passive" *) inout GND_16,
    (* pad = "17", etype = "output" *) inout PPU_RD_N,
    (* pad = "18", etype = "input" *) inout CIRAM_A10,
    (* pad = "19", etype = "output" *) inout PPU_A6,
    (* pad = "20", etype = "output" *) inout PPU_A5,
    (* pad = "21", etype = "output" *) inout PPU_A4,
    (* pad = "22", etype = "output" *) inout PPU_A3,
    (* pad = "23", etype = "output" *) inout PPU_A2,
    (* pad = "24", etype = "output" *) inout PPU_A1,
    (* pad = "25", etype = "output" *) inout PPU_A0,
    (* pad = "26", etype = "bidirectional" *) inout PPU_D0,
    (* pad = "27", etype = "bidirectional" *) inout PPU_D1,
    (* pad = "28", etype = "bidirectional" *) inout PPU_D2,
    (* pad = "29", etype = "bidirectional" *) inout PPU_D3,
    (* pad = "30", etype = "power_out" *) inout VCC5_30,
    (* pad = "31", etype = "passive" *) inout VCC5_31,
    (* pad = "32", etype = "output" *) inout M2,
    (* pad = "33", etype = "output" *) inout CPU_A12,
    (* pad = "34", etype = "output" *) inout CPU_A13,
    (* pad = "35", etype = "output" *) inout CPU_A14,
    (* pad = "36", etype = "bidirectional" *) inout CPU_D7,
    (* pad = "37", etype = "bidirectional" *) inout CPU_D6,
    (* pad = "38", etype = "bidirectional" *) inout CPU_D5,
    (* pad = "39", etype = "bidirectional" *) inout CPU_D4,
    (* pad = "40", etype = "bidirectional" *) inout CPU_D3,
    (* pad = "41", etype = "bidirectional" *) inout CPU_D2,
    (* pad = "42", etype = "bidirectional" *) inout CPU_D1,
    (* pad = "43", etype = "bidirectional" *) inout CPU_D0,
    (* pad = "44", etype = "output" *) inout ROMSEL_N,
    (* pad = "45", etype = "output" *) inout AUDIO_IN,
    (* pad = "46", etype = "input" *) inout AUDIO_OUT,
    (* pad = "47", etype = "output" *) inout PPU_WR_N,
    (* pad = "48", etype = "input" *) inout CIRAM_CE_N,
    (* pad = "49", etype = "output" *) inout PPU_A13_N,
    (* pad = "50", etype = "output" *) inout PPU_A7,
    (* pad = "51", etype = "output" *) inout PPU_A8,
    (* pad = "52", etype = "output" *) inout PPU_A9,
    (* pad = "53", etype = "output" *) inout PPU_A10,
    (* pad = "54", etype = "output" *) inout PPU_A11,
    (* pad = "55", etype = "output" *) inout PPU_A12,
    (* pad = "56", etype = "output" *) inout PPU_A13,
    (* pad = "57", etype = "bidirectional" *) inout PPU_D7,
    (* pad = "58", etype = "bidirectional" *) inout PPU_D6,
    (* pad = "59", etype = "bidirectional" *) inout PPU_D5,
    (* pad = "60", etype = "bidirectional" *) inout PPU_D4
);
endmodule

// Cypress (Infineon) CY62148ELL 512K x 8 SRAM, 4.5-5.5 V, 45 ns, VIH 2.2 V,
// 32-pin TSOP II 400 mil (datasheet 38-05442 Rev. *S, Figure 1 and 51-85095), CHR-RAM
(* footprint = "tsc_jlcpcb:TSOP-II-32_21.0x10.2mm_P1.27mm_C2952831", mpn = "CY62148ELL-45ZSXIT", prefix = "U", property = "LCSC PN=C2952831" *)
module CY62148E (
    (* pad = "1", etype = "input" *) inout A17,
    (* pad = "2", etype = "input" *) inout A16,
    (* pad = "3", etype = "input" *) inout A14,
    (* pad = "4", etype = "input" *) inout A12,
    (* pad = "5", etype = "input" *) inout A7,
    (* pad = "6", etype = "input" *) inout A6,
    (* pad = "7", etype = "input" *) inout A5,
    (* pad = "8", etype = "input" *) inout A4,
    (* pad = "9", etype = "input" *) inout A3,
    (* pad = "10", etype = "input" *) inout A2,
    (* pad = "11", etype = "input" *) inout A1,
    (* pad = "12", etype = "input" *) inout A0,
    (* pad = "13", etype = "bidirectional" *) inout IO0,
    (* pad = "14", etype = "bidirectional" *) inout IO1,
    (* pad = "15", etype = "bidirectional" *) inout IO2,
    (* pad = "16", etype = "power_in" *) inout VSS,
    (* pad = "17", etype = "bidirectional" *) inout IO3,
    (* pad = "18", etype = "bidirectional" *) inout IO4,
    (* pad = "19", etype = "bidirectional" *) inout IO5,
    (* pad = "20", etype = "bidirectional" *) inout IO6,
    (* pad = "21", etype = "bidirectional" *) inout IO7,
    (* pad = "22", etype = "input" *) inout CE_N,
    (* pad = "23", etype = "input" *) inout A10,
    (* pad = "24", etype = "input" *) inout OE_N,
    (* pad = "25", etype = "input" *) inout A11,
    (* pad = "26", etype = "input" *) inout A9,
    (* pad = "27", etype = "input" *) inout A8,
    (* pad = "28", etype = "input" *) inout A13,
    (* pad = "29", etype = "input" *) inout WE_N,
    (* pad = "30", etype = "input" *) inout A18,
    (* pad = "31", etype = "input" *) inout A15,
    (* pad = "32", etype = "power_in", decouple = "required" *) inout VCC
);
endmodule

// TI TLV9061 10 MHz rail-to-rail op amp, 1.8-5.5 V, SOT-23-5 (DBV)
(* footprint = "tsc_jlcpcb:SOT-23-5_C398358", mpn = "TLV9061IDBVR", prefix = "U", property = "LCSC PN=C398358" *)
module TLV9061 (
    (* pad = "1", etype = "output" *) inout OUT,
    (* pad = "2", etype = "power_in" *) inout VM,
    (* pad = "3", etype = "input" *) inout INP,
    (* pad = "4", etype = "input" *) inout INN,
    (* pad = "5", etype = "power_in", decouple = "required" *) inout VP
);
endmodule

// 3-pad solder jumper, open (no assembled part)
(* footprint = "Jumper:SolderJumper-3_P1.3mm_Open_RoundedPad1.0x1.5mm", prefix = "JP", value = "JP" *)
module JUMPER3_OPEN (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout C,
    (* pad = "3", etype = "passive" *) inout B
);
endmodule

// UNI-ROYAL 100R 1% 0603, JLCPCB Basic
(* footprint = "Resistor_SMD:R_0603_1608Metric", mpn = "0603WAF1000T5E", prefix = "R", property = "LCSC PN=C22775", value = "100" *)
module R0603_100R (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout B
);
endmodule

// UNI-ROYAL 15k 1% 0603, JLCPCB Basic
(* footprint = "Resistor_SMD:R_0603_1608Metric", mpn = "0603WAF1502T5E", prefix = "R", property = "LCSC PN=C22809", value = "15k" *)
module R0603_15K (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout B
);
endmodule

// UNI-ROYAL 27R 1% 0603, JLCPCB Extended
(* footprint = "Resistor_SMD:R_0603_1608Metric", mpn = "0603WAF270JT5E", prefix = "R", property = "LCSC PN=C25190", value = "27" *)
module R0603_27R (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout B
);
endmodule

// UNI-ROYAL 33R 1% 0603, JLCPCB Basic
(* footprint = "Resistor_SMD:R_0603_1608Metric", mpn = "0603WAF330JT5E", prefix = "R", property = "LCSC PN=C23140", value = "33" *)
module R0603_33R (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout B
);
endmodule

// UNI-ROYAL 150R 1% 0603, JLCPCB Basic
(* footprint = "Resistor_SMD:R_0603_1608Metric", mpn = "0603WAF1500T5E", prefix = "R", property = "LCSC PN=C22808", value = "150" *)
module R0603_150R (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout B
);
endmodule

// UNI-ROYAL 220R 1% 0603, JLCPCB Basic
(* footprint = "Resistor_SMD:R_0603_1608Metric", mpn = "0603WAF2200T5E", prefix = "R", property = "LCSC PN=C22962", value = "220" *)
module R0603_220R (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout B
);
endmodule

// UNI-ROYAL 4D03 4 x 1k concave-terminal array (0603x4, 3.2 x 1.6), JLCPCB Basic
(* footprint = "Resistor_SMD:R_Array_Concave_4x0603", mpn = "4D03WGJ0102T5E", prefix = "RN", property = "LCSC PN=C20197", value = "4x1k" *)
module RN4_1K (
    (* pad = "1", etype = "passive" *) inout A1,
    (* pad = "2", etype = "passive" *) inout A2,
    (* pad = "3", etype = "passive" *) inout A3,
    (* pad = "4", etype = "passive" *) inout A4,
    (* pad = "5", etype = "passive" *) inout B4,
    (* pad = "6", etype = "passive" *) inout B3,
    (* pad = "7", etype = "passive" *) inout B2,
    (* pad = "8", etype = "passive" *) inout B1
);
endmodule

// UNI-ROYAL 4D03 4 x 10k concave-terminal array (0603x4, 3.2 x 1.6), JLCPCB Basic
(* footprint = "Resistor_SMD:R_Array_Concave_4x0603", mpn = "4D03WGJ0103T5E", prefix = "RN", property = "LCSC PN=C29718", value = "4x10k" *)
module RN4_10K (
    (* pad = "1", etype = "passive" *) inout A1,
    (* pad = "2", etype = "passive" *) inout A2,
    (* pad = "3", etype = "passive" *) inout A3,
    (* pad = "4", etype = "passive" *) inout A4,
    (* pad = "5", etype = "passive" *) inout B4,
    (* pad = "6", etype = "passive" *) inout B3,
    (* pad = "7", etype = "passive" *) inout B2,
    (* pad = "8", etype = "passive" *) inout B1
);
endmodule

// UNI-ROYAL 0R 0603, JLCPCB Basic
(* footprint = "Resistor_SMD:R_0603_1608Metric", mpn = "0603WAF0000T5E", prefix = "R", property = "LCSC PN=C21189", value = "0" *)
module R0603_0R (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout B
);
endmodule

// UNI-ROYAL 1K 1% 0603, JLCPCB Basic
(* footprint = "Resistor_SMD:R_0603_1608Metric", mpn = "0603WAF1001T5E", prefix = "R", property = "LCSC PN=C21190", value = "1k" *)
module R0603_1K (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout B
);
endmodule

// UNI-ROYAL 5K1 1% 0603, JLCPCB Basic
(* footprint = "Resistor_SMD:R_0603_1608Metric", mpn = "0603WAF5101T5E", prefix = "R", property = "LCSC PN=C23186", value = "5.1k" *)
module R0603_5K1 (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout B
);
endmodule

// UNI-ROYAL 10K 1% 0603, JLCPCB Basic
(* footprint = "Resistor_SMD:R_0603_1608Metric", mpn = "0603WAF1002T5E", prefix = "R", property = "LCSC PN=C25804", value = "10k" *)
module R0603_10K (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout B
);
endmodule

// UNI-ROYAL 47K 1% 0603, JLCPCB Basic
(* footprint = "Resistor_SMD:R_0603_1608Metric", mpn = "0603WAF4702T5E", prefix = "R", property = "LCSC PN=C25819", value = "47k" *)
module R0603_47K (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout B
);
endmodule

// 15 pF C0G 50 V 0603, Basic
(* footprint = "Capacitor_SMD:C_0603_1608Metric", mpn = "CL10C150JB8NNNC", prefix = "C", property = "LCSC PN=C1644", value = "15p C0G" *)
module C0603_15P (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout B
);
endmodule

// 6.8 nF C0G 50 V 0603 (Murata), Extended, LPF stage 2
(* footprint = "Capacitor_SMD:C_0603_1608Metric", mpn = "GRM1885C1H682JA01D", prefix = "C", property = "LCSC PN=C162241", value = "6.8n C0G" *)
module C0603_6N8_C0G (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout B
);
endmodule

// 100 nF X7R 50 V 0603, Basic
(* footprint = "Capacitor_SMD:C_0603_1608Metric", mpn = "CC0603KRX7R9BB104", prefix = "C", property = "LCSC PN=C14663", value = "100n" *)
module C0603_100N (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout B
);
endmodule

// 1 uF X5R 50 V 0603, Basic
(* footprint = "Capacitor_SMD:C_0603_1608Metric", mpn = "CL10A105KB8NNNC", prefix = "C", property = "LCSC PN=C15849", value = "1u" *)
module C0603_1U (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout B
);
endmodule

// 4.7 uF X5R 16 V 0603, Basic
(* footprint = "Capacitor_SMD:C_0603_1608Metric", mpn = "CL10A475KO8NNNC", prefix = "C", property = "LCSC PN=C19666", value = "4.7u" *)
module C0603_4U7 (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout B
);
endmodule

// 12 nF C0G 50 V 0805 (Murata), Extended, LPF stage 1
(* footprint = "Capacitor_SMD:C_0805_2012Metric", mpn = "GRM2195C1H123JA01D", prefix = "C", property = "LCSC PN=C97906", value = "12n C0G" *)
module C0805_12N_C0G (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout B
);
endmodule

// 10 uF X5R 25 V 0805, Basic
(* footprint = "Capacitor_SMD:C_0805_2012Metric", mpn = "CL21A106KAYNNNE", prefix = "C", property = "LCSC PN=C15850", value = "10u" *)
module C0805_10U (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout B
);
endmodule

// Bare copper test pad (no assembled part)
(* footprint = "TestPoint:TestPoint_Pad_D1.0mm", prefix = "TP", value = "TP" *)
module TESTPAD (
    (* pad = "1", etype = "passive" *) inout P
);
endmodule

// Net tie joining the analog ground pour to digital ground at one point (no assembled part)
(* footprint = "NetTie:NetTie-2_SMD_Pad2.0mm", prefix = "NT", value = "NetTie" *)
module NETTIE2 (
    (* pad = "1", etype = "passive" *) inout A,
    (* pad = "2", etype = "passive" *) inout B
);
endmodule

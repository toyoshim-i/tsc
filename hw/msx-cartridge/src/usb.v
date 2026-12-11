// USB-C receptacle, USB 2.0 FS device (UF2 flashing via BOOTSEL).
// Both D+/D- pairs are shorted at the connector; CC1/CC2 get 5.1 kOhm Rd.
module usb (
    (* etype = "power_out" *) inout VBUS,
    (* etype = "bidirectional" *) inout USB_D_P,
    (* etype = "bidirectional" *) inout USB_D_N,
    (* etype = "power_in" *) inout GND
);
    wire CC1;
    wire CC2;

    USB_C_HRO_31M12 J_USB (
        .GND_A1(GND),
        .VBUS_A4(VBUS),
        .CC1(CC1),
        .DP1(USB_D_P),
        .DN1(USB_D_N),
        .SBU1(),
        .VBUS_A9(VBUS),
        .GND_A12(GND),
        .GND_B1(GND),
        .VBUS_B4(VBUS),
        .CC2(CC2),
        .DP2(USB_D_P),
        .DN2(USB_D_N),
        .SBU2(),
        .VBUS_B9(VBUS),
        .GND_B12(GND),
        .SHIELD(GND)
    );
    R0603_5K1 R_CC1 (
        .A(CC1),
        .B(GND)
    );
    R0603_5K1 R_CC2 (
        .A(CC2),
        .B(GND)
    );
endmodule

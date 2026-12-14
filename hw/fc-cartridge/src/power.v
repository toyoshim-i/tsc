// Power: Famicom +5V and USB VBUS diode-ORed into V5_IN, then three 3.3 V LDOs.
// V3_D (AP2112K) feeds all digital logic; V3_A and V3_M (TPS7A2033) feed only
// the PWM re-clock buffers: V3_A the line-out L/R channels on AGND_J, V3_M the
// mono channel on AGND. Each analog LDO and its output bulk capacitor sit on
// its analog ground; the input capacitors return to GND with the 5 V side.
module power (
    (* etype = "power_in" *) inout FC_5V,
    (* etype = "power_in" *) inout VBUS,
    (* etype = "power_out" *) inout V3_D,
    (* etype = "power_out" *) inout V3_A,
    (* etype = "power_out" *) inout V3_M,
    (* etype = "power_in" *) inout GND,
    (* etype = "power_in" *) inout AGND,
    (* etype = "power_in" *) inout AGND_J
);
    (* current = "300mA", netclass = "Power5V" *)
    wire V5_IN;
    (* nearby *)
    wire v5_in_u_ldo_d_vin;
    wire U_LDO_D_VIN;
    wire C_LDO_D_IN_A;
    (* nearby *)
    wire v5_in_u_ldo_a_in;
    wire U_LDO_A_IN;
    wire C_LDO_A_IN_A;
    (* nearby *)
    wire v5_in_u_ldo_m_in;
    wire U_LDO_M_IN;
    wire C_LDO_M_IN_A;

    join j_v5_in_u_ldo_d_vin (.P(V5_IN), .C(v5_in_u_ldo_d_vin));
    join j_U_LDO_D_VIN (.P(v5_in_u_ldo_d_vin), .C(U_LDO_D_VIN));
    join j_C_LDO_D_IN_A (.P(v5_in_u_ldo_d_vin), .C(C_LDO_D_IN_A));
    join j_v5_in_u_ldo_a_in (.P(V5_IN), .C(v5_in_u_ldo_a_in));
    join j_U_LDO_A_IN (.P(v5_in_u_ldo_a_in), .C(U_LDO_A_IN));
    join j_C_LDO_A_IN_A (.P(v5_in_u_ldo_a_in), .C(C_LDO_A_IN_A));
    join j_v5_in_u_ldo_m_in (.P(V5_IN), .C(v5_in_u_ldo_m_in));
    join j_U_LDO_M_IN (.P(v5_in_u_ldo_m_in), .C(U_LDO_M_IN));
    join j_C_LDO_M_IN_A (.P(v5_in_u_ldo_m_in), .C(C_LDO_M_IN_A));
    // Diode-OR: either source can power the board without back-feeding the other
    B5819W D_FC (
        .K(V5_IN),
        .A(FC_5V)
    );
    B5819W D_USB (
        .K(V5_IN),
        .A(VBUS)
    );
    C0805_10U C_5V (
        .A(V5_IN),
        .B(GND)
    );
    C0603_1U C_LDO_D_IN (
        .A(C_LDO_D_IN_A),
        .B(GND)
    );
    AP2112K_3V3 U_LDO_D (
        .VIN(U_LDO_D_VIN),
        .GND(GND),
        .EN(V5_IN),
        .NC(),
        .VOUT(V3_D)
    );
    C0805_10U C_3V3_D (
        .A(V3_D),
        .B(GND)
    );
    C0603_1U C_LDO_A_IN (
        .A(C_LDO_A_IN_A),
        .B(GND)
    );
    TPS7A2033 U_LDO_A (
        .IN(U_LDO_A_IN),
        .GND(AGND_J),
        .EN(V5_IN),
        .NC(),
        .OUT(V3_A)
    );
    C0805_10U C_3V3_A (
        .A(V3_A),
        .B(AGND_J)
    );
    C0603_1U C_LDO_M_IN (
        .A(C_LDO_M_IN_A),
        .B(GND)
    );
    TPS7A2033 U_LDO_M (
        .IN(U_LDO_M_IN),
        .GND(AGND),
        .EN(V5_IN),
        .NC(),
        .OUT(V3_M)
    );
    C0805_10U C_3V3_M (
        .A(V3_M),
        .B(AGND)
    );
endmodule

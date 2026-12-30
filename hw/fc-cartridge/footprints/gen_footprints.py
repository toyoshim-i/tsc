#!/usr/bin/env python3
"""Generate the tsc_fc KiCad footprint library from datasheet dimensions.

Every footprint here is derived from the manufacturer drawing cited in its
descr. Re-run after editing: python3 gen_footprints.py
Output: tsc_fc.pretty/*.kicad_mod (next to this script).
"""

from pathlib import Path

OUT = Path(__file__).resolve().parent / "tsc_fc.pretty"


def f(v):
    s = f"{v:.4f}".rstrip("0").rstrip(".")
    return "0" if s in ("-0", "") else s


class Fp:
    def __init__(self, name, descr, tags, attr="smd"):
        self.name, self.descr, self.tags, self.attr = name, descr, tags, attr
        self.items = []

    def line(self, x1, y1, x2, y2, layer, w=0.12):
        self.items.append(
            f'\t(fp_line (start {f(x1)} {f(y1)}) (end {f(x2)} {f(y2)}) '
            f'(stroke (width {f(w)}) (type solid)) (layer "{layer}"))'
        )

    def rect(self, x1, y1, x2, y2, layer, w=0.12):
        self.line(x1, y1, x2, y1, layer, w)
        self.line(x2, y1, x2, y2, layer, w)
        self.line(x2, y2, x1, y2, layer, w)
        self.line(x1, y2, x1, y1, layer, w)

    def circle(self, x, y, r, layer, w=0.12, fill=False):
        self.items.append(
            f'\t(fp_circle (center {f(x)} {f(y)}) (end {f(x + r)} {f(y)}) '
            f'(stroke (width {f(w)}) (type solid)) (fill {"yes" if fill else "no"}) (layer "{layer}"))'
        )

    def text(self, kind, value, x, y, layer, hide=False):
        h = " (hide yes)" if hide else ""
        self.items.append(
            f'\t(fp_text {kind} "{value}" (at {f(x)} {f(y)}) (layer "{layer}"){h}\n'
            f'\t\t(effects (font (size 1 1) (thickness 0.15))))'
        )

    def smd(self, num, x, y, w, h, shape="roundrect", layers=None, rot=0):
        layers = layers or '"F.Cu" "F.Paste" "F.Mask"'
        rr = " (roundrect_rratio 0.25)" if shape == "roundrect" else ""
        at = f"{f(x)} {f(y)}" + (f" {f(rot)}" if rot else "")
        self.items.append(
            f'\t(pad "{num}" smd {shape} (at {at}) (size {f(w)} {f(h)}) (layers {layers}){rr})'
        )

    def npth(self, x, y, d):
        self.items.append(
            f'\t(pad "" np_thru_hole circle (at {f(x)} {f(y)}) (size {f(d)} {f(d)}) '
            f'(drill {f(d)}) (layers "*.Cu" "*.Mask"))'
        )

    def via_pad(self, num, x, y, drill, size):
        self.items.append(
            f'\t(pad "{num}" thru_hole circle (at {f(x)} {f(y)}) (size {f(size)} {f(size)}) '
            f'(drill {f(drill)}) (layers "*.Cu") (zone_connect 2))'
        )

    def paste(self, num, x, y, w, h):
        # Paste-only aperture carrying the EP number, for windowed exposed pads.
        self.items.append(
            f'\t(pad "{num}" smd roundrect (at {f(x)} {f(y)}) (size {f(w)} {f(h)}) '
            f'(layers "F.Paste") (roundrect_rratio 0.25))'
        )

    def write(self):
        body = "\n".join(self.items)
        attr = f"\t(attr {self.attr})\n" if self.attr else ""
        s = (
            f'(footprint "{self.name}"\n'
            f'\t(version 20241229)\n'
            f'\t(generator "tsc_gen_footprints")\n'
            f'\t(layer "F.Cu")\n'
            f'\t(descr "{self.descr}")\n'
            f'\t(tags "{self.tags}")\n'
            f'{attr}{body}\n)\n'
        )
        (OUT / f"{self.name}.kicad_mod").write_text(s)


def rp2350b_qfn80():
    # RP2350 Datasheet, Figure 150 "Recommended PCB Footprint for the RP2350
    # QFN-80 package": pads 0.78 x 0.22 at 0.40 pitch, 10.573 outer / 9.013
    # inner span, 3.40 x 3.40 exposed pad. EP is the only GND of the device.
    fp = Fp(
        "RP2350B_QFN-80_10x10mm_P0.4mm_EP3.4mm",
        "Raspberry Pi RP2350B QFN-80 10x10mm, land pattern per RP2350 Datasheet Figure 150 "
        "- lands 0.78x0.22 at 0.40 pitch, outer 10.573, inner 9.013, EP 3.40 - LCSC C42415655",
        "RP2350B QFN-80",
    )
    c = (10.573 + 9.013) / 4  # pad centre distance from origin
    pl, pw = 0.78, 0.22
    first = 19 * 0.4 / 2
    for i in range(20):
        o = -first + i * 0.4
        fp.smd(str(1 + i), -c, o, pl, pw)            # left, top -> bottom
        fp.smd(str(21 + i), o, c, pw, pl)            # bottom, left -> right
        fp.smd(str(41 + i), c, -o, pl, pw)           # right, bottom -> top
        fp.smd(str(61 + i), -o, -c, pw, pl)          # top, right -> left
    ep = 3.4
    fp.smd("81", 0, 0, ep, ep, shape="rect", layers='"F.Cu" "F.Mask"')
    for sx in (-1, 1):                               # 2x2 paste windows, ~50 % cover
        for sy in (-1, 1):
            fp.paste("81", sx * 0.9, sy * 0.9, 1.2, 1.2)
    # GND vias sit in the 0.6 mm cross-shaped gap between paste windows.
    for x, y in ((0, 0), (0, -1.2), (0, 1.2), (-1.2, 0), (1.2, 0)):
        fp.via_pad("81", x, y, 0.3, 0.5)
    b = 5.0
    fp.rect(-b, -b, b, b, "F.Fab", 0.1)
    s = 5.11
    for sx, sy in ((-1, -1), (1, -1), (1, 1), (-1, 1)):
        fp.line(sx * s, sy * s, sx * s, sy * 4.1, "F.SilkS")
        fp.line(sx * s, sy * s, sx * 4.1, sy * s, "F.SilkS")
    fp.circle(-5.6, -4.6, 0.15, "F.SilkS", 0.3, fill=True)
    fp.rect(-5.6, -5.6, 5.6, 5.6, "F.CrtYd", 0.05)
    fp.text("reference", "REF**", 0, -6.4, "F.SilkS")
    fp.text("value", "RP2350B", 0, 6.4, "F.Fab")
    fp.write()


def abm8_crystal():
    # Abracon ABM8-272-T3 drawing #456603 p.2: lands 1.4 x 1.1, 0.8 gap in X,
    # 1.6 centre pitch in Y (matches the 0.9 mm package terminals on 2.5 mm body).
    # Pins 1 & 3 = crystal, 2 & 4 = case/GND. Numbered CCW from bottom-left.
    fp = Fp(
        "Crystal_Abracon_ABM8_3.2x2.5mm",
        "Abracon ABM8 3.2x2.5mm SMD crystal, land per ABM8-272-T3 drawing 456603 "
        "- 1.4x1.1 lands, 0.8 X gap, 1.6 Y pitch - LCSC C20625731",
        "crystal ABM8 3225",
    )
    for n, (x, y) in enumerate(((-1.1, 0.8), (1.1, 0.8), (1.1, -0.8), (-1.1, -0.8)), 1):
        fp.smd(str(n), x, y, 1.4, 1.1)
    fp.rect(-1.6, -1.25, 1.6, 1.25, "F.Fab", 0.1)
    fp.line(-2.0, 1.55, 2.0, 1.55, "F.SilkS")
    fp.line(-2.0, 1.55, -2.0, 0.0, "F.SilkS")
    fp.rect(-2.1, -1.65, 2.1, 1.65, "F.CrtYd", 0.05)
    fp.text("reference", "REF**", 0, -2.4, "F.SilkS")
    fp.text("value", "12MHz", 0, 2.4, "F.Fab")
    fp.write()


def vreg_inductor():
    # Common land for two 2.0x1.6 molded parts with bottom terminals:
    #   Fenghua PIM201610 (p.3): 0.70 terminals, 0.60 gap; land 0.85 x 1.80, 0.50 gap
    #   Abracon AOTA-B201610 (p.4): 0.60 terminals, 0.80 gap; land 1.00 x 1.60, 1.00 gap
    # Outer edges as Abracon, inner gap reduced to 0.70. Pad 1 = Abracon's white
    # dot: connect to VREG_LX per Hardware design with RP2350 section 2.1.
    fp = Fp(
        "L_2.0x1.6mm_Molded_VREG",
        "2.0x1.6mm molded inductor, common land for Fenghua PIM201610 and Abracon AOTA-B201610 "
        "(pad 1 = polarity dot), 1.15x1.6 lands, 0.7 gap",
        "inductor 0806 2016 RP2350 VREG",
    )
    fp.smd("1", -0.925, 0, 1.15, 1.6)
    fp.smd("2", 0.925, 0, 1.15, 1.6)
    fp.rect(-1.0, -0.8, 1.0, 0.8, "F.Fab", 0.1)
    fp.circle(-0.55, -0.35, 0.12, "F.Fab", 0.1, fill=True)
    fp.circle(-1.9, -1.1, 0.12, "F.SilkS", 0.24, fill=True)
    fp.rect(-1.75, -1.05, 1.75, 1.05, "F.CrtYd", 0.05)
    fp.text("reference", "REF**", 0, -1.9, "F.SilkS")
    fp.text("value", "3.3uH", 0, 1.9, "F.Fab")
    fp.write()


def pj320d_jack():
    # SHOU HAN PJ-320D (LCSC C431535) drawing, "P.C.B LAYOUT": from the jack
    # face, pads D/C/B at 3.30/6.30/10.30 on the top row, A at 11.40 on the
    # bottom row, 1.50 x 1.60 lands, 9.30 overall row span, two 1.00 holes
    # 7.00 apart, 1.65 from the face. Hole Y is undimensioned; placed on the
    # row midline (as in KiCad's PJ320D footprints). Origin = hole midpoint.
    # Contact order from the face: D (R2), C (R1), B (tip, deepest), A (sleeve).
    fp = Fp(
        "Jack_3.5mm_SHOUHAN_PJ-320D_Horizontal",
        "SHOU HAN PJ-320D 3.5mm SMD jack, land per manufacturer P.C.B LAYOUT "
        "- 1.5x1.6 lands, D/C/B at 3.3/6.3/10.3 and A at 11.4 from face, 2x d1.0 holes 7.0 apart - "
        "LCSC C431535. Tip=B, Ring=C, D and A are sleeve-side contacts",
        "audio jack 3.5mm PJ-320D",
    )
    x0, y0 = 5.15, 4.65
    for name, x, y in (("D", 3.30, 0.8), ("C", 6.30, 0.8), ("B", 10.30, 0.8), ("A", 11.40, 8.5)):
        fp.smd(name, x - x0, y - y0, 1.5, 1.6, shape="rect")
    fp.npth(1.65 - x0, 0, 1.0)
    fp.npth(8.65 - x0, 0, 1.0)
    fp.rect(-x0, -3.05, 11.4 - x0, 3.05, "F.Fab", 0.1)       # body 11.4 x 6.1
    fp.rect(-x0 - 2.0, -2.5, -x0, 2.5, "F.Fab", 0.1)         # nose 2.0 x d5.0
    fp.line(-x0 - 2.0, 3.6, -x0 - 2.0, -3.6, "Dwgs.User", 0.1)
    fp.text("user", "board edge", -x0 - 2.0, -5.6, "Dwgs.User")
    fp.rect(-x0 - 2.3, -4.95, 11.4 - x0 + 0.5, 4.95, "F.CrtYd", 0.05)
    fp.line(-x0 + 0.2, -3.15, 2.3 - x0, -3.15, "F.SilkS")
    fp.line(-x0 + 0.2, 3.15, 10.4 - x0, 3.15, "F.SilkS")
    fp.text("reference", "REF**", 0, -5.6, "F.SilkS")
    fp.text("value", "PJ-320D", 0, 5.6, "F.Fab")
    fp.write()


def fc_edge():
    # Famicom 60-pin card edge, NESdev "Famicom cartridge dimensions"
    # (HVC-TGROM-01): 2.54 mm pitch, 30 contacts per side, 1.2 mm board.
    # Component side = F.Cu = pins 31-60: Nintendo boards carry their parts
    # on the side away from the label, and pins 1-30 face the label. Seen
    # from F.Cu pin 31 is at the right end and pin 60 at the left; pin n on
    # B.Cu lies behind pin n+30. Signal pads 1.6 x 5.7, outer power pads
    # 2.6 x 6.7 (1, 30, 31), tops 3.0 below the top of the 10.7 mm tongue.
    # Origin: board centre, top of the tongue (y down to the finger edge).
    fp = Fp(
        "Famicom_Cartridge_Edge_2x30_P2.54mm",
        "Famicom cartridge edge, 60 contacts, 30 per side, 2.54mm pitch, pins 31-60 on F.Cu "
        "(component side), 1-30 on B.Cu (label side), tongue 78.4x10.7mm, 1.2mm board. "
        "Order ENIG + gold fingers + 30 deg bevel",
        "Famicom cartridge edge card",
        attr="allow_soldermask_bridges",
    )
    for pin in range(1, 61):
        k = (pin - 1) % 30                      # 0 = right end seen from F.Cu
        side = "F" if pin > 30 else "B"
        if pin in (1, 30, 31):
            x, y, w, h = (37.33 if k == 0 else -37.33), 6.35, 2.6, 6.7
        else:
            x, y, w, h = 36.83 - 2.54 * k, 5.85, 1.6, 5.7
        fp.smd(str(pin), x, y, w, h, shape="rect", layers=f'"{side}.Cu" "{side}.Mask"')
    for side in "FB":                           # no solder mask between fingers
        for a, b in ((-39.2, 39.2),):
            fp.items.append(f'\t(fp_rect (start {f(a)} 4) (end {f(b)} 10.7) (stroke (width 0) (type solid)) '
                            f'(fill yes) (layer "{side}.Mask"))')
        fp.rect(-39.2, 0.2, 39.2, 10.7, f"{side}.CrtYd", 0.05)
    fp.text("user", "60", -36.83, 1.9, "F.SilkS")
    fp.text("user", "31", 36.6, 1.9, "F.SilkS")
    fp.text("reference", "REF**", 0, -1.0, "F.SilkS", hide=True)
    fp.text("value", "FC_SLOT", 0, 1.5, "F.Fab")
    fp.write()


def swd_pads():
    # 3-pad SMD testpad row for SWD (placed on B.Cu / non-component side):
    # 2.0 x 2.5 mm bare copper pads at 2.54 mm pitch, no paste, excluded from BOM/POS.
    # Order matches Raspberry Pi Debug Probe: 1=SWCLK, 2=GND, 3=SWDIO.
    fp = Fp(
        "SWD_Pads_3x1_P2.54mm",
        "3-pad SMD SWD test pads (2.0x2.5 mm, 2.54 mm pitch, no paste) for non-component side: 1=SWCLK, 2=GND, 3=SWDIO",
        "SWD testpad 2.54mm",
        attr="smd exclude_from_pos_files exclude_from_bom",
    )
    for idx, (x, label) in enumerate(((-2.54, "SWCLK"), (0.0, "GND"), (2.54, "SWDIO")), 1):
        fp.smd(str(idx), x, 0.0, 2.0, 2.5, shape="roundrect", layers='"F.Cu" "F.Mask"')
        fp.items.append(
            f'\t(fp_text user "{label}" (at {f(x)} -3.3 90) (layer "F.SilkS")\n'
            f'\t\t(effects (font (size 0.8 0.8) (thickness 0.15))))'
        )
    fp.rect(-3.8, -5.2, 3.8, 1.5, "F.CrtYd", 0.05)
    fp.text("reference", "REF**", 0, 2.2, "F.SilkS", hide=True)
    fp.text("value", "SWD", 0, 2.2, "F.Fab")
    fp.write()


if __name__ == "__main__":
    OUT.mkdir(exist_ok=True)
    rp2350b_qfn80()
    abm8_crystal()
    vreg_inductor()
    pj320d_jack()
    fc_edge()
    swd_pads()
    print("wrote", sorted(p.name for p in OUT.iterdir()))

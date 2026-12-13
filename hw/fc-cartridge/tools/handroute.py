"""Hand-drawn critical routes, written into board.kicad_pcb as fixed copper
before tools/maze.py routes the rest.

    python3 tools/handroute.py [board.kicad_pcb]

Coordinates are those of the MSX board (RP2350B at (36, 36)); apply() shifts
them by placement.MCU_DU. Re-running replaces the copper written here.

QSPI (U4 flash, rot 0, right column facing the RP2350B QSPI pins):
  * SD3/SCLK/SD0 leave pads 7/6/5 inward, run a hairpin under the flash body
    to gain length, and exit between pads 8-7 / 7-6 / 6-5 straight to the MCU.
  * SS/SD1/SD2 (pads 1/2/3, far column) drop to B.Cu next to their pads,
    cross under the flash diagonally, and come back up below the SD0 line to
    enter MCU pins 75/74/73 from the lower left. This is the only planar
    order: the flash ring and the MCU QSPI pins run in opposite senses.
  Lengths are matched by the hairpin depth (see report()).
"""

import math
import sys
import uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import placement  # noqa: E402
import shell  # noqa: E402
from sexpr import Q, dump, find, parse  # noqa: E402

VIA = (0.6, 0.3)
VIA_LEN = 1.2          # board thickness, counted by KiCad length checks
W = 0.2

# --- geometry from placement (U4 at (24.0, 36.0) rot 0, U3 at (36, 36) rot 90)
FU, FV = 24.0, 36.0
PITCH = 1.27
R_PAD = FU + 3.588           # right column pad centre
R_IN = R_PAD - 0.8125        # inner end of right pads
L_PAD = FU - 3.588
L_IN = L_PAD + 0.8125
MCU_PAD = 31.103             # left-side pad centre u
MCU_OUT = 30.713


def fv(pin):
    """flash pin -> v (pins 1-4 left top->bottom, 5-8 right bottom->top)"""
    if pin <= 4:
        return FV + 1.5 * PITCH - (pin - 1) * PITCH
    return FV - 1.5 * PITCH + (pin - 5) * PITCH


def mv(pin):
    """MCU left-side pin 61..80 -> v"""
    return 36.0 + 3.8 - 0.4 * (pin - 61)


ROUTES = []   # (net, layer, width, [(u, v), ...])
VIAS = []     # (net, (u, v))


def exit_to_pin(exit_v, mcu_pin):
    """From the gap between right-column pads at exit_v, 45-degree jog to the
    MCU pin level and straight in."""
    ve = mv(mcu_pin)
    x = R_PAD + 1.0
    return [(x, exit_v), (x + abs(ve - exit_v), ve), (MCU_PAD, ve)]


def sd3(a):
    """SD3 (pad 7): serpentine under the body using the pad-8 row, exits
    between pads 8-7. `a` (deepest u) tunes the length."""
    c = R_IN - 0.3
    pts = [(R_PAD, fv(7)), (a, fv(7)), (a, fv(8)), (c, fv(8)),
           (c, (fv(7) + fv(8)) / 2)] + exit_to_pin((fv(7) + fv(8)) / 2, 70)
    ROUTES.append(("MCU.QSPI_SD3", "F.Cu", W, pts))


def sd0(b):
    """SD0 (pad 5): dips under the body bottom, exits between pads 6-5.
    `b` (deepest u) tunes the length."""
    a = R_IN - 0.4
    dip = fv(5) - PITCH / 2
    ex = (fv(5) + fv(6)) / 2
    pts = [(R_PAD, fv(5)), (a, fv(5)), (a, dip), (b, dip), (b, ex)] + exit_to_pin(ex, 72)
    ROUTES.append(("MCU.QSPI_SD0", "F.Cu", W, pts))


def sclk():
    """SCLK (pad 6): straight across. Not length matched: the clock only adds
    to the round trip that the QMI RX delay absorbs; the data lines are what
    must arrive together."""
    v0, ve = fv(6), mv(71)
    x = R_PAD + 0.86
    ROUTES.append(("MCU.QSPI_SCLK", "F.Cu", W, [(R_PAD, v0), (x, v0), (x + ve - v0, ve), (MCU_PAD, ve)]))


def far(net, pad, f_path):
    """Far-column line: pad -> via inside the left column -> B.Cu diagonal
    -> via next to the MCU -> F path (given pin-first) into the pin."""
    v0 = fv(pad)
    a = (L_IN + 0.7, v0)
    ROUTES.append((net, "F.Cu", W, [(L_PAD, v0), a]))
    VIAS.append((net, a))
    end = f_path[-1]
    ROUTES.append((net, "B.Cu", W, [a, end]))
    VIAS.append((net, end))
    ROUTES.append((net, "F.Cu", W, f_path))


def bpin(pin):
    """MCU bottom-row pin 1..20 -> u"""
    return 32.2 + 0.4 * (pin - 1)


def rv(pin):
    """MCU right-side pin 21..40 -> v"""
    return 32.2 + 0.4 * (pin - 21)


MCU_R = 40.897      # right-side pad centre u
def g_escape():
    """G0-G3 leave pins 77-80 past the SD1/SD2 vias: G1-G3 at 0.36 mm pitch,
    G0 inward and down between pad 80 and pad 1. The router takes over
    below the package, as for all other bus lines."""
    for g, pin, u, c in ((1, 78, 29.89, 29.49), (2, 79, 30.25, 30.05), (3, 80, 30.61, 30.61)):
        ROUTES.append((f"G[{g}]", "F.Cu", W, [(MCU_PAD, mv(pin)), (u, mv(pin)), (u, 31.1 + u - c), (c, 31.1), (c, 30.2)]))
    ROUTES.append(("G[0]", "F.Cu", W, [(MCU_PAD, mv(77)), (31.8, mv(77)), (31.8, 30.2)]))


def power_entry():
    """Slot pin 30 (B.Cu finger) through two vias into the OR diode and on to
    the bulk capacitor, 1.0 mm wide. Board-frame coordinates."""
    def sh(pts):
        return [(u - placement.MCU_DU, v) for u, v in pts]
    ROUTES.append(("FC_5V", "B.Cu", 1.0, sh([(7.67, 7.2), (7.67, 12.5)])))
    ROUTES.append(("FC_5V", "F.Cu", 1.0, sh([(7.67, 11.7), (7.67, 12.5), (5.6, 12.55)])))
    for v in (11.7, 12.5):
        VIAS.append(("FC_5V", sh([(7.67, v)])[0]))
    ROUTES.append(("PWR.V5_IN", "F.Cu", 1.0, sh([(5.6, 15.85), (5.6, 18.45)])))
    # slot GND pins 16 (into the GND pad of the AGND net tie) and 1
    ROUTES.append(("GND", "B.Cu", 1.0, sh([(43.73, 7.2), (43.73, 11.6), (43.3, 12.1), (43.3, 13.0)])))
    ROUTES.append(("GND", "B.Cu", 1.0, sh([(82.33, 7.2), (82.33, 11.0), (83.4, 12.0), (83.4, 12.8)])))
    for p in ((43.3, 12.1), (43.3, 13.0), (83.4, 12.0), (83.4, 12.8)):
        VIAS.append(("GND", sh([p])[0]))
    # keep the op amp's V- via connected to the AGND pour: the mixer's own
    # B.Cu tracks would otherwise fence it in
    ROUTES.append(("AGND", "B.Cu", 0.4, sh([(38.6, 21.6), (39.3, 20.9), (39.3, 18.3)])))


def build(t):
    ROUTES.clear()
    VIAS.clear()
    sd3(t["SD3"])
    sclk()
    sd0(t["SD0"])
    pin = MCU_PAD
    far("MCU.QSPI_SS", 1, [(pin, mv(75)), (30.5, mv(75)), (30.05, 33.75)])
    far("MCU.QSPI_SD1", 2, [(pin, mv(74)), (29.6, mv(74)), (29.15, 34.15), (29.15, 33.0)])
    far("MCU.QSPI_SD2", 3, [(pin, mv(73)), (29.49, mv(73)), (28.79, 34.3), (28.79, 33.5), (28.0, 32.71)])
    g_escape()
    vdd_strip()
    usb()
    smps()
    crystal()
    top_caps()
    buffer_caps()
    swd()
    power_entry()


RING_V = 32.75   # bottom inner V3_D ring, deep enough for the DVDD via


def vdd_strip():
    """Pins 68 (USB_OTP_VDD), 69 (QSPI_IOVDD) and 76 (IOVDD) are 3V3_D and
    their outside is taken by neighbours: tie them on F.Cu inside the pad
    ring and on along the bottom to pins 5/15 and up the right to 24/29.
    The bottom-row supply pins (5, 10, 15) do not go outward: the 3.3 V bus
    fans out between them, so they are fed only from inside."""
    x = MCU_PAD + 0.39 + 0.46
    for pin in (68, 69, 76):
        ROUTES.append(("V3_D", "F.Cu", W, [(MCU_PAD, mv(pin)), (x, mv(pin))]))
    ROUTES.append(("V3_D", "F.Cu", W, [(x, mv(68)), (x, mv(76)), (32.6, mv(76)), (32.6, RING_V),
                                       (33.8, RING_V)]))
    xr = 36.0 + 4.05
    ROUTES.append(("V3_D", "F.Cu", 0.3, [(33.8, RING_V), (37.8, RING_V), (xr, RING_V), (xr, 35.4)]))
    for u in (33.8, 37.8):   # pins 5, 15
        ROUTES.append(("V3_D", "F.Cu", W, [(u, 31.103), (u, RING_V)]))
    # DVDD pin 10 is boxed in by the ring: via just inside its pad, B.Cu
    # under the package to the inner V1_1 path of pin 32
    v1 = "MCU.V1_1"
    a, c = (35.8, 32.05), (39.35, 36.6)
    ROUTES.append((v1, "F.Cu", W, [(35.8, 31.103), a]))
    VIAS.append((v1, a))
    ROUTES.append((v1, "B.Cu", 0.3, [a, (38.3, 32.05), (39.35, 33.1), c]))
    VIAS.append((v1, c))
    ROUTES.append((v1, "F.Cu", 0.3, [c, (36.0 + 4.05, 36.6)]))
    for v in (33.4, 35.4):   # pins 24, 29
        ROUTES.append(("V3_D", "F.Cu", W, [(40.897, v), (xr, v)]))
    # DVDD pin 32 (right) takes V1_1 from pin 51 (top, next to its cap)
    # inside the pad ring; pins 33-50 between go outward only
    ROUTES.append(("MCU.V1_1", "F.Cu", W, [(40.897, 36.6), (xr, 36.6)]))
    ROUTES.append(("MCU.V1_1", "F.Cu", 0.3, [(xr, 36.6), (xr, 40.05), (35.8, 40.05)]))
    ROUTES.append(("MCU.V1_1", "F.Cu", W, [(35.8, 40.05), (35.8, 40.897)]))


def top_caps():
    """Top-row supply pins straight up into the cap right above them (the
    caps stand with their supply pad towards the MCU)."""
    T = 40.897
    for net, pin_u, cap_u in (("V3_D", 39.8, 40.6), ("V3_D", 36.2, 37.2), ("MCU.V1_1", 35.8, 35.4),
                              ("V3_D", 32.6, 32.2)):
        ROUTES.append((net, "F.Cu", W, [(pin_u, T), (pin_u, 41.5), (cap_u, 41.95)]))
    ROUTES.append(("V3_D", "F.Cu", W, [(32.2, T), (32.2, 41.95)]))


def buffer_caps():
    """Buffer VCC (pin 20, top left) straight into its cap on the left, so
    the bus never wraps between them."""
    for name in ("U_CTRL", "U_ADDR_LO", "U_DATA", "U_ADDR_HI"):
        c = placement.PLACE[f"BUS.{name}"][0] - placement.MCU_DU
        pin_u, cap_u = c - 2.925, c - 4.4
        ROUTES.append(("V3_D", "F.Cu", 0.3, [(pin_u, 19.36), (pin_u, 20.3), (cap_u + 0.75, 20.3),
                                             (cap_u + 0.25, 19.8)]))


def swd():
    """U3's right side above the crystal leaves as one nested F.Cu fan in
    pin order: SWCLK (outermost) and SWDIO into the JST-SH, RUN, GPIO30 and
    GPIO31 (innermost) up and right to their test pads, which therefore sit
    in reverse pin order. PWM_L hops to B.Cu next to the caps."""
    R = 41.6
    ROUTES.append(("MCU.SWCLK", "F.Cu", W, [(40.897, 37.0), (44.8, 37.0), (44.8, 40.0), (48.6, 40.0)]))
    ROUTES.append(("MCU.SWDIO", "F.Cu", W, [(40.897, 37.4), (44.4, 37.4), (44.4, 42.0), (48.6, 42.0)]))
    ROUTES.append(("MCU.RUN", "F.Cu", W, [(40.897, 37.8), (44.0, 37.8), (44.0, 44.0), (49.4, 44.0), (49.4, 45.6)]))
    ROUTES.append(("MCU.RUN", "F.Cu", W, [(49.4, 45.6), (49.4, 47.43)]))
    ROUTES.append(("MCU.GPIO30", "F.Cu", W, [(40.897, 39.0), (41.9, 39.0), (43.55, 40.65), (43.55, 44.4),
                                              (47.2, 44.4), (47.2, 45.6)]))
    ROUTES.append(("MCU.GPIO31", "F.Cu", W, [(40.897, 39.4), (R, 39.4), (43.15, 40.95), (43.15, 44.8),
                                              (45.0, 44.8), (45.0, 45.6)]))
    ROUTES.append(("PWM_L", "F.Cu", W, [(40.897, 39.8), (41.45, 39.8), (41.45, 41.0)]))
    VIAS.append(("PWM_L", (41.45, 41.0)))
    # PWM_R / PWM_M drop to B.Cu between C_IOVDD6 and C_IOVDD5
    ROUTES.append(("PWM_R", "F.Cu", W, [(39.4, 40.897), (39.4, 42.6)]))
    VIAS.append(("PWM_R", (39.4, 42.6)))
    ROUTES.append(("PWM_M", "F.Cu", W, [(39.0, 40.897), (39.0, 41.4), (38.6, 41.8)]))
    VIAS.append(("PWM_M", (38.6, 41.8)))


def crystal():
    """XIN runs above G27 into pad 1 (lower left); XOUT goes through the
    series resistor and over the crystal top to pad 3 (upper right). G21-G27
    turn down between the MCU and the crystal; the load caps sit below pad 1
    and right of pad 3."""
    ROUTES.append(("MCU.XIN", "F.Cu", W, [(40.897, 35.8), (41.6, 35.8), (42.05, 35.35), (46.0, 35.35), (46.0, 35.0)]))
    ROUTES.append(("MCU.XIN", "F.Cu", W, [(46.3, 34.6), (46.3, 33.03)]))
    ROUTES.append(("MCU.XOUT", "F.Cu", W, [(40.897, 36.2), (42.6, 36.2), (42.98, 36.25)]))
    ROUTES.append(("MCU.XOUT_R", "F.Cu", W, [(44.62, 36.25), (45.2, 36.83), (45.2, 37.15), (48.5, 37.15), (48.5, 36.2)]))
    ROUTES.append(("MCU.XOUT_R", "F.Cu", W, [(48.5, 36.2), (50.7, 36.2)]))


def usb():
    """USB D+/D- leave pins 67/66 inward, drop to B.Cu under the package
    (above the exposed-pad vias), turn up and surface below the 27R series
    resistors of the USB-C on the top edge."""
    dp, dm = "MCU.RP_USB_D_P", "MCU.RP_USB_D_N"
    ju = placement.PLACE["USB.J_USB"][0] - placement.MCU_DU
    rv0 = placement.PLACE["MCU.R_USB_DP"][1]
    up, un, vv = ju - 0.75, ju + 0.75, 44.85
    ROUTES.append((dp, "F.Cu", W, [(MCU_PAD, mv(67)), (32.5, 37.45)]))
    VIAS.append((dp, (32.5, 37.45)))
    ROUTES.append((dp, "B.Cu", W, [(32.5, 37.45), (31.7, 37.45), (31.7, 38.95), (36.0, 38.95), (36.9, 39.85),
                                   (36.9, vv - 0.35), (up, vv)]))
    VIAS.append((dp, (up, vv)))
    ROUTES.append((dp, "F.Cu", W, [(up, vv), (up, rv0 - 0.825)]))
    ROUTES.append((dm, "F.Cu", W, [(MCU_PAD, mv(66)), (32.0, 37.8), (32.45, 38.25)]))
    VIAS.append((dm, (32.45, 38.25)))
    ROUTES.append((dm, "B.Cu", W, [(32.45, 38.25), (36.3, 38.25), (37.35, 39.3), (37.35, 43.45), (un, vv)]))
    VIAS.append((dm, (un, vv)))
    ROUTES.append((dm, "F.Cu", W, [(un, vv), (un, rv0 - 0.825)]))
    # connector side: B6/B7 straight, A6 joins below the pads, A7 above
    jv = placement.PLACE["USB.J_USB"][1] - 4.04
    ROUTES.append(("USB_D_P", "F.Cu", W, [(up, rv0 + 0.825), (up, jv)]))
    ROUTES.append(("USB_D_P", "F.Cu", W, [(ju + 0.25, jv), (ju + 0.25, jv - 1.16), (up, jv - 1.16)]))
    ROUTES.append(("USB_D_N", "F.Cu", W, [(un, rv0 + 0.825), (un, jv)]))
    ROUTES.append(("USB_D_N", "F.Cu", W, [(ju - 0.25, jv), (ju - 0.25, jv + 1.09), (un, jv + 1.09), (un, jv)]))


def smps():
    """Core SMPS corner (pins 61-65). LX goes out and up to the inductor
    between the MCU and the VIN cap; VIN (64) goes straight out to its cap,
    which also feeds flash VCC (pad 8) and C_FLASH; FB (65) drops to B.Cu
    and senses at the inductor output; VREG_AVDD (61) leaves inward through
    a via to its RC filter above. PGND (62) is the fanout stub to the EP."""
    lx = "MCU.VREG_LX"
    ROUTES.append((lx, "F.Cu", W, [(MCU_PAD, mv(63)), (30.3, mv(63)), (30.3, 39.3)]))
    ROUTES.append((lx, "F.Cu", 0.45, [(30.3, 39.3), (30.3, 41.45), (27.8, 41.45)]))
    ROUTES.append(("V3_D", "F.Cu", W, [(MCU_PAD, mv(64)), (29.4, mv(64))]))
    ROUTES.append(("V3_D", "F.Cu", 0.3, [(28.0, fv(8)), (29.1, fv(8)), (29.3, 38.1)]))
    ROUTES.append(("V3_D", "F.Cu", 0.3, [(27.75, fv(8)), (27.75, 39.65)]))
    fb = "MCU.V1_1"
    ROUTES.append((fb, "F.Cu", W, [(MCU_PAD, mv(65)), (30.55, mv(65)), (30.25, 37.9), (30.25, 37.55)]))
    VIAS.append((fb, (30.25, 37.55)))
    ROUTES.append((fb, "B.Cu", W, [(30.25, 37.55), (28.6, 37.55), (25.95, 40.2), (24.85, 40.2)]))
    VIAS.append((fb, (24.85, 40.2)))
    ROUTES.append((fb, "F.Cu", W, [(24.85, 40.2), (25.4, 40.9)]))
    av = "MCU.VREG_AVDD_F"
    ROUTES.append((av, "F.Cu", W, [(MCU_PAD, mv(61)), (31.8, mv(61)), (32.2, 40.0)]))
    VIAS.append((av, (32.2, 40.0)))
    ROUTES.append((av, "B.Cu", W, [(32.2, 40.0), (31.0, 41.2), (31.0, 41.6)]))
    VIAS.append((av, (31.0, 41.6)))
    ROUTES.append((av, "F.Cu", W, [(31.0, 41.6), (30.2, 42.32), (29.5, 42.32), (28.6, 43.22), (28.6, 43.77)]))


def length(net):
    s = 0.0
    for n, _, _, pts in ROUTES:
        if n == net:
            s += sum(math.dist(a, b) for a, b in zip(pts, pts[1:]))
    return s + VIA_LEN * sum(1 for n, _ in VIAS if n == net)


def report():
    for n in sorted({r[0] for r in ROUTES if "QSPI" in r[0]}):
        print(f"  {n:16s} {length(n):6.2f} mm")


TAG = "4a4e"   # uuid prefix marking copper written by this script
def tag_uuid():
    return TAG + str(uuid.uuid4())[4:]


def to_xy(p):
    return shell.to_kicad(p[0] + placement.MCU_DU, p[1])


def apply(path):
    board = parse(Path(path).read_text())
    # drop previous hand routes: everything carrying our uuid tag
    def ours(c):
        if not (isinstance(c, list) and c and c[0] in ("segment", "via")):
            return False
        return str(find(c, "uuid")[1]).startswith(TAG)
    board[:] = [c for c in board if not ours(c)]
    for net, layer, w, pts in ROUTES:
        for a, b in zip(pts, pts[1:]):
            (x0, y0), (x1, y1) = to_xy(a), to_xy(b)
            board.append(["segment", ["start", f"{x0:.4f}", f"{y0:.4f}"], ["end", f"{x1:.4f}", f"{y1:.4f}"],
                          ["width", f"{w}"], ["layer", Q(layer)], ["net", Q(net)], ["uuid", Q(tag_uuid())]])
    for net, p in VIAS:
        x, y = to_xy(p)
        board.append(["via", ["at", f"{x:.4f}", f"{y:.4f}"], ["size", f"{VIA[0]}"], ["drill", f"{VIA[1]}"],
                      ["layers", Q("F.Cu"), Q("B.Cu")], ["net", Q(net)], ["uuid", Q(tag_uuid())]])
    Path(path).write_text(dump(board) + "\n")


DATA = ("MCU.QSPI_SD0", "MCU.QSPI_SD1", "MCU.QSPI_SD2", "MCU.QSPI_SD3")


def main(path="board.kicad_pcb"):
    # tune SD3/SD0 to the longer of the fixed far-column data lines
    t = {"SD3": R_IN - 1.0, "SD0": R_IN - 1.0}
    build(t)
    target = max(length(n) for n in ("MCU.QSPI_SD1", "MCU.QSPI_SD2"))
    for k, net, lo in (("SD3", "MCU.QSPI_SD3", 22.6), ("SD0", "MCU.QSPI_SD0", 21.5)):
        for _ in range(20):
            t[k] = max(lo, t[k] - (target - length(net)) / 2)
            build(t)
    apply(path)
    print(f"{path}: {len(ROUTES)} hand routes, {len(VIAS)} vias")
    report()
    d = [length(n) for n in DATA]
    print(f"  data skew {max(d) - min(d):.2f} mm")


if __name__ == "__main__":
    main(*sys.argv[1:])

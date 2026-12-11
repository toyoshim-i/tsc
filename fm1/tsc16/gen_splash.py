"""Pack the shared TSC-16 icon for the FM-1 boot screen."""

import sys
from pathlib import Path

from PIL import Image

SIZE = 192
BACKGROUND = (10, 12, 16)


def rgb565(r, g, b):
    return ((r >> 3) << 11) | ((g >> 2) << 5) | (b >> 3)


def write_array(out, c_type, name, values, per_row, hex_digits):
    print(f"static const {c_type} {name}[] = {{", file=out)
    for start in range(0, len(values), per_row):
        row = values[start : start + per_row]
        print("    " + ", ".join(f"0x{value:0{hex_digits}X}" for value in row) + ",", file=out)
    print("};", file=out)


def main():
    asset = Path(__file__).resolve().parents[2] / "assets" / "tsc16-icon.png"
    with Image.open(asset) as source:
        icon = source.convert("RGBA")
    background = Image.new("RGBA", icon.size, (*BACKGROUND, 255))
    indexed = (
        Image.alpha_composite(background, icon)
        .convert("RGB")
        .resize((SIZE, SIZE), Image.Resampling.LANCZOS)
        .quantize(colors=256, dither=Image.Dither.NONE)
    )
    colors = indexed.getpalette()
    palette = [rgb565(*colors[i : i + 3]) for i in range(0, len(colors), 3)]

    with Path(sys.argv[1]).open("w", encoding="ascii") as out:
        print("/* Generated from assets/tsc16-icon.png by gen_splash.py. */", file=out)
        print(f"#define TSC_SPLASH_SIZE {SIZE}u", file=out)
        print(f"#define TSC_SPLASH_BACKGROUND 0x{rgb565(*BACKGROUND):04X}u", file=out)
        write_array(out, "uint16_t", "tsc_splash_palette", palette, 12, 4)
        write_array(out, "uint8_t", "tsc_splash_pixels", indexed.tobytes(), 16, 2)


if __name__ == "__main__":
    main()

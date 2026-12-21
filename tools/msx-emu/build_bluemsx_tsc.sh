#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
UPSTREAM_BLUEMSX="${BLUEMSX_SRC:-$HOME/Work/czx/third_party/blueMSX-libretro}"
BUILD_DIR="$REPO_ROOT/tools/bluemsx-tsc"
EMU_DIR="$REPO_ROOT/tools/msx-emu"

if [[ ! -d "$UPSTREAM_BLUEMSX/Src" ]]; then
    echo "ERROR: blueMSX-libretro source not found at $UPSTREAM_BLUEMSX" >&2
    exit 1
fi

echo "[1/4] Building Rust C-ABI cartridge library (tsc-msx-emu)..."
(cd "$REPO_ROOT" && cargo build --release -p tsc-msx-emu)

echo "[2/4] Syncing isolated blueMSX-libretro copy to $BUILD_DIR..."
mkdir -p "$BUILD_DIR"
rsync -a --delete --exclude '.git' --exclude '*.o' --exclude '*.so' "$UPSTREAM_BLUEMSX/" "$BUILD_DIR/"

echo "[3/4] Injecting romMapperTsc16 and debug/MCP exports..."
cp "$EMU_DIR/romMapperTsc16.h" "$BUILD_DIR/Src/Memory/romMapperTsc16.h"
cp "$EMU_DIR/romMapperTsc16.c" "$BUILD_DIR/Src/Memory/romMapperTsc16.c"
cp "$REPO_ROOT/crates/tsc-msx-emu/include/tsc_msx_emu.h" "$BUILD_DIR/Src/Memory/tsc_msx_emu.h"

python3 - "$BUILD_DIR" "$REPO_ROOT" <<'PY'
import pathlib, sys

build_dir = pathlib.Path(sys.argv[1])
repo_root = pathlib.Path(sys.argv[2])

def patch(rel, old, new):
    p = build_dir / rel
    s = p.read_text()
    assert old in s, f"Pattern not found in {rel}: {old!r}"
    p.write_text(s.replace(old, new, 1))

# 1. MediaDb.h: add ROM_TSC16 = 176
patch(
    "Src/Media/MediaDb.h",
    "    ROM_SC3000_MEGACART      = 175,\n    ROM_MAXROMID             = 175",
    "    ROM_SC3000_MEGACART      = 175,\n    ROM_TSC16                = 176,\n    ROM_MAXROMID             = 176",
)

# 2. MediaDb.cpp: string tables, romTypeIsMegaRom, and TSC16MSX tag auto-detect
patch(
    "Src/Media/MediaDb.cpp",
    '    if (iequals(name, "ASCII8"))           return ROM_ASCII8;',
    '    if (iequals(name, "TSC16"))            return ROM_TSC16;\n    if (iequals(name, "ASCII8"))           return ROM_ASCII8;',
)
patch(
    "Src/Media/MediaDb.cpp",
    '    case ROM_ASCII8:      return langRomTypeAscii8();',
    '    case ROM_TSC16:       return "TSC-16 Cartridge";\n    case ROM_ASCII8:      return langRomTypeAscii8();',
)
patch(
    "Src/Media/MediaDb.cpp",
    '    case ROM_ASCII8:      return "ASCII8";',
    '    case ROM_TSC16:       return "TSC16";\n    case ROM_ASCII8:      return "ASCII8";',
)
patch(
    "Src/Media/MediaDb.cpp",
    '    case ROM_ASCII8:      return 1;',
    '    case ROM_TSC16:       return 1;\n    case ROM_ASCII8:      return 1;',
)
patch(
    "Src/Media/MediaDb.cpp",
    '    case BOARD_MSX:\n        break;\n    }',
    '''    case BOARD_MSX:
        break;
    }

    /* Auto-detect TSC-16 MSX cartridge images carrying "TSC16MSX" tag in bank 0 header */
    {
        int scanLen = size < 512 ? size : 512;
        for (i = 0; i <= scanLen - 8; i++) {
            if (romData[i] == 'T' && memcmp(romData + i, "TSC16MSX", 8) == 0) {
                staticMediaType.romType = ROM_TSC16;
                return &staticMediaType;
            }
        }
    }''',
)

# 3. MegaromCartridge.c: include & instantiate romMapperTsc16
patch(
    "Src/Memory/MegaromCartridge.c",
    '#include "romMapperASCII8.h"',
    '#include "romMapperASCII8.h"\n#include "romMapperTsc16.h"',
)
patch(
    "Src/Memory/MegaromCartridge.c",
    '        case ROM_ASCII8:\n            success &= romMapperASCII8Create(romName, buf, size, slot, sslot, 2);\n            break;',
    '''        case ROM_TSC16:
            success &= romMapperTsc16Create(romName, buf, size, slot, sslot, 2);
            break;

        case ROM_ASCII8:
            success &= romMapperASCII8Create(romName, buf, size, slot, sslot, 2);
            break;''',
)

# 4. Makefile.common: add romMapperTsc16.c
patch(
    "Makefile.common",
    "SOURCES_C  += $(CORE_DIR)/Src/Memory/romMapperASCII8.c",
    "SOURCES_C  += $(CORE_DIR)/Src/Memory/romMapperASCII8.c\nSOURCES_C  += $(CORE_DIR)/Src/Memory/romMapperTsc16.c",
)

# 5. Makefile.libretro: link libtsc_msx_emu.a
lib_path = repo_root / "target/release/libtsc_msx_emu.a"
patch(
    "Makefile.libretro",
    "$(LD) $(LINKOUT)$@ $(SHARED) $(OBJS) $(LDFLAGS) $(LIBS)",
    f"$(LD) $(LINKOUT)$@ $(SHARED) $(OBJS) {lib_path} $(LDFLAGS) $(LIBS) -lpthread -ldl -lm",
)

# 6. link.T: export tscdbg_* symbols alongside retro_*
(build_dir / "link.T").write_text("{\n   global: retro_*; tscdbg_*;\n   local: *;\n};\n")
PY

echo "[4/4] Compiling bluemsx_tsc_libretro.so..."
make -C "$BUILD_DIR" -f Makefile.libretro -j"$(nproc)"
cp "$BUILD_DIR/bluemsx_libretro.so" "$BUILD_DIR/bluemsx_tsc_libretro.so"
echo "Built: $BUILD_DIR/bluemsx_tsc_libretro.so"
ls -lh "$BUILD_DIR/bluemsx_tsc_libretro.so"

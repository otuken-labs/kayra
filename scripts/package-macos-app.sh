#!/usr/bin/env bash
set -euo pipefail

# Package Kayra.app (macOS native bundle with icon + sibling kayra CLI) and optional .dmg.
# Usage:
#   ./scripts/package-macos-app.sh [--target <triple>] [--version <ver>] [--dmg] [--install] [--skip-build]

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
TARGET=""
VERSION="$(grep -m1 '^version' "${ROOT_DIR}/Cargo.toml" | sed -E 's/.*"([^"]+)".*/\1/')"
MAKE_DMG=false
INSTALL_APP=false
SKIP_BUILD=false

while [[ $# -gt 0 ]]; do
  case "$1" in
    --target) TARGET="$2"; shift 2 ;;
    --version) VERSION="$2"; shift 2 ;;
    --dmg) MAKE_DMG=true; shift ;;
    --install) INSTALL_APP=true; shift ;;
    --skip-build) SKIP_BUILD=true; shift ;;
    *) echo "Unknown option: $1" >&2; exit 1 ;;
  esac
done

VERSION="${VERSION#v}"
BIN_DIR="${ROOT_DIR}/target/release"
if [[ -n "${TARGET}" ]]; then
  BIN_DIR="${ROOT_DIR}/target/${TARGET}/release"
fi

if [[ "${SKIP_BUILD}" == false ]]; then
  BUILD_ARGS=(build --release --locked -p kayra -p kayra-gui)
  if [[ -n "${TARGET}" ]]; then
    BUILD_ARGS+=(--target "${TARGET}")
  fi
  echo "==> Building release binaries (kayra + kayra-gui)..."
  (cd "${ROOT_DIR}" && cargo "${BUILD_ARGS[@]}")
fi

OUT_DIR="${ROOT_DIR}/dist"
APP_DIR="${OUT_DIR}/Kayra.app"
rm -rf "${APP_DIR}"
mkdir -p "${APP_DIR}/Contents/MacOS" "${APP_DIR}/Contents/Resources"

cp "${BIN_DIR}/kayra-gui" "${APP_DIR}/Contents/MacOS/kayra-gui"
cp "${BIN_DIR}/kayra" "${APP_DIR}/Contents/MacOS/kayra"
chmod +x "${APP_DIR}/Contents/MacOS/kayra-gui" "${APP_DIR}/Contents/MacOS/kayra"

sed "s/__VERSION__/${VERSION}/g" "${ROOT_DIR}/crates/kayra-gui/assets/Info.plist" \
  > "${APP_DIR}/Contents/Info.plist"

# Generate 1024x1024 obsidian + warm amber Kayra app icon using Python stdlib only
TMP_ICON_DIR="$(mktemp -d)"
trap 'rm -rf "${TMP_ICON_DIR}"' EXIT
BASE_PNG="${TMP_ICON_DIR}/kayra-1024.png"

python3 - "${BASE_PNG}" <<'PYEOF'
import math, struct, sys, zlib

out_path = sys.argv[1]
size = 1024
buf = bytearray(size * size * 4)

cx = cy = (size - 1) / 2.0
radius = 220.0
margin = 84.0
box_min = margin
box_max = size - 1 - margin

def in_rounded_rect(x, y):
    dx = max(box_min + radius - x, 0.0, x - (box_max - radius))
    dy = max(box_min + radius - y, 0.0, y - (box_max - radius))
    return (dx * dx + dy * dy) <= (radius * radius)

for y in range(size):
    row_off = y * size * 4
    t = y / (size - 1)
    bg_r = int(14 + 12 * (1.0 - t))
    bg_g = int(18 + 14 * (1.0 - t))
    bg_b = int(28 + 20 * (1.0 - t))
    for x in range(size):
        if not in_rounded_rect(x, y):
            continue
        dx = abs(x - cx)
        dy = abs(y - cy)
        manhattan = dx + dy
        dist = math.hypot(dx, dy)
        r, g, b, a = bg_r, bg_g, bg_b, 255
        # Subtle warm radial glow in center
        if dist < 340.0:
            glow = (1.0 - dist / 340.0) ** 2 * 0.25
            r = min(255, int(r + 245 * glow))
            g = min(255, int(g + 158 * glow))
            b = min(255, int(b + 11 * glow))
        # Outer amber diamond ring + inner radiant core
        if 215.0 <= manhattan <= 295.0 or manhattan <= 95.0:
            r, g, b = 245, 158, 11
            if manhattan <= 55.0:
                r, g, b = 253, 224, 71
        off = row_off + x * 4
        buf[off] = r
        buf[off + 1] = g
        buf[off + 2] = b
        buf[off + 3] = a

raw = b"".join(b"\x00" + bytes(buf[y * size * 4 : (y + 1) * size * 4]) for y in range(size))

def chunk(tag, data):
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b"")
with open(out_path, "wb") as f:
    f.write(png)
PYEOF

ICONSET="${TMP_ICON_DIR}/Kayra.iconset"
mkdir -p "${ICONSET}"
for sz in 16 32 64 128 256 512; do
  sips -z "${sz}" "${sz}" "${BASE_PNG}" --out "${ICONSET}/icon_${sz}x${sz}.png" >/dev/null
  sz2=$((sz * 2))
  sips -z "${sz2}" "${sz2}" "${BASE_PNG}" --out "${ICONSET}/icon_${sz}x${sz}@2x.png" >/dev/null
done
iconutil -c icns "${ICONSET}" -o "${APP_DIR}/Contents/Resources/Kayra.icns"

# Ad-hoc codesign so macOS LaunchServices recognizes the bundle cleanly locally
codesign --force --deep --sign - "${APP_DIR}" >/dev/null 2>&1 || true

echo "✓ Packaged ${APP_DIR} (v${VERSION})"

if [[ "${MAKE_DMG}" == true ]]; then
  ARCH_TAG="${TARGET:-$(uname -m)-apple-darwin}"
  DMG_PATH="${OUT_DIR}/Kayra-v${VERSION}-${ARCH_TAG}.dmg"
  DMG_STAGE="${TMP_ICON_DIR}/dmg-stage"
  mkdir -p "${DMG_STAGE}"
  cp -R "${APP_DIR}" "${DMG_STAGE}/Kayra.app"
  ln -s /Applications "${DMG_STAGE}/Applications"
  rm -f "${DMG_PATH}"
  hdiutil create -volname "Kayra" -srcfolder "${DMG_STAGE}" -ov -format UDZO "${DMG_PATH}" >/dev/null
  echo "✓ Created ${DMG_PATH}"
fi

if [[ "${INSTALL_APP}" == true ]]; then
  rm -rf "/Applications/Kayra.app"
  cp -R "${APP_DIR}" "/Applications/Kayra.app"
  echo "✓ Installed /Applications/Kayra.app — launch via Spotlight, Raycast, or 'open -a Kayra'"
fi

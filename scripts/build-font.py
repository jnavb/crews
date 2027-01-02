# Builds the "Crews Inter" family in resources/ from the Inter release.
#
#   uv run --with fonttools scripts/build-font.py <Inter-4.1 dir>
#
# <Inter-4.1 dir> is the unzipped https://github.com/rsms/inter/releases/download/v4.1/Inter-4.1.zip.
#
# The faces are only renamed, so they can't be confused with an Inter installed on the system.
# Emoji aren't bundled: cosmic-text falls back to Apple Color Emoji on macOS.
import sys
from pathlib import Path

from fontTools.ttLib import TTFont

FAMILY = "Crews Inter"
STYLES = ["Regular", "Medium", "SemiBold", "Bold", "Italic", "BoldItalic"]

inter_dir = Path(sys.argv[1])
out_dir = Path(__file__).resolve().parent.parent / "resources"

for style in STYLES:
    font = TTFont(inter_dir / "extras" / "ttf" / f"Inter-{style}.ttf")
    names = font["name"]
    full = FAMILY if style == "Regular" else f"{FAMILY} {style}"
    for record in list(names.names):
        if record.nameID in (1, 16):
            names.setName(FAMILY, record.nameID, record.platformID, record.platEncID, record.langID)
        elif record.nameID == 4:
            names.setName(full, 4, record.platformID, record.platEncID, record.langID)
        elif record.nameID == 6:
            names.setName(full.replace(" ", ""), 6, record.platformID, record.platEncID, record.langID)
    # Drop variation-font/STAT naming that would still say "Inter"
    names.names = [r for r in names.names if r.nameID < 256]
    if "STAT" in font:
        del font["STAT"]
    path = out_dir / f"CrewsInter-{style}.ttf"
    font.save(path)
    print(f"{path.name}: {path.stat().st_size // 1024} KB")

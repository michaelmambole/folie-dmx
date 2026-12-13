"""Régénère la police d'icônes de Folie (sous-ensemble de Tabler Icons, MIT) et
crates/folie-app/src/icons.rs.

    npm pack @tabler/icons-webfont && tar xzf tabler-icons-webfont-*.tgz
    python3 -m venv venv && venv/bin/pip install fonttools
    venv/bin/python -I scripts/icons.py <dossier package/ du paquet>

Pour ajouter une icône : une ligne dans ICONS (nom Rust, nom Tabler), puis relancer.
"""
import re
import sys
from pathlib import Path

from fontTools import subset

ICONS = [
    # Transport des executors.
    ("PLAY", "player-play"),
    ("PAUSE", "player-pause"),
    ("BACK", "player-track-prev"),
    ("STOP", "player-stop"),
    # Familles de presets.
    ("DIMMER", "brightness-half"),
    ("POSITION", "crosshair"),
    ("GOBO", "aperture"),
    ("COLOR", "palette"),
    ("BEAM", "cone"),
    ("FOCUS", "focus-2"),
    ("CONTROL", "adjustments"),
    # Actions secondaires.
    ("ARCHIVE", "archive"),
    ("SQUARE", "square"),
    ("TAP", "hand-finger"),
    ("ERASER", "eraser"),
    ("TRY", "player-play"),
    # Programmer.
    ("FULL", "sun-high"),
    ("REMOVE", "minus"),
    ("RELEASE", "arrow-back-up"),
    ("PARK", "lock"),
    ("PROG_TIME", "clock-play"),
    # Touches console.
    ("STORE", "circle-dot"),
    ("CLEAR", "eraser"),
    ("BLIND", "eye-off"),
    ("HIGHLIGHT", "bulb"),
    ("BLACKOUT", "moon"),
    # Barre d'état.
    ("DMX", "plug-connected"),
    ("REMOTE", "device-mobile"),
    ("NETWORK", "broadcast"),
]

root = Path(__file__).resolve().parent.parent
package = Path(sys.argv[1])
css = (package / "dist" / "tabler-icons.css").read_text()
codes = {}
for rust, name in ICONS:
    match = re.search(r"\.ti-" + re.escape(name) + r':before\s*\{\s*content:\s*"\\([0-9a-f]+)"', css)
    if not match:
        sys.exit(f"icône introuvable : {name}")
    codes[rust] = (name, int(match.group(1), 16))

fonts = root / "crates" / "folie-app" / "assets" / "fonts"
options = subset.Options()
options.layout_features = []
options.name_IDs = ["*"]
font = subset.load_font(str(package / "dist" / "fonts" / "tabler-icons.ttf"), options)
subsetter = subset.Subsetter(options)
subsetter.populate(unicodes=sorted({code for _, code in codes.values()}))
subsetter.subset(font)
subset.save_font(font, str(fonts / "TablerIcons-Folie.ttf"), options)
(fonts / "LICENSE-TablerIcons.txt").write_text((package / "LICENSE").read_text())

lines = [
    "//! Icônes de Folie : un sous-ensemble de Tabler Icons (licence MIT), dans",
    "//! assets/fonts/TablerIcons-Folie.ttf. Fichier produit par scripts/icons.py : ne pas",
    "//! le modifier à la main.",
    "",
]
for rust, (name, code) in codes.items():
    lines.append(f"/// Tabler « {name} ».")
    lines.append(f'pub const {rust}: &str = "\\u{{{code:x}}}";')
lines.append("")
lines.append("/// Toutes les icônes, pour vérifier qu'aucune ne manque à la police.")
lines.append("#[cfg(test)]")
lines.append(f"pub const ALL: [&str; {len(codes)}] = [{', '.join(codes)}];")
(root / "crates" / "folie-app" / "src" / "icons.rs").write_text("\n".join(lines) + "\n")
print(f"{len(codes)} icônes")

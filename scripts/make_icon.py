"""Pack app-icon.png (256x256) into app.ico (single PNG-compressed entry)."""

import struct
from pathlib import Path

root = Path(__file__).resolve().parent.parent
png = (root / "app-icon.png").read_bytes()
ico = struct.pack("<HHH", 0, 1, 1)
ico += struct.pack("<BBBBHHII", 0, 0, 0, 0, 1, 32, len(png), 6 + 16)
ico += png
(root / "app.ico").write_bytes(ico)
print("wrote", root / "app.ico", len(ico), "bytes")

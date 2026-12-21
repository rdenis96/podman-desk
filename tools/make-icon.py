# Rebuilds icon.png and icon.ico from the logo drawn in src/tray.rs (icon_rgba), so every icon matches the app.
#   cargo test write_app_icon -- --ignored
#   python tools/make-icon.py        (needs Pillow)
from pathlib import Path
from PIL import Image

root = Path(__file__).resolve().parent.parent
sizes = [16, 24, 32, 48, 64, 128, 256]
imgs = [Image.frombytes("RGBA", (n, n), (root / f"target/icon-{n}.rgba").read_bytes()) for n in sizes]
imgs[-1].save(root / "icon.png")
# Each size is drawn natively rather than scaled down from 256, so the small ones stay crisp.
imgs[-1].save(root / "icon.ico", sizes=[(n, n) for n in sizes], append_images=imgs[:-1])
print("wrote icon.png and icon.ico")

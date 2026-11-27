"""Draw the app icon from the branching pathway and the Workbench palette."""

from pathlib import Path
import sys

from PIL import Image, ImageDraw, PngImagePlugin


folder = Path(sys.argv[1])
folder.mkdir()
icon = Image.new("RGBA", (1024, 1024))
draw = ImageDraw.Draw(icon)
draw.rounded_rectangle((84, 84, 940, 940), radius=200, fill="#0e1b29")

trace = "#91aabe"
draw.line([(284, 512), (479, 512), (618, 350), (739, 350)], width=50, fill=trace, joint="curve")
draw.line([(479, 512), (618, 674), (739, 674)], width=50, fill=trace, joint="curve")

for x, y, color in [(284, 512, "#60d9ca"), (739, 350, "#85b1ff"), (739, 674, "#ffbb68")]:
    radius = 78
    draw.ellipse((x - radius, y - radius, x + radius, y + radius), fill=color)

draw.polygon([(479, 440), (551, 512), (479, 584), (407, 512)], fill="#ebf5fa")

provenance = PngImagePlugin.PngInfo()
provenance.add_text("Source", "Programmatic rendering from scripts/macos-icon.py")
for points in (16, 32, 128, 256, 512):
    for scale in (1, 2):
        side = points * scale
        suffix = "@2x" if scale == 2 else ""
        path = folder / f"icon_{points}x{points}{suffix}.png"
        icon.resize((side, side), Image.Resampling.LANCZOS).save(path, pnginfo=provenance)

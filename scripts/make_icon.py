"""从手绘原图 assets/icon-src.jpg 生成统一应用图标（透明底墨迹）：
assets/icon/fuck_{16..1024}.png、assets/icon/fuck.ico（Windows 多尺寸）、
Windows 安装器图标 assets/icon/fuck.ico。依赖: pillow, numpy。
用法: python scripts/make_icon.py
"""
import os
import numpy as np
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC = os.path.join(ROOT, "assets", "icon-src.jpg")
OUT = os.path.join(ROOT, "assets", "icon")
os.makedirs(OUT, exist_ok=True)

im = Image.open(SRC).convert("RGB")
rgb = np.asarray(im).astype(np.float32)
lum = rgb[..., 0] * 0.299 + rgb[..., 1] * 0.587 + rgb[..., 2] * 0.114

# 纸面亮度 ~130-200，墨迹 <~100：在 [LO, HI] 之间做软阈值得到抗锯齿 alpha
LO, HI = 78.0, 128.0
alpha = np.clip((HI - lum) / (HI - LO), 0.0, 1.0)
# 去掉孤立噪点：只保留较暗像素附近的 alpha（简单 3x3 最大/平均门限）
ink = lum < 80.0
if ink.any():
    mean_rgb = rgb[ink].mean(axis=0)
    ink_rgb = np.clip(mean_rgb * 0.55, 0, 40)  # 压成干净的深墨色
else:
    ink_rgb = np.array([24, 24, 24], dtype=np.float32)
# 浅 alpha 噪声清掉
alpha[alpha < 0.08] = 0.0

rgba = np.zeros((im.height, im.width, 4), dtype=np.uint8)
rgba[..., 0] = int(ink_rgb[0])
rgba[..., 1] = int(ink_rgb[1])
rgba[..., 2] = int(ink_rgb[2])
rgba[..., 3] = (alpha * 255.0 + 0.5).astype(np.uint8)

ys, xs = np.where(rgba[..., 3] > 40)
y0, y1, x0, x1 = ys.min(), ys.max() + 1, xs.min(), xs.max() + 1
# 去掉零星毛边：用 alpha>110 的核心笔画定框，再外扩一点
ys2, xs2 = np.where(rgba[..., 3] > 110)
cy0, cy1, cx0, cx1 = ys2.min(), ys2.max() + 1, xs2.min(), xs2.max() + 1
pad = int(max(cy1 - cy0, cx1 - cx0) * 0.04)
y0 = max(0, cy0 - pad); y1 = min(im.height, cy1 + pad)
x0 = max(0, cx0 - pad); x1 = min(im.width, cx1 + pad)
core = Image.fromarray(rgba, "RGBA").crop((x0, y0, x1, y1))

# 方形画布，留 12% 边距（让 16px 里也不会贴边）
w, h = core.size
side = int(max(w, h) * 1.12)
canvas = Image.new("RGBA", (side, side), (0, 0, 0, 0))
canvas.paste(core, ((side - w) // 2, (side - h) // 2), core)
glyph = canvas.resize((1024, 1024), Image.LANCZOS)

# 统一图标的底板：暖白圆角方块 + 细描边（深色任务栏/面板上也看得清；墨迹图原样放中间）。
from PIL import ImageDraw
PLATE = (247, 244, 238, 255)
BORDER = (214, 207, 194, 255)
tile = Image.new("RGBA", (1024, 1024), (0, 0, 0, 0))
d = ImageDraw.Draw(tile)
d.rounded_rectangle([24, 24, 1000, 1000], radius=210, fill=PLATE, outline=BORDER, width=14)
g = glyph.resize((800, 800), Image.LANCZOS)
tile.alpha_composite(g, (112, 112))
master = tile
master.save(os.path.join(OUT, "fuck_1024.png"))
glyph.save(os.path.join(OUT, "fuck_ink_1024.png"))

sizes = [16, 24, 32, 48, 64, 128, 256, 512]
imgs = []
for s in sizes:
    ic = master.resize((s, s), Image.LANCZOS)
    ic.save(os.path.join(OUT, f"fuck_{s}.png"))
    imgs.append(ic)

# Windows .ico：多尺寸（含 256 PNG 帧）
ico_path = os.path.join(OUT, "fuck.ico")
imgs[-1].save(ico_path, format="ICO", sizes=[(s, s) for s in [16, 24, 32, 48, 64, 128, 256]])

# 预览图（灰底棋盘看透明 + 黑底看效果）
prev = Image.new("RGBA", (1024, 560), (235, 238, 242, 255))
for i, s in enumerate([16, 24, 32, 48, 64, 128, 256]):
    ic = master.resize((s, s), Image.LANCZOS)
    prev.paste(ic, (20 + sum([16, 24, 32, 48, 64, 128, 256][:i]) + i * 20, 30), ic)
big = master.resize((256, 256), Image.LANCZOS)
prev.paste(big, (20, 280), big)
dark = Image.new("RGBA", (256, 256), (30, 32, 36, 255))
dark.paste(big, (0, 0), big)
prev.paste(dark, (300, 280))
tray = Image.new("RGBA", (200, 200), (32, 32, 32, 255))
t24 = master.resize((24, 24), Image.LANCZOS)
tray.paste(t24, (30, 40), t24)
t16 = master.resize((16, 16), Image.LANCZOS)
tray.paste(t16, (90, 44), t16)
prev.paste(tray, (580, 280))
os.makedirs(os.path.join(ROOT, "_tmp"), exist_ok=True)
prev.save(os.path.join(ROOT, "_tmp", "icon-preview.png"))
print("crop", (x0, y0, x1, y1), "ink", ink_rgb.astype(int).tolist(), "files:", sorted(os.listdir(OUT)))

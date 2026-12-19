"""从手绘原图 assets/icon-src.jpg 生成统一应用图标（暖白圆角底板 + 墨迹）。

产物（assets/icon/）:
  fuck_{16,24,32,48,64,128,256,512,1024}.png   各尺寸 RGBA PNG（1024 为母版）
  fuck.ico                                      Windows 多尺寸 ICO：16–128 用 32bpp BMP(DIB) 帧，
                                                256 用 PNG 压缩帧（老式 .NET/GDI+ 读不了 PNG 小帧）
  fuck_ink_1024.png                             纯透明底墨迹版（备用）
依赖: pillow, numpy。用法: python scripts/make_icon.py （从任意 cwd 运行均可）。
"""
import os
import struct
import sys

import numpy as np
from PIL import Image, ImageDraw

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
ink = lum < 80.0
if int(alpha[alpha > 0.5].size) < 500:
    sys.exit("make_icon: 原图里几乎找不到墨迹（阈值 LO=78/HI=128），检查 icon-src.jpg 是否还是白底黑字手绘照片")
mean_rgb = rgb[ink].mean(axis=0)
ink_rgb = np.clip(mean_rgb * 0.55, 0, 40)  # 压成干净的深墨色
alpha[alpha < 0.08] = 0.0

rgba = np.zeros((im.height, im.width, 4), dtype=np.uint8)
rgba[..., 0] = int(ink_rgb[0])
rgba[..., 1] = int(ink_rgb[1])
rgba[..., 2] = int(ink_rgb[2])
rgba[..., 3] = (alpha * 255.0 + 0.5).astype(np.uint8)

# 用 alpha>110 的核心笔画定框，去掉零星毛边，外扩 4%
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
# 在 4× 画布上画圆角再降采样，得到平滑抗锯齿边缘。
PLATE = (247, 244, 238, 255)
BORDER = (214, 207, 194, 255)
SS = 4
big_plate = Image.new("RGBA", (1024 * SS, 1024 * SS), (0, 0, 0, 0))
d = ImageDraw.Draw(big_plate)
d.rounded_rectangle([24 * SS, 24 * SS, 1000 * SS, 1000 * SS], radius=210 * SS, fill=PLATE, outline=BORDER, width=14 * SS)
tile = big_plate.resize((1024, 1024), Image.LANCZOS)
g = glyph.resize((800, 800), Image.LANCZOS)
tile.alpha_composite(g, (112, 112))
master = tile

master.save(os.path.join(OUT, "fuck_1024.png"))
glyph.save(os.path.join(OUT, "fuck_ink_1024.png"))

sizes = [16, 24, 32, 48, 64, 128, 256, 512]
imgs = {}
for s in sizes:
    ic = master.resize((s, s), Image.LANCZOS)
    ic.save(os.path.join(OUT, f"fuck_{s}.png"))
    imgs[s] = ic

# ---- 写 ICO：16..128 用 32bpp BMP(DIB) 帧（兼容 .NET System.Drawing.Icon / 老资源编辑器），256 用 PNG ----
def bmp_frame(ic: Image.Image) -> bytes:
    w, h = ic.size
    a = np.asarray(ic, dtype=np.uint8)  # RGBA, top-down
    # XOR bitmap: BGRA, bottom-up
    bgra = a[..., [2, 1, 0, 3]][::-1]  # reverse rows
    xor = bgra.tobytes()
    # AND mask: 1 bit per pixel, rows padded to 4 bytes, bottom-up; 1 = transparent
    mask_row = ((w + 31) // 32) * 4
    mask = bytearray(mask_row * h)
    alpha_rows = a[..., 3][::-1]
    for y in range(h):
        row = alpha_rows[y]
        for x in range(w):
            if row[x] == 0:
                mask[y * mask_row + (x >> 3)] |= 0x80 >> (x & 7)
    hdr = struct.pack(
        "<IiiHHIIiiII",
        40,            # biSize
        w,             # biWidth
        h * 2,         # biHeight (XOR + AND)
        1,             # biPlanes
        32,            # biBitCount
        0,             # biCompression = BI_RGB
        len(xor) + len(mask),  # biSizeImage
        0, 0, 0, 0,
    )
    return hdr + xor + bytes(mask)


def png_bytes(ic: Image.Image) -> bytes:
    import io as _io
    buf = _io.BytesIO()
    ic.save(buf, format="PNG")
    return buf.getvalue()


frames = [(s, bmp_frame(imgs[s])) for s in [16, 24, 32, 48, 64, 128]]
frames.append((256, png_bytes(imgs[256])))

ico = bytearray()
ico += struct.pack("<HHH", 0, 1, len(frames))
offset = 6 + 16 * len(frames)
for s, data in frames:
    wb = 0 if s >= 256 else s
    ico += struct.pack("<BBBBHHII", wb, wb, 0, 0, 1, 32, len(data), offset)
    offset += len(data)
for _, data in frames:
    ico += data
with open(os.path.join(OUT, "fuck.ico"), "wb") as f:
    f.write(ico)

# 预览图：第一行小尺寸 + 第二行大图/深底/托盘 24px 16px（行间留够空间不重叠）
prev = Image.new("RGBA", (1100, 620), (235, 238, 242, 255))
x = 20
for s in [16, 24, 32, 48, 64, 128, 256]:
    ic = imgs[s]
    prev.paste(ic, (x, 24), ic)
    x += s + 20
big = imgs[256]
prev.paste(big, (20, 330), big)
dark = Image.new("RGBA", (256, 256), (30, 32, 36, 255))
dark.paste(big, (0, 0), big)
prev.paste(dark, (300, 330))
tray = Image.new("RGBA", (200, 200), (32, 32, 32, 255))
tray.paste(imgs[24], (30, 40), imgs[24])
tray.paste(imgs[16], (90, 44), imgs[16])
prev.paste(tray, (600, 330))
os.makedirs(os.path.join(ROOT, "_tmp"), exist_ok=True)
prev.save(os.path.join(ROOT, "_tmp", "icon-preview.png"))
print("crop", (int(x0), int(y0), int(x1), int(y1)), "ink", ink_rgb.astype(int).tolist(), "ico", len(ico), "B, files:", sorted(os.listdir(OUT)))

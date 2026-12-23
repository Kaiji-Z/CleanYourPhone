"""从 app-icon.svg 生成应用图标的各个尺寸。

产物（都在 resources/assets/）：
  icon.ico   Windows 可执行文件 / 任务栏图标，内含 16~256 共 8 个尺寸
  icon.png   512px 通用母版：窗口图标（iced 的 img 特性）、Linux 桌面、README

改 resources/icons/app-icon.svg 后重跑：
  target/icon-venv/Scripts/python.exe -I resources/icons/build_app_icon.py
依赖：pillow、resvg-py（装在任选一个虚拟环境里即可，不要装进全局）。
"""

from __future__ import annotations

import io
import sys
from pathlib import Path

import resvg_py
from PIL import Image

HERE = Path(__file__).resolve().parent
SVG = HERE / "app-icon.svg"
OUT = HERE.parent / "assets"

ICO_SIZES = [16, 24, 32, 48, 64, 96, 128, 256]


def render(size: int) -> Image.Image:
    """把 SVG 画成 size×size 的 RGBA 位图。"""
    png = resvg_py.svg_to_bytes(
        svg_string=SVG.read_text(encoding="utf-8"),
        width=size,
        height=size,
    )
    return Image.open(io.BytesIO(bytes(png))).convert("RGBA")


def main() -> int:
    if not SVG.is_file():
        print(f"找不到 {SVG}", file=sys.stderr)
        return 1
    OUT.mkdir(parents=True, exist_ok=True)

    # 每个尺寸都从 SVG 直接光栅化（而不是从大图降采样），
    # 这样线条在各尺寸下都是锐的
    frames = {s: render(s) for s in ICO_SIZES}
    master = render(512)

    # Pillow 存 ICO 时：给了 `sizes` 就按这个清单出帧；`append_images` 里有
    # 尺寸完全匹配的帧就直接用，没有的才从主图降采样。两者都给，每档才都是
    # 直接光栅化的那张
    biggest = frames[256]
    biggest.save(
        OUT / "icon.ico",
        format="ICO",
        sizes=[(s, s) for s in ICO_SIZES],
        append_images=[frames[s] for s in ICO_SIZES if s != 256],
    )
    master.save(OUT / "icon.png")

    ico = Image.open(OUT / "icon.ico")
    print("icon.ico", f"{(OUT / 'icon.ico').stat().st_size:>8,d} bytes", sorted(ico.ico.sizes()))
    print("icon.png", f"{(OUT / 'icon.png').stat().st_size:>8,d} bytes", master.size)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

"""从仓库里的可变字体子集生成界面用的三个静态字重。

    python -I resources/fonts/build_weights.py

输入  resources/fonts/NotoSansSC-Subset.ttf   （Noto Sans SC 可变字体，wght 100–900）
输出  resources/assets/NotoSansSC-{Regular,Medium,Bold}.ttf

为什么要这一步（踩过的坑）：
- 只嵌入 Regular 时，界面请求粗体会**静默**回退成常规字重，没有任何报错，
  标题和正文一个粗细。所以 500 / 700 必须真的各有一份字面。
- 字体匹配按「家族名 + 字重」进行。三个字面的字体家族名（name ID 16）必须
  完全相同（都是 "Noto Sans SC"），只靠字重区分；这样 500 没加载成功时也会
  自然退回同一家的 400，而不是整段换成系统字体。
- 旧的 Regular 子集不含 ASCII（字母、数字、空格、标点），界面里的
  "USB"、"62%"、"v1.3.1" 都在借用系统字体。现在统一带上源字体的全部码位
  （`subset-charset.txt` 圈定的范围 + ASCII）：手机上的应用名什么字都有，
  缺字会临时换成系统字体，粗细和周围对不上。

覆盖范围由 `NotoSansSC-Subset.ttf` 决定，要增删用字先重新生成它，再跑本脚本。
每个字重约 2.3 MB，三个共约 6.8 MB，编译进二进制。

需要 fontTools（pip install fonttools）。输出文件提交进仓库，平时不需要重跑。
"""

import os
import sys

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.ttLib.tables._n_a_m_e import NameRecord
from fontTools.varLib.instancer import instantiateVariableFont

HERE = os.path.dirname(os.path.abspath(__file__))
SOURCE = os.path.join(HERE, "NotoSansSC-Subset.ttf")
OUT_DIR = os.path.join(os.path.dirname(HERE), "assets")

FAMILY = "Noto Sans SC"
ASCII = range(0x20, 0x7F)

# (文件名, wght, name ID 1 老式家族名, name ID 2 老式样式名, name ID 17 排版样式名,
#  PostScript 名, 是否粗体)。写法跟 Google Fonts 发布的静态字面一致
WEIGHTS = [
    ("NotoSansSC-Regular.ttf", 400, FAMILY, "Regular", "Regular", "NotoSansSC-Regular", False),
    ("NotoSansSC-Medium.ttf", 500, FAMILY + " Medium", "Regular", "Medium", "NotoSansSC-Medium", False),
    ("NotoSansSC-Bold.ttf", 700, FAMILY, "Bold", "Bold", "NotoSansSC-Bold", True),
]

# 版权、许可、商标、厂商链接这些长字段原样从源字体拷过来
COPIED_IDS = [0, 5, 7, 8, 9, 10, 11, 13, 14]


def build_name_table(source, legacy_family, legacy_subfamily, subfamily, psname):
    new = source["name"].__class__()
    new.names = []
    version = source["name"].getDebugName(5) or ""

    def add(nid, text, windows=True, mac=False):
        if windows:
            rec = NameRecord()
            rec.platformID, rec.platEncID, rec.langID, rec.nameID = 3, 1, 0x409, nid
            rec.string = text  # 编译时转成 UTF-16BE
            new.names.append(rec)
        if mac:
            rec = NameRecord()
            rec.platformID, rec.platEncID, rec.langID, rec.nameID = 1, 0, 0, nid
            rec.string = text.encode("mac-roman", errors="replace")
            new.names.append(rec)

    for nid in COPIED_IDS:
        recs = [r for r in source["name"].names
                if r.nameID == nid and (r.platformID, r.platEncID) in ((3, 1), (1, 0))]
        if recs:
            recs.sort(key=lambda r: r.platformID)
            add(nid, recs[0].toUnicode(), windows=True)
        elif nid == 11:
            add(11, "https://fonts.google.com/noto", windows=True)

    add(1, legacy_family, windows=True, mac=True)
    add(2, legacy_subfamily, windows=True, mac=True)
    add(3, f"{psname};{version}".rstrip(";"), windows=True, mac=True)
    # 全名：样式是 "Regular" 时就是家族名本身（"Noto Sans SC"、"Noto Sans SC Medium"）
    full_name = legacy_family if legacy_subfamily == "Regular" else f"{legacy_family} {legacy_subfamily}"
    add(4, full_name, windows=True, mac=True)
    add(6, psname, windows=True, mac=True)
    # 字体匹配真正读的是这两个：排版用家族名 + 排版用样式名
    add(16, FAMILY, windows=True, mac=True)
    add(17, subfamily, windows=True, mac=True)
    return new


def build(vf_source, codepoints, out_path, wght, legacy_family, legacy_subfamily, subfamily, psname, bold):
    font = TTFont(vf_source)
    instantiateVariableFont(font, {"wght": wght}, inplace=True, updateFontNames=False)

    opts = subset.Options()
    opts.glyph_names = False  # post 3.0，不带字形名，体积更小
    opts.name_IDs = ["*"]
    opts.name_legacy = True
    opts.name_languages = ["*"]
    opts.notdef_outline = True
    opts.recalc_timestamp = False
    subsetter = subset.Subsetter(options=opts)
    subsetter.populate(unicodes=codepoints)
    subsetter.subset(font)

    font["name"] = build_name_table(font, legacy_family, legacy_subfamily, subfamily, psname)
    # STAT 是给可变字体描述轴用的，静态字面用不上，留着还是源字体的旧数据
    if "STAT" in font:
        del font["STAT"]

    os2 = font["OS/2"]
    os2.usWeightClass = wght
    italic, bold_bit, regular = 0x01, 0x20, 0x40
    if bold:
        os2.fsSelection = (os2.fsSelection | bold_bit) & ~regular
        font["head"].macStyle |= 0x01
    else:
        # 规范：400 和 500 都算「常规」，置 REGULAR 位
        os2.fsSelection = (os2.fsSelection | regular) & ~bold_bit
        font["head"].macStyle &= ~0x01
    os2.fsSelection &= ~italic

    font.save(out_path)
    return out_path


def verify(paths):
    """三个字面必须：字符集完全一致、含 ASCII、同一家族名、字重 400/500/700。"""
    cmaps = []
    for path, expected in zip(paths, [400, 500, 700]):
        font = TTFont(path)
        cps = set(font.getBestCmap().keys())
        cmaps.append(cps)
        assert font["OS/2"].usWeightClass == expected, (path, font["OS/2"].usWeightClass)
        assert font["name"].getDebugName(16) == FAMILY, path
        assert all(cp in cps for cp in ASCII), f"{path}: 缺 ASCII"
        assert font["post"].formatType == 3.0, (path, font["post"].formatType)
        print(f"  {os.path.basename(path)}: {font['maxp'].numGlyphs} 字形, "
              f"{os.path.getsize(path):,} 字节, 字重 {expected}")
    assert cmaps[0] == cmaps[1] == cmaps[2], "三个字重的字符集不一致"
    print(f"  字符集一致：{len(cmaps[0])} 个码位（含 ASCII 95 个）")


def main():
    if not os.path.isfile(SOURCE):
        sys.exit(f"找不到源字体：{SOURCE}")
    available = set(TTFont(SOURCE).getBestCmap().keys())
    codepoints = available | set(ASCII)
    print(f"源字体 {len(available)} 个码位，取 {len(codepoints)} 个")

    outputs = []
    for filename, wght, legacy_family, legacy_subfamily, subfamily, psname, bold in WEIGHTS:
        out_path = os.path.join(OUT_DIR, filename)
        build(SOURCE, codepoints, out_path, wght, legacy_family, legacy_subfamily,
              subfamily, psname, bold)
        outputs.append(out_path)
    verify(outputs)


if __name__ == "__main__":
    main()

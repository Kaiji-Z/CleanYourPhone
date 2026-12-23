# NOTICE / 致谢

CleanYourPhone（擦机）是 [UAD-ng](https://github.com/Universal-Debloater-Alliance/universal-android-debloater-next-generation)
的衍生作品，感谢 Universal-Debloater-Alliance 与全体贡献者。

## 许可

- 本项目代码：**GPL-3.0**（继承上游）。上游版本基线：v1.3.1 及其后的 main 提交。
- 内置的 Android platform-tools（adb 等）：**Apache-2.0**，Copyright (C) The Android Open
  Source Project。随应用分发其 `NOTICE.txt`，解包位置见
  `crates/cyp-core/src/adb_bundle.rs`；版本固定为 37.0.4，SHA-256 校验于 `build.rs`。
- 界面字体：**Noto Sans SC 子集**，SIL Open Font License 1.1
  （https://github.com/google/fonts/blob/main/ofl/notosanssc/OFL.txt，全文见
  `resources/fonts/OFL.txt`）。子集裁剪自上游可变字体，含 GB2312 全集。内嵌的三个字重
  （`resources/assets/NotoSansSC-{Regular,Medium,Bold}.ttf`）由这份子集用
  `resources/fonts/build_weights.py` 在 400 / 500 / 700 三个字重上静态实例化得到，未改动字形。
- 界面图标：**Lucide**（https://lucide.dev），ISC License，Copyright (c) Lucide Icons and
  Contributors；其中部分图标源自 Feather 项目。原样放在 `resources/icons/`，许可证全文见
  `resources/icons/LICENSE`。
- 应用图标：本项目自绘（`resources/icons/app-icon.svg`，随本项目以 GPL-3.0 发布），不含任何
  上游素材。`resources/assets/icon.ico` 与 `icon.png` 由 `resources/icons/build_app_icon.py`
  从该 SVG 生成，不手改生成物。
- 图标渲染（SVG 解码与光栅化）：**resvg / usvg**，MPL-2.0，作为 iced 的 `svg` 特性引入。

## 数据来源

规则库（`data/`）中的清单数据来自以下项目，均按其声明许可引入：

| 来源 | 许可 | 用途 |
|---|---|---|
| UAD-ng `uad_lists.json` | GPL-3.0 | 厂商预装包基线；Oem 清单按包名前缀补 OPPO/vivo/华为/荣耀/三星/魅族（`import-vendor`，上游 Recommended 保守降为 caution） |
| [fadeltd/xiaomi-debloater](https://github.com/fadeltd/xiaomi-debloater) `bloatware.json` | GPL-3.0 | MIUI/HyperOS 国行预装清单 |
| [Heznc/uad-ng-zh](https://github.com/Heznc/uad-ng-zh) 已译条目 | GPL-3.0 | 预装包说明的中文翻译 |
| [GKD](https://github.com/gkd-kit/gkd)（gkd.li）v1.13.2 官方 APK | GPL-3.0 | 「防打扰」一键安装的内嵌安装包（build.rs 固定版本 + SHA-256 校验；GKD 的订阅规则文件是我们自己维护的 `data/gkd/cyp-elder.json5`，不包含他人订阅） |
| 国家计算机病毒应急处理中心（CVERC）通报 | 公开事实 | 流氓应用证据（附原文链接，按名称匹配） |
| 工业和信息化部《关于涉诈情况突出APP的通报》 | 公开事实 | 流氓应用记录：官方附件 PDF 带包名（`import-miit`），逐包引用并附原文链接 |

通报数据只引用官方公开的事实（应用名、日期、问题类别、原文链接）。CVERC 等不带包名的
通报按名称模糊匹配，仅进入「需人工确认」档；工信部涉诈通报的附件 PDF 公布了包名，据此
建立逐包证据（`confirmed` + 卸载建议），解析器以真实附件为夹具（`tools/cyp-tools/src/miit.rs`）。
不作任何「病毒/木马」定性表述；如内容有误请提 issue 纠正，我们会核实后移除。

## 商标与归属

CleanYourPhone 与 UAD-ng、Google、小米、华为、荣耀、OPPO、vivo 等公司无任何隶属或认可关系。
各公司名称仅用于识别兼容的设备与软件。

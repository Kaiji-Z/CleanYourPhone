<div align="center">

<img src="resources/assets/icon.png" alt="擦机 CleanYourPhone" width="112" height="112">

# 擦机 · CleanYourPhone

**给爸妈一部干净的手机。**

[![CI](https://github.com/Kaiji-Z/CleanYourPhone/actions/workflows/ci.yml/badge.svg)](https://github.com/Kaiji-Z/CleanYourPhone/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Kaiji-Z/CleanYourPhone?label=%E4%B8%8B%E8%BD%BD)](https://github.com/Kaiji-Z/CleanYourPhone/releases)
[![License](https://img.shields.io/badge/License-GPL--3.0-blue.svg)](LICENSE)

公益 · 免费 · 开源 · 没有遥测

</div>

爸妈的安卓手机用久了越来越卡、广告越来越多：预装的推广组件、被诱导装上的应用、
不知道什么时候被打开的权限。**擦机**是一个桌面程序：子女用数据线把爸妈的手机连上电脑，
在一台电脑上做完「体检 → 一键清理 → 加固 → 出报告」。
**操作的是子女，老人什么都不用做，也不用学。**

[它解决什么问题](#它解决什么问题) ·
[特色](#特色) ·
[快速开始](#快速开始) ·
[下载与安装](#下载与安装) ·
[安全须知](#安全须知) ·
[已验证的范围](#已验证的范围) ·
[命令行](#命令行) ·
[从源码构建](#从源码构建) ·
[参与贡献](#参与贡献) ·
[常见问题](#常见问题) ·
[English](#english)

## 界面

五步走完：连接手机 → 体检 → 确认清理 → 加固 → 完成。以下截图用的是演示数据
（应用是虚构的，被通报的那条来自真实规则库），真实体检的样式一致。

| 连接手机 | 体检 | 确认清理 |
|---|---|---|
| ![](resources/screenshots/connect.png) | ![](resources/screenshots/checkup.png) | ![](resources/screenshots/review.png) |

| 二次确认 | 加固 | 完成 |
|---|---|---|
| ![](resources/screenshots/confirm.png) | ![](resources/screenshots/harden.png) | ![](resources/screenshots/report.png) |

## 它解决什么问题

| 爸妈手机上的常见问题 | 擦机怎么处理 | 能不能恢复 |
|---|---|---|
| 被主管部门通报过的涉诈、骚扰、仿冒应用 | 体检时报出来，写明依据；子女确认后卸载 | **不能**，所以要多确认一次 |
| 预装的广告、推广、数据上报组件 | 只「停用」，不卸载 | 能，在手机的「设置 → 应用管理」里随时恢复 |
| 被滥用的权限（悬浮窗、静默安装、无障碍、通知读取） | 收回来 | 能，重新授权就行 |
| 以后还会被装上、被打扰 | 加固：关掉几个开关，按品牌列出手机上该关的选项 | 能 |

「体检」只是查看，不改手机。真正改动之前会先保存一份快照，所以清理这一步整体上是有退路的。
每一步都能导出一份可以打印的报告，写清楚做了什么、还剩什么要在手机上手动做。

## 特色

- **五步走完**：连接手机 → 体检 → 确认清理 → 加固 → 完成。左侧栏标着走到哪一步，
  每一屏只有一个主按钮。
- **只做有依据的事**：流氓应用库的每一条都附有官方通报的原文链接；没有证据链接的条目
  进不了「建议处理」。
- **默认保守**：系统组件只停用、不卸载；第三方应用卸载前逐项列出，再确认一次；
  拿不准的归到「需要你确认」，默认不勾选。
- **先留后路**：清理之前自动保存一份快照，记录改动前的状态。
- **国内预装清单**：2 397 条国行预装组件的分级记录（小米、华为、荣耀、OPPO、vivo、三星、魅族，
  含上游清单的覆盖）。
- **行为体检**：除了应用本身，还检查谁占着无障碍、谁开着悬浮窗、谁能静默安装、
  装了什么新的、哪些半年没打开过。
- **保护名单**：微信、支付宝、银行、政务、医疗、出行、运营商、通讯类应用不出现在任何清理建议里，
  权限也不动。
- **加固**：清理之后，按品牌列出手机上值得关掉的开关和设置路径，其中一部分可以直接在手机上
  打开对应的那一页；也可以选择顺手关闭 USB 调试。还可以一键安装开源的 [GKD](https://gkd.li)，
  让它自动关掉「去评分」「开启通知」这类打扰弹窗。
- **自带 adb 和中文字体**：解压即用，全中文界面，不会出现方块字。
- **全程可演练**：命令行每一步都有 `--dry-run`，只列出将执行的操作，不碰手机。
- **高级模式**：保留上游 UAD-ng 的完整应用列表，留给懂的人。

## 快速开始

1. 从 [Releases](https://github.com/Kaiji-Z/CleanYourPhone/releases) 下载并解压（见[下载与安装](#下载与安装)）。
2. 双击运行 `CleanYourPhone`。
3. 在爸妈的手机上打开「USB 调试」，用数据线连上电脑。软件里按品牌写了怎么打开：
   小米 / 红米、华为、荣耀、OPPO / 一加 / 真我、vivo / iQOO、三星、魅族，其它品牌有通用步骤。
4. 点「开始体检」。体检只是查看，不会改动手机上的任何东西。
5. 在清单里确认要处理的项目，点「清理选中的 N 项」。勾选里有卸载时，会再确认一次。
6. 加固页：按清单在手机上关掉几个开关；需要的话一键安装 GKD。
7. 保存报告。报告是一份网页文件，可以直接打印。

全程大约 5 分钟。

## 下载与安装

到 [Releases](https://github.com/Kaiji-Z/CleanYourPhone/releases) 下载对应平台的压缩包。
每个版本都附有 `SHA256SUMS.txt`。

| 平台 | 下载这个 | 状态 |
|---|---|---|
| Windows 11 / 10（64 位） | `CleanYourPhone-windows.zip` | ✅ 已在 Windows 11 上实际使用；Windows 10 未测试 |
| macOS（Apple 芯片） | `CleanYourPhone-macos.zip` | 🧪 实验性：能构建，未实机验证 |
| macOS（Intel） | `CleanYourPhone-macos-intel.zip` | 🧪 实验性：能构建，未实机验证 |
| Linux（x86_64） | `CleanYourPhone-linux.tar.gz` | 🧪 实验性：能构建，未实机验证 |
| 命令行版 | `cyp-<平台>.zip` 或 `.tar.gz` | 桌面版的命令行版本 |

发布页上的 `CleanYourPhone-windows.exe` 和几个 `.tar.gz` 是给「关于」页的应用内更新用的，
手动下载请用上表里的压缩包。

- **Windows**：目前没有代码签名证书，第一次运行时 SmartScreen 会拦一下，点「更多信息」→「仍以运行」。
- **macOS**：同样没有签名。把 `CleanYourPhone.app` 拖进「应用程序」后**右键 → 打开**；
  或者在终端里执行 `xattr -dr com.apple.quarantine /Applications/CleanYourPhone.app`。
- **Linux**：`tar -xzf CleanYourPhone-linux.tar.gz && ./CleanYourPhone`，需要图形桌面。

校验下载是否完整：

```bash
# Windows
certutil -hashfile CleanYourPhone-windows.zip SHA256
# macOS / Linux
shasum -a 256 CleanYourPhone-linux.tar.gz
```

输出的那一串应该和 `SHA256SUMS.txt` 里对应的那一行一致。

## 安全须知

动手之前，请花一分钟读完。任何系统级修改都有风险，擦机把这些风险尽量收窄了，但不能降到零。

**擦机做了什么来保护手机**

- **体检不改手机。** 只有你点了「清理选中的 N 项」并确认之后才会动手机。
- **改之前先拍快照。** 清理前自动保存一份快照，记录每一项改动之前的状态；快照保存失败就不会开始清理。
- **系统组件只停用，不卸载。** 停用随时可以恢复，手机不会因为少了一个系统包而起不来。
- **第三方应用卸载前逐项列出，还要再确认一次。** 卸载不能恢复，应用的数据会一起没了。
- **有 60 个系统组件在任何模式下都不允许操作**（包括高级模式），其中有的删了会变砖。
- **保护名单里的应用不出现在任何清理建议里。**
- **体检结果只对体检时的那台手机有效。** 中途换了手机，旧结果作废。
- **规则库里带的命令只能用来打开系统设置页**，别的命令不会被执行。

**擦机不碰的东西**：照片、联系人、短信、聊天记录、文件。清理只涉及应用和系统设置。

**出了问题怎么恢复**

| 改动 | 怎么恢复 |
|---|---|
| 被停用的系统应用 | 手机的「设置 → 应用管理」里找到它，重新启用；或用命令行 `cyp enable <包名>` |
| 被收回的权限 | 在手机的设置里重新打开 |
| 被卸载的第三方应用 | 重新安装（应用数据找不回来） |
| 关闭的 USB 调试 | 在开发者选项里重新打开 |
| 安装的 GKD | 像普通应用一样卸载 |

**已知限制**

- 「按快照一键还原」还没有做成界面，目前只能像上面那样逐项手动恢复。
- 国行系统五花八门，清单里的预装组件没有在每一款真机上验证过。遇到问题请提
  [issue](https://github.com/Kaiji-Z/CleanYourPhone/issues)，附上手机型号和系统版本。

## 已验证的范围

擦机只声称自己验证过的东西。

| 环境 | 验证情况 |
|---|---|
| Windows 11 | ✅ 开发和实测环境，桌面版全流程走过 |
| Windows 10 | 未测试 |
| macOS、Linux | 每次提交都会构建并跑测试，但没有在真机上用过 |
| vivo（FuntouchOS 12 / Android 11）真机 | ✅ 体检、演练、加固页的 GKD 一键安装都实测通过 |
| Android 16 模拟器 | ✅ 体检 → 演练 → 真执行 → 复检，完整走通 |
| 小米、华为、荣耀、OPPO、三星、魅族 | 有清单和分品牌指引，还没有真机验证 |
| 纯血鸿蒙（HarmonyOS NEXT）、iOS | 没有 ADB 通道，用不了 |

真机上跑过的是体检和演练；清理的真执行只在模拟器上验证过。欢迎带着你的手机来补充：
见[参与贡献](#参与贡献)。

## 明确不做

- **不做「杀毒」。** 不说「病毒」「木马」，只说「曾被某部门通报（日期 / 批次）」和「检测到的行为」。
- **不碰不能碰的东西。** 有变砖案例的系统组件，任何模式下都不能操作。
- **不做开屏广告跳过。** 有法律风险。GKD 只用来关闭打扰性的弹窗，也不分发别人的订阅规则。
- **不收集任何数据。** 没有遥测、不上传。
- **不让老人操作。**

## 隐私

不收集、不上传任何数据。全部源码可审计。

程序唯一的联网行为是几个 `GET` 请求：拉取规则库和预装清单、检查新版本、下载程序更新。
体检记录、快照、报告都只存在你自己的电脑上。GKD 的安装包和订阅规则随程序一起发布，
经数据线传到手机，手机不用联网。

## 命令行

桌面版之外还有一个命令行 `cyp`，适合熟悉终端的人。每一步都支持 `--dry-run`。

```bash
cyp devices                                   # 列出已连接的手机
cyp checkup -d <序列号> --skip-labels          # 体检：分级清单、清理计划 plan.json、报告
cyp fix -d <序列号> --plan cyp-report/plan.json --dry-run   # 演练：只列出将执行的命令
cyp fix -d <序列号> --plan cyp-report/plan.json --yes       # 执行：先拍快照；不加 --yes 会逐条确认
cyp harden -d <序列号> --apply --dry-run       # 加固项演练
cyp enable -d <序列号> <包名…>                 # 恢复被停用或卸载的系统包
cyp --help                                    # 全部命令
```

连着多台手机时每条命令都要带 `-d`，免得打到别的手机上。

## 从源码构建

需要 Rust 1.85+（edition 2024）、`curl`，以及能访问 `dl.google.com` 和 GitHub：
构建脚本会下载固定版本（37.0.4）的 Android platform-tools 和固定版本的 GKD 安装包，
核对 SHA-256 后内嵌进程序，运行时不下载。

```bash
git clone https://github.com/Kaiji-Z/CleanYourPhone.git
cd CleanYourPhone
cargo build --release -p cyp-gui    # 桌面程序：target/release/CleanYourPhone(.exe)
cargo build --release -p cyp-cli    # 命令行：target/release/cyp(.exe)
```

离线构建时，把这两个环境变量指向本地文件（用绝对路径）：

```bash
export CYP_PLATFORM_TOOLS_ZIP="<platform-tools_r37.0.4-win.zip 的绝对路径>"
export CYP_GKD_APK="<gkd-v1.13.2.apk 的绝对路径>"
```

提交前跑一遍和 CI 相同的检查：

```bash
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo run -p cyp-tools -- validate data/      # 规则库：0 错误 0 警告
```

## 参与贡献

擦机是公益项目，欢迎各种形式的贡献：规则库数据、代码、文档、翻译，尤其是**真机反馈**。

模拟器覆盖不了国行系统的实际表现，所以最缺的是这些：

- 各品牌打开 USB 调试的真实步骤
- 国行系统里预装组件的实际表现
- 变砖、无法开机的案例（附设备型号、系统版本和操作序列）

提 issue 时请写明手机型号、系统版本、擦机版本和日志（「关于」页可以打开日志目录）。
开发约定、规则库的写法和项目红线见 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 常见问题

**连不上手机？**
换一根能传文件的数据线（有些线只能充电），确认手机上已经打开「USB 调试」并点过「允许」。
软件的连接页里有分品牌的图文步骤。

**会动微信、支付宝、银行应用吗？**
不会。这些应用在保护名单里，不出现在任何清理建议里，权限也不动。

**老人需要在手机上做什么吗？**
不需要。只有两件事例外：加固页列出的几个开关要在手机上手动关（软件里写了路径），
一键安装 GKD 时手机屏幕需要是解锁状态。

**为什么没有杀毒、清理垃圾、加速球这些功能？**
擦机只做有依据、可恢复、能说清楚的事。「垃圾清理」「内存加速」多半是吓唬人的，
不做。想管预装组件的高级用户可以切到高级模式。

**macOS / Linux 版能直接用吗？**
能构建，测试也通过，但还没有人在真机上完整用过。试过的话欢迎反馈。

## 致谢与许可

擦机基于 [UAD-ng](https://github.com/Universal-Debloater-Alliance/universal-android-debloater-next-generation)
（及其前身 UAD），在它的 ADB 设备管理和预装卸载能力之上，补上了自带 adb、全中文界面、
国行预装清单、流氓应用库、行为体检和简易模式。

规则数据来自 [fadeltd/xiaomi-debloater](https://github.com/fadeltd/xiaomi-debloater)、
[Heznc/uad-ng-zh](https://github.com/Heznc/uad-ng-zh)，以及工业和信息化部的公开通报。
界面字体是思源黑体（Noto Sans SC，OFL），图标来自 [Lucide](https://lucide.dev)（ISC）。
完整的致谢与许可见 [NOTICE.md](NOTICE.md)。

本项目以 [GPL-3.0](LICENSE) 发布，与上游一致。

**免责声明**：按现状提供，不附带任何担保。修改手机上的系统设置的风险由使用者承担。
请保留清理前保存的快照和报告。

## English

**CleanYourPhone** (擦机) is a free, open-source desktop app for adult children to clean up their
parents' Android phones over a USB cable: *checkup → one-click cleanup → hardening → printable report*.
The operator is the child at the computer; the parent does nothing.

It targets Chinese Android ROMs (MIUI / HyperOS, EMUI / HarmonyOS ≤ 4, ColorOS, OriginOS / FuntouchOS,
One UI, Flyme) with a curated list of 2,397 preinstalled components, a database of 61 apps with official
public notices (each entry links to the source), and behavior checks (accessibility, overlay windows,
silent installs, notification access, newly installed and long-unused apps).

Safety rails: a snapshot is saved before any change, system packages are disabled (reversible) instead of
uninstalled, third-party uninstalls are listed and confirmed twice, protected apps (WeChat, Alipay, banks,
government, …) never appear in suggestions, 60 components with brick reports cannot be touched in any mode,
and every command supports `--dry-run`. No telemetry.

It is a fork of [UAD-ng](https://github.com/Universal-Debloater-Alliance/universal-android-debloater-next-generation)
under GPL-3.0. The UI is Chinese only. Windows is tested; macOS and Linux builds are experimental.

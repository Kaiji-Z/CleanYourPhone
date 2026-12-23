# CleanYourPhone · 擦机

> 给爸妈一部干净的手机。公益、免费、开源（GPL-3.0）。

## 定位

一款 **Windows 桌面软件**（后续支持 macOS / Linux），让子女用数据线连上父母的安卓手机后，完成
「体检 → 一键清理 → 加固 → 出报告」。它清除流氓应用和预装广告组件，让不擅长操作手机的老人
也能用上干净流畅的手机。**操作者是子女，老人不做任何操作。**

技术基线：fork 自
[UAD-ng](https://github.com/Universal-Debloater-Alliance/universal-android-debloater-next-generation)
v1.3.1（GPL-3.0），复用其 ADB 执行、预装卸载/停用/恢复、快照备份与跨平台构建；
在其上新增自带 adb、全中文界面、国内 ROM 预装清单、第三方流氓应用库与行为体检。

## 开工必读

1. **先跑基线**：`cargo build --workspace`、`cargo test -p cyp-core`。全绿再动手。
2. 构建需要 `CYP_PLATFORM_TOOLS_ZIP` 指向 platform-tools 37.0.4 的 zip（SHA-256 校验写在
   `crates/cyp-core/build.rs`；本机可把任意官方 zip 放进 `target/cyp-cache/`，build.rs
   会自己下载并缓存）。路径必须是**绝对路径**（相对路径按 `crates/cyp-core/` 解析，会找不到）。
   不要用未校验的 zip，除非设置 `CYP_PLATFORM_TOOLS_ALLOW_UNPINNED=1`。
3. 解析器改动必须带**真实设备输出**做夹具测试。夹具在 `crates/cyp-core/src/cyp/appinfo.rs`
   的 tests 模块（Android 16 模拟器实测采样）。国产 ROM 的格式可能不同，有真机样本就补夹具。
4. 网络注意：本机 cargo 需要 `CARGO_HTTP_MULTIPLEXING=false`（HTTP/2 复用会卡死）；
   仓库数据源在 `crates/cyp-core/src/cyp/sources.rs` 统一管理，改地址只改那里。
5. `data/` 的四个 JSON（rogue_apps / china_vendor / protect_list / manual_tasks）经
   `include_str!` 编译进二进制（见 `rules.rs`），改数据后必须重新编译才生效；
   改完跑 `cargo run -p cyp-tools -- validate data/`（校验器：`tools/cyp-tools/src/validate.rs`）。
   数据更新走导入器：`import-miit`（工信部涉诈通报 PDF → rogue_apps.json，批次 URL
   人工发现）、`import-vendor`（上游 Oem 清单按厂商前缀合并）+ `merge-upstream`；
   都是只补缺、幂等，不会覆盖人工维护的条目。
6. CI（`.github/workflows/ci.yml`）用**最新稳定版**工具链，在 Windows / macOS / Linux 上各跑一遍
   fmt、clippy、测试，外加规则库校验。本机的 Rust 可能落后好几个版本：本地 clippy 全绿不代表 CI 全绿
   （新版 clippy 多出的规则本地看不到），反过来 `Option::map_or_default` 这类本机还不稳定的 API
   本地直接编译不过。写两边都成立的代码；CI 日志里出现本地没报的 `clippy::…` 就是这种情况。
   发版流程见 `RELEASE.md`。
7. 仓库历史从 v1.0.0 重新起步（2026-12-23）：`git log` 里只有一个起始提交和之后的提交。更早的历史——
   fork 自 UAD-ng 的两千多个提交，以及我们在它上面的 23 个提交——没有带过来，也没有留存（备份已删）。
   想知道那段时间做过什么，看 `VERIFICATION.md` 的状态表，不要去翻提交记录；要查上游自己的提交，
   去 UAD-ng 的仓库。基于 UAD-ng 这件事不变：出处、许可、致谢在 `NOTICE.md`。

## 红线（任何改动不得违反）

1. **never_touch 名单在一切模式下不可操作**，包括高级模式。名单在 `data/china_vendor.json`
   （`neverTouch: true`）与 `upstreamOverrides`。变砖案例：上游 issues #1400 #1284 #1069 #718。
2. **保护名单（微信、支付宝、银行、政务……）不出现在任何清理建议里**，权限也不动。
   名单在 `data/protect_list.json`；判断在 `Rules::is_protected_app`，
   计划构建（`plan::CleanPlan::build`）里还有第二道闸。
3. **系统包默认只停用（可逆），不卸载**；第三方应用卸载前必须明确列出并确认。
4. **任何修改设备前必须先拍快照**（`fixup::execute` 已强制；改执行流程时不得绕过）。
5. **全流程必须支持 `--dry-run`**。
6. **文案纪律**：只写「曾被某部门通报（日期/批次）」和「检测到的行为」，不写「病毒/木马」。
   每条流氓应用记录必须带证据链接；无证据的进不了 A 档（`Rules::is_confirmed_rogue`）。
7. **GKD 订阅不做开屏广告跳过**（法律风险，李跳跳事件），只做防误触与关闭打扰性弹窗；
   不再分发他人的订阅规则，只给链接。GKD 本体是 GPL-3.0，官方 APK 固定版本
   （SHA-256 校验，见 `crates/cyp-core/build.rs`）内嵌发布，一键安装走
   `cyp/gkd.rs`；升级 GKD 版本时要同步核对 `cyp/gkd.rs` 里的界面文案常量。
8. 不做遥测、不上传任何用户数据；应用唯一的网络行为是拉取规则库和检查更新。
   GKD 安装包是编译期内嵌（不是运行时下载）；订阅导入经 `adb reverse` 走数据线
   本地传输，手机不用联网。
9. 上游是 GPL-3.0，本项目同协议。`data/` 引入的第三方清单（GPL-3.0）在 NOTICE.md 致谢；
   不要引入未声明许可证的数据（如多数 GKD 社区订阅）。

## 验证协议

完成 = 机器可查证（详见 `VERIFICATION.md`）：

```bash
export CYP_PLATFORM_TOOLS_ZIP="<platform-tools zip 的绝对路径>"
export CARGO_HTTP_MULTIPLEXING=false
cargo fmt --check
cargo clippy --workspace --all-features --all-targets -- -D warnings
cargo test --workspace --all-features
cargo run -p cyp-tools -- validate data/      # 规则库：0 错误
```

涉及设备行为时，另跑模拟器端到端（Pixel_7 AVD，Android 16）：

```bash
target/debug/cyp.exe checkup --skip-labels --out <dir>   # 体检
target/debug/cyp.exe fix --plan <dir>/plan.json --dry-run
```

**改了界面（`crates/cyp-gui`）**：先读 `DESIGN.md`（怎么画）和 `PRODUCT.md`（给谁用、不做什么）。
测试不开窗口就能把界面画成图，改完重新生成并**逐张打开看**——对比度测试拦不住
「按钮被挤成一条」「文字压到滚动条」这类版式问题：

```bash
CYP_UI_SNAPSHOTS=1 cargo test -p cyp-gui --lib     # PNG 落在 target/ui-snapshots/
```

动效全在 `crates/cyp-gui/src/motion.rs`，视图按传入的时刻算出该画什么样（`view_at`）；
外壳只在有动画进行时订阅 16 ms 定时器。换步骤、开关弹窗、勾选、开始 / 结束后台工作
必须走 `goto` / `open_dialog` / `close_dialog` / `pop` / `set_running`，不要直接改字段——
动效和「做完才拿掉」的收尾都挂在这几个入口上。系统关掉「动画效果」时全部直接落在终态
（测试用 `CYP_REDUCE_MOTION=1`）。机器验证到无头截图为止；真实窗口里「顺不顺」由人自己开窗口看，
自动化不要去驱动真实窗口——不发真实鼠标键盘输入、不移动光标、不把窗口提到前台，电脑前坐着人。
交付说明必须区分「已验证」与「只能人眼或真机判断」的部分。

## 目录速览

| 位置 | 内容 |
|---|---|
| `crates/cyp-core/src/cyp/` | 我们的领域层（规则库/体检/计划/执行/加固/报告/上次体检记录） |
| `crates/cyp-core/src/cyp/appinfo.rs` | 第三方应用画像与行为采集（解析器夹具在此） |
| `crates/cyp-core/src/cyp/apkmeta.rs` | APK 显示名/安装来源解析（设备端 app_process） |
| `crates/cyp-core/src/adb_bundle.rs` + `build.rs` | 内置 adb |
| `crates/cyp-core/src/cyp/sources.rs` | 全部下载源（规则库、上游清单、发布页；检查更新也走这里） |
| `PRODUCT.md` | 产品事实：一句话、给谁用、解决什么、明确不做 |
| `DESIGN.md` | 界面设计约定：为谁设计、令牌、组件、外壳与五屏、动效、文案规范 |
| `crates/cyp-gui/src/theme.rs` | 设计令牌：浅色 / 深色两套主题的颜色、字号、间距、圆角 + 对比度测试 |
| `crates/cyp-gui/src/style.rs` | iced 控件样式，只从令牌取色 |
| `crates/cyp-gui/src/motion.rs` | 动效：时长、缓动、补间 / 脉冲 / 循环、「减少动效」判断 |
| `crates/cyp-gui/src/widgets/kit.rs` | 新界面基础组件（主按钮/次要按钮/可勾选的列表行/标签/提示条） |
| `crates/cyp-gui/src/widgets/sidebar.rs` | 简易模式的左侧栏（品牌、手机、五个步骤） |
| `crates/cyp-gui/src/widgets/icon.rs` | Lucide 图标枚举（`resources/icons/`） |
| `crates/cyp-gui/src/widgets/text.rs` | 文字规格（title/lead/heading/label/body/small/caption） |
| `crates/cyp-gui/src/views/elder.rs` | 简易模式五步界面（默认首页） |
| `crates/cyp-gui/src/views/about.rs` | 关于页（版本、更新、链接） |
| `crates/cyp-gui/src/snapshot.rs` | 测试用无头截图（不开窗口把界面画成 PNG） |
| `crates/cyp-gui/src/i18n.rs` | 界面中文化 `tr()`、下拉框选项 `Zh`、中文字体 |
| `crates/cyp-cli/src/elder.rs` | 命令行 checkup / fix / harden / labels / render |
| `data/` | 规则库（JSON，schema 见 `cyp/rules.rs`；GKD 订阅在 `data/gkd/`） |
| `resources/fonts/` | Noto Sans SC 子集（OFL）+ `build_weights.py`（生成三个字重） |
| `resources/icons/` | Lucide 界面图标（ISC）；应用图标矢量源 `app-icon.svg` + 生成脚本 `build_app_icon.py`（产物是 `resources/assets/icon.ico`、`icon.png`，不手改） |
| `resources/assets/` | 内嵌字体：Noto Sans SC 三个字重、上游的图标字体 |
| `tools/cyp-tools/` | 数据校验/合并/通报导入工具（`cargo run -p cyp-tools -- validate data/`） |
| `docs/` | GKD 订阅说明等文档 |

# VERIFICATION.md · 验证协议

完成 = 机器可查证：静态检查、单元测试、数据校验、模拟器端到端全部单命令可复现。

## 1. 静态检查（每次改动后必跑）

```bash
export CYP_PLATFORM_TOOLS_ZIP="<platform-tools zip 的绝对路径>"
export CARGO_HTTP_MULTIPLEXING=false
cargo fmt --check
cargo clippy --workspace --all-features --all-targets -- -D warnings   # `--` 不能省，否则 cargo 不认识 -D
cargo test --workspace --all-features
```

CI（`.github/workflows/ci.yml`）在 Windows / macOS / Linux 上各跑一遍这组命令（带 `--locked`），
外加规则库校验；用的是最新稳定版工具链，本机工具链落后时新 clippy 的规则只在 CI 上出现。
纯文档改动（`*.md`、`docs/`、模板）不触发 CI。

### 1b. 界面（改了 `crates/cyp-gui` 时）

界面测试不开窗口：用 iced 的 CPU 渲染后端把界面树画成位图，和正式运行的布局、字体、图标一致。

```bash
cargo test -p cyp-gui --lib                        # 渲染 + 对比度断言 + 动效断言，不落盘
CYP_UI_SNAPSHOTS=1 cargo test -p cyp-gui --lib     # 另存 PNG 到 target/ui-snapshots/，逐张打开看
```

- `theme::tests`：正文 / 说明 / 各语义色在每个底色和浅底上 ≥ 4.5:1，可交互控件边框 ≥ 3:1（浅色、深色两套）；
  发丝线和画布的对比度在 1.1–2.0 之间；主色的每个候选都过同一组断言
- `views::elder::tests`：卸载必经二次确认（红线 3）、可逆操作不弹窗；`OpenSetting` 只放行
  `am start -a android.settings.<名字>`，前缀之后只许大写字母、数字、`_`、`.`（`;`、`$()`、反引号、空白一律拒绝——
  `adb shell` 会把整条字符串再交给手机上的 sh 解释一遍）；体检结果绑定设备：中途换机作废，
  换机后不能拿旧结果清理或加固
- `motion::tests` + `views::elder::tests` 里的动效测试：把时钟固定住，在起点、中途、终点上断言画出来的值
  （换页落位、侧栏高亮、只有刚做完的那一步弹、进度追上来、弹窗开着时一定看得见、淡完了才拿掉）；
  走完以后不再要帧；「减少动效」时直接是终态。`wipe_lead_stays_visible_at_both_ends` 直接数像素，
  守着擦痕亮点在两端不被挤没（`FillPortion(0)` 的布局陷阱）。测试构建不读系统的「动画效果」设置：
  动效恒为开启，要测「减少动效」用 `motion::with_reduced`。否则关了动画的开发机、没有桌面的 CI 会话上
  这组测试会挂（Windows CI 上真的挂过 9 个）
- `motion_filmstrip_renders`：把换页、勾选、忙碌循环、完成页、弹窗各拍几帧（`motion-*.png`），
  时钟固定在动作之后的第 N 毫秒，逐帧看有没有错位、闪白、裁剪过头
- `rules::tests`：装载规则库时，编译内嵌的 never_touch / 保护名单是底线，缓存里的规则库只能更严；
  规则库测试锁不可重入，嵌套获取直接报错（以前是整套测试一起卡死）
- `every_screen_renders` / `shell_screens_render` / `simple_mode_screens_render_with_sidebar`：
  每一屏在浅色、深色、最小窗口下都真的画出了内容（非空白）
- 版式问题（按钮被挤扁、文字压到滚动条）只能靠看截图发现，测试拦不住

真窗口里的两条路径是**人工步骤**（状态表里记为「需人工」）：由人自己开窗口、连模拟器走一遍，
**不接真机**，只走到演练：

```bash
cargo run -p cyp-gui                                    # 正常动效
CYP_REDUCE_MOTION=1 cargo run -p cyp-gui                # 模拟系统关掉「动画效果」：全部直接落在终态
```

无头截图拍不出「顺不顺」，这一层只能人眼看；机器验证的标准到无头截图为止。
自动化（包括 AI 助手）不要去驱动真实窗口：不发送真实鼠标键盘输入、不移动光标、不把窗口提到前台——
电脑前坐着人，这些都会打断正在做的事。系统「动画效果」开关本身（设置 → 辅助功能 → 视觉效果）
同样只能靠人眼确认，环境变量只是同一道开关的另一个入口。

## 2. 数据校验

```bash
cargo run -p cyp-tools -- validate data/   # 0 错误 0 警告 = 通过
```

校验器断言（`tools/cyp-tools/src/validate.rs`）：
- 每条流氓应用必须有名称；`confirmed` 条目必须有证据且 `action=uninstall`
- 每条 `confirmed` 流氓应用的证据链接必须是真实的 http(s) URL（判据 7）
- 国内预装条目必须有包名与中文名；分级只能是 safe / caution / danger
- 有变砖案例来源（brick-report）的条目必须标 `neverTouch`
- 保护名单微信/支付宝/银行/政务类只增不减；与流氓库交叉比对
- GKD 订阅可被 JSON5 解析；任何规则不得匹配「跳过」（不做开屏，红线 7）

## 3. 模拟器端到端（涉及设备行为时必跑）

环境：`Pixel_7` AVD（Android 16，Google Play 镜像），`emulator -avd Pixel_7 -no-window`。
从快照恢复后偶尔会出现 `pm` 一直报 `Broken pipe`（包管理服务卡住），这时加 `-no-snapshot-load` 冷启动。
连着多台设备时每条命令都要带 `-d`，免得打到别的手机上。

```bash
ADB="$ANDROID_HOME/platform-tools/adb.exe"
U="target/debug/cyp.exe"

# 制造一个真实的行为问题
$ADB -s emulator-5554 shell appops set <测试包> REQUEST_INSTALL_PACKAGES allow

# 体检 → 应出现 A 档发现
$U checkup -d emulator-5554 --skip-labels --out /tmp/cyp-e2e

# 演练 → 列出命令但不修改设备；执行前后 `appops get` 保持 allow
$U fix -d emulator-5554 --plan /tmp/cyp-e2e/plan.json --dry-run

# 真执行 → appops 恢复 default，快照文件生成（打开看一眼：记录的是设备上的真实原值）
$U fix -d emulator-5554 --plan /tmp/cyp-e2e/plan.json --yes

# 复检 → A 档清零
$U checkup -d emulator-5554 --skip-labels --out /tmp/cyp-e2e
```

## 4. 安全断言（规则改动时必跑，见 `cargo test -p cyp-core plan::tests` 和 `rules::tests`）

- `protected_and_never_touch_are_dropped`：保护名单与 never_touch 在任何档位都不会进入计划
- `conservative_plan_keeps_only_tier_a`：保守档只勾选 A 档
- `review_only_findings_never_execute`：人工确认项永远不会被执行
- `confirmed_rogue_requires_evidence_and_uninstall_action`：无证据的流氓记录不会自动卸载
- `confirmed_rogue_without_evidence_stays_out_of_tier_a`：同上，但走的是体检的运行时判定路径——
  规则库刷新下来的数据不一定经过 validate，这道闸不能只靠数据校验
- `cached_rules_can_only_be_stricter_than_the_embedded_ones` / `loaded_rules_keep_every_embedded_protection`：
  缓存里的规则库（将来的远程更新）不能放开或删掉内嵌的禁止操作条目和保护条目
- `gkd_installed_by_us_is_only_mentioned_never_scheduled_for_removal`：擦机自己装的 GKD 的无障碍服务
  只提醒、不进清理计划（否则清理一次就把加固步骤刚装好的 GKD 关掉）
- `restore_targets_the_user_recorded_in_the_backup`：恢复命令对着快照里记的那个用户

## 5. 状态记录

| 日期 | 项目 | 状态 |
|---|---|---|
| 2026-12-19 | 基线（上游 main @ 61fda8b）build + 26 测试 | ✅ 全绿 |
| 2026-12-19 | cyp 领域层 + 内置 adb + CLI 简易模式，71 测试 | ✅ 全绿 |
| 2026-12-19 | 模拟器端到端（种毒→体检→演练→执行→复检） | ✅ 通过 |
| 2026-12-20 | 种子数据六文件 + cyp-tools 校验（validate 0 错 0 警） | ✅ 通过 |
| 2026-12-20 | apkmeta APK 取名（模拟器实测：推送 jar + app_process 读取） | ✅ 通过 |
| 2026-12-20 | 体检增强（进度/安装来源/新装检测/快照恢复/never_touch 闸门） | ✅ 通过 |
| 2026-12-20 | 判据 5 端到端复跑：appops 恢复 default、快照生成、A 档清零 | ✅ 通过 |
| 2026-12-20 | GUI 中文化（tr() + Noto Sans SC 子集 1.1 MiB）+ 简易模式五视图 | ✅ 全绿 |
| 2026-12-20 | 判据 6：GUI 五步流程（连接→体检→确认→加固→报告）模拟器实机截图 | ✅ 通过 |
| 2026-12-20 | M7 GKD 订阅 + docs/gkd.md + validate 反开屏断言 | ✅ 通过 |
| 2026-12-20 | M8：bin 改名（CleanYourPhone / cyp）、CI 数据 job、README/CONTRIBUTING/issue 模板 | ✅ 完成 |
| 2026-12-21 | GUI 重设计：设计令牌 + 三字重中文字体 + Lucide 图标 + kit 组件 + 简易模式五屏/顶栏/关于页重写；fmt + clippy（workspace, all-targets）+ 158 测试 + validate 0 错 0 警；45 张无头截图逐屏目检（浅/深/最小窗口） | ✅ 全绿 |
| 2026-12-21 | 真机实测（vivo V2068A / Android 11）：体检 42 应用 → 5 A + 25 B，保守计划 5 个收权限动作，应用名解析、dry-run 闭环正常；发现并修复 vendor safe→A 档误映射 | ✅ 通过 |
| 2026-12-22 | GKD 一键安装真机闭环（vivo V2068A / Android 11）：装 v1.13.2 + 授权 + 开无障碍 + `adb reverse` 本地导订阅全部成功，订阅「净手机 · 长辈防打扰」（3 全局组 / 2 应用）出现在 GKD 订阅列表；重跑幂等（「订阅已存在」分支处理）。过程中修 4 个真问题：① 订阅缺 GKD 必填顶层 `id`（validate 加防回归检查）；② vivo 上无障碍必须先 `accessibility_enabled 1` 再写服务列表（反序时写入成功但永不绑定）；③ 残留对话框挡流程（启动前清理 + 「关闭/取消」点掉）；④ GKD 停在内页时普通启动到不了订阅页（改 `gkd://page?tab=1` 深链直达）。新增电池优化白名单步骤（防 vivo 后台冻结，可逆）。fmt + clippy（workspace, all-targets）+ 169 测试 + validate 0 错 0 警；真机演练+实跑+幂等重跑三验 | ✅ 全绿 |
| 2026-12-22 | 手动动作自动化扩展：4 个加固步骤补 `adbOpen` 跳转（vivo/华为/通用的个性化广告 + 应用通知，标准 intent 在 vivo 真机验证可解析）；厂商私有页面无公开 intent、保持图文指引不动。GKD 首页「故障」边角（系统层已绑定无崩溃，应用内状态待人工确认一次）记入 docs/gkd.md | ✅ 完成 |
| 待办 | 真实 wgpu 窗口里简易模式的动效与新版式「顺不顺」（截图用 tiny-skia CPU 后端；GPU 抗锯齿、窗口缩放、系统「动画效果」开关都需人眼复核）。2026-12-23 重设计后，真窗口里只确认了 wgpu 下连接页的渲染与无头截图一致、窗口拉高后侧栏底部正常跟随；换页 / 进度 / 弹窗动效由人自己开窗口看（自动化不驱动真实窗口） | ⏳ 需人工 |
| 待办 | 国行 ROM 真机验证（MIUI/鸿蒙/ColorOS/OriginOS 的预装清单与设置路径） | ⏳ 需真机 |
| 2026-12-22 | 改名「净手机」→「擦机」（45 处）+ 自绘应用图标替换上游 UAD logo（矢量源 app-icon.svg，build_app_icon.py 生成 icon.ico 8 档/icon.png；logo-dark/light.png 删除，窗口图标改用 icon.png）。GKD 订阅改名兼容：GKD 按 id 判重不允许覆盖，装过旧版的手机上仍是旧名——成功判据同时认新旧名，且订阅名在 content-desc 而非 text（原实现只看 text，是个一直靠别的分支兜住的老 bug）；真机（vivo，旧名订阅在列）重跑一键安装通过。另修 vivo 锁屏检测失效：FuntouchOS 的 `dumpsys window policy` 只在 KeyguardServiceDelegate 下写 `showing=true`，原实现查的字符串一个都不出现——改为精确键名匹配（`showingAndNotOccluded=` 不会误命中），锁屏/解锁两态真机输出各做成夹具。fmt + clippy + 172 测试 + validate 0 错 0 警；47 张无头截图目检（关于页/顶栏/深浅主题无旧名残留） | ✅ 全绿 |
| 2026-12-22 | GKD vivo 最终结论（修正）：vivo 账号密码验证（一次性人工）通过后，开启初期 GKD 首页在「故障/已关闭」间漂移约 1 小时，最终**稳定为「无障碍正在运行」**（截图 + 常驻通知 + dumpsys 三重确认，观察期间无额外干预）。此前「厂商限制无法运行」的结论系收敛期内误判，已修正 docs/gkd.md 并在 gkd-kit#1578 跟进说明 | ✅ 修正 |
| 2026-12-22 | 代码审查修复（只修有把握的，取舍类的只报告）。**会碰手机的**：① 拍快照时系统设置读不到会伪装成 `null`，恢复时就会删掉家长手机上全部无障碍服务 → 读不到直接中止、不动设备；② 改动写 `--user N` 而校验不带用户，非 0 用户的动作成功也被报成失败 → 改动、校验、快照、恢复全部对着同一个用户（主用户路径的命令与真机验证过的一字不差）。**红线**：③ 体检的运行时路径没调 `is_confirmed_rogue`，无证据的流氓记录照样进 A 档（红线 6 的闸是死代码）→ 接上并补测试；④ 装载规则库时以内嵌的 never_touch / 保护名单为底线，缓存只能更严；⑤ `OpenSetting` 只查前缀，`android.settings.X; rm -rf …`、`$()` 都能过 → 前缀后只许设置页名字的字符。**真机暴露的产品自相矛盾**：⑥ 擦机一键装好的 GKD，下一次体检把它的无障碍服务当成 A 档默认勾选「关闭」→ 降为仅提醒（vivo 复检：保守计划 1 → 0）。**界面**：清理 / 加固 / 出报告缺 running 守卫、体检结果不绑定设备（换机作废）、高级模式列表三处越界、关于页在 `view()` 里同步起 `adb` 进程、计数下溢。**健壮性**：`getprop` 解析失败不再 panic；规则库测试锁嵌套不再卡死整套测试（本轮自己新加的测试就触发了）。fmt + clippy（workspace, all-targets）+ 186 测试 + validate 0 错 0 警；模拟器端到端（种毒→体检→演练→真执行→复检，快照内容与设备真实值逐项一致）；vivo 只读体检 + 演练；47 张截图与上一版逐字节比对，仅关于页 2 张变化并已目检 | ✅ 全绿 |
| 2026-12-23 | 界面重设计「擦干净之后」：白底 + 发丝线分组、每屏最多一张卡、每屏一个主按钮；主色只用在「你在哪一步 / 下一步 / 进度」；字号整体下调（标题 24 / 正文 14 / 说明 13 / 最小 12），以 Regular / Medium 为主；简易模式改左侧栏 + 顶部 2px「擦痕」进度；新增动效（换页 220 / 侧栏 240 / 勾选 180 / 进度 400 / 呼吸 1100 / 擦痕 1400 / 完成页 640 / 弹窗 180 ms，`motion.rs`），系统关「动画效果」时全部直接落在终态；「长辈模式」改名「简易模式」（GKD 订阅名不改）；默认浅色，去掉紫罗兰主题；高级模式 / 设置 / 关于统一配色和字号（16 处写死字号换成令牌）。**不改任何设备行为**。修了一个布局陷阱：`Length::FillPortion(0)` 在弹性布局第一轮里被当成非弹性元素、撑满可用宽度挤掉同行兄弟，进度条两端的亮点被挤没 → 改 `Fixed(0.0)` 并加数像素的回归测试（旧代码上确认会红）。fmt + clippy（workspace, all-targets）+ 209 测试 + validate 0 错 0 警；69 张无头截图逐张目检（五屏 / 弹窗 / 报错条 / 外壳 × 浅深最小窗口 + 16 帧动效中间帧 + 3 个主色候选）。主色候选用户未选，暂用默认深晴空蓝 `#0369A1` | ✅ 全绿 |
| 2026-12-23 | README 重写（暂不含截图）；GitHub 公开仓库 `Kaiji-Z/CleanYourPhone` 建立，`main` 已推送（没推上游标签）。CI 改为 Windows / macOS / Linux 各跑一遍 fmt、clippy、测试，外加规则库校验（`.github/workflows/ci.yml`，工具链是最新 stable）。发版工作流：推 `vX.Y.Z` 标签或在网页上发布时触发，四个平台构建、按自更新约定打包、生成 `SHA256SUMS.txt`、贴到 Release。手动空跑四个平台全部成功，产物逐项核对（压缩包内容、tar 包第一项是程序、`cyp.exe --version` 能跑、界面程序是静态链接的窗口程序、macOS 的 `Info.plist` 版本号）；没有创建任何 Release。期间修掉两个真问题：① 本机 clippy 1.94 过、CI 的 1.100 不过的十余处新规则；② 动效测试跟着系统「动画效果」设置走，关了动画的开发机和无桌面的 CI 会话上挂 9 个（旧代码上用 `CYP_REDUCE_MOTION=1` 复现，新代码通过）。macOS arm64 托管 runner 容量紧张时任务会被 GitHub 直接取消，CI 的 macOS 检查改用 Intel runner。fmt + clippy + 210 测试 + validate 0 错 0 警；CI 四项全绿 | ✅ 全绿 |
| 2026-12-23 | 主色定为**亮青** `#0EA5E9` 配深色字（三个候选里用户选了 C；深色主题本就是亮天蓝一族，浅色改后两套同族）。README 加入六张界面截图（`resources/screenshots/`，演示数据：应用虚构、被通报条目来自真实规则库；上游旧截图删除）。版本号定为 **1.0.0**、authors 改 Kaiji-Z。上游遗留清理：英文的包列表 issue 模板 ×3 与 CI 模板删除（未用 labels 一并删）、专用 PR 模板删除、flake.nix 的 uad-ng/uad 命名改成 CleanYourPhone/cyp（本机无 Nix，未构建验证）、`.goal/SPEC.md` 移出跟踪（本地保留；历史里仍有，仅含本机路径）。本机 Rust 升到 1.100.1（与 CI 同版本）。fmt + clippy + 210 测试 + validate 0 错 0 警 | ✅ 全绿 |
| 2026-12-23 | 上游债清理 + **v1.0.0 发版**：删 14 个本地旧上游标签和 upstream 远端；crate 更名 uad-core/gui/cli → **cyp-core/gui/cli**（目录、包名、import、`-p` 参数、flake、usage.sh、文档路径），自有标识符去 uad 化（`UadGui`→`CypGui`、`setup_uad_dir`→`setup_app_dir`——磁盘目录本就叫 cleanyourphone、`capture_uad_backup`→`capture_settings_backup`、repl 提示符 `cyp>`、CLI 三句英文 UAD 文案改中文）。按用户要求**不避讳**基于 UAD-ng：上游署名（NOTICE/README/关于页）与清单数据模型命名（`UadList`/`uad_lists`/来源串/下载 URL）原样保留。CONTRIBUTING 改为「不再合并上游代码，数据只走导入器」。fmt + clippy + 210 测试 + validate 0 错 0 警；CI 全绿（7eabe2f）。推 `v1.0.0` 标签发版：preflight 过（标签=Cargo.toml 版本、指向本项目提交），四平台构建成功（arm64 runner 首次排队 15 分钟被 GitHub 取消，Re-run failed jobs 后立即成功），发布作业自动创建 Release 并贴上 12 个文件（11 产物 + SHA256SUMS.txt），发布说明=固定下载表+首版说明；Release 里的 Windows CLI 冒烟测试通过；标签指向 7eabe2f | ✅ 全绿 || 2026-12-23 | 仓库重新起步：远端仓库删除后，本地历史压成**一个起始提交**（代码树与原 `main` 逐字节相同），fork 自 UAD-ng 的 2110 个提交（192 位作者）和我们在其上的 23 个提交不再随仓库分发，当时留了本机备份（仓库外的 bundle + 完整 `.git` 压缩包；bundle 克隆还原验证过，2133 个提交、树哈希一致），2026-12-24 按用户要求删除——旧历史不再留存，上游自己的提交去 UAD-ng 仓库查。随之清掉只对旧历史有意义的东西：`.mailmap`；`RELEASE.md` / `AGENTS.md` / 发版工作流里「本地可能有上游旧标签、不要推上来」的说明。基于 UAD-ng 的出处、许可与致谢（NOTICE.md / README / 关于页）原样保留。重写前后文件树比对：只有上述文档、工作流的一句报错文案和 `.mailmap` 不同，代码与数据零改动（因此没有重跑构建；上面各行里的提交短号 `61fda8b`、`7eabe2f` 指向的是重写前的历史） | ✅ 通过 |
| 2026-12-24 | 远端重建 + **v1.0.0 重新发版**：重建公开仓库 `Kaiji-Z/CleanYourPhone`（同名；简介与 9 个 topics 重填，补 `device-report` / `data-correction` 标签），推两个提交的 `main`，手动触发 CI（新仓库的首次推送不触发）四项全绿。推 `v1.0.0`（指向起始提交 `4f9f175`）发版：Windows / macOS Intel / Linux 一次过；Apple 芯片的托管 runner 连续 6 次排队 15 分钟被 GitHub 取消（状态页无事故），第 7 次排上，距首次尝试约两小时。发布作业创建 Release 并贴上 12 个文件。逐项核对：非草稿、非预发布、为最新版；发布说明与上一版逐字相同；11 个文件全部下载后 `sha256sum -c` 通过；Windows 命令行版 `cyp.exe --version` → `cyp-cli 1.0.0`；按文件头读架构——Windows 版 x64（界面程序是窗口程序）、Apple 芯片版 arm64、Intel 版 x86_64；tar 包第一项是程序。macOS / Linux 产物没有运行过（与上一版相同） | ✅ 全绿 |
| 2026-12-24 | **Apple 芯片版改为交叉编译**（`eb53039`）：构建矩阵里 `macos-arm64` 改到 `macos-15-intel`，和 Intel 版只差 `--target`；新增「Check binary architecture」一步，用 `lipo -archs` 读构建出来的两个程序，架构和目标对不上就让任务失败。手动空跑四平台构建成功；期间发现 Intel 的 macOS runner 在高峰时段同样紧张——同一时刻三个 macOS 任务（推送触发的 CI 加空跑的两个），一个秒排、一个等 10 分钟、交叉编译那个 15 分钟没排上被取消，重跑一次即过。产物与 v1.0.0 正式版里原生构建的 arm64 版逐项对比：都是 arm64 Mach-O；加载命令逐条一致（界面程序 30 条、命令行版 19 条），最低系统版本 11.0.0、SDK 15.5.0、链接的系统库（14 / 3 个）一致；ad-hoc 签名段都在；`.app` 包的文件清单、`Info.plist`、图标（逐字节）一致；tar 包第一项是程序。差别只有文件大小（界面程序 +7,200 字节、命令行版 −48 字节）和随之移动的签名段位置。CI 在同一提交四项全绿。**没有验证的**：交叉编译的产物没有在任何 Mac 上运行过（CI 里跑不了；原生构建的那一份同样没有） | ✅ 全绿 |
| 待办 | 按擦机自己的快照恢复：核心层 `fixup::restore` 有实现有测试，但 CLI 和界面都没有入口（README 写的「一键恢复」目前做不到） | ⏳ 待定 |
| 待办 | GKD 规则实际命中验证（弹「去评分/开启通知」类对话框观察自动点击） | ⏳ 需真机 |
| 待办 | GKD 在其它 ROM（MIUI/鸿蒙/ColorOS 等）上的表现需逐台真机验证（含是否也有收敛期、是否要求厂商账号验证） | ⏳ 需真机 |
| 待办 | 通知发布前请懂开源协议与名誉权的人复核措辞 | ⏳ 需人工 |

已知修复记录（本轮）：
- GUI 简易模式体检进度闭包 u8 溢出（p=100 时 `p*50` panic 导致任务线程死亡、界面永久停在 52%）
- 体检大输出命令（dumpsys package ≈2.7 MB）改走 `exec-out`：GUI 进程里 `adb shell` 的行转换缓冲会写满管道卡死
- 后台阻塞任务全部包 `smol::unblock`，避免占住 iced 异步线程
- GKD 订阅缺顶层 `id`（GKD 解析器必填字段），validate 加检查防回归
- vivo 开无障碍顺序：必须先 `accessibility_enabled 1` 再写服务列表，反序时写入成功但服务永不绑定（真机实测）
- 快照读不到系统设置时伪装成 `null`（恢复时会删掉全部无障碍服务）→ 改为读不到就中止
- 体检把擦机自己装的 GKD 无障碍服务当成 A 档「关闭」（真机体检暴露）→ 降为仅提醒
- 规则库测试锁不可重入，新测试嵌套获取导致整套测试卡死 → 嵌套直接报错

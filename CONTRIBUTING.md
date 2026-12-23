# 贡献指南

擦机是一个公益项目，欢迎各种形式的贡献：规则库数据、代码、文档、真机反馈。
提 PR 前请先读一遍本文件和 [AGENTS.md](AGENTS.md)（项目红线都在那里）。

## 开发环境

- Rust 1.85+（edition 2024），`cargo fmt` / `cargo clippy` / `cargo test`
- 数据校验：`cargo run -p cyp-tools -- validate data/`
- 桌面构建需要 platform-tools zip（见 README「从源码构建」）

提交前本地跑一遍（CI 会跑同样的东西）：

```bash
cargo fmt --check
cargo clippy --workspace --all-features -- -D warnings
cargo test --workspace --all-features
cargo run -p cyp-tools -- validate data/
```

## 修改规则库（data/）

所有数据文件都有 `cyp-tools validate` 断言，改完跑一次即可知道有没有破坏结构。

- **流氓应用**（`data/rogue_apps.json`）：只收有官方通报证据的条目；每条必须有
  可访问的 http(s) 原文链接；文案写「曾被通报」「检测到的行为」，**禁止**写
  「病毒 / 木马 / 恶意软件」。
- **国内预装**（`data/china_vendor.json`）：分级用 safe / caution / danger；
  任何有变砖案例来源的条目必须标 `never_touch`。
- **保护名单**（`data/protect_list.json`）：微信 / 支付宝 / 银行 / 政务类应用
  只增不减；它不会出现在任何清理建议里。
- **官方通报**（`data/notices.json`）：只记录官方公开的事实（名称、日期、批次、
  原文链接），不做定性表述。
- **GKD 订阅**（`data/gkd/cyp-elder.json5`）：不做开屏广告跳过（校验器会拒绝
  任何匹配「跳过」的规则）；也不再分发他人订阅。

## 修改代码

- crate 名是我们自己的（cyp-core / cyp-gui / cyp-cli），二进制名是 CleanYourPhone / cyp。
  代码 fork 自 UAD-ng（GPL-3.0，出处与致谢见 NOTICE.md），但已经分流：**不再合并上游代码**，
  按自己的节奏演进；只通过 `import-vendor` / `merge-upstream` 持续引入上游的预装清单**数据**。
  注意 Windows 的目标文件名不区分大小写，两个 bin 名不能只是大小写不同。
- 安全红线在代码里也有闸门（`sync.rs` 的 never_touch / protected 拒绝执行、
  `fixup.rs` 的 blocked 整计划拒绝）：不要绕过它们，也不要在没有对应测试的
  情况下改动它们。
- 界面文案走 `crates/cyp-gui/src/i18n.rs` 的 `tr()`：以英文原文为键，查不到
  自动回退英文。新加界面文案时把中文也登记进 `ZH` 表。
- 后台任务里的同步 adb 调用要用 `smol::unblock` 包起来（参考 `views/elder.rs`），
  否则会占住 iced 的异步线程；进度百分比计算注意 u8 溢出。
- 大批量自动改动（脚本、LLM）必须在 PR 描述里给出所用命令/工具与复现步骤，
  让评审者不读全文也能核对。

## 真机反馈

模拟器（AOSP 镜像）覆盖不了国行 ROM 的实际表现。尤其欢迎：

- 各品牌开启 USB 调试的真实步骤差异（补充进 `data/manual_tasks.json`）
- MIUI / HyperOS / 鸿蒙等国行预装包的实际行为（补充进 `data/china_vendor.json`）
- 变砖 / 无法开机案例：附设备型号、ROM 版本与操作序列，我们据此更新
  `never_touch` 名单

提 issue 时请说明设备型号、系统版本、擦机版本与完整日志
（「关于」页可打开日志目录）。

## 行为准则

- 讨论对事不对人。
- 涉及具体应用「是流氓软件」的表述必须给出证据链接。
- 不接受任何形式的遥测、埋点类贡献。

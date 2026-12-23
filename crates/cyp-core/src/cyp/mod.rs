//! `CleanYourPhone` 在上游 UAD-ng 之上新增的功能。
//!
//! - [`rules`]：规则库（流氓应用、国内预装、保护名单、手动清单、官方通报）
//! - [`sources`]：数据与更新的下载来源
//! - [`device_info`]：识别手机的厂商、系统和地区
//! - [`appinfo`]：枚举第三方应用及其安装来源、权限、使用情况
//! - [`apkparse`]：解析 APK 的 zip 目录、二进制清单和资源表（纯解析，不碰设备）
//! - [`apkmeta`]：从手机上的 APK 读取应用的真实名称和图标
//! - [`checkup`]：体检，得出发现项
//! - [`history`]：上次体检时的应用列表，用来发现“又装了什么”
//! - [`plan`]：把发现项变成可执行、可撤销的清理计划
//! - [`fixup`]：执行和撤销行为修复
//! - [`hardening`]：加固项
//! - [`report`]：导出体检报告

pub mod apkmeta;
pub mod apkparse;
pub mod appinfo;
pub mod checkup;
pub mod device_info;
pub mod fixup;
pub mod gkd;
pub mod hardening;
pub mod history;
pub mod plan;
pub mod report;
pub mod rules;
pub mod sources;

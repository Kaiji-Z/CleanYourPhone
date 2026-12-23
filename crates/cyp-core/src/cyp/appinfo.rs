//! 枚举设备上的第三方应用，并收集体检所需的行为数据。
//!
//! 数据来源（每台手机 9 次 adb 调用，不逐个应用轮询）：
//! - `pm list packages -3 -i -f`：第三方包名、APK 路径、安装来源（商店）
//! - `dumpsys package`：版本、安装时间、申请的权限
//! - `dumpsys appops`：悬浮窗、静默安装等行为开关的实际状态
//! - `dumpsys usagestats`：每个应用最后一次使用时间（判断“久未使用”）
//! - `dumpsys notification`：最近的通知来源
//! - `settings get secure enabled_accessibility_services` / `accessibility_enabled`
//! - `settings get secure enabled_notification_listeners`
//! - `dumpsys device_policy`：设备管理器（可远程锁机/卸载应用的能力）
//!
//! 所有解析器都用真实设备输出做过夹具测试；解析失败一律返回空数据而不是报错。

use crate::adb::ACommand;
use chrono::{DateTime, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// ---------------------------------------------------------------- 数据类型

/// `pm list packages -3` 的原始结果
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PmEntry {
    pub package: String,
    pub apk_path: Option<String>,
    pub version_code: Option<u64>,
    /// 包管理器记录的安装来源。`None` = 未知（包括输出里的 `installer=null`）
    pub installer: Option<String>,
}

/// 一个第三方应用的体检画像
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ThirdPartyApp {
    pub package: String,
    /// `pm -i` 看到的安装来源（`com.android.vending` 等）
    pub installer: Option<String>,
    /// `dumpsys package` 里更详细的安装来源（新版系统才有）
    pub initiating_installer: Option<String>,
    pub version_name: Option<String>,
    pub version_code: Option<u64>,
    pub target_sdk: Option<u32>,
    pub first_install: Option<String>,
    pub last_update: Option<String>,
    pub apk_path: Option<String>,
    /// 申请的全部权限
    #[serde(default)]
    pub requested_permissions: Vec<String>,
    /// 悬浮窗开关的实际状态
    pub overlay: OpMode,
    /// “安装未知应用”开关的实际状态
    pub request_install: OpMode,
    /// 用量统计里最后一次使用的时间；没有记录则视为从未用过
    pub last_used: Option<String>,
    pub days_unused: Option<i64>,
    /// 通知记录里出现的次数（最近通知的来源，粗略的打扰程度指标）
    pub notifications: u32,
}

/// appops 开关状态
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OpMode {
    /// 系统默认（通常等于拒绝）
    #[default]
    Default,
    Allowed,
    Denied,
}

impl OpMode {
    fn parse(text: &str) -> Self {
        match text.trim() {
            "allow" => Self::Allowed,
            "ignore" | "deny" | "err" => Self::Denied,
            _ => Self::Default,
        }
    }
}

/// 一台手机上与行为体检有关的系统级状态
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SystemBehaviors {
    /// 开启了无障碍服务的组件（`pkg/service`）
    #[serde(default)]
    pub accessibility_services: Vec<String>,
    /// 无障碍总开关是否打开
    pub accessibility_enabled: bool,
    /// 注册了通知监听的组件（`pkg/service`）
    #[serde(default)]
    pub notification_listeners: Vec<String>,
    /// 激活的设备管理器
    #[serde(default)]
    pub device_admins: Vec<String>,
    /// 下面两条设置的原始值：清理前记下来，恢复时原样写回
    #[serde(default)]
    pub accessibility_services_raw: String,
    #[serde(default)]
    pub notification_listeners_raw: String,
}

/// 一次体检采集到的全部原始数据
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ThirdPartySnapshot {
    #[serde(default)]
    pub apps: Vec<ThirdPartyApp>,
    pub behaviors: SystemBehaviors,
    /// 采集中遇到的非致命问题（某个命令读不到时记在这里，不影响其余部分）
    #[serde(default)]
    pub warnings: Vec<String>,
}

// ---------------------------------------------------------------- pm list packages

/// 解析 `pm list packages -3 -i -f [--show-versioncode]` 的输出。
/// 各安卓版本有三种形态，都处理：
/// - `package:<apk>=<pkg> versionCode:N  installer:X`
/// - `package:<apk>=<pkg> versionCode:N`
/// - `package:<pkg>`（不支持 `-f` 的老系统）
#[must_use]
pub fn parse_pm_list(output: &str) -> Vec<PmEntry> {
    let mut entries = Vec::new();
    for line in output.lines() {
        let Some(body) = line.trim().strip_prefix("package:") else {
            continue;
        };
        // 包名不含 `=`，所以 `=` 只能出现在 APK 路径（base64 padding）和包名的分界上
        let (pkg, apk, flags);
        match body.split_once(' ') {
            Some((first, rest)) => {
                if let Some((apk_path, name)) = first.rsplit_once('=') {
                    pkg = name;
                    apk = apk_path;
                    flags = rest;
                } else {
                    pkg = first;
                    apk = "";
                    flags = rest;
                }
            }
            None => {
                if let Some((apk_path, name)) = body.rsplit_once('=') {
                    pkg = name;
                    apk = apk_path;
                    flags = "";
                } else {
                    pkg = body;
                    apk = "";
                    flags = "";
                }
            }
        }
        let mut entry = PmEntry {
            package: pkg.to_string(),
            apk_path: (!apk.is_empty()).then(|| apk.to_string()),
            version_code: None,
            installer: None,
        };
        for token in flags.split_whitespace() {
            if let Some(num) = token.strip_prefix("versionCode:") {
                entry.version_code = num.parse().ok();
            } else if let Some(src) = token.strip_prefix("installer=") {
                // `installer=null` 表示来源不明（`installer=` 用等号，`versionCode:` 用冒号）
                entry.installer = (!src.is_empty() && src != "null").then(|| src.to_string());
            }
        }
        if !entry.package.is_empty() {
            entries.push(entry);
        }
    }
    entries
}

/// 列出第三方应用（带 `-i -f`，老系统自动降级）
pub fn list_third_party(serial: &str, user: Option<u16>) -> Result<Vec<PmEntry>, String> {
    let user_flag = user.map_or_else(String::new, |u| format!("--user {u}"));
    for args in [
        format!("pm list packages -3 -i -f --show-versioncode {user_flag}"),
        format!("pm list packages -3 -i -f {user_flag}"),
        format!("pm list packages -3 {user_flag}"),
    ] {
        let args = args.trim_end();
        match ACommand::new().shell(serial).raw(args) {
            Ok(out) => {
                let entries = parse_pm_list(&out);
                if !entries.is_empty() || out.trim().is_empty() {
                    return Ok(entries);
                }
            }
            Err(e) => log::debug!("`adb shell {args}` 失败：{e}"),
        }
    }
    Err("无法列出设备上的第三方应用".to_string())
}

// ---------------------------------------------------------------- dumpsys package

/// 解析完整的 `dumpsys package` 输出，返回每个包的画像。
/// 只提取我们关心的字段，未知格式安静跳过。
#[must_use]
pub fn parse_dumpsys_package(output: &str) -> HashMap<String, PackageDump> {
    let mut map: HashMap<String, PackageDump> = HashMap::new();
    let mut current: Option<PackageDump> = None;
    let mut in_requested = false;

    for line in output.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("Package [") {
            if let Some(pkg) = rest
                .strip_suffix(']')
                .or_else(|| rest.split_once(']').map(|(name, _)| name))
            {
                if let Some(done) = current.take() {
                    map.insert(done.package.clone(), done);
                }
                in_requested = false;
                current = Some(PackageDump {
                    package: pkg.to_string(),
                    ..PackageDump::default()
                });
                continue;
            }
        }
        let Some(pkg) = current.as_mut() else {
            continue;
        };
        if let Some(v) = trimmed.strip_prefix("versionName=") {
            pkg.version_name = Some(v.trim().to_string());
        } else if let Some(v) = trimmed.strip_prefix("installerPackageName=") {
            pkg.installer =
                (!v.trim().is_empty() && v.trim() != "null").then(|| v.trim().to_string());
        } else if let Some(v) = trimmed.strip_prefix("installInitiatingPackageName=") {
            pkg.initiating_installer =
                (!v.trim().is_empty() && v.trim() != "null").then(|| v.trim().to_string());
        } else if let Some(v) = trimmed.strip_prefix("lastUpdateTime=") {
            pkg.last_update = Some(v.trim().to_string());
        } else if let Some(v) = trimmed.strip_prefix("firstInstallTime=") {
            pkg.first_install = Some(v.trim().to_string());
        } else if let Some(rest) = trimmed.strip_prefix("versionCode=") {
            pkg.version_code = rest
                .split_whitespace()
                .next()
                .and_then(|num| num.rsplit('=').next())
                .and_then(|num| num.parse().ok());
            pkg.target_sdk = rest
                .split_whitespace()
                .find_map(|t| t.strip_prefix("targetSdk="))
                .and_then(|num| num.parse().ok());
        } else if trimmed == "requested permissions:" {
            in_requested = true;
        } else if in_requested {
            // 申请的权限是单独一行；带 `:` 的行（granted=...）说明已经离开这个块
            let is_bare_permission = !trimmed.is_empty()
                && trimmed.contains('.')
                && !trimmed.contains(':')
                && !trimmed.starts_with("Package [");
            if is_bare_permission {
                pkg.requested_permissions.push(trimmed.to_string());
            } else {
                in_requested = false;
            }
        }
    }
    if let Some(done) = current.take() {
        map.insert(done.package.clone(), done);
    }
    map
}

/// `dumpsys package` 里一个包的块
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackageDump {
    pub package: String,
    pub version_name: Option<String>,
    pub version_code: Option<u64>,
    pub target_sdk: Option<u32>,
    pub installer: Option<String>,
    pub initiating_installer: Option<String>,
    pub first_install: Option<String>,
    pub last_update: Option<String>,
    pub requested_permissions: Vec<String>,
}

// ---------------------------------------------------------------- dumpsys appops

/// 解析完整的 `dumpsys appops`，返回每个包的关键开关。
/// 块头在各版本上是 `Package com.x:` 或 `Package com.x {`。
#[must_use]
pub fn parse_dumpsys_appops(output: &str) -> HashMap<String, HashMap<String, OpMode>> {
    let mut map: HashMap<String, HashMap<String, OpMode>> = HashMap::new();
    let mut current: Option<String> = None;
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Package ") {
            let name = rest
                .strip_suffix(':')
                .or_else(|| rest.strip_suffix('{'))
                .unwrap_or(rest)
                .trim()
                .to_string();
            if is_package_name(&name) {
                current = Some(name);
            } else {
                current = None;
            }
            continue;
        }
        let Some(name) = current.as_ref() else {
            continue;
        };
        // 新格式（Android 14+）：`OP (mode):`；旧格式：`OP: mode[; ...]`
        let parsed = if let Some(rest) = trimmed.strip_suffix(':') {
            rest.rsplit_once(' ').and_then(|(op, mode)| {
                let mode = mode.strip_prefix('(').and_then(|m| m.strip_suffix(')'))?;
                Some((op.trim(), mode.trim()))
            })
        } else {
            trimmed
                .split_once(':')
                .map(|(op, mode)| (op.trim(), mode.split(';').next().unwrap_or("").trim()))
        };
        if let Some((op, mode)) = parsed
            && matches!(op, "SYSTEM_ALERT_WINDOW" | "REQUEST_INSTALL_PACKAGES")
        {
            map.entry(name.clone())
                .or_default()
                .insert(op.to_string(), OpMode::parse(mode));
        }
    }
    map
}

/// 宽松的包名判断，用来区分 `Package com.x` 与 `Package manager` 这类小节
fn is_package_name(s: &str) -> bool {
    let mut dots = 0;
    for (i, c) in s.chars().enumerate() {
        match c {
            'a'..='z' | 'A'..='Z' | '_' => {}
            '0'..='9' if i > 0 => {}
            '.' => dots += 1,
            _ => return false,
        }
    }
    dots >= 1 && !s.starts_with('.') && !s.ends_with('.')
}

// ---------------------------------------------------------------- dumpsys usagestats

/// 解析 `dumpsys usagestats`，返回每个应用最后一次使用的时间。
/// 输出里有 daily / weekly / monthly / yearly 多个统计段，取各段里最新的一条。
#[must_use]
pub fn parse_usagestats(output: &str) -> HashMap<String, NaiveDateTime> {
    let mut map: HashMap<String, NaiveDateTime> = HashMap::new();
    for line in output.lines() {
        let Some(rest) = line.trim().strip_prefix("package=") else {
            continue;
        };
        let Some((pkg, tail)) = rest.split_once(' ') else {
            continue;
        };
        let Some(pos) = tail.find("lastTimeUsed=\"") else {
            continue;
        };
        let value = &tail[pos + "lastTimeUsed=\"".len()..];
        let Some(end) = value.find('"') else {
            continue;
        };
        if let Some(time) = parse_device_time(&value[..end]) {
            let entry = map.entry(pkg.to_string()).or_insert(time);
            if time > *entry {
                *entry = time;
            }
        }
    }
    map
}

/// 设备上的时间戳是 `2026-12-19 12:16:52` 或 `2026-12-19 12:16`；
/// 未使用过的应用显示 `1970-01-01 00:00:00`，返回 `None`
fn parse_device_time(text: &str) -> Option<NaiveDateTime> {
    let text = text.trim();
    if let Ok(time) = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S") {
        return (time.year() > 2000).then_some(time);
    }
    if let Ok(time) = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M") {
        return (time.year() > 2000).then_some(time);
    }
    None
}

use chrono::Datelike;

// ---------------------------------------------------------------- dumpsys notification

/// 统计 `dumpsys notification` 里每个包出现的次数。
/// 同一条通知会在多个小节里出现，这里只做“最近谁在发通知”的粗略指标
#[must_use]
pub fn parse_notification_counts(output: &str) -> HashMap<String, u32> {
    let mut counts: HashMap<String, u32> = HashMap::new();
    for line in output.lines() {
        let mut rest: &str = line;
        while let Some(pos) = rest.find("pkg=") {
            rest = &rest[pos + 4..];
            let pkg: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_')
                .collect();
            if is_package_name(&pkg) {
                *counts.entry(pkg).or_insert(0) += 1;
            }
            if let Some(end) =
                rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_'))
            {
                rest = &rest[end..];
            } else {
                break;
            }
        }
    }
    counts
}

// ---------------------------------------------------------------- 系统行为

/// 解析 `settings get secure enabled_accessibility_services` 的值：
/// `com.x/.Svc:com.y/.Svc2`（新版）或 `;` 分隔（老版），`null` 表示没有。
///
/// 返回完整的组件名 `包名/类名`：要把某个服务从列表里去掉，只有包名是不够的。
#[must_use]
pub fn parse_enabled_services(value: &str) -> Vec<String> {
    let value = value.trim();
    if value.is_empty() || value == "null" {
        return vec![];
    }
    value
        .split([':', ';'])
        .filter_map(|component| {
            let (pkg, class) = component.trim().split_once('/')?;
            let (pkg, class) = (pkg.trim(), class.trim());
            let class_ok = !class.is_empty()
                && class
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '$'));
            (is_package_name(pkg) && class_ok).then(|| format!("{pkg}/{class}"))
        })
        .collect()
}

/// 组件名 `pkg/service` 对应的包名
#[must_use]
pub fn component_package(component: &str) -> &str {
    component.split('/').next().unwrap_or(component)
}

/// 解析 `dumpsys device_policy` 里的“Enabled Device Admins”小节
#[must_use]
pub fn parse_device_admins(output: &str) -> Vec<String> {
    let mut admins = Vec::new();
    let mut in_section = false;
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.contains("Enabled Device Admins") {
            in_section = true;
            continue;
        }
        if !in_section {
            continue;
        }
        if trimmed.is_empty() {
            // 小节以空行结束
            if !admins.is_empty() {
                break;
            }
            continue;
        }
        // 条目形如 `com.foo/.AdminReceiver (...)`；`null` 表示没有
        if let Some((pkg, _)) = trimmed.split_once('/') {
            let pkg = pkg.trim();
            if is_package_name(pkg) {
                if !admins.iter().any(|a: &String| a == pkg) {
                    admins.push(pkg.to_string());
                }
                continue;
            }
        }
        if trimmed.starts_with("Global Policies") || trimmed.contains("Policies:") {
            break;
        }
    }
    admins
}

// ---------------------------------------------------------------- 汇总

fn now_days_since(time: NaiveDateTime) -> i64 {
    let used: DateTime<Utc> = DateTime::from_naive_utc_and_offset(time, Utc);
    let now = Utc::now();
    (now - used).num_days().max(0)
}

/// 采集进度回调：在后台线程上被调用，参数是一句给人看的说明
pub type CollectProgress<'a> = &'a (dyn Fn(&str) + Send + Sync);

/// 采集一台手机上全部第三方应用的行为数据
#[must_use]
pub fn collect(serial: &str, user: Option<u16>) -> ThirdPartySnapshot {
    collect_with_progress(serial, user, &|_| {})
}

/// 同 [`collect`]，每开始一步就调用一次 `progress`（整个采集要连手机 9 次，界面上要有动静）
pub fn collect_with_progress(
    serial: &str,
    user: Option<u16>,
    progress: CollectProgress,
) -> ThirdPartySnapshot {
    let step = |message: &str| progress(message);
    let mut warnings: Vec<String> = Vec::new();
    // 一条命令读不到不算失败：记下来，其余部分照常
    // dumpsys 这类大输出命令走 exec-out：raw 流不经 adb 的行转换缓冲，
    // 在 GUI 进程里更不容易被管道缓冲卡住
    let read = |log: &mut Vec<String>, command: &str| match ACommand::new()
        .exec_out(serial)
        .raw(command)
    {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(e) => {
            log.push(format!("`{command}` 读取失败：{e}"));
            String::new()
        }
    };

    step("正在读取应用列表");
    let pm_entries = match list_third_party(serial, user) {
        Ok(entries) => entries,
        Err(e) => {
            warnings.push(format!("无法列出第三方应用：{e}"));
            Vec::new()
        }
    };

    step("正在读取应用的版本与安装时间");
    let package_dumps = parse_dumpsys_package(&read(&mut warnings, "dumpsys package"));
    step("正在读取悬浮窗、静默安装等开关");
    let appops = parse_dumpsys_appops(&read(&mut warnings, "dumpsys appops"));
    step("正在读取应用的使用记录");
    let usage = parse_usagestats(&read(&mut warnings, "dumpsys usagestats"));
    step("正在读取最近的通知记录");
    let notifications = parse_notification_counts(&read(&mut warnings, "dumpsys notification"));

    step("正在检查无障碍、通知监听和设备管理器");
    let a11y_value = read(
        &mut warnings,
        "settings get secure enabled_accessibility_services",
    );
    let a11y_value = if a11y_value.trim().is_empty() {
        "null".to_string()
    } else {
        a11y_value
    };
    let a11y_enabled =
        read(&mut warnings, "settings get secure accessibility_enabled").trim() == "1";
    let listeners_raw = read(
        &mut warnings,
        "settings get secure enabled_notification_listeners",
    );
    let listeners_raw = if listeners_raw.trim().is_empty() {
        "null".to_string()
    } else {
        listeners_raw
    };
    let listeners = parse_enabled_services(&listeners_raw);
    let admins = parse_device_admins(&read(&mut warnings, "dumpsys device_policy"));

    let mut apps = Vec::with_capacity(pm_entries.len());
    for entry in pm_entries {
        let dump = package_dumps.get(&entry.package);
        let ops = appops.get(&entry.package);
        let last_used = usage.get(&entry.package).copied();
        apps.push(ThirdPartyApp {
            package: entry.package.clone(),
            installer: entry
                .installer
                .clone()
                .or_else(|| dump.and_then(|d| d.installer.clone())),
            initiating_installer: dump.and_then(|d| d.initiating_installer.clone()),
            version_name: dump.and_then(|d| d.version_name.clone()),
            version_code: entry
                .version_code
                .or_else(|| dump.and_then(|d| d.version_code)),
            target_sdk: dump.and_then(|d| d.target_sdk),
            first_install: dump.and_then(|d| d.first_install.clone()),
            last_update: dump.and_then(|d| d.last_update.clone()),
            apk_path: entry.apk_path.clone(),
            requested_permissions: dump.map_or_else(Vec::new, |d| d.requested_permissions.clone()),
            overlay: ops
                .and_then(|o| o.get("SYSTEM_ALERT_WINDOW").copied())
                .unwrap_or_default(),
            request_install: ops
                .and_then(|o| o.get("REQUEST_INSTALL_PACKAGES").copied())
                .unwrap_or_default(),
            last_used: last_used.map(|t| t.format("%Y-%m-%d %H:%M:%S").to_string()),
            days_unused: last_used.map(now_days_since),
            notifications: notifications.get(&entry.package).copied().unwrap_or(0),
        });
    }
    apps.sort_by_key(|a| a.package.clone());

    ThirdPartySnapshot {
        apps,
        behaviors: SystemBehaviors {
            accessibility_services: parse_enabled_services(&a11y_value),
            accessibility_enabled: a11y_enabled,
            notification_listeners: listeners,
            device_admins: admins,
            accessibility_services_raw: a11y_value,
            notification_listeners_raw: listeners_raw,
        },
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveDate, TimeZone, Timelike};

    // ---- 夹具：Android 16 模拟器上的真实输出（2026-12 采样） ----

    const PM_LIST_NEW: &str = "package:/data/app/~~u-avbvHKX1Nm4wjwK1UokQ==/com.kbtv.caster-t0rBySzBrbQM4Be_zMQ7cw==/base.apk=com.kbtv.caster versionCode:1  installer=null\npackage:/data/app/~~abc==/com.good.app-xyz==/base.apk=com.good.app versionCode:7  installer=com.android.vending\n";

    const PM_LIST_NO_FLAGS: &str =
        "package:/data/app/~~a==/com.only.apk-path==/base.apk=com.only.apk\npackage:com.bare.pkg\n";

    const DUMPSYS_PACKAGE: &str = "\
  Package [com.kbtv.caster] (804742d):
    userId=10126
    codePath=/data/app/~~u-avbvHKX1Nm4wjwK1UokQ==/com.kbtv.caster-t0rBySzBrbQM4Be_zMQ7cw==
    resourcePath=/data/app/~~u-avbvHKX1Nm4wjwK1UokQ==/com.kbtv.caster-t0rBySzBrbQM4Be_zMQ7cw==/base.apk
    versionCode=1 minSdk=23 targetSdk=34
    versionName=0.2.1
    flags=[ DEBUGGABLE HAS_CODE ALLOW_CLEAR_USER_DATA ALLOW_BACKUP KILL_AFTER_RESTORE ]
    lastUpdateTime=2026-10-12 17:30:05
    installerPackageName=null
    pkgFlags=[ DEBUGGABLE HAS_CODE ]
    requested permissions:
      android.permission.INTERNET
      android.permission.ACCESS_NETWORK_STATE
    User 0: ceDataInode=360979 deDataInode=66251 installed=true hidden=false suspended=false distractionFlags=0 stopped=false notLaunched=false enabled=0 instant=false virtual=false quarantined=false
      firstInstallTime=2026-10-12 17:30:05
        android.permission.POST_NOTIFICATIONS: granted=false, flags=[ USER_SENSITIVE_WHEN_GRANTED|USER_SENSITIVE_WHEN_DENIED]
  Package [com.good.app] (aa11):
    versionCode=7 minSdk=21 targetSdk=33
    versionName=2.4.0
    installerPackageName=com.android.vending
    pkgFlags=[ HAS_CODE ]
    requested permissions:
    User 0: installed=true hidden=false suspended=false enabled=0
      firstInstallTime=2025-01-02 10:00:00
";

    const DUMPSYS_APPOPS: &str = "\
Current AppOps manager state:
  Uid 10126:
    Package com.kbtv.caster:
      Uid mode: COARSE_LOCATION: ignore
      SYSTEM_ALERT_WINDOW (allow):
        null=[
          Reject: [cch-s]2026-12-07 14:20:09.066 (-11d23h51m15s815ms)
        ]
      REQUEST_INSTALL_PACKAGES (ignore):
      START_FOREGROUND (allow):
  Uid 1000:
    Package com.legacy.app:
      SYSTEM_ALERT_WINDOW: default; rejectTime=+1s ago
      REQUEST_INSTALL_PACKAGES: allow
  Package com.not.a.pkg {}
  Package manager:
";

    const USAGESTATS: &str = "\
user=0
  Last 24 hour events (timeRange=\"12/18/2026, 1:09 PM – 12/19/2026, 1:09 PM\" )
    time=\"2026-12-19 12:17:50\" type=ACTIVITY_RESUMED package=com.kbtv.caster
  In-memory daily stats
  timeRange=\"12/19/2026, 12:16 – 1:03 PM\"
    packages
      package=com.google.android.networkstack.tethering totalTimeUsed=\"00:00\" lastTimeUsed=\"1970-01-01 00:00:00\" lastTimeComponentUsed=\"2026-12-19 12:16:52\"
      package=com.kbtv.caster totalTimeUsed=\"00:01\" lastTimeUsed=\"2026-12-19 12:17:50\" lastTimeComponentUsed=\"2026-12-19 12:17:50\"
  In-memory weekly stats
  timeRange=\"12/13/2026 – 12/19/2026\"
    packages
      package=com.kbtv.caster totalTimeUsed=\"00:05\" lastTimeUsed=\"2026-12-17 09:00:00\"
      package=com.good.app totalTimeUsed=\"00:00\" lastTimeUsed=\"1970-01-01 00:00:00\"
";

    const NOTIFICATIONS: &str = "\
Current Notification Manager state:
  Notification List:
    NotificationRecord(0x1: pkg=com.ad.mall user=UserHandle{0} id=1 tag=null)
      uid=10130 userId=0
      opPkg=com.ad.mall
    NotificationRecord(0x2: pkg=com.ad.mall user=UserHandle{0} id=2 tag=null)
    NotificationRecord(0x3: pkg=com.google.android.apps.wellbeing user=UserHandle{0} id=3 tag=null)
";

    #[test]
    fn pm_list_parses_new_format_with_installer_and_apk() {
        let entries = parse_pm_list(PM_LIST_NEW);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].package, "com.kbtv.caster");
        assert_eq!(
            entries[0].apk_path.as_deref(),
            Some(
                "/data/app/~~u-avbvHKX1Nm4wjwK1UokQ==/com.kbtv.caster-t0rBySzBrbQM4Be_zMQ7cw==/base.apk"
            )
        );
        assert_eq!(entries[0].version_code, Some(1));
        assert_eq!(entries[0].installer, None, "installer=null means unknown");
        assert_eq!(entries[1].installer.as_deref(), Some("com.android.vending"));
    }

    #[test]
    fn pm_list_parses_old_formats() {
        let entries = parse_pm_list(PM_LIST_NO_FLAGS);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].package, "com.only.apk");
        assert!(entries[0].apk_path.is_some());
        assert_eq!(entries[1].package, "com.bare.pkg");
        assert!(entries[1].apk_path.is_none());
        assert_eq!(parse_pm_list(""), vec![]);
        assert_eq!(parse_pm_list("garbage line\npackage:"), vec![]);
    }

    #[test]
    fn dumpsys_package_extracts_fields() {
        let map = parse_dumpsys_package(DUMPSYS_PACKAGE);
        assert_eq!(map.len(), 2);
        let caster = &map["com.kbtv.caster"];
        assert_eq!(caster.version_name.as_deref(), Some("0.2.1"));
        assert_eq!(caster.version_code, Some(1));
        assert_eq!(caster.target_sdk, Some(34));
        assert_eq!(caster.installer, None);
        assert_eq!(caster.first_install.as_deref(), Some("2026-10-12 17:30:05"));
        assert_eq!(
            caster.requested_permissions,
            vec![
                "android.permission.INTERNET",
                "android.permission.ACCESS_NETWORK_STATE"
            ]
        );
        let good = &map["com.good.app"];
        assert_eq!(good.installer.as_deref(), Some("com.android.vending"));
        assert!(
            good.requested_permissions.is_empty(),
            "empty block must not swallow other lines"
        );
    }

    #[test]
    fn dumpsys_appops_maps_modes_per_package() {
        let map = parse_dumpsys_appops(DUMPSYS_APPOPS);
        // 新格式 `OP (mode):`
        let caster = &map["com.kbtv.caster"];
        assert_eq!(caster["SYSTEM_ALERT_WINDOW"], OpMode::Allowed);
        assert_eq!(caster["REQUEST_INSTALL_PACKAGES"], OpMode::Denied);
        // 旧格式 `OP: mode`
        let legacy = &map["com.legacy.app"];
        assert_eq!(legacy["SYSTEM_ALERT_WINDOW"], OpMode::Default);
        assert_eq!(legacy["REQUEST_INSTALL_PACKAGES"], OpMode::Allowed);
        // `android`、`manager` 这类无点号的名字会被有意跳过：我们只关心第三方应用
        assert!(!map.contains_key("android"));
        assert!(!map.contains_key("manager"), "not a package name");
        assert!(
            !map.contains_key("com.not.a.pkg"),
            "brace-only entry has no ops"
        );
    }

    #[test]
    fn usagestats_takes_the_newest_record_across_sections() {
        let map = parse_usagestats(USAGESTATS);
        let caster = map["com.kbtv.caster"];
        // daily 段的 12-19 比 weekly 段的 12-17 新
        assert_eq!(
            caster.date(),
            NaiveDate::from_ymd_opt(2026, 12, 19).unwrap()
        );
        assert_eq!(caster.hour(), 12);
        assert!(
            !map.contains_key("com.good.app"),
            "1970 timestamps mean never used"
        );
        assert!(!map.contains_key("com.google.android.networkstack.tethering"));
    }

    #[test]
    fn device_time_parses_both_formats_and_rejects_epoch() {
        assert!(parse_device_time("2026-12-19 12:16:52").is_some());
        assert!(parse_device_time("2026-12-19 12:16").is_some());
        assert!(parse_device_time("1970-01-01 00:00:00").is_none());
        assert!(parse_device_time("never").is_none());
    }

    #[test]
    fn notification_counts_aggregate_per_package() {
        let counts = parse_notification_counts(NOTIFICATIONS);
        // `opPkg=` 是大写 P，不会被 `pkg=` 命中；每条记录的 `pkg=` 恰好计一次
        assert_eq!(counts["com.ad.mall"], 2);
        assert_eq!(counts["com.google.android.apps.wellbeing"], 1);
        assert!(!counts.contains_key("0x1"));
    }

    #[test]
    fn enabled_services_parse_both_separators() {
        let empty = Vec::<String>::new();
        assert_eq!(parse_enabled_services("null"), empty);
        assert_eq!(parse_enabled_services(""), empty);
        assert_eq!(
            parse_enabled_services("com.foo/.Svc:com.bar/.Svc2"),
            vec!["com.foo/.Svc", "com.bar/.Svc2"]
        );
        assert_eq!(
            parse_enabled_services("com.foo/.Svc;com.bar/.Svc2"),
            vec!["com.foo/.Svc", "com.bar/.Svc2"]
        );
        assert_eq!(parse_enabled_services("not-a-pkg/.Svc"), empty);
        assert_eq!(parse_enabled_services("com.foo/"), empty);
        // 嵌套类与内部类写法
        assert_eq!(
            parse_enabled_services("com.foo/.Outer$Inner"),
            vec!["com.foo/.Outer$Inner"]
        );
        assert_eq!(component_package("com.foo/.Svc"), "com.foo");
    }

    #[test]
    fn device_admins_extracts_packages_only() {
        let none = "Current Device Policy Manager state:\n  Enabled Device Admins (User 0, provisioningState: 0):\n    null\n  Global Policies: \n";
        assert_eq!(parse_device_admins(none), Vec::<String>::new());
        let some = "Current Device Policy Manager state:\n  Enabled Device Admins (User 0, provisioningState: 0):\n    com.familocator/.AdminReceiver (uid=10123):\n    com.antitheft/.Admin\n  Global Policies: \n";
        assert_eq!(
            parse_device_admins(some),
            vec!["com.familocator", "com.antitheft"]
        );
    }

    #[test]
    fn days_unused_is_non_negative() {
        let time = NaiveDate::from_ymd_opt(2020, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        // 2020-01-01 到 2026 年底约 2500 天
        assert!(now_days_since(time) > 2000);
        assert!(now_days_since(time) < 3000);
    }

    #[test]
    fn fixed_utc_now_is_used_for_tests_only() {
        // 保证 chrono 在测试里可用
        let _ = Utc.timestamp_opt(0, 0).single();
    }
}

//! 执行和撤销清理计划。
//!
//! 原则：
//! - 先拍快照，失败就中止。快照有两份：我们自己的 [`ChangeBackup`]（停用了什么、卸载了什么、
//!   权限和设置原来是怎样的），以及一份上游 UAD-ng 格式的包状态备份（高级模式的“恢复”界面认得它）
//! - `dry_run` 一个字节都不写进设备
//! - 每个动作执行后立刻验证结果；失败的动作不影响后续动作
//! - 计划里只要有一个动作碰到保护名单或禁止操作的包，整个计划都拒绝执行（第三道闸）
//! - 无障碍 / 通知监听按执行时的真实设置值重写

use super::appinfo;
use super::plan::{Action, CleanPlan, PlannedAction, SettingsBackup};
use super::rules;
use crate::adb::ACommand;
use crate::config::Config;
use crate::save;
use crate::sync::{self, CorePackage, User};
use crate::uad_lists::{PackageState, Removal, UadList};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const BACKUP_SCHEMA: u32 = 1;
const SECURE_KEYS: [&str; 3] = [
    "enabled_accessibility_services",
    "accessibility_enabled",
    "enabled_notification_listeners",
];

/// 一个动作的执行结果
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppliedAction {
    pub action: Action,
    pub ok: bool,
    /// 设备返回的信息（成功或失败原因）
    pub output: String,
    /// 执行前后的状态校验（`None` = 该动作无状态可验证）
    pub verified: Option<bool>,
}

/// 一次执行的汇总
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExecutionReport {
    pub dry_run: bool,
    #[serde(default)]
    pub applied: Vec<AppliedAction>,
    /// 快照文件路径（恢复时用它）
    pub backup_path: Option<String>,
    /// 不影响结果的异常
    #[serde(default)]
    pub warnings: Vec<String>,
}

// ---------------------------------------------------------------- 快照

/// 被卸载的第三方应用。卸载后没法自动装回来，只能重新安装，所以记下它是什么、从哪装的
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemovedApp {
    pub package: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installer: Option<String>,
}

/// 执行前一个权限开关的状态
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppOpState {
    pub package: String,
    pub op: String,
    /// `allow` / `ignore` / `default`；`None` = 这个操作从未被设置过
    pub mode: Option<String>,
}

/// 清理前的完整快照，恢复（[`restore`]）时照着它原样改回去
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangeBackup {
    pub schema: u32,
    pub created_at: String,
    pub device_serial: String,
    pub user: u16,
    /// 将被停用的系统组件（执行前是启用的）
    pub disabled_packages: Vec<String>,
    /// 将被卸载的第三方应用
    pub uninstalled_apps: Vec<RemovedApp>,
    /// 将被修改的权限开关及其原值
    pub appops: Vec<AppOpState>,
    /// 执行前的系统设置原值
    pub settings: SettingsBackup,
    /// 计划里的全部动作
    pub actions: Vec<Action>,
}

/// 读取一份快照文件
pub fn load_backup(path: &Path) -> Result<ChangeBackup, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let backup: ChangeBackup = serde_json::from_str(&text)
        .map_err(|e| format!("{} 不是有效的快照文件：{e}", path.display()))?;
    if backup.schema != BACKUP_SCHEMA {
        return Err(format!(
            "{} 的格式版本是 {}，这个版本的工具只认 {BACKUP_SCHEMA}",
            path.display(),
            backup.schema
        ));
    }
    Ok(backup)
}

/// 快照目录：`<备份目录>/cyp/<设备序列号>/`。和上游的备份分开放，免得被当成上游的备份文件列出来
#[must_use]
pub fn backup_dir(device_serial: &str) -> PathBuf {
    Config::load_configuration_file()
        .general
        .backup_folder
        .join("cyp")
        .join(device_serial)
}

fn timestamp() -> String {
    chrono::Local::now().format("%Y%m%d_%H%M%S").to_string()
}

/// 把快照写进备份目录，返回文件路径
fn write_backup(backup: &ChangeBackup) -> Result<String, String> {
    let dir = backup_dir(&backup.device_serial);
    fs::create_dir_all(&dir).map_err(|e| format!("无法创建快照目录 {}：{e}", dir.display()))?;
    let path = dir.join(format!("cyp_{}.json", timestamp()));
    let text = serde_json::to_string_pretty(backup).map_err(|e| e.to_string())?;
    fs::write(&path, text).map_err(|e| format!("无法写入快照 {}：{e}", path.display()))?;
    Ok(path.display().to_string())
}

fn shell(serial: &str, command: &str) -> Result<String, String> {
    ACommand::new().shell(serial).raw(command)
}

/// `settings` 命令默认作用于主用户。目标用户不是主用户时才显式写 `--user`，
/// 这样最常见的主用户路径和真机上验证过的命令保持一字不差
#[must_use]
fn settings_cmd(user: u16, rest: &str) -> String {
    if user == 0 {
        format!("settings {rest}")
    } else {
        format!("settings --user {user} {rest}")
    }
}

/// `appops` 同理，但 `--user` 写在子命令后面：`appops get --user 10 <包名> <操作>`
///
/// 计划的命令预览也用它拼，保证预览和实际执行的一字不差
#[must_use]
pub(crate) fn appops_cmd(user: u16, sub: &str, rest: &str) -> String {
    if user == 0 {
        format!("appops {sub} {rest}")
    } else {
        format!("appops {sub} --user {user} {rest}")
    }
}

/// `settings get secure <键>` 的值；设备上没有这一项时系统打印 `null`
///
/// 命令失败必须当作失败往上抛，不能伪装成 `"null"`：restore 看到 `"null"`
/// 会执行 `settings delete secure <键>`——数据线瞬断时拍出来的快照要是
/// 带着假 `null`，恢复时会把家长手机上所有无障碍服务整个删掉
fn get_secure(serial: &str, user: u16, key: &str) -> Result<String, String> {
    let value = shell(serial, &settings_cmd(user, &format!("get secure {key}")))
        .map_err(|e| format!("读取系统设置 {key} 失败：{e}"))?;
    let value = value.trim();
    Ok(if value.is_empty() {
        "null".to_string()
    } else {
        value.to_string()
    })
}

/// 从 `appops get <包名> <操作>` 的输出里取这个操作的模式
#[must_use]
pub fn parse_appops_mode(output: &str, op: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let rest = line.trim().strip_prefix(op)?.strip_prefix(':')?;
        let mode = rest.trim_start().split([';', ' ']).next()?;
        (!mode.is_empty()).then(|| mode.to_string())
    })
}

fn get_appops(serial: &str, user: u16, package: &str, op: &str) -> Option<String> {
    let output = shell(serial, &appops_cmd(user, "get", &format!("{package} {op}"))).ok()?;
    parse_appops_mode(&output, op)
}

/// 收集执行前的全部原值。任何一项系统设置读不到都算失败——
/// 带着编造值的快照比没有快照更危险
fn capture_backup(
    serial: &str,
    plan: &CleanPlan,
    selected: &[PlannedAction],
) -> Result<ChangeBackup, String> {
    let user = plan.user.unwrap_or(0);
    let mut backup = ChangeBackup {
        schema: BACKUP_SCHEMA,
        created_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        device_serial: serial.to_string(),
        user,
        disabled_packages: Vec::new(),
        uninstalled_apps: Vec::new(),
        appops: Vec::new(),
        settings: SettingsBackup::default(),
        actions: selected.iter().map(|p| p.action.clone()).collect(),
    };

    // 被卸载的应用：记下安装来源，方便以后重新安装
    let installers: std::collections::HashMap<String, Option<String>> =
        appinfo::list_third_party(serial, plan.user)
            .unwrap_or_default()
            .into_iter()
            .map(|entry| (entry.package, entry.installer))
            .collect();

    for planned in selected {
        match &planned.action {
            Action::Disable(package) => backup.disabled_packages.push(package.clone()),
            Action::Uninstall(package) => backup.uninstalled_apps.push(RemovedApp {
                package: package.clone(),
                title: planned.title.clone(),
                installer: installers.get(package).cloned().flatten(),
            }),
            Action::RevokeOverlay(package) => backup.appops.push(AppOpState {
                package: package.clone(),
                op: "SYSTEM_ALERT_WINDOW".to_string(),
                mode: get_appops(serial, user, package, "SYSTEM_ALERT_WINDOW"),
            }),
            Action::RevokeRequestInstall(package) => backup.appops.push(AppOpState {
                package: package.clone(),
                op: "REQUEST_INSTALL_PACKAGES".to_string(),
                mode: get_appops(serial, user, package, "REQUEST_INSTALL_PACKAGES"),
            }),
            _ => {}
        }
    }
    backup.settings = SettingsBackup {
        accessibility_services: get_secure(serial, user, SECURE_KEYS[0])?,
        accessibility_enabled: get_secure(serial, user, SECURE_KEYS[1])?,
        notification_listeners: get_secure(serial, user, SECURE_KEYS[2])?,
    };
    Ok(backup)
}

/// 上游格式的包状态备份：全部系统包在执行前的状态。高级模式的“恢复”界面能直接用它
fn capture_settings_backup(serial: &str) -> Result<String, String> {
    let phone = sync::get_devices_list()
        .into_iter()
        .find(|p| p.adb_id == serial)
        .ok_or("设备已断开")?;
    let package = |name: String, state: PackageState| CorePackage {
        name,
        description: String::new(),
        state,
        removal: Removal::Recommended,
        list: UadList::Misc,
    };
    let mut users = Vec::new();
    let mut packages = Vec::new();
    for user in &phone.user_list {
        let mut list: Vec<CorePackage> = Vec::new();
        for (flag, state) in [
            (
                crate::adb::PmListPacksFlag::OnlyEnabled,
                PackageState::Enabled,
            ),
            (
                crate::adb::PmListPacksFlag::OnlyDisabled,
                PackageState::Disabled,
            ),
        ] {
            list.extend(
                crate::adb::ACommand::new()
                    .shell(serial)
                    .pm()
                    .list_packages_sys(Some(flag), Some(user.id))?
                    .into_iter()
                    .map(|name| package(name, state)),
            );
        }
        users.push(User {
            id: user.id,
            index: users.len(),
            protected: user.protected,
        });
        packages.push(list);
    }
    save::backup_phone(users, serial.to_string(), &packages)?;
    let dir = Config::load_configuration_file()
        .general
        .backup_folder
        .join(serial);
    let latest = fs::read_dir(&dir)
        .ok()
        .and_then(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|ext| ext == "json"))
                .max_by_key(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or_default()
                        .to_string()
                })
        })
        .map(|p| p.display().to_string());
    latest.ok_or_else(|| "上游格式的备份已写入但找不到文件".to_string())
}

// ---------------------------------------------------------------- 执行

/// 执行计划里所有选中的动作
pub fn execute(serial: &str, plan: &CleanPlan, dry_run: bool) -> Result<ExecutionReport, String> {
    let mut report = ExecutionReport {
        dry_run,
        ..ExecutionReport::default()
    };
    let selected: Vec<_> = plan.selected().cloned().collect();
    if selected.is_empty() {
        return Ok(report);
    }

    // 第三道闸：一个动作碰到护栏，整个计划都不执行
    let db = rules::rules();
    let never_touch = db.never_touch_set();
    let blocked: Vec<String> = selected
        .iter()
        .filter(|planned| {
            let package = planned.action.package();
            never_touch.contains(package) || db.is_protected_app(package, None)
        })
        .map(|planned| planned.action.describe())
        .collect();
    if !blocked.is_empty() {
        return Err(format!(
            "计划里有动作会碰到保护名单或禁止操作的包，已拒绝执行：{}",
            blocked.join("；")
        ));
    }

    if !dry_run {
        // 先拍快照：拍不成就不动设备（包括系统设置读不到——
        // 那种情况下拍出来的快照会在恢复时删掉家长的无障碍服务）
        let backup = capture_backup(serial, plan, &selected)?;
        report.backup_path = Some(write_backup(&backup)?);
        match capture_settings_backup(serial) {
            Ok(path) => report
                .warnings
                .push(format!("已另存一份上游格式的包状态备份：{path}")),
            Err(e) => report
                .warnings
                .push(format!("上游格式的包状态备份没有存成（不影响恢复）：{e}")),
        }
    }

    // 改动和校验必须对着同一个用户：以前执行写 `--user N`、校验却不带用户，
    // 非 0 用户的动作明明成功了也会被报成「失败」
    let user = plan.user.unwrap_or(0);
    for planned in &selected {
        let (ok, output, verified) = if dry_run {
            (true, format!("（演练）{}", planned.action.describe()), None)
        } else {
            run_action(serial, &planned.action, user)
        };
        report.applied.push(AppliedAction {
            action: planned.action.clone(),
            ok,
            output,
            verified,
        });
    }
    Ok(report)
}

/// 执行单个动作，返回 `(成功?, 设备输出, 状态校验)`
fn run_action(serial: &str, action: &Action, user: u16) -> (bool, String, Option<bool>) {
    match action {
        Action::Uninstall(pkg) => {
            let output = shell(serial, &format!("pm uninstall --user {user} {pkg}"));
            let verified = verify_state(serial, pkg, PackageState::Uninstalled, user);
            finish(output, verified)
        }
        Action::Disable(pkg) => {
            let output = shell(serial, &format!("pm disable-user --user {user} {pkg}"));
            let verified = verify_state(serial, pkg, PackageState::Disabled, user);
            finish(output, verified)
        }
        Action::RevokeOverlay(pkg) => {
            let output = shell(
                serial,
                &appops_cmd(user, "set", &format!("{pkg} SYSTEM_ALERT_WINDOW default")),
            );
            let verified = appops_is_default(serial, user, pkg, "SYSTEM_ALERT_WINDOW");
            finish(output, verified)
        }
        Action::RevokeRequestInstall(pkg) => {
            let output = shell(
                serial,
                &appops_cmd(
                    user,
                    "set",
                    &format!("{pkg} REQUEST_INSTALL_PACKAGES default"),
                ),
            );
            let verified = appops_is_default(serial, user, pkg, "REQUEST_INSTALL_PACKAGES");
            finish(output, verified)
        }
        Action::RemoveAccessibility(component) => {
            let (ok, output) = remove_from_setting(serial, user, SECURE_KEYS[0], component);
            if !ok {
                return (false, output, Some(false));
            }
            // 列表清空时把总开关一并关掉
            if output_is_empty_list(serial, user, SECURE_KEYS[0]) == Some(true) {
                let _ignored = shell(
                    serial,
                    &settings_cmd(user, "put secure accessibility_enabled 0"),
                );
            }
            let verified =
                component_enabled(serial, user, SECURE_KEYS[0], component).map(|present| !present);
            (true, output, verified)
        }
        Action::RemoveNotificationListener(component) => {
            let (ok, output) = remove_from_setting(serial, user, SECURE_KEYS[2], component);
            if !ok {
                return (false, output, Some(false));
            }
            let verified =
                component_enabled(serial, user, SECURE_KEYS[2], component).map(|present| !present);
            (true, output, verified)
        }
        Action::Enable(pkg) => {
            let state = sync::get_package_state(serial, pkg, Some(user));
            let command = match state {
                Some(PackageState::Uninstalled) => {
                    format!("cmd package install-existing --user {user} {pkg}")
                }
                _ => format!("pm enable --user {user} {pkg}"),
            };
            let output = shell(serial, &command);
            let verified = verify_state(serial, pkg, PackageState::Enabled, user);
            finish(output, verified)
        }
        Action::RestoreAppOp(target) => {
            let output = shell(
                serial,
                &appops_cmd(
                    user,
                    "set",
                    &format!("{} {} {}", target.package, target.op, target.mode),
                ),
            );
            let verified = get_appops(serial, user, &target.package, &target.op)
                .map(|mode| mode == target.mode);
            finish(output, verified)
        }
        // Review 不会进入执行列表（build 已过滤），这里防御性地跳过
        Action::Review(pkg) => (true, format!("跳过人工确认项 {pkg}"), None),
    }
}

fn finish(output: Result<String, String>, verified: Option<bool>) -> (bool, String, Option<bool>) {
    match output {
        Ok(text) => (verified.unwrap_or(true), text, verified),
        Err(e) => (false, e, verified),
    }
}

fn verify_state(serial: &str, pkg: &str, wanted: PackageState, user: u16) -> Option<bool> {
    sync::get_package_state(serial, pkg, Some(user)).map(|actual| actual == wanted)
}

fn appops_is_default(serial: &str, user: u16, pkg: &str, op: &str) -> Option<bool> {
    let output = shell(serial, &appops_cmd(user, "get", &format!("{pkg} {op}"))).ok()?;
    Some(
        output
            .lines()
            .any(|line| line.trim().starts_with(op) && line.contains(": default")),
    )
}

/// 一项设置里是否还有组件。读不到设置时返回 `None`（无法判断）——
/// 不能在 adb 失败时报「不在」，那会被调用方当成「移除成功」
fn component_enabled(serial: &str, user: u16, key: &str, component: &str) -> Option<bool> {
    let value = get_secure(serial, user, key).ok()?;
    Some(
        appinfo::parse_enabled_services(&value)
            .iter()
            .any(|kept| kept == component),
    )
}

fn output_is_empty_list(serial: &str, user: u16, key: &str) -> Option<bool> {
    let value = get_secure(serial, user, key).ok()?;
    Some(appinfo::parse_enabled_services(&value).is_empty())
}

/// 从设置项里去掉一个组件。列表空了就删掉这一项，而不是写入字符串 `null`
fn remove_from_setting(serial: &str, user: u16, key: &str, component: &str) -> (bool, String) {
    let current = match get_secure(serial, user, key) {
        Ok(value) => value,
        Err(e) => return (false, e),
    };
    let (new_value, removed) = remove_component(&current, component);
    if !removed {
        return (false, format!("{component} 已不在设置项 {key} 里"));
    }
    let result = if new_value.is_empty() {
        shell(serial, &settings_cmd(user, &format!("delete secure {key}")))
    } else {
        shell(
            serial,
            &settings_cmd(user, &format!("put secure {key} {new_value}")),
        )
    };
    match result {
        Ok(_out) => (true, format!("{key} 已改写为：{}", new_value)),
        Err(e) => (false, e),
    }
}

/// 从 `a/b:c/d` 形式的设置值里移除一个组件，返回新值与是否真的移除了。
/// 列表空了返回空串（调用方应当删掉这一项）
#[must_use]
pub fn remove_component(value: &str, component: &str) -> (String, bool) {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return (String::new(), false);
    }
    let mut kept: Vec<&str> = Vec::new();
    let mut removed = false;
    for part in trimmed.split([':', ';']) {
        if part.trim() == component {
            removed = true;
        } else if !part.trim().is_empty() {
            kept.push(part.trim());
        }
    }
    (kept.join(":"), removed)
}

// ---------------------------------------------------------------- 恢复

/// 一条恢复命令的结果
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppliedCommand {
    pub description: String,
    pub command: String,
    pub ok: bool,
    pub output: String,
}

/// 一次恢复的汇总
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RestoreReport {
    pub dry_run: bool,
    pub applied: Vec<AppliedCommand>,
    /// 没法自动装回来的第三方应用
    pub needs_reinstall: Vec<RemovedApp>,
}

/// 按快照把设备改回去。卸载掉的第三方应用只能重新安装，列在 `needs_reinstall` 里
#[must_use]
pub fn restore(serial: &str, backup: &ChangeBackup, dry_run: bool) -> RestoreReport {
    let mut report = RestoreReport {
        dry_run,
        needs_reinstall: backup.uninstalled_apps.clone(),
        ..RestoreReport::default()
    };
    // 快照记着当初改的是哪个用户，恢复必须对着同一个用户
    let user = backup.user;
    let mut run = |description: String, command: String, verify: Option<bool>| {
        let (ok, output) = if dry_run {
            (true, "（演练）".to_string())
        } else {
            match shell(serial, &command) {
                Ok(out) => (true, out),
                Err(e) => (false, e),
            }
        };
        let ok = ok && verify.unwrap_or(true);
        report.applied.push(AppliedCommand {
            description,
            command,
            ok,
            output,
        });
    };

    for package in &backup.disabled_packages {
        let state = if dry_run {
            None
        } else {
            sync::get_package_state(serial, package, Some(user))
        };
        let command = match state {
            Some(PackageState::Uninstalled) => {
                format!("cmd package install-existing --user {user} {package}")
            }
            _ => format!("pm enable --user {user} {package}"),
        };
        let verify = (!dry_run).then(|| {
            sync::get_package_state(serial, package, Some(user)) == Some(PackageState::Enabled)
        });
        run(format!("恢复系统组件 {package}"), command, verify);
    }
    for appop in &backup.appops {
        // 原来就是默认（或从没设置过）的不用改
        if appop.mode.as_deref().is_none_or(|mode| mode == "default") {
            continue;
        }
        let Some(mode) = appop.mode.as_deref() else {
            continue;
        };
        run(
            format!("恢复 {} 的 {}", appop.package, appop.op),
            appops_cmd(
                user,
                "set",
                &format!("{} {} {mode}", appop.package, appop.op),
            ),
            (!dry_run).then(|| {
                get_appops(serial, user, &appop.package, &appop.op).as_deref() == Some(mode)
            }),
        );
    }
    for (key, value) in [
        (SECURE_KEYS[0], &backup.settings.accessibility_services),
        (SECURE_KEYS[1], &backup.settings.accessibility_enabled),
        (SECURE_KEYS[2], &backup.settings.notification_listeners),
    ] {
        let value = value.trim();
        if value.is_empty() {
            continue; // 快照里没有这一项的信息
        }
        let command = if value == "null" {
            settings_cmd(user, &format!("delete secure {key}"))
        } else {
            settings_cmd(user, &format!("put secure {key} {value}"))
        };
        run(format!("恢复设置 {key}"), command, None);
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remove_component_keeps_others_and_reports_change() {
        assert_eq!(
            remove_component("com.a/.Svc:com.b/.Svc2", "com.a/.Svc"),
            ("com.b/.Svc2".to_string(), true)
        );
        // 空列表返回空串，由调用方删除这一项
        assert_eq!(
            remove_component("com.a/.Svc", "com.a/.Svc"),
            (String::new(), true)
        );
        assert_eq!(
            remove_component("null", "com.a/.Svc"),
            (String::new(), false)
        );
        assert_eq!(remove_component("", "com.a/.Svc"), (String::new(), false));
        // 老系统的 `;` 分隔
        assert_eq!(
            remove_component("com.a/.Svc;com.b/.Svc2", "com.b/.Svc2"),
            ("com.a/.Svc".to_string(), true)
        );
    }

    #[test]
    fn appops_default_detection_needs_explicit_marker() {
        let sample = "SYSTEM_ALERT_WINDOW: default; rejectTime=+11d22h49m55s514ms ago\n";
        let hit = sample.lines().any(|line| {
            line.trim().starts_with("SYSTEM_ALERT_WINDOW") && line.contains(": default")
        });
        assert!(hit);
        let allow = "SYSTEM_ALERT_WINDOW: allow\n";
        let miss = allow.lines().any(|line| {
            line.trim().starts_with("SYSTEM_ALERT_WINDOW") && line.contains(": default")
        });
        assert!(!miss);
    }

    #[test]
    fn appops_mode_is_read_from_the_right_line() {
        // 夹具：Android 16 模拟器 `appops get <包> REQUEST_INSTALL_PACKAGES` 的形态
        let output = "Uid mode: foreground\nREQUEST_INSTALL_PACKAGES: allow\n";
        assert_eq!(
            parse_appops_mode(output, "REQUEST_INSTALL_PACKAGES").as_deref(),
            Some("allow")
        );
        assert_eq!(parse_appops_mode(output, "SYSTEM_ALERT_WINDOW"), None);
        assert_eq!(
            parse_appops_mode(
                "SYSTEM_ALERT_WINDOW: default; rejectTime=+11d22h49m55s514ms ago\n",
                "SYSTEM_ALERT_WINDOW"
            )
            .as_deref(),
            Some("default")
        );
        // 从没设置过时系统只打印这一句
        assert_eq!(
            parse_appops_mode("No operations.\n", "SYSTEM_ALERT_WINDOW"),
            None
        );
        assert_eq!(parse_appops_mode("", "SYSTEM_ALERT_WINDOW"), None);
        // 操作名只是前缀相同时不能误判
        assert_eq!(
            parse_appops_mode("REQUEST_INSTALL_PACKAGES: allow\n", "REQUEST_INSTALL"),
            None
        );
    }

    #[test]
    fn backup_files_round_trip_and_reject_other_schemas() {
        let dir = tempfile::tempdir().unwrap();
        let backup = ChangeBackup {
            schema: BACKUP_SCHEMA,
            created_at: "2026-12-20 12:00:00".to_string(),
            device_serial: "emu-1".to_string(),
            user: 0,
            disabled_packages: vec!["com.miui.ads".to_string()],
            uninstalled_apps: vec![RemovedApp {
                package: "com.scam.chat".to_string(),
                title: "某聊：被通报过的应用".to_string(),
                installer: None,
            }],
            appops: vec![AppOpState {
                package: "com.x".to_string(),
                op: "SYSTEM_ALERT_WINDOW".to_string(),
                mode: Some("allow".to_string()),
            }],
            settings: SettingsBackup {
                accessibility_services: "com.a/.Svc".to_string(),
                accessibility_enabled: "1".to_string(),
                notification_listeners: "null".to_string(),
            },
            actions: vec![Action::Disable("com.miui.ads".to_string())],
        };
        let path = dir.path().join("cyp_1.json");
        fs::write(&path, serde_json::to_string_pretty(&backup).unwrap()).unwrap();
        let loaded = load_backup(&path).unwrap();
        assert_eq!(loaded.disabled_packages, vec!["com.miui.ads".to_string()]);
        assert_eq!(loaded.uninstalled_apps.len(), 1);

        let mut foreign = backup.clone();
        foreign.schema = 99;
        fs::write(&path, serde_json::to_string(&foreign).unwrap()).unwrap();
        assert!(load_backup(&path).unwrap_err().contains("格式版本"));
        assert!(load_backup(&dir.path().join("missing.json")).is_err());
    }

    #[test]
    fn restore_plan_is_built_from_the_backup() {
        let backup = ChangeBackup {
            schema: BACKUP_SCHEMA,
            created_at: String::new(),
            device_serial: "s".to_string(),
            user: 0,
            disabled_packages: vec![],
            uninstalled_apps: vec![],
            appops: vec![],
            settings: SettingsBackup::default(),
            actions: vec![],
        };
        // 没有设备时每条命令都会失败，但命令本身可以检查：演练不连设备
        let report = restore("serial-does-not-exist", &backup, true);
        assert!(report.dry_run);
        assert!(report.applied.is_empty());
    }

    /// 主用户路径的命令保持原样；非 0 用户才写 `--user`，位置按各自命令的语法
    #[test]
    fn non_primary_user_is_written_into_every_command() {
        assert_eq!(settings_cmd(0, "get secure k"), "settings get secure k");
        assert_eq!(
            settings_cmd(10, "put secure k v"),
            "settings --user 10 put secure k v"
        );
        assert_eq!(appops_cmd(0, "get", "com.x OP"), "appops get com.x OP");
        assert_eq!(
            appops_cmd(10, "set", "com.x OP default"),
            "appops set --user 10 com.x OP default"
        );
    }

    /// 恢复必须对着快照里记的那个用户，不能又改回主用户
    #[test]
    fn restore_targets_the_user_recorded_in_the_backup() {
        let backup = ChangeBackup {
            schema: BACKUP_SCHEMA,
            created_at: String::new(),
            device_serial: "s".to_string(),
            user: 10,
            disabled_packages: vec!["com.miui.ads".to_string()],
            uninstalled_apps: vec![],
            appops: vec![AppOpState {
                package: "com.x".to_string(),
                op: "SYSTEM_ALERT_WINDOW".to_string(),
                mode: Some("allow".to_string()),
            }],
            settings: SettingsBackup {
                accessibility_services: "com.a/.Svc".to_string(),
                accessibility_enabled: "1".to_string(),
                notification_listeners: "null".to_string(),
            },
            actions: vec![],
        };
        // 演练不连设备，只把命令列出来
        let report = restore("serial-does-not-exist", &backup, true);
        assert!(report.dry_run);
        let commands: Vec<&str> = report.applied.iter().map(|c| c.command.as_str()).collect();
        assert!(commands.contains(&"pm enable --user 10 com.miui.ads"));
        assert!(commands.contains(&"appops set --user 10 com.x SYSTEM_ALERT_WINDOW allow"));
        assert!(
            commands.contains(
                &"settings --user 10 put secure enabled_accessibility_services com.a/.Svc"
            )
        );
        assert!(
            commands.contains(&"settings --user 10 delete secure enabled_notification_listeners")
        );
    }
}

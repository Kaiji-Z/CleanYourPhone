//! 体检：把设备快照对照规则库，得出一份发现项列表。
//!
//! 发现项分三档：
//! - **A 档（默认处理）**：证据确凿的流氓应用、可安全撤销的危险开关、明确的广告预装组件
//! - **B 档（列出待确认）**：官方通报按名称匹配到的应用、来源不明的安装、久未使用等
//! - **C 档（高级模式）**：上游清单的进阶项，简易模式不出现
//!
//! 保护名单里的应用（微信、银行、政务……）无论命中什么规则都会被跳过，
//! `never_touch` 的系统组件同样一票否决。
//!
//! 分析部分（[`analyze`]）只吃数据、不碰设备，规则库可以在测试里替换，所以每条规则
//! 都能不连手机就验证。

use super::{
    appinfo::{self, ThirdPartyApp, ThirdPartySnapshot},
    device_info::{self, DeviceInfo},
    history,
    plan::{Action, SettingsBackup, Tier},
    rules,
};
use crate::uad_lists::PackageState;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};

/// 体检进度回调：`(0–100 的百分比, 一句话说明)`，在调用体检的线程上被调用
pub type Progress<'a> = &'a (dyn Fn(u8, &str) + Send + Sync);

/// 体检发现的一项
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Finding {
    /// 稳定标识，例如 `rogue:com.x.y`、`overlay:com.x.y`，用于去重和界面勾选
    pub id: String,
    pub package: String,
    /// 应用显示名（拿不到时为 `None`，界面用包名兜底）
    pub label: Option<String>,
    /// 类别标签：`rogue_app` / `notice_match` / `accessibility` / `overlay` /
    /// `silent_install` / `notification_listener` / `device_admin` / `vendor_bloat` /
    /// `unknown_installer` / `sideloaded` / `installed_by` / `long_unused` / `new_app`
    pub kind: String,
    pub tier: Tier,
    pub severity: Severity,
    /// 一句话标题
    pub title: String,
    /// 面向子女的说明
    pub detail: String,
    /// 证据（链接或事实描述）
    pub evidence: Vec<String>,
    /// 建议的处置动作
    pub suggested: Action,
}

/// 严重程度。声明顺序就是从重到轻，直接按它排序
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    High,
    Medium,
    Low,
}

/// 一次完整的体检结果
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CheckupResult {
    pub device: DeviceInfo,
    /// 设备摘要（`summary()`）
    pub device_summary: String,
    pub findings: Vec<Finding>,
    /// 快照统计（界面显示“共检查 N 个应用”）
    pub scanned_apps: usize,
    /// 采集中遇到的非致命问题（如某个 dumpsys 读取失败）
    pub warnings: Vec<String>,
    /// 清理前的系统设置原值（恢复无障碍、通知监听时用）
    #[serde(default)]
    pub settings_backup: SettingsBackup,
    /// 与上次体检相比新出现的应用；第一次体检为空
    #[serde(default)]
    pub new_apps: Vec<String>,
}

/// 体检用的全部输入。`S` 是 labels 的哈希器（调用方一般用默认的）
pub struct Input<'a, S: std::hash::BuildHasher = std::collections::hash_map::RandomState> {
    pub device: &'a DeviceInfo,
    pub snapshot: &'a ThirdPartySnapshot,
    /// 包名 → 设备上读到的应用名（来自 [`super::apkmeta`]），没有就传空表
    pub labels: &'a HashMap<String, String, S>,
    /// 设备上全部系统包的状态；`None` 表示没取到（此时跳过预装组件检查）
    pub system_states: Option<&'a HashMap<String, PackageState>>,
    /// 上次体检的记录；`None` 表示这台设备第一次体检
    pub previous: Option<&'a history::PreviousScan>,
}

/// 体检并生成发现项
pub fn run<S: std::hash::BuildHasher>(
    serial: &str,
    user: Option<u16>,
    labels: &HashMap<String, String, S>,
) -> CheckupResult {
    run_with_progress(serial, user, labels, &|_, _| {})
}

/// 同 [`run`]，过程中不断报告进度。整台手机的 adb 调用都在这里，分析不连手机
pub fn run_with_progress<S: std::hash::BuildHasher>(
    serial: &str,
    user: Option<u16>,
    labels: &HashMap<String, String, S>,
    progress: Progress,
) -> CheckupResult {
    progress(2, "正在识别手机型号");
    let device = device_info::detect(serial);
    let mut warnings = Vec::new();

    let steps = AtomicU8::new(0);
    let snapshot = appinfo::collect_with_progress(serial, user, &|message| {
        let step = steps.fetch_add(1, Ordering::Relaxed);
        progress(5 + step * 7, message);
    });
    warnings.extend(snapshot.warnings.iter().cloned());

    progress(50, "正在检查系统预装组件");
    let system_states = if device.uses_china_rules() {
        match crate::sync::get_system_package_states(serial, user) {
            Ok(states) => Some(states),
            Err(e) => {
                warnings.push(format!("无法读取系统组件状态，预装组件这次没有检查：{e}"));
                None
            }
        }
    } else {
        None
    };

    progress(70, "正在对照规则库分析");
    let previous = history::load(serial);
    let input = Input {
        device: &device,
        snapshot: &snapshot,
        labels,
        system_states: system_states.as_ref(),
        previous: previous.as_ref(),
    };
    let findings = analyze(&input);
    let new_apps: Vec<String> = findings
        .iter()
        .filter(|f| f.kind == "new_app")
        .map(|f| f.package.clone())
        .collect();

    progress(92, "正在保存本次体检记录");
    let device_summary = device.summary();
    if let Err(e) = history::record(serial, &device_summary, &snapshot, labels) {
        warnings.push(format!("无法保存体检记录，下次体检不能对比新装的应用：{e}"));
    }

    progress(100, "体检完成");
    CheckupResult {
        device_summary,
        settings_backup: settings_backup(&snapshot),
        scanned_apps: snapshot.apps.len(),
        findings,
        warnings,
        new_apps,
        device,
    }
}

/// 清理前的系统设置原值
#[must_use]
pub fn settings_backup(snapshot: &ThirdPartySnapshot) -> SettingsBackup {
    let behaviors = &snapshot.behaviors;
    SettingsBackup {
        accessibility_services: behaviors.accessibility_services_raw.trim().to_string(),
        accessibility_enabled: if behaviors.accessibility_enabled {
            "1".to_string()
        } else {
            "0".to_string()
        },
        notification_listeners: behaviors.notification_listeners_raw.trim().to_string(),
    }
}

/// 应用的安装来源分类
#[derive(Debug, Clone, PartialEq, Eq)]
enum InstallSource {
    /// 手机自带的应用商店、Google Play，或通过 adb 安装
    Trusted,
    /// 用安装包文件装的：浏览器下载、扫码
    Sideloaded,
    /// 被另一个应用装进来的（第三方手机助手也在这里）
    InstalledBy(String),
    /// 系统没有记录来源
    Unknown,
}

fn classify_installer(app: &ThirdPartyApp, vendor_key: &str) -> InstallSource {
    let Some(installer) = app
        .installer
        .as_deref()
        .filter(|s| !s.is_empty())
        .or(app.initiating_installer.as_deref())
    else {
        return InstallSource::Unknown;
    };
    let db = rules::rules();
    if matches!(installer, "com.android.vending" | "com.android.shell")
        || db.is_trusted_installer(installer, vendor_key)
    {
        return InstallSource::Trusted;
    }
    if installer.contains("packageinstaller") {
        return InstallSource::Sideloaded;
    }
    InstallSource::InstalledBy(installer.to_string())
}

/// 把设备快照对照规则库。拆成几个小函数：每个只负责一类发现项
#[must_use]
pub fn analyze<S: std::hash::BuildHasher>(input: &Input<'_, S>) -> Vec<Finding> {
    let db = rules::rules();
    let mut findings = Vec::new();
    let label_of = |pkg: &str| -> Option<String> {
        input
            .labels
            .get(pkg)
            .cloned()
            .or_else(|| db.china_package(pkg).map(|p| p.name.clone()))
            .or_else(|| db.rogue(pkg).map(|r| r.name.clone()))
    };
    app_findings(input, &db, &label_of, &mut findings);
    behavior_findings(input, &db, &label_of, &mut findings);
    vendor_bloat_findings(input, &db, &mut findings);
    new_app_findings(input, &db, &label_of, &mut findings);

    // 先按档位、再按严重度（`Severity` 的顺序就是从重到轻），最后按包名，
    // 保证同样的输入总是同样的顺序
    findings.sort_by(|a, b| {
        a.tier
            .cmp(&b.tier)
            .then(a.severity.cmp(&b.severity))
            .then(a.package.cmp(&b.package))
            .then(a.id.cmp(&b.id))
    });
    findings.dedup_by(|a, b| a.id == b.id);
    findings
}

/// 名称显示（拿不到设备上的名字时用包名兜底）
fn shown_name(label: Option<&str>, package: &str) -> String {
    label.unwrap_or(package).to_string()
}

/// 应用级发现：流氓应用库、官方通报、危险开关、安装来源、久未使用
fn app_findings<S: std::hash::BuildHasher>(
    input: &Input<'_, S>,
    db: &rules::Rules,
    label_of: &dyn Fn(&str) -> Option<String>,
    findings: &mut Vec<Finding>,
) {
    for app in &input.snapshot.apps {
        // 名称匹配（保护名单关键词、官方通报）只信设备上读到的名字
        let device_label = input.labels.get(&app.package).cloned();
        if db.is_protected_app(&app.package, device_label.as_deref())
            || db.is_never_touch(&app.package)
        {
            continue;
        }
        let label = label_of(&app.package);
        let shown = shown_name(label.as_deref(), &app.package);

        // 流氓应用库（按包名精确匹配）：命中后不再叠加轻量项
        if let Some(rogue) = db.rogue(&app.package) {
            findings.push(rogue_finding(db, rogue, app));
            continue;
        }

        // 官方通报（按“名称 + 版本”匹配，只在拿得到设备上的应用名时进行）
        if let Some(name) = &device_label
            && let Some(finding) = notice_finding(db, app, name)
        {
            findings.push(finding);
        }

        risky_settings_findings(app, label.as_deref(), &shown, findings);
        installer_findings(input, db, app, label.as_deref(), &shown, findings);
        unused_finding(app, label.as_deref(), &shown, findings);
    }
}

/// 流氓应用库条目 → 发现项
fn rogue_finding(db: &rules::Rules, rogue: &rules::RogueApp, app: &ThirdPartyApp) -> Finding {
    // A 档（默认勾选、建议卸载）只给「证据确凿且建议卸载」的条目——
    // 判定必须走 `Rules::is_confirmed_rogue`，它带着「必须有证据链接」这条
    // （红线 6）。以前这里自己写了个只看 confidence/action 的判定，
    // 证据检查被漏掉，`is_confirmed_rogue` 成了没人调用的死代码
    let confirmed = db.is_confirmed_rogue(&app.package);
    Finding {
        id: format!("rogue:{}", app.package),
        package: app.package.clone(),
        label: Some(rogue.name.clone()),
        kind: "rogue_app".to_string(),
        tier: if confirmed { Tier::A } else { Tier::B },
        severity: if confirmed {
            Severity::High
        } else {
            Severity::Medium
        },
        title: format!(
            "{}：被{}通报过的应用",
            rogue.name,
            rogue
                .evidence
                .first()
                .map_or("主管部门", |e| e.source.as_str())
        ),
        detail: rogue.notes.clone().unwrap_or_else(|| {
            let behaviors = if rogue.behaviors.is_empty() {
                "详见证据".to_string()
            } else {
                rogue.behaviors.join("、")
            };
            format!("记录的行为：{behaviors}。")
        }),
        evidence: rogue
            .evidence
            .iter()
            .map(|e| {
                format!(
                    "{}（{}）：{} {}",
                    e.source,
                    e.date,
                    e.note.as_deref().unwrap_or(""),
                    e.url
                )
            })
            .collect(),
        suggested: if confirmed {
            Action::Uninstall(app.package.clone())
        } else {
            Action::Review(app.package.clone())
        },
    }
}

/// 官方通报按“名称（+版本）”匹配 → 发现项。通报不含包名，所以只进 B 档
fn notice_finding(db: &rules::Rules, app: &ThirdPartyApp, name: &str) -> Option<Finding> {
    let notices = db.notices_for(name, app.version_name.as_deref());
    if notices.is_empty() {
        return None;
    }
    let mut evidence = Vec::new();
    let mut problems: Vec<&str> = Vec::new();
    let mut version_seen = false;
    for (notice, app_entry) in &notices {
        version_seen |= app_entry.version.is_some();
        for category in notice.category_names(app_entry) {
            if !problems.contains(&category) {
                problems.push(category);
            }
        }
        evidence.push(format!(
            "{}（{}）：{} {}，{}",
            notice.source,
            notice.date,
            name,
            app_entry.version.as_deref().unwrap_or(""),
            notice.url
        ));
    }
    let problems = if problems.is_empty() {
        "详见通报原文".to_string()
    } else {
        problems.join("、")
    };
    let how = if version_seen {
        "通报不含包名，这里按应用名和版本号都对得上来匹配"
    } else {
        "通报不含包名，这里只按应用名匹配"
    };
    Some(Finding {
        id: format!("notice:{}", app.package),
        package: app.package.clone(),
        label: Some(name.to_string()),
        kind: "notice_match".to_string(),
        tier: Tier::B,
        severity: if version_seen {
            Severity::Medium
        } else {
            Severity::Low
        },
        title: format!("{name}：曾被通报（{}）", how_part(version_seen)),
        detail: format!("通报指出的问题：{problems}。{how}，请确认是同一个应用。"),
        evidence,
        suggested: Action::Review(app.package.clone()),
    })
}

/// 标题括号里的匹配方式说明
fn how_part(version_seen: bool) -> &'static str {
    if version_seen {
        "名称与版本一致"
    } else {
        "名称一致"
    }
}

/// 危险开关类发现：悬浮窗、静默安装
fn risky_settings_findings(
    app: &ThirdPartyApp,
    label: Option<&str>,
    shown: &str,
    findings: &mut Vec<Finding>,
) {
    if app.overlay == appinfo::OpMode::Allowed {
        findings.push(Finding {
            id: format!("overlay:{}", app.package),
            package: app.package.clone(),
            label: label.map(str::to_string),
            kind: "overlay".to_string(),
            tier: Tier::B,
            severity: Severity::Medium,
            title: format!("{shown}：可以显示悬浮窗"),
            detail:
                "悬浮窗会盖在其它应用上面弹广告，普通应用几乎用不到。撤销后这种广告弹窗会消失。"
                    .to_string(),
            evidence: vec!["检测到悬浮窗权限（SYSTEM_ALERT_WINDOW）处于允许状态".to_string()],
            suggested: Action::RevokeOverlay(app.package.clone()),
        });
    }
    // 可以静默安装应用。第三方手机助手也算：它们正是靠这个权限成批装进推广应用的
    if app.request_install == appinfo::OpMode::Allowed {
        findings.push(Finding {
            id: format!("silent_install:{}", app.package),
            package: app.package.clone(),
            label: label.map(str::to_string),
            kind: "silent_install".to_string(),
            tier: Tier::A,
            severity: Severity::High,
            title: format!("{shown}：可以不经确认安装应用"),
            detail:
                "这是“全家桶”的源头：它能在后台把别的应用装进来。撤销后它再装应用都必须经过确认。"
                    .to_string(),
            evidence: vec![
                "检测到“安装未知应用”权限（REQUEST_INSTALL_PACKAGES）处于允许状态".to_string(),
            ],
            suggested: Action::RevokeRequestInstall(app.package.clone()),
        });
    }
}

/// 安装来源类发现：装包文件、被别的应用装、来源不明。
/// 认不出手机品牌时不知道它的商店是哪个，这一类不下结论
fn installer_findings<S: std::hash::BuildHasher>(
    input: &Input<'_, S>,
    db: &rules::Rules,
    app: &ThirdPartyApp,
    label: Option<&str>,
    shown: &str,
    findings: &mut Vec<Finding>,
) {
    if matches!(
        input.device.vendor,
        device_info::Vendor::Unknown | device_info::Vendor::Other
    ) {
        return;
    }
    let vendor_key = input.device.vendor.key();
    let label_of = |pkg: &str| -> Option<String> {
        input
            .labels
            .get(pkg)
            .cloned()
            .or_else(|| db.china_package(pkg).map(|p| p.name.clone()))
            .or_else(|| db.rogue(pkg).map(|r| r.name.clone()))
    };
    let first_install = app.first_install.as_deref().unwrap_or("未知");
    let mut push =
        |kind: &str, severity: Severity, title: String, detail: String, evidence: String| {
            findings.push(Finding {
                id: format!("{kind}:{}", app.package),
                package: app.package.clone(),
                label: label.map(str::to_string),
                kind: kind.to_string(),
                tier: Tier::B,
                severity,
                title: format!("{shown}：{title}"),
                detail,
                evidence: vec![evidence],
                suggested: Action::Review(app.package.clone()),
            });
        };
    match classify_installer(app, vendor_key) {
        InstallSource::Trusted => {}
        InstallSource::Sideloaded => push(
            "sideloaded",
            Severity::Low,
            "是用安装包文件装的".to_string(),
            "不是从应用商店安装的，而是通过浏览器下载、扫码或文件管理器安装。\
             流氓应用常用这种方式传播，请确认是不是家人自己装的。"
                .to_string(),
            format!("安装方式：安装包文件；首次安装：{first_install}"),
        ),
        InstallSource::InstalledBy(installer) => {
            // 第三方手机助手（应用宝、360 手机助手……）装进来的应用单列一类
            let (kind, severity, title, detail) =
                if let Some(store) = db.third_party_store(&installer) {
                    (
                        "third_party_store",
                        Severity::Low,
                        format!("是通过「{}」装的", store.name),
                        format!(
                            "「{}」是第三方手机助手，安装应用时常顺带推广别的应用。\
                             如果不是特意用它装的，可以考虑卸载这个应用，\
                             以后用手机自带的应用商店。",
                            store.name
                        ),
                    )
                } else {
                    (
                        "installed_by",
                        Severity::Medium,
                        "是被另一个应用装进来的".to_string(),
                        "它不是家人自己在商店里装的，而是被另一个应用安装的——\
                         “全家桶”应用就是这么扩散的。请确认是否需要它。"
                            .to_string(),
                    )
                };
            push(
                kind,
                severity,
                title,
                detail,
                format!(
                    "安装它的应用：{}（{installer}）；首次安装：{first_install}",
                    label_of(&installer).unwrap_or_else(|| installer.clone())
                ),
            );
        }
        InstallSource::Unknown => push(
            "unknown_installer",
            Severity::Low,
            "查不到是从哪里安装的".to_string(),
            "系统没有记录安装来源。常见于浏览器下载、扫码安装，或者被别的应用悄悄装进来。\
             请确认是不是家人自己装的。"
                .to_string(),
            format!("安装来源：系统没有记录；首次安装：{first_install}"),
        ),
    }
}

/// 久未使用
fn unused_finding(
    app: &ThirdPartyApp,
    label: Option<&str>,
    shown: &str,
    findings: &mut Vec<Finding>,
) {
    if app.days_unused.is_none_or(|days| days < 180) {
        return;
    }
    findings.push(Finding {
        id: format!("long_unused:{}", app.package),
        package: app.package.clone(),
        label: label.map(str::to_string),
        kind: "long_unused".to_string(),
        tier: Tier::B,
        severity: Severity::Low,
        title: format!("{shown}：超过半年没有打开过"),
        detail: "长期不用的应用还在后台运行、弹通知。确认不需要后可以卸载。".to_string(),
        evidence: vec![format!(
            "最后使用：{}（{} 天前）",
            app.last_used.as_deref().unwrap_or("无记录"),
            app.days_unused.unwrap_or(0)
        )],
        suggested: Action::Review(app.package.clone()),
    });
}

/// 系统行为级发现：无障碍、通知监听、设备管理器。
/// 只报第三方应用；桌面启动器、AI 服务等系统组件不算
fn behavior_findings<S: std::hash::BuildHasher>(
    input: &Input<'_, S>,
    db: &rules::Rules,
    label_of: &dyn Fn(&str) -> Option<String>,
    findings: &mut Vec<Finding>,
) {
    let snapshot = input.snapshot;
    let third_party = |pkg: &str| snapshot.apps.iter().find(|a| a.package == pkg);
    let skipped = |pkg: &str| {
        db.is_protected_app(pkg, input.labels.get(pkg).map(String::as_str))
            || db.is_never_touch(pkg)
    };
    for component in &snapshot.behaviors.accessibility_services {
        let pkg = appinfo::component_package(component);
        if third_party(pkg).is_none() || skipped(pkg) {
            continue;
        }
        // 擦机自己装的 GKD 就是靠无障碍来关打扰弹窗的（加固步骤一键安装并打开）。
        // 不能一边推荐装它、一边把它默认勾选成「关闭」——清理一次就把刚装好的
        // 防打扰关掉了。只认这一个完整组件名，降成「仅提醒」；别的照常按 A 档报
        if super::gkd::is_gkd_accessibility(component) {
            findings.push(Finding {
                id: format!("accessibility:{component}"),
                package: pkg.to_string(),
                label: label_of(pkg),
                kind: "accessibility".to_string(),
                tier: Tier::C,
                severity: Severity::Low,
                title: format!(
                    "{}：防打扰工具的无障碍服务开着（正常）",
                    label_of(pkg).unwrap_or_else(|| pkg.to_string())
                ),
                detail: "擦机的「一键安装 GKD」会打开这个服务，靠它自动关掉「去评分」「开启通知」这类打扰弹窗。\
                         是你在擦机里装的就不用处理；不记得装过 GKD 的话，请人工确认。"
                    .to_string(),
                evidence: vec![format!("无障碍服务：{component}")],
                suggested: Action::Review(pkg.to_string()),
            });
            continue;
        }
        findings.push(Finding {
            id: format!("accessibility:{component}"),
            package: pkg.to_string(),
            label: label_of(pkg),
            kind: "accessibility".to_string(),
            tier: Tier::A,
            severity: Severity::High,
            title: format!(
                "{}：开启了无障碍服务",
                label_of(pkg).unwrap_or_else(|| pkg.to_string())
            ),
            detail: "无障碍服务能读取屏幕上的全部内容并代替你点击，是流氓应用“自动点广告、自动领金币”的手法。\
                     除了读屏软件等辅助功能，普通应用不该有这个权限。"
                .to_string(),
            evidence: vec![format!("无障碍服务：{component}")],
            suggested: Action::RemoveAccessibility(component.clone()),
        });
    }
    for component in &snapshot.behaviors.notification_listeners {
        let pkg = appinfo::component_package(component);
        if third_party(pkg).is_none() || skipped(pkg) {
            continue;
        }
        findings.push(Finding {
            id: format!("notification_listener:{component}"),
            package: pkg.to_string(),
            label: label_of(pkg),
            kind: "notification_listener".to_string(),
            tier: Tier::B,
            severity: Severity::Medium,
            title: format!(
                "{}：可以读取所有通知",
                label_of(pkg).unwrap_or_else(|| pkg.to_string())
            ),
            detail: "通知监听能读到验证码等全部通知内容。除了手表、手环类应用，普通应用不该有。"
                .to_string(),
            evidence: vec![format!("通知监听：{component}")],
            suggested: Action::RemoveNotificationListener(component.clone()),
        });
    }
    for pkg in &snapshot.behaviors.device_admins {
        if third_party(pkg).is_none() || skipped(pkg) {
            continue;
        }
        findings.push(Finding {
            id: format!("device_admin:{pkg}"),
            package: pkg.clone(),
            label: label_of(pkg),
            kind: "device_admin".to_string(),
            tier: Tier::A,
            severity: Severity::High,
            title: format!(
                "{}：是设备管理器",
                label_of(pkg).unwrap_or_else(|| pkg.clone())
            ),
            detail: "设备管理器可以锁定手机、阻止卸载——流氓应用常用它让自己删不掉。\
                     这个只能在手机的“设置 → 安全 → 设备管理应用”里手动取消。"
                .to_string(),
            evidence: vec![],
            suggested: Action::Review(pkg.clone()),
        });
    }
}

/// 国内预装组件：只报简易模式可见的条目（有中文名和说明的那些），且只报设备上还在启用的
fn vendor_bloat_findings<S: std::hash::BuildHasher>(
    input: &Input<'_, S>,
    db: &rules::Rules,
    findings: &mut Vec<Finding>,
) {
    let Some(states) = input.system_states else {
        return;
    };
    let device = input.device;
    let vendor_key = device.vendor.key();
    for pkg in &db.china.packages {
        if !pkg.elder || pkg.never_touch {
            continue;
        }
        let vendor_matches = pkg.vendors.is_empty()
            || pkg.vendors.iter().any(|v| *v == vendor_key)
            || (pkg.vendors.iter().any(|v| *v == "generic") && device.vendor.is_chinese());
        if !vendor_matches {
            continue;
        }
        if !pkg.roms.is_empty() && !pkg.roms.iter().any(|r| *r == device.rom.key()) {
            continue;
        }
        if db.is_protected_app(&pkg.package, Some(&pkg.name)) {
            continue;
        }
        if states.get(&pkg.package) != Some(&PackageState::Enabled) {
            continue;
        }
        // 清单的 tier 讲的是「删了安不安全」（safe = 可以放心删），
        // 发现项的 tier 讲的是「问题有多严重」（A = 确证的问题）——两套词表不能对号入座：
        // 「删了没风险」不等于「它是问题」。所以 safe 也只进 B（需要你确认），默认不勾选
        let (tier, severity) = match pkg.tier {
            rules::Tier::Safe | rules::Tier::Caution => (Tier::B, Severity::Low),
            rules::Tier::Danger => continue,
        };
        findings.push(Finding {
            id: format!("vendor_bloat:{}", pkg.package),
            package: pkg.package.clone(),
            label: Some(pkg.name.clone()),
            kind: "vendor_bloat".to_string(),
            tier,
            severity,
            title: format!("{}：{}", pkg.name, rules::category_label(&pkg.category)),
            detail: pkg.description.clone(),
            evidence: pkg.sources.clone(),
            suggested: Action::Disable(pkg.package.clone()),
        });
    }
}

/// 与上次体检对比：新出现的应用
fn new_app_findings<S: std::hash::BuildHasher>(
    input: &Input<'_, S>,
    db: &rules::Rules,
    label_of: &dyn Fn(&str) -> Option<String>,
    findings: &mut Vec<Finding>,
) {
    let Some(previous) = input.previous else {
        return;
    };
    let day = previous.scanned_at.chars().take(10).collect::<String>();
    for app in &input.snapshot.apps {
        if previous.apps.contains_key(&app.package) {
            continue;
        }
        if db.is_protected_app(
            &app.package,
            input.labels.get(&app.package).map(String::as_str),
        ) || db.is_never_touch(&app.package)
        {
            continue;
        }
        let label = label_of(&app.package);
        findings.push(Finding {
            id: format!("new_app:{}", app.package),
            package: app.package.clone(),
            label: label.clone(),
            kind: "new_app".to_string(),
            tier: Tier::B,
            severity: Severity::Medium,
            title: format!(
                "{}：上次体检（{day}）之后新装的",
                label.as_deref().unwrap_or(&app.package)
            ),
            detail: "这台手机在上次体检之后多出了这个应用。如果不是家人自己装的，请留意它的来源。"
                .to_string(),
            evidence: vec![format!(
                "首次安装：{}；安装来源：{}",
                app.first_install.as_deref().unwrap_or("未知"),
                app.installer.as_deref().unwrap_or("系统没有记录")
            )],
            suggested: Action::Review(app.package.clone()),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cyp::device_info::{Region, Rom, Vendor};
    use crate::cyp::rules::{
        AppStore, ChinaPackage, Evidence, Notice, NoticeApp, ProtectedApp, RogueApp,
    };

    fn device_info(vendor: Vendor) -> DeviceInfo {
        DeviceInfo {
            vendor,
            rom: if vendor == Vendor::Xiaomi {
                Rom::Hyperos
            } else {
                Rom::Android
            },
            region: Region::China,
            model: "Test".to_string(),
            ..DeviceInfo::default()
        }
    }

    fn app(package: &str, installer: Option<&str>) -> ThirdPartyApp {
        ThirdPartyApp {
            package: package.to_string(),
            installer: installer.map(str::to_string),
            version_name: Some("1.0".to_string()),
            first_install: Some("2026-12-01 08:00:00".to_string()),
            ..ThirdPartyApp::default()
        }
    }

    /// 一份可以随意改写的小规则库（种子数据太大，测试从这里开始）
    fn small_rules() -> rules::Rules {
        rules::Rules {
            protect: rules::ProtectList {
                schema: 1,
                updated: "2026-12-20".into(),
                apps: vec![ProtectedApp {
                    package: "com.bank.app".into(),
                    name: "某某银行".into(),
                    category: "银行".into(),
                    url: None,
                }],
                label_keywords: vec!["医院".into()],
            },
            rogue: rules::RogueDb {
                schema: 1,
                updated: "2026-12-20".into(),
                apps: vec![RogueApp {
                    package: "com.scam.chat".into(),
                    name: "某聊".into(),
                    developer: None,
                    behaviors: vec!["欺诈".into()],
                    evidence: vec![Evidence {
                        source: "工业和信息化部".into(),
                        date: "2026-11-16".into(),
                        url: "https://example.test/notice".into(),
                        note: Some("附件列有此包名".into()),
                    }],
                    confidence: rules::Confidence::Confirmed,
                    action: rules::RogueAction::Uninstall,
                    notes: Some("被通报：被不法分子利用实施电信网络诈骗活动。".into()),
                }],
            },
            notices: rules::NoticeDb {
                schema: 1,
                updated: "2026-12-20".into(),
                notices: vec![Notice {
                    source: "CVERC".into(),
                    title: "测试通报".into(),
                    date: "2026-12-02".into(),
                    url: "https://example.test/cverc".into(),
                    categories: vec!["违规收集个人信息".into(), "超范围收集".into()],
                    apps: vec![
                        NoticeApp {
                            name: "清理大师".into(),
                            version: Some("3.2.1".into()),
                            channel: None,
                            categories: vec![0],
                        },
                        NoticeApp {
                            name: "WiFi 神器".into(),
                            version: None,
                            channel: None,
                            categories: vec![0, 1],
                        },
                    ],
                }],
            },
            ..rules::Rules::default()
        }
    }

    /// 在指定的规则库下跑一段代码，结束后恢复原来的规则库
    fn with_rules<T>(state: rules::Rules, body: impl FnOnce() -> T) -> T {
        rules::with_rules(state, body)
    }

    fn snapshot_of(apps: Vec<ThirdPartyApp>) -> ThirdPartySnapshot {
        ThirdPartySnapshot {
            apps,
            ..ThirdPartySnapshot::default()
        }
    }

    fn input<'a>(
        device: &'a DeviceInfo,
        snapshot: &'a ThirdPartySnapshot,
        labels: &'a HashMap<String, String>,
    ) -> Input<'a> {
        Input {
            device,
            snapshot,
            labels,
            system_states: None,
            previous: None,
        }
    }

    fn analyze_apps(
        device: &DeviceInfo,
        apps: Vec<ThirdPartyApp>,
        labels: &HashMap<String, String>,
    ) -> Vec<Finding> {
        with_rules(small_rules(), || {
            analyze(&input(device, &snapshot_of(apps), labels))
        })
    }

    fn packages_of<'a>(findings: &'a [Finding], kind: &str) -> Vec<&'a str> {
        findings
            .iter()
            .filter(|f| f.kind == kind)
            .map(|f| f.package.as_str())
            .collect()
    }

    #[test]
    fn findings_ids_are_unique_per_subject() {
        let mut result = CheckupResult::default();
        let mk = |id: &str, pkg: &str| Finding {
            id: id.to_string(),
            package: pkg.to_string(),
            label: None,
            kind: "test".to_string(),
            tier: Tier::A,
            severity: Severity::High,
            title: String::new(),
            detail: String::new(),
            evidence: vec![],
            suggested: Action::Review(pkg.to_string()),
        };
        result.findings = vec![mk("a", "p"), mk("a", "p"), mk("b", "p")];
        result.findings.sort_by_key(|x| x.id.clone());
        result.findings.dedup_by(|a, b| a.id == b.id);
        assert_eq!(result.findings.len(), 2);
    }

    #[test]
    fn confirmed_rogue_is_tier_a_uninstall_with_evidence() {
        let device = device_info(Vendor::Xiaomi);
        let findings = analyze_apps(&device, vec![app("com.scam.chat", None)], &HashMap::new());
        let rogue = findings.iter().find(|f| f.kind == "rogue_app").unwrap();
        assert_eq!(rogue.tier, Tier::A);
        assert_eq!(rogue.severity, Severity::High);
        assert!(matches!(rogue.suggested, Action::Uninstall(_)));
        assert!(rogue.title.contains("被工业和信息化部通报过的应用"));
        assert!(rogue.evidence[0].contains("https://example.test/notice"));
        // 流氓应用不再叠加“查不到安装来源”之类的轻量项
        assert_eq!(packages_of(&findings, "unknown_installer").len(), 0);
    }

    /// 红线 6：没有证据链接的条目进不了 A 档，哪怕它标着 Confirmed + Uninstall。
    /// 规则库将来可以从网络刷新，刷新下来的数据不一定经过 validate——
    /// 这道闸必须在运行时的判定路径上，不能只靠数据校验
    #[test]
    fn confirmed_rogue_without_evidence_stays_out_of_tier_a() {
        let device = device_info(Vendor::Xiaomi);
        let mut state = small_rules();
        state.rogue.apps[0].evidence.clear();
        // 直接调 `analyze`：`analyze_apps` 自己会再拿一次规则库的测试锁，套在这里会卡死
        let snapshot = snapshot_of(vec![app("com.scam.chat", None)]);
        let findings = with_rules(state, || {
            analyze(&input(&device, &snapshot, &HashMap::new()))
        });
        let rogue = findings.iter().find(|f| f.kind == "rogue_app").unwrap();
        assert_eq!(rogue.tier, Tier::B, "无证据的条目只能进 B 档");
        assert_eq!(rogue.severity, Severity::Medium);
        assert!(rogue.evidence.is_empty(), "没有证据就没有可展示的链接");
    }

    #[test]
    fn protected_apps_never_appear() {
        let device = device_info(Vendor::Xiaomi);
        let mut labels: HashMap<String, String> = HashMap::new();
        labels.insert("com.other.app".to_string(), "某某医院挂号".to_string());
        let findings = analyze_apps(
            &device,
            vec![
                app("com.bank.app", None),
                app("com.other.app", None),
                ThirdPartyApp {
                    request_install: appinfo::OpMode::Allowed,
                    ..app("com.other.app", None)
                },
            ],
            &labels,
        );
        assert!(findings.is_empty(), "保护名单里的应用不应有任何发现项");
    }

    #[test]
    fn notices_need_matching_version_when_the_notice_has_one() {
        let device = device_info(Vendor::Xiaomi);
        let apps = vec![
            ThirdPartyApp {
                version_name: Some("3.2.1".to_string()),
                ..app("com.cleaner.a", Some("com.android.vending"))
            },
            ThirdPartyApp {
                version_name: Some("9.9.9".to_string()),
                ..app("com.cleaner.b", Some("com.android.vending"))
            },
            app("com.wifi.tool", Some("com.android.vending")),
        ];
        let labels: HashMap<String, String> = [
            ("com.cleaner.a".to_string(), "清理大师".to_string()),
            ("com.cleaner.b".to_string(), "清理大师".to_string()),
            ("com.wifi.tool".to_string(), "WiFi 神器".to_string()),
        ]
        .into_iter()
        .collect();
        let findings = analyze_apps(&device, apps, &labels);
        assert_eq!(
            packages_of(&findings, "notice_match"),
            vec!["com.cleaner.a", "com.wifi.tool"]
        );
        let exact = &findings[0];
        assert_eq!(exact.severity, Severity::Medium);
        assert!(exact.title.contains("名称与版本一致"));
        assert!(exact.detail.contains("违规收集个人信息"));
        assert!(exact.evidence[0].contains("清理大师 3.2.1"));
        let name_only = &findings[1];
        assert_eq!(name_only.severity, Severity::Low);
        assert!(name_only.title.contains("名称一致"));
        assert!(name_only.detail.contains("违规收集个人信息、超范围收集"));
        assert!(findings.iter().all(|f| f.tier == Tier::B));
    }

    #[test]
    fn installer_sources_are_classified() {
        let device = device_info(Vendor::Xiaomi);
        let apps = vec![
            app("com.from.play", Some("com.android.vending")),
            app("com.via.adb", Some("com.android.shell")),
            app(
                "com.sideloaded",
                Some("com.google.android.packageinstaller"),
            ),
            app("com.no.source", None),
            app("com.pushed", Some("com.from.yyb")),
        ];
        let mut labels: HashMap<String, String> = HashMap::new();
        labels.insert("com.from.yyb".to_string(), "应用宝".to_string());
        let findings = analyze_apps(&device, apps.clone(), &labels);
        assert_eq!(packages_of(&findings, "installed_by"), vec!["com.pushed"]);
        assert_eq!(packages_of(&findings, "sideloaded"), vec!["com.sideloaded"]);
        assert_eq!(
            packages_of(&findings, "unknown_installer"),
            vec!["com.no.source"]
        );
        // Google Play 与 adb 一定是可信的
        assert_eq!(packages_of(&findings, "installed_by").len(), 1);
        let pushed = findings.iter().find(|f| f.package == "com.pushed").unwrap();
        assert!(
            pushed.evidence[0].contains("应用宝（com.from.yyb）"),
            "{}",
            pushed.evidence[0]
        );

        // 认不出品牌时不下结论
        let unknown = device_info(Vendor::Unknown);
        let unknown_findings = analyze_apps(&unknown, apps, &labels);
        assert!(unknown_findings.is_empty(), "{unknown_findings:?}");
    }

    #[test]
    fn trusted_stores_and_third_party_assistants_are_told_apart() {
        let device = device_info(Vendor::Xiaomi);
        let apps = vec![
            app("com.from.xiaomi.store", Some("com.xiaomi.market")),
            app("com.from.yyb", Some("com.tencent.android.qqdownloader")),
        ];
        let labels = HashMap::new();
        let mut state = small_rules();
        state.china.stores.insert(
            "xiaomi".to_string(),
            AppStore {
                package: "com.xiaomi.market".into(),
                name: "小米应用商店".into(),
            },
        );
        state.china.third_party_stores.push(AppStore {
            package: "com.tencent.android.qqdownloader".into(),
            name: "应用宝".into(),
        });
        let snapshot = snapshot_of(apps);
        let findings = with_rules(state, || analyze(&input(&device, &snapshot, &labels)));
        assert_eq!(
            packages_of(&findings, "third_party_store"),
            vec!["com.from.yyb"]
        );
        assert!(findings[0].title.contains("应用宝"));
        assert_eq!(packages_of(&findings, "installed_by").len(), 0);
    }

    #[test]
    fn dangerous_permissions_become_actions() {
        let device = device_info(Vendor::Xiaomi);
        let mut snapshot = snapshot_of(vec![
            ThirdPartyApp {
                overlay: appinfo::OpMode::Allowed,
                ..app("com.overlay.app", Some("com.android.vending"))
            },
            ThirdPartyApp {
                request_install: appinfo::OpMode::Allowed,
                ..app("com.installer.app", Some("com.android.vending"))
            },
        ]);
        snapshot.behaviors.accessibility_services = vec!["com.overlay.app/.AutoClick".to_string()];
        snapshot.behaviors.notification_listeners = vec!["com.overlay.app/.Listener".to_string()];
        snapshot.behaviors.device_admins = vec!["com.installer.app".to_string()];
        let findings = with_rules(small_rules(), || {
            analyze(&input(&device, &snapshot, &HashMap::new()))
        });
        let by_id: HashMap<&str, &Finding> = findings.iter().map(|f| (f.id.as_str(), f)).collect();
        let a11y = by_id["accessibility:com.overlay.app/.AutoClick"];
        assert_eq!(a11y.tier, Tier::A);
        assert_eq!(
            a11y.suggested,
            Action::RemoveAccessibility("com.overlay.app/.AutoClick".into())
        );
        assert_eq!(by_id["silent_install:com.installer.app"].tier, Tier::A);
        assert_eq!(by_id["overlay:com.overlay.app"].tier, Tier::B);
        assert_eq!(
            by_id["notification_listener:com.overlay.app/.Listener"].tier,
            Tier::B
        );
        // 设备管理器只能手动处理
        let admin = by_id["device_admin:com.installer.app"];
        assert_eq!(admin.tier, Tier::A);
        assert!(matches!(admin.suggested, Action::Review(_)));
    }

    /// 擦机自己装的 GKD 靠无障碍来关打扰弹窗，不能被默认勾选成「关闭无障碍」——
    /// 真机上体检完直接清理，会把加固步骤刚装好的 GKD 关掉。
    /// 同一个包里的其它无障碍服务照常按 A 档报
    #[test]
    fn gkd_installed_by_us_is_only_mentioned_never_scheduled_for_removal() {
        use super::super::gkd::{GKD_A11Y_COMPONENT, GKD_PACKAGE};
        use super::super::plan::{CleanPlan, PlanOptions, SettingsBackup};
        let device = device_info(Vendor::Xiaomi);
        let mut snapshot = snapshot_of(vec![app(GKD_PACKAGE, None)]);
        snapshot.behaviors.accessibility_services = vec![
            format!("{GKD_PACKAGE}/{GKD_A11Y_COMPONENT}"),
            format!("{GKD_PACKAGE}/.OtherService"),
        ];
        let findings = with_rules(small_rules(), || {
            analyze(&input(&device, &snapshot, &HashMap::new()))
        });
        let ours = findings
            .iter()
            .find(|f| f.id == format!("accessibility:{GKD_PACKAGE}/{GKD_A11Y_COMPONENT}"))
            .unwrap();
        assert_eq!(ours.tier, Tier::C);
        assert!(matches!(ours.suggested, Action::Review(_)));
        let other = findings
            .iter()
            .find(|f| f.id == format!("accessibility:{GKD_PACKAGE}/.OtherService"))
            .unwrap();
        assert_eq!(other.tier, Tier::A);
        assert!(matches!(other.suggested, Action::RemoveAccessibility(_)));

        // 清理计划里只会有「另一个」无障碍服务
        rules::with_lock(|| {
            let plan = CleanPlan::build(
                "serial",
                &findings,
                PlanOptions {
                    standard: true,
                    user: None,
                },
                SettingsBackup::default(),
            );
            let scheduled: Vec<&Action> = plan.selected().map(|p| &p.action).collect();
            assert_eq!(scheduled.len(), 1);
            assert!(matches!(
                scheduled[0],
                Action::RemoveAccessibility(component) if component == &format!("{GKD_PACKAGE}/.OtherService")
            ));
        });
    }

    #[test]
    fn vendor_bloat_reports_only_elder_entries_still_enabled() {
        let device = device_info(Vendor::Xiaomi);
        let entry =
            |package: &str, elder: bool, tier: rules::Tier, vendors: &[&str]| ChinaPackage {
                package: package.to_string(),
                name: format!("组件 {package}"),
                vendors: vendors
                    .iter()
                    .map(std::string::ToString::to_string)
                    .collect(),
                roms: vec![],
                tier,
                never_touch: false,
                description: "说明".to_string(),
                sources: vec![],
                elder,
                category: "ads".to_string(),
            };
        let mut state = small_rules();
        state.china.packages = vec![
            entry("com.ads.enabled", true, rules::Tier::Safe, &["xiaomi"]),
            entry("com.ads.disabled", true, rules::Tier::Safe, &["xiaomi"]),
            entry("com.ads.hidden", false, rules::Tier::Safe, &["xiaomi"]),
            entry("com.other.vendor", true, rules::Tier::Safe, &["huawei"]),
            entry("com.generic.any", true, rules::Tier::Safe, &["generic"]),
            entry("com.other.rom", true, rules::Tier::Caution, &["xiaomi"]),
        ];
        state.china.packages[5].roms = vec!["miui".to_string()];
        let mut states: HashMap<String, PackageState> = HashMap::new();
        for package in state.china.packages.iter().map(|p| p.package.clone()) {
            let want = if package == "com.ads.disabled" {
                PackageState::Disabled
            } else {
                PackageState::Enabled
            };
            states.insert(package, want);
        }
        let snapshot = ThirdPartySnapshot::default();
        let findings = with_rules(state, || {
            analyze(&Input {
                device: &device,
                snapshot: &snapshot,
                labels: &HashMap::new(),
                system_states: Some(&states),
                previous: None,
            })
        });
        let bloat: Vec<&Finding> = findings
            .iter()
            .filter(|f| f.kind == "vendor_bloat")
            .collect();
        assert_eq!(
            bloat.iter().map(|f| f.package.as_str()).collect::<Vec<_>>(),
            vec!["com.ads.enabled", "com.generic.any"]
        );
        // 清单里的 safe 指「删了没风险」，不是「严重问题」；进了 B（需要你确认）
        assert_eq!(bloat[0].tier, Tier::B);
        assert!(bloat[0].title.ends_with("：广告组件"));
        assert!(matches!(bloat[0].suggested, Action::Disable(_)));
    }

    #[test]
    fn new_apps_since_the_previous_scan_are_reported() {
        let device = device_info(Vendor::Xiaomi);
        let snapshot = snapshot_of(vec![
            app("com.old.app", Some("com.android.vending")),
            app("com.new.app", Some("com.android.vending")),
        ]);
        let previous = history::PreviousScan {
            scanned_at: "2026-06-01 10:20:30".to_string(),
            device: "Test".to_string(),
            apps: [("com.old.app".to_string(), history::PreviousApp::default())]
                .into_iter()
                .collect(),
        };
        let findings = with_rules(small_rules(), || {
            analyze(&Input {
                device: &device,
                snapshot: &snapshot,
                labels: &HashMap::new(),
                system_states: None,
                previous: Some(&previous),
            })
        });
        assert_eq!(packages_of(&findings, "new_app"), vec!["com.new.app"]);
        assert!(findings[0].title.contains("2026-06-01"));
        assert!(findings[0].evidence[0].contains("com.android.vending"));
    }

    #[test]
    fn findings_are_sorted_by_tier_then_severity() {
        let device = device_info(Vendor::Xiaomi);
        let findings = analyze_apps(
            &device,
            vec![
                app("com.scam.chat", None),
                ThirdPartyApp {
                    request_install: appinfo::OpMode::Allowed,
                    ..app("com.a.installer", Some("com.android.vending"))
                },
                app("com.z.unknown", None),
            ],
            &HashMap::new(),
        );
        let tiers: Vec<Tier> = findings.iter().map(|f| f.tier).collect();
        assert_eq!(tiers, vec![Tier::A, Tier::A, Tier::B]);
        // A 档里高严重度的排在前面
        assert!(matches!(findings[0].severity, Severity::High));
        assert!(matches!(findings[1].severity, Severity::High));
        assert!(matches!(findings[2].severity, Severity::Low));
    }

    #[test]
    fn settings_backup_keeps_raw_values() {
        let mut snapshot = ThirdPartySnapshot::default();
        snapshot.behaviors.accessibility_services_raw = "com.a/.Svc".to_string();
        snapshot.behaviors.accessibility_enabled = true;
        snapshot.behaviors.notification_listeners_raw = " null\n".to_string();
        let backup = settings_backup(&snapshot);
        assert_eq!(backup.accessibility_services, "com.a/.Svc");
        assert_eq!(backup.accessibility_enabled, "1");
        assert_eq!(backup.notification_listeners, "null");
    }
}

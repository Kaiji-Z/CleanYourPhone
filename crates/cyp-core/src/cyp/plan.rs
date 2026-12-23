//! 清理计划：把发现项变成一组可执行、可撤销、可预览的动作。
//!
//! 安全规则在这里集中兜底（体检层已经过滤，这里是第二道闸）：
//! - 保护名单和 `never_touch` 一票否决
//! - 系统包只“停用”（可恢复），第三方流氓应用才“卸载”
//! - 默认只收 A 档；`standard` 才把 B 档收进来
//! - 每个动作都能生成命令预览，`--dry-run` 不碰设备

use super::checkup::Finding;
use super::rules;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// 处置档位：A 默认处理，B 建议处理，C 高级
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Tier {
    A,
    B,
    C,
}

/// 一个具体的处置动作
///
/// 序列化为外部标签形式（`{"uninstall": "com.x"}`），因为带 tag 的内部标签
/// 表示法不支持纯字符串 newtype 变体。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// 卸载第三方应用
    Uninstall(String),
    /// 停用系统预装组件（可恢复）
    Disable(String),
    /// 撤销悬浮窗权限
    RevokeOverlay(String),
    /// 撤销“安装未知应用”权限
    RevokeRequestInstall(String),
    /// 关闭一个无障碍服务（完整组件名 `pkg/cls`）
    RemoveAccessibility(String),
    /// 关闭一个通知监听（完整组件名）
    RemoveNotificationListener(String),
    /// 恢复一个被停用的系统组件（撤销阶段的动作）
    Enable(String),
    /// 把一个权限开关改回快照里的原值（撤销阶段的动作）
    RestoreAppOp(AppOpTarget),
    /// 只提示，不自动处理（通报匹配、来源不明等需要人工判断的项）
    Review(String),
}

/// 一个权限开关的目标状态（来自快照的原值）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppOpTarget {
    pub package: String,
    /// appops 的操作名，例如 `SYSTEM_ALERT_WINDOW`
    pub op: String,
    /// 要改回的模式，例如 `allow`、`ignore`
    pub mode: String,
}

impl Action {
    /// 主体包名
    #[must_use]
    pub fn package(&self) -> &str {
        match self {
            Self::Uninstall(p)
            | Self::Disable(p)
            | Self::Enable(p)
            | Self::RevokeOverlay(p)
            | Self::RevokeRequestInstall(p)
            | Self::Review(p) => p,
            Self::RemoveAccessibility(c) | Self::RemoveNotificationListener(c) => {
                c.split('/').next().unwrap_or(c)
            }
            Self::RestoreAppOp(target) => &target.package,
        }
    }

    /// 稳定标识（与发现项对应）
    #[must_use]
    pub fn id(&self) -> String {
        match self {
            Self::Uninstall(p) => format!("uninstall:{p}"),
            Self::Disable(p) => format!("disable:{p}"),
            Self::RevokeOverlay(p) => format!("overlay:{p}"),
            Self::RevokeRequestInstall(p) => format!("silent_install:{p}"),
            Self::RemoveAccessibility(c) => format!("accessibility:{c}"),
            Self::RemoveNotificationListener(c) => format!("notification_listener:{c}"),
            Self::Enable(p) => format!("enable:{p}"),
            Self::RestoreAppOp(t) => format!("appop:{}:{}", t.package, t.op),
            Self::Review(p) => format!("review:{p}"),
        }
    }

    /// 给子女看的一句话
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Uninstall(p) => format!("卸载 {p}"),
            Self::Disable(p) => format!("停用系统组件 {p}（可恢复）"),
            Self::RevokeOverlay(p) => format!("撤销 {p} 的悬浮窗权限"),
            Self::RevokeRequestInstall(p) => format!("禁止 {p} 未经确认安装应用"),
            Self::RemoveAccessibility(c) => format!("关闭 {c} 的无障碍服务"),
            Self::RemoveNotificationListener(c) => format!("关闭 {c} 的通知监听"),
            Self::Enable(p) => format!("恢复系统组件 {p}（重新启用）"),
            Self::RestoreAppOp(t) => {
                format!("把 {} 的 {} 改回 {}", t.package, t.op, t.mode)
            }
            Self::Review(p) => format!("请人工确认 {p}"),
        }
    }
}

/// 计划里的一项动作（带上来源信息和勾选状态）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlannedAction {
    pub action: Action,
    pub tier: Tier,
    /// 来自哪条发现（`Finding::id`）
    pub finding_id: String,
    pub title: String,
    pub detail: String,
    #[serde(default)]
    pub selected: bool,
}

/// 计划选项
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default)]
pub struct PlanOptions {
    /// `false`（保守，默认）只收 A 档；`true`（标准）把 B 档也收进来
    pub standard: bool,
    /// 操作哪个用户（`--user`）；`None` 用主用户 0
    #[serde(default)]
    pub user: Option<u16>,
}

/// 一台手机的清理计划
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanPlan {
    pub device_serial: String,
    #[serde(default = "default_schema")]
    pub schema: u32,
    /// 操作哪个用户；`None` 用主用户 0
    #[serde(default)]
    pub user: Option<u16>,
    pub actions: Vec<PlannedAction>,
    /// 生成计划时抓的系统设置原值，用于恢复无障碍/通知监听
    pub settings_backup: SettingsBackup,
}

fn default_schema() -> u32 {
    1
}

/// 生成计划时的系统设置快照
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SettingsBackup {
    pub accessibility_services: String,
    pub accessibility_enabled: String,
    pub notification_listeners: String,
}

impl CleanPlan {
    /// 选中并会执行的动作
    pub fn selected(&self) -> impl Iterator<Item = &PlannedAction> {
        self.actions.iter().filter(|a| a.selected)
    }

    /// 从发现项组装计划。`settings_backup` 由调用方在体检时抓取
    #[must_use]
    pub fn build(
        device_serial: &str,
        findings: &[Finding],
        options: PlanOptions,
        settings_backup: SettingsBackup,
    ) -> Self {
        let db = rules::rules();
        let never_touch = db.never_touch_set();
        let mut actions: Vec<PlannedAction> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        for finding in findings {
            // 只提示的项不进入执行列表，展示层会单独呈现
            if matches!(finding.suggested, Action::Review(_)) {
                continue;
            }
            // 档位过滤
            if finding.tier == Tier::B && !options.standard {
                continue;
            }
            // 第二道闸：保护名单与 never_touch
            let pkg = finding.suggested.package();
            if db.is_protected_app(pkg, finding.label.as_deref()) || never_touch.contains(pkg) {
                continue;
            }
            let id = finding.suggested.id();
            if !seen.insert(id) {
                continue;
            }
            actions.push(PlannedAction {
                action: finding.suggested.clone(),
                tier: finding.tier,
                finding_id: finding.id.clone(),
                title: finding.title.clone(),
                detail: finding.detail.clone(),
                selected: true,
            });
        }
        actions.sort_by_key(|a| a.action.id());
        Self {
            device_serial: device_serial.to_string(),
            schema: default_schema(),
            user: options.user,
            actions,
            settings_backup,
        }
    }

    /// 选中动作的命令预览（不执行）。写法和 [`super::fixup::execute`] 实际执行的
    /// 保持一致，包括 `--user`：以前这里写死了 `--user 0`，`--user 10` 的计划
    /// 预览出来是另一套命令
    #[must_use]
    pub fn preview_commands(&self) -> Vec<String> {
        let user = self.user.unwrap_or(0);
        let mut commands = Vec::new();
        for planned in self.selected() {
            match &planned.action {
                Action::Uninstall(pkg) => {
                    commands.push(format!("pm uninstall --user {user} {pkg}"));
                }
                Action::Disable(pkg) => {
                    commands.push(format!("pm disable-user --user {user} {pkg}"));
                }
                Action::RevokeOverlay(pkg) => {
                    commands.push(super::fixup::appops_cmd(
                        user,
                        "set",
                        &format!("{pkg} SYSTEM_ALERT_WINDOW default"),
                    ));
                }
                Action::RevokeRequestInstall(pkg) => {
                    commands.push(super::fixup::appops_cmd(
                        user,
                        "set",
                        &format!("{pkg} REQUEST_INSTALL_PACKAGES default"),
                    ));
                }
                Action::RemoveAccessibility(_) | Action::RemoveNotificationListener(_) => {
                    commands.push(format!(
                        "settings put secure …（{}，执行时按当前值计算）",
                        planned.action.describe()
                    ));
                }
                Action::Enable(pkg) => {
                    commands.push(format!(
                        "pm enable --user {user} {pkg}（卸载过的组件改用 install-existing，执行时按当前状态）"
                    ));
                }
                Action::RestoreAppOp(target) => commands.push(super::fixup::appops_cmd(
                    user,
                    "set",
                    &format!("{} {} {}", target.package, target.op, target.mode),
                )),
                Action::Review(_) => {}
            }
        }
        commands
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cyp::checkup::Severity;

    fn finding(id: &str, pkg: &str, tier: Tier, action: Action) -> Finding {
        Finding {
            id: id.to_string(),
            package: pkg.to_string(),
            label: None,
            kind: "test".to_string(),
            tier,
            severity: Severity::High,
            title: String::new(),
            detail: String::new(),
            evidence: vec![],
            suggested: action,
        }
    }

    #[test]
    fn conservative_plan_keeps_only_tier_a() {
        let findings = vec![
            finding("1", "com.a", Tier::A, Action::Uninstall("com.a".into())),
            finding("2", "com.b", Tier::B, Action::Uninstall("com.b".into())),
        ];
        let plan = CleanPlan::build(
            "s",
            &findings,
            PlanOptions::default(),
            SettingsBackup::default(),
        );
        let pkgs: Vec<_> = plan
            .selected()
            .map(|p| p.action.package().to_string())
            .collect();
        assert_eq!(pkgs, vec!["com.a"]);
    }

    #[test]
    fn standard_plan_includes_tier_b() {
        let findings = vec![
            finding("1", "com.a", Tier::A, Action::Uninstall("com.a".into())),
            finding("2", "com.b", Tier::B, Action::RevokeOverlay("com.b".into())),
        ];
        let plan = CleanPlan::build(
            "s",
            &findings,
            PlanOptions {
                standard: true,
                user: None,
            },
            SettingsBackup::default(),
        );
        assert_eq!(plan.selected().count(), 2);
    }

    #[test]
    fn protected_and_never_touch_are_dropped() {
        let mut rules_state = rules::Rules::default();
        rules_state.protect.apps = vec![rules::ProtectedApp {
            package: "com.tencent.mm".into(),
            name: "微信".into(),
            category: "通讯".into(),
            url: None,
        }];
        rules_state.china.upstream_overrides = vec![rules::UpstreamOverride {
            package: "com.miui.powerkeeper".into(),
            upstream: "Recommended".into(),
            tier: rules::Tier::Caution,
            never_touch: true,
            reason: "bootloop #1284".into(),
        }];
        rules::with_rules(rules_state, || {
            let findings = vec![
                finding(
                    "1",
                    "com.tencent.mm",
                    Tier::A,
                    Action::Uninstall("com.tencent.mm".into()),
                ),
                finding(
                    "2",
                    "com.miui.powerkeeper",
                    Tier::A,
                    Action::Disable("com.miui.powerkeeper".into()),
                ),
                finding(
                    "3",
                    "com.ok.app",
                    Tier::A,
                    Action::Uninstall("com.ok.app".into()),
                ),
            ];
            let plan = CleanPlan::build(
                "s",
                &findings,
                PlanOptions::default(),
                SettingsBackup::default(),
            );
            let pkgs: Vec<_> = plan
                .selected()
                .map(|p| p.action.package().to_string())
                .collect();
            assert_eq!(pkgs, vec!["com.ok.app"]);
        });
    }

    #[test]
    fn review_only_findings_never_execute() {
        let findings = vec![finding(
            "1",
            "com.x",
            Tier::A,
            Action::Review("com.x".into()),
        )];
        let plan = CleanPlan::build(
            "s",
            &findings,
            PlanOptions::default(),
            SettingsBackup::default(),
        );
        assert_eq!(plan.selected().count(), 0);
        assert_eq!(plan.preview_commands(), Vec::<String>::new());
    }

    #[test]
    fn preview_shows_dry_runnable_commands() {
        let findings = vec![
            finding("1", "com.a", Tier::A, Action::Uninstall("com.a".into())),
            finding("2", "com.b", Tier::A, Action::Disable("com.b".into())),
            finding("3", "com.c", Tier::A, Action::RevokeOverlay("com.c".into())),
        ];
        let plan = CleanPlan::build(
            "s",
            &findings,
            PlanOptions::default(),
            SettingsBackup::default(),
        );
        let preview = plan.preview_commands();
        assert!(preview.iter().any(|c| c == "pm uninstall --user 0 com.a"));
        assert!(
            preview
                .iter()
                .any(|c| c == "pm disable-user --user 0 com.b")
        );
        assert!(
            preview
                .iter()
                .any(|c| c == "appops set com.c SYSTEM_ALERT_WINDOW default")
        );
    }

    #[test]
    fn tiers_sort_and_serialize_uppercase() {
        assert!(Tier::A < Tier::B);
        assert_eq!(serde_json::to_string(&Tier::A).unwrap(), "\"A\"");
    }

    #[test]
    fn undo_actions_preview_and_round_trip() {
        let target = AppOpTarget {
            package: "com.a".into(),
            op: "SYSTEM_ALERT_WINDOW".into(),
            mode: "allow".into(),
        };
        let action = Action::RestoreAppOp(target);
        assert_eq!(action.package(), "com.a");
        assert_eq!(action.id(), "appop:com.a:SYSTEM_ALERT_WINDOW");
        assert!(action.describe().contains("改回 allow"));
        let text = serde_json::to_string(&action).unwrap();
        let back: Action = serde_json::from_str(&text).unwrap();
        assert_eq!(back, action);
    }

    #[test]
    fn plan_records_the_user() {
        let plan = CleanPlan::build(
            "s",
            &[],
            PlanOptions {
                standard: false,
                user: Some(10),
            },
            SettingsBackup::default(),
        );
        assert_eq!(plan.user, Some(10));
        let default_plan =
            CleanPlan::build("s", &[], PlanOptions::default(), SettingsBackup::default());
        assert_eq!(default_plan.user, None);
    }
}

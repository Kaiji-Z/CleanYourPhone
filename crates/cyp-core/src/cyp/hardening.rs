//! 加固项：清理之外、让手机长期保持干净的动作。
//!
//! 分两类：
//! - **自动**：可以用 adb 完成的（装完后可选关闭 USB 调试等）
//! - **手动**：系统深处的开关，只能给子女一步步的图文指引（规则库 `manual_tasks.json`）

use super::rules;
use serde::{Deserialize, Serialize};

/// 一个自动加固项
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardeningItem {
    pub id: String,
    pub title: String,
    pub detail: String,
    /// 要执行的 adb shell 命令
    pub commands: Vec<String>,
    /// 是否默认勾选
    pub recommended: bool,
    /// 撤销用的命令
    pub undo_commands: Vec<String>,
}

/// 清理完成后可选的自动加固项
#[must_use]
pub fn auto_items() -> Vec<HardeningItem> {
    vec![HardeningItem {
        id: "close_usb_debugging".to_string(),
        title: "关闭 USB 调试".to_string(),
        detail: "清理已经完成。USB 调试开着虽然方便复检，但任何能碰到手机的电脑都能操作它。\
                     关闭后下次清理需要重新打开。"
            .to_string(),
        commands: vec!["settings put global adb_enabled 0".to_string()],
        recommended: false,
        undo_commands: vec!["settings put global adb_enabled 1".to_string()],
    }]
}

/// 一个手动步骤
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManualStep {
    pub title: String,
    pub detail: String,
    /// 设置里的路径，例如 `设置 → 更多设置 → 开发者选项`
    pub path: Option<String>,
    /// 可选：用 adb 直接打开对应设置页
    pub adb_open: Option<String>,
}

/// 分厂商的连接指引与手动加固清单
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VendorGuide {
    pub vendor: String,
    pub label: String,
    pub connect: Vec<ManualStep>,
    pub drivers: Option<String>,
    pub hardening: Vec<ManualStep>,
}

/// 读取某厂商的手动清单；没有该厂商的数据时回退到通用清单
#[must_use]
pub fn vendor_guide(vendor_key: &str) -> VendorGuide {
    let db = rules::rules();
    let from_rules = |key: &str| -> Option<(rules::VendorTasks, String)> {
        db.tasks
            .vendors
            .get(key)
            .map(|t| (t.clone(), t.label.clone()))
    };
    // 规则库里没有的品牌用通用清单（`generic` 是单独的字段，不在 `vendors` 里）
    let (tasks, label) = from_rules(vendor_key)
        .or_else(|| from_rules("generic"))
        .or_else(|| {
            db.tasks
                .generic
                .clone()
                .map(|t| (t.clone(), t.label.clone()))
        })
        .unwrap_or_else(|| (rules::VendorTasks::default(), "通用".to_string()));
    let map = |steps: &[rules::ManualStep]| -> Vec<ManualStep> {
        steps
            .iter()
            .map(|s| ManualStep {
                title: s.title.clone(),
                detail: s.detail.clone(),
                path: s.path.clone(),
                adb_open: s.adb_open.clone(),
            })
            .collect()
    };
    VendorGuide {
        vendor: vendor_key.to_string(),
        label,
        connect: map(&tasks.connect),
        drivers: tasks.drivers.clone(),
        hardening: map(&tasks.hardening),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_items_have_undo_and_ids() {
        let items = auto_items();
        assert!(!items.is_empty());
        for item in &items {
            assert_ne!(item.commands, Vec::<String>::new());
            assert_ne!(item.undo_commands, Vec::<String>::new());
            assert_ne!(item.id, "");
        }
    }

    #[test]
    fn vendor_guide_prefers_the_vendor_and_falls_back_to_generic() {
        // 种子数据里有小米的清单，也有通用清单。持有测试锁，免得别的测试临时换掉规则库
        rules::with_lock(|| {
            let xiaomi = vendor_guide("xiaomi");
            assert_eq!(xiaomi.vendor, "xiaomi");
            assert!(
                !xiaomi.connect.is_empty(),
                "小米应当有自己的开启 USB 调试步骤"
            );
            assert!(!xiaomi.hardening.is_empty());
            // 规则库里没有的品牌回退到通用清单
            let other = vendor_guide("nonexistent-vendor");
            assert_eq!(other.vendor, "nonexistent-vendor");
            assert!(!other.connect.is_empty());
            assert!(!other.hardening.is_empty());
        });
    }

    #[test]
    fn missing_rules_yield_an_empty_guide() {
        let guide = rules::with_rules(rules::Rules::default(), || vendor_guide("generic"));
        assert_eq!(guide.label, "通用");
        assert!(guide.connect.is_empty());
    }
}

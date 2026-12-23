//! 体检历史：记住每台手机上次体检时有哪些应用，下次体检就能发现“又装了什么新东西”。
//!
//! 记录只存在本机配置目录里，不会上传。按设备序列号区分，换电脑或清空配置目录后从零开始。

use super::appinfo::ThirdPartySnapshot;
use crate::CONFIG_DIR;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

const SCHEMA: u32 = 1;

/// 一台设备上一次体检的记录
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviousScan {
    pub scanned_at: String,
    pub device: String,
    pub apps: HashMap<String, PreviousApp>,
}

/// 上次体检时某个应用的样子
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PreviousApp {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_install: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installer: Option<String>,
}

/// 全部历史文件的内容
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct History {
    schema: u32,
    #[serde(default)]
    devices: BTreeMap<String, PreviousScan>,
}

fn history_path() -> PathBuf {
    CONFIG_DIR.join("cyp").join("history.json")
}

fn read(path: &Path) -> History {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .filter(|history: &History| history.schema == SCHEMA)
        .unwrap_or_default()
}

fn write(path: &Path, history: &History) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(history).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// 上次体检的记录；这台设备第一次体检时返回 `None`
#[must_use]
pub fn load(serial: &str) -> Option<PreviousScan> {
    load_from(&history_path(), serial)
}

/// 记下这次体检时的应用列表
pub fn record<S: std::hash::BuildHasher>(
    serial: &str,
    device_summary: &str,
    snapshot: &ThirdPartySnapshot,
    labels: &HashMap<String, String, S>,
) -> Result<(), String> {
    record_to(
        &history_path(),
        serial,
        device_summary,
        snapshot,
        labels,
        &chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    )
}

fn load_from(path: &Path, serial: &str) -> Option<PreviousScan> {
    read(path).devices.remove(serial)
}

fn record_to<S: std::hash::BuildHasher>(
    path: &Path,
    serial: &str,
    device_summary: &str,
    snapshot: &ThirdPartySnapshot,
    labels: &HashMap<String, String, S>,
    scanned_at: &str,
) -> Result<(), String> {
    let mut history = read(path);
    history.schema = SCHEMA;
    history.devices.insert(
        serial.to_string(),
        PreviousScan {
            scanned_at: scanned_at.to_string(),
            device: device_summary.to_string(),
            apps: snapshot
                .apps
                .iter()
                .map(|app| {
                    (
                        app.package.clone(),
                        PreviousApp {
                            label: labels.get(&app.package).cloned(),
                            first_install: app.first_install.clone(),
                            installer: app.installer.clone(),
                        },
                    )
                })
                .collect(),
        },
    );
    write(path, &history)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cyp::appinfo::ThirdPartyApp;

    fn snapshot(packages: &[&str]) -> ThirdPartySnapshot {
        ThirdPartySnapshot {
            apps: packages
                .iter()
                .map(|p| ThirdPartyApp {
                    package: (*p).to_string(),
                    installer: Some("com.android.vending".to_string()),
                    ..ThirdPartyApp::default()
                })
                .collect(),
            ..ThirdPartySnapshot::default()
        }
    }

    #[test]
    fn records_are_kept_per_device_and_survive_reloads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("history.json");
        let labels: HashMap<String, String> = [("com.a".to_string(), "应用甲".to_string())]
            .into_iter()
            .collect();
        assert!(load_from(&path, "emu-1").is_none());

        record_to(
            &path,
            "emu-1",
            "Pixel · Android 16",
            &snapshot(&["com.a", "com.b"]),
            &labels,
            "2026-12-20 10:00:00",
        )
        .unwrap();
        record_to(
            &path,
            "emu-2",
            "Redmi · HyperOS",
            &snapshot(&["com.c"]),
            &labels,
            "2026-12-20 11:00:00",
        )
        .unwrap();

        let first = load_from(&path, "emu-1").unwrap();
        assert_eq!(first.scanned_at, "2026-12-20 10:00:00");
        assert_eq!(first.apps.len(), 2);
        assert_eq!(first.apps["com.a"].label.as_deref(), Some("应用甲"));
        assert_eq!(
            first.apps["com.b"].installer.as_deref(),
            Some("com.android.vending")
        );
        assert_eq!(load_from(&path, "emu-2").unwrap().apps.len(), 1);
        assert!(load_from(&path, "emu-3").is_none());
    }

    #[test]
    fn recording_again_replaces_the_old_scan() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        let labels = HashMap::new();
        record_to(
            &path,
            "s",
            "d",
            &snapshot(&["com.a", "com.b"]),
            &labels,
            "t1",
        )
        .unwrap();
        record_to(&path, "s", "d", &snapshot(&["com.a"]), &labels, "t2").unwrap();
        let scan = load_from(&path, "s").unwrap();
        assert_eq!(scan.scanned_at, "t2");
        assert_eq!(scan.apps.len(), 1);
    }

    #[test]
    fn unreadable_or_foreign_history_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        std::fs::write(&path, "not json").unwrap();
        assert!(load_from(&path, "s").is_none());
        std::fs::write(
            &path,
            r#"{"schema":99,"devices":{"s":{"scanned_at":"x","device":"d","apps":{}}}}"#,
        )
        .unwrap();
        assert!(load_from(&path, "s").is_none());
    }
}

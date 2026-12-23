//! 合并 [fadeltd/xiaomi-debloater](https://github.com/fadeltd/xiaomi-debloater) 的 MIUI/HyperOS 清单。
//!
//! 来源数据（GPL-3.0，与本仓库同协议）每条的形态：
//!
//! ```json
//! { "package": "com.miui.analytics", "description": "…", "category": "bloatware",
//!   "risk": "safe", "sources": ["uad", "kerneltruth"], "os": ["miui"], "neverRemove": true }
//! ```
//!
//! 映射关系：`risk` 直接对应我们的 `safe / caution / danger`；`neverRemove` 即 `neverTouch`。
//! 已经存在的条目（尤其是人工核对过的 `elder` 条目）一律不动，只补充缺失的包。

use crate::http;
use crate::util::{read_json, today, write_json};
use cyp_core::cyp::rules::{AppStore, ChinaPackage, ChinaVendorDb, Tier};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;

const JSDELIVR: &str = "https://cdn.jsdelivr.net/gh/fadeltd/xiaomi-debloater@main/bloatware.json";
const SOURCE_URL: &str = "https://github.com/fadeltd/xiaomi-debloater/blob/main/bloatware.json";
const SOURCE_KEY: &str = "xiaomi-debloater";

#[derive(Deserialize)]
pub(crate) struct SourceFile {
    #[serde(default)]
    version: Option<String>,
    packages: Vec<SourcePackage>,
}

#[derive(Deserialize)]
struct SourcePackage {
    package: String,
    #[serde(default)]
    description: String,
    risk: String,
    #[serde(default)]
    sources: Vec<String>,
    #[serde(default)]
    os: Vec<String>,
    #[serde(default, rename = "neverRemove")]
    never_remove: bool,
}

fn tier_of(risk: &str) -> Option<Tier> {
    match risk {
        "safe" => Some(Tier::Safe),
        "caution" => Some(Tier::Caution),
        "danger" => Some(Tier::Danger),
        _ => None,
    }
}

/// 把来源里的系统名换算成我们的 ROM 标识
fn roms_of(os: &[String]) -> Vec<String> {
    let mut roms: Vec<String> = Vec::new();
    for name in os {
        let key = if name.starts_with("hyperos") {
            "hyperos"
        } else if name.starts_with("miui") {
            "miui"
        } else {
            continue;
        };
        if !roms.iter().any(|r| r == key) {
            roms.push(key.to_string());
        }
    }
    roms
}

/// 没有中文名时用说明的第一行充当名称
#[must_use]
pub fn name_from_description(description: &str) -> String {
    let first = description
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("系统预装组件");
    let cut: String = first.chars().take(40).collect();
    if first.chars().count() > 40 {
        format!("{cut}…")
    } else {
        cut
    }
}

/// 把来源里的贡献者标识整理成可读的来源列表
#[must_use]
pub fn source_labels(sources: &[String]) -> Vec<String> {
    let mut labels: Vec<String> = vec![format!("{SOURCE_KEY}:bloatware.json")];
    for source in sources {
        let label = match source.as_str() {
            "uad" => "UAD-ng uad_lists.json",
            "xda" => "XDA 论坛",
            other => other,
        };
        if !labels.iter().any(|l| l == label) {
            labels.push(label.to_string());
        }
    }
    labels
}

/// 把来源数据合并进 `china_vendor.json`（只补缺，不覆盖）
pub fn merge(db: &mut ChinaVendorDb, file: &SourceFile) -> (usize, Vec<String>) {
    let mut added = 0;
    let mut skipped = Vec::new();
    let known: HashMap<String, ()> = db
        .packages
        .iter()
        .map(|p| (p.package.clone(), ()))
        .collect();
    for entry in &file.packages {
        if known.contains_key(&entry.package) {
            continue;
        }
        let Some(tier) = tier_of(&entry.risk) else {
            skipped.push(format!("{}（未知风险等级 {}）", entry.package, entry.risk));
            continue;
        };
        let never_touch = entry.never_remove;
        // 来源里标记为“绝不能删”的 AOSP / Google 基础组件在任何手机上都不能动，
        // 所以不限定厂商；小米自家的包才限定为小米
        let xiaomi_owned = [
            "com.miui",
            "com.xiaomi",
            "com.lbe",
            "android.miui",
            "cn.wps",
            "com.mi.",
        ]
        .iter()
        .any(|prefix| entry.package.starts_with(prefix));
        let vendors = if xiaomi_owned || !never_touch {
            vec!["xiaomi".to_string()]
        } else {
            Vec::new()
        };
        let roms = if vendors.is_empty() {
            Vec::new()
        } else {
            roms_of(&entry.os)
        };
        db.packages.push(ChinaPackage {
            package: entry.package.clone(),
            name: name_from_description(&entry.description),
            vendors,
            roms,
            tier,
            never_touch,
            description: entry.description.clone(),
            sources: source_labels(&entry.sources),
            elder: false,
            category: String::new(),
        });
        added += 1;
    }
    (added, skipped)
}

/// 生成“各厂商自有应用商店”表
#[must_use]
pub fn default_stores() -> Vec<(String, AppStore)> {
    [
        ("xiaomi", ("com.xiaomi.market", "小米应用商店")),
        ("huawei", ("com.huawei.appmarket", "华为应用市场")),
        ("honor", ("com.hihonor.appmarket", "荣耀应用市场")),
        ("oppo", ("com.oppo.market", "OPPO 软件商店")),
        ("vivo", ("com.bbk.appstore", "vivo 应用商店")),
        ("meizu", ("com.meizu.flyme.appstore", "魅族应用商店")),
        (
            "samsung",
            ("com.sec.android.app.samsungapps", "三星应用商店"),
        ),
    ]
    .into_iter()
    .map(|(vendor, (package, name))| {
        (
            vendor.to_string(),
            AppStore {
                package: package.to_string(),
                name: name.to_string(),
            },
        )
    })
    .collect()
}

/// 第三方分发平台（它们自己也是应用，经常互相推荐安装）
#[must_use]
pub fn default_third_party_stores() -> Vec<AppStore> {
    [
        ("com.tencent.android.qqdownloader", "应用宝"),
        ("com.qihoo.appstore", "360 手机助手"),
        ("com.baidu.appsearch", "百度手机助手"),
        ("com.pp.assistant", "PP 助手"),
        ("com.wandoujia", "豌豆荚"),
    ]
    .into_iter()
    .map(|(package, name)| AppStore {
        package: package.to_string(),
        name: name.to_string(),
    })
    .collect()
}

pub fn run(file: Option<&Path>, out: &Path) -> Result<(), String> {
    let file_text = match file {
        Some(path) => {
            std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?
        }
        None => http::get(JSDELIVR, None)?,
    };
    let parsed: SourceFile =
        serde_json::from_str(&file_text).map_err(|e| format!("bloatware.json 无法解析：{e}"))?;

    let mut db: ChinaVendorDb = read_json(out).unwrap_or_else(|_| ChinaVendorDb {
        schema: 1,
        updated: today(),
        sources: HashMap::new(),
        packages: Vec::new(),
        upstream_overrides: Vec::new(),
        stores: HashMap::new(),
        third_party_stores: Vec::new(),
    });
    db.schema = 1;
    let version = parsed.version.clone().unwrap_or_default();
    db.sources.insert(
        SOURCE_KEY.to_string(),
        format!("{SOURCE_URL}（数据版本 {version}，GPL-3.0）"),
    );
    for (vendor, store) in default_stores() {
        db.stores.entry(vendor).or_insert(store);
    }
    for store in default_third_party_stores() {
        if !db
            .third_party_stores
            .iter()
            .any(|s| s.package == store.package)
        {
            db.third_party_stores.push(store);
        }
    }

    let (added, skipped) = merge(&mut db, &parsed);
    db.packages
        .sort_by(|a, b| a.package.cmp(&b.package).then(a.vendors.cmp(&b.vendors)));
    db.updated = today();
    write_json(out, &db)?;
    println!(
        "已写入 {}：共 {} 条国内预装条目（本次新增 {}，来源版本 {}）",
        out.display(),
        db.packages.len(),
        added,
        version
    );
    for line in &skipped {
        eprintln!("  跳过 {line}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> SourceFile {
        serde_json::from_str(
            r#"{"version":"2026.09.27","packages":[
            {"package":"com.miui.analytics","description":"Xiaomi Analytics telemetry.\nEvery source recommends removing it.","category":"bloatware","risk":"safe","sources":["uad","kerneltruth"],"os":["miui","hyperos3"]},
            {"package":"com.miui.home","description":"MIUI/HyperOS launcher.","category":"system","risk":"danger","sources":["uad"],"os":[],"neverRemove":true},
            {"package":"com.x.weird","description":"x","category":"oem","risk":"unknown","sources":[],"os":[]}
            ]}"#,
        )
        .unwrap()
    }

    #[test]
    fn maps_tiers_never_touch_and_roms() {
        let mut db = ChinaVendorDb::default();
        let (added, skipped) = merge(&mut db, &sample());
        assert_eq!(added, 2);
        assert_eq!(skipped.len(), 1);
        let analytics = db
            .packages
            .iter()
            .find(|p| p.package == "com.miui.analytics")
            .unwrap();
        assert_eq!(analytics.tier, Tier::Safe);
        assert!(!analytics.never_touch);
        assert!(!analytics.elder);
        assert_eq!(analytics.roms, ["miui", "hyperos"]);
        assert_eq!(analytics.vendors, ["xiaomi"]);
        assert_eq!(analytics.sources[0], "xiaomi-debloater:bloatware.json");
        assert_eq!(analytics.sources[1], "UAD-ng uad_lists.json");
        assert_eq!(analytics.name, "Xiaomi Analytics telemetry.");
        let home = db
            .packages
            .iter()
            .find(|p| p.package == "com.miui.home")
            .unwrap();
        assert_eq!(home.tier, Tier::Danger);
        assert!(home.never_touch);
        assert_eq!(home.roms, Vec::<String>::new());
    }

    #[test]
    fn merge_never_touches_existing_entries() {
        let mut db = ChinaVendorDb::default();
        db.packages.push(ChinaPackage {
            package: "com.miui.analytics".into(),
            name: "小米统计分析".into(),
            vendors: vec![],
            roms: vec![],
            tier: Tier::Safe,
            never_touch: false,
            description: "人工核对过的说明".into(),
            sources: vec![],
            elder: true,
            category: "data".into(),
        });
        let (added, _) = merge(&mut db, &sample());
        assert_eq!(added, 1);
        let kept = db
            .packages
            .iter()
            .find(|p| p.package == "com.miui.analytics")
            .unwrap();
        assert_eq!(kept.name, "小米统计分析");
        assert!(kept.elder);
    }

    #[test]
    fn store_tables_are_complete() {
        let stores = default_stores();
        assert_eq!(stores.len(), 7);
        assert!(
            stores
                .iter()
                .any(|(v, s)| v == "honor" && s.package == "com.hihonor.appmarket")
        );
        assert!(
            default_third_party_stores()
                .iter()
                .all(|s| s.package.contains('.'))
        );
        assert_eq!(default_third_party_stores().len(), 5);
    }
}

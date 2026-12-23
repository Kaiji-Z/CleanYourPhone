//! 按国内预装清单重新生成“对上游等级的修正”。
//!
//! 国内 ROM 上不能直接照搬上游的推荐档（国行小米有变砖案例，见上游 issues #1400 #1284 #1069 #718）。
//! 修正规则完全由 `china_vendor.json` 推导，所以这个命令是幂等的：
//!
//! | 国内清单                    | 上游等级                          | 生成的修正                       |
//! |-----------------------------|-----------------------------------|----------------------------------|
//! | `neverTouch: true`          | 任意                              | `danger` + `neverTouch`          |
//! | `danger`                    | Recommended / Advanced / Expert   | `danger`（仅高级模式可见）       |
//! | `caution`                   | Recommended                       | `caution`（降为待确认）          |
//! | `safe`                      | 任意                              | 不生成，沿用上游                 |

use crate::util::{read_json, today, write_json};
use cyp_core::cyp::rules::{ChinaVendorDb, Tier, UpstreamOverride};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;

#[derive(Deserialize)]
pub(crate) struct UpstreamEntry {
    removal: String,
}

const REASON_NEVER_TOUCH: &str =
    "国行 ROM 上移除会导致卡在开机界面或核心功能失效，任何模式下都不允许操作";
const REASON_CAUTION: &str = "国行 ROM 上有系统功能依赖它，上游的推荐档在这里降为待确认";
const REASON_DANGER: &str = "国行 ROM 上风险高，只在高级模式里可见";

/// 由国内清单和上游清单推导出全部修正
#[must_use]
pub fn build_overrides(
    db: &ChinaVendorDb,
    upstream: &HashMap<String, UpstreamEntry>,
) -> Vec<UpstreamOverride> {
    let mut overrides: Vec<UpstreamOverride> = Vec::new();
    for package in &db.packages {
        let Some(entry) = upstream.get(&package.package) else {
            continue;
        };
        let upstream_removal = entry.removal.as_str();
        let (tier, never_touch, reason) = if package.never_touch {
            (Tier::Danger, true, REASON_NEVER_TOUCH)
        } else if package.tier == Tier::Caution && upstream_removal == "Recommended" {
            (Tier::Caution, false, REASON_CAUTION)
        } else if package.tier == Tier::Danger
            && matches!(upstream_removal, "Recommended" | "Advanced" | "Expert")
        {
            (Tier::Danger, false, REASON_DANGER)
        } else {
            continue;
        };
        overrides.push(UpstreamOverride {
            package: package.package.clone(),
            upstream: upstream_removal.to_string(),
            tier,
            never_touch,
            reason: reason.to_string(),
        });
    }
    overrides.sort_by_key(|a| a.package.clone());
    overrides.dedup_by(|a, b| a.package == b.package);
    overrides
}

pub fn run(data: &Path, upstream_path: &Path) -> Result<(), String> {
    let mut db: ChinaVendorDb = read_json(data)?;
    let upstream: HashMap<String, UpstreamEntry> = read_json(upstream_path)?;
    let before = db.upstream_overrides.len();
    db.upstream_overrides = build_overrides(&db, &upstream);
    db.updated = today();
    write_json(data, &db)?;
    let never = db
        .upstream_overrides
        .iter()
        .filter(|o| o.never_touch)
        .count();
    println!(
        "已写入 {}：{} 条对上游等级的修正（原有 {before} 条），其中禁止操作 {never} 条",
        data.display(),
        db.upstream_overrides.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cyp_core::cyp::rules::ChinaPackage;

    fn entry(package: &str, tier: Tier, never_touch: bool) -> ChinaPackage {
        ChinaPackage {
            package: package.to_string(),
            name: "x".into(),
            vendors: vec![],
            roms: vec![],
            tier,
            never_touch,
            description: String::new(),
            sources: vec![],
            elder: false,
            category: String::new(),
        }
    }

    fn upstream(packages: &[(&str, &str)]) -> HashMap<String, UpstreamEntry> {
        packages
            .iter()
            .map(|(p, r)| {
                (
                    p.to_string(),
                    UpstreamEntry {
                        removal: r.to_string(),
                    },
                )
            })
            .collect()
    }

    #[test]
    fn overrides_follow_the_documented_rules() {
        let db = ChinaVendorDb {
            packages: vec![
                entry("com.a.never", Tier::Danger, true),
                entry("com.b.caution", Tier::Caution, false),
                entry("com.c.danger", Tier::Danger, false),
                entry("com.d.safe", Tier::Safe, false),
                entry("com.e.caution_advanced", Tier::Caution, false),
                entry("com.f.not_upstream", Tier::Danger, false),
            ],
            ..ChinaVendorDb::default()
        };
        let up = upstream(&[
            ("com.a.never", "Recommended"),
            ("com.b.caution", "Recommended"),
            ("com.c.danger", "Expert"),
            ("com.d.safe", "Recommended"),
            ("com.e.caution_advanced", "Advanced"),
            ("com.g.unlisted", "Recommended"),
        ]);
        let overrides = build_overrides(&db, &up);
        let packages: Vec<_> = overrides.iter().map(|o| o.package.as_str()).collect();
        assert_eq!(packages, ["com.a.never", "com.b.caution", "com.c.danger"]);
        assert!(overrides[0].never_touch);
        assert_eq!(overrides[0].tier, Tier::Danger);
        assert_eq!(overrides[0].upstream, "Recommended");
        assert_eq!(overrides[1].tier, Tier::Caution);
        assert!(!overrides[1].never_touch);
        assert_eq!(overrides[2].tier, Tier::Danger);
    }
}

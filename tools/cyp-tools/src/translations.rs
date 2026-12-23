//! 合并上游清单说明的中文翻译。
//!
//! 两个来源：
//! - [Heznc/uad-ng-zh](https://github.com/Heznc/uad-ng-zh)（GPL-3.0）的整份中文清单，取其中有中文的条目；
//! - 人工翻译分片目录里的 `tr_*.json`（包名 → 中文）。
//!
//! 只保留上游清单里仍然存在的包；已有条目默认不覆盖（人工修订优先），`force` 时才覆盖。
//!
//! 另外提供「回填」：把译文写回国内预装清单（`china_vendor.json`）里还是英文说明的条目——
//! `import-vendor` 建条目时说明用的是上游英文原文，译文只用来起名，不回填的话
//! 这些条目永远进不了简易模式（简易模式条目要求中文名和说明）。

use crate::http;
use crate::util::{has_cjk, is_valid_package, read_json, today, write_json};
use cyp_core::cyp::rules::ChinaVendorDb;
use cyp_core::cyp::rules::Translations;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

const UAD_NG_ZH: &str = "https://cdn.jsdelivr.net/gh/Heznc/uad-ng-zh@main/data/uad_lists.zh.json";
const UPSTREAM_KEY: &str =
    "Universal-Debloater-Alliance/universal-android-debloater-next-generation";

#[derive(Deserialize)]
pub(crate) struct UadListEntry {
    #[serde(default)]
    description: String,
}

/// 上游清单里有这个包、而且带了说明。上游没有说明的包不收译文：那种“译文”只是占位符，
/// 显示出来不如直接显示包名
fn is_described(upstream: &HashMap<String, UadListEntry>, package: &str) -> bool {
    upstream
        .get(package)
        .is_some_and(|entry| !entry.description.trim().is_empty())
}

/// 从 uad-ng-zh 的整份清单里挑出已翻译的条目
#[must_use]
pub fn pick_translated(
    zh_text: &str,
    upstream: &HashMap<String, UadListEntry>,
) -> HashMap<String, String> {
    let zh: HashMap<String, UadListEntry> = serde_json::from_str(zh_text).unwrap_or_default();
    zh.into_iter()
        .filter(|(package, entry)| is_described(upstream, package) && has_cjk(&entry.description))
        .map(|(package, entry)| (package, entry.description))
        .collect()
}

/// 合并人工翻译分片：只收上游清单里存在、且译文含中文的条目
pub fn pick_parts(
    dir: &Path,
    upstream: &HashMap<String, UadListEntry>,
) -> Result<HashMap<String, String>, String> {
    let mut merged = HashMap::new();
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("tr_") && n.ends_with(".json"))
        })
        .collect();
    files.sort();
    for path in files {
        let parts: HashMap<String, String> = read_json(&path)?;
        for (package, text) in parts {
            if !upstream.contains_key(&package) {
                eprintln!("  跳过 {}：上游清单里没有这个包", package);
                continue;
            }
            if !is_described(upstream, &package) {
                continue;
            }
            if !has_cjk(&text) {
                eprintln!("  跳过 {}：译文没有中文", package);
                continue;
            }
            merged.insert(package, text);
        }
    }
    Ok(merged)
}

pub fn run(
    uad_ng_zh: Option<&Path>,
    parts: Option<&Path>,
    upstream: &Path,
    out: &Path,
    force: bool,
) -> Result<(), String> {
    let upstream_text =
        std::fs::read_to_string(upstream).map_err(|e| format!("{}: {e}", upstream.display()))?;
    let upstream: HashMap<String, UadListEntry> =
        serde_json::from_str(&upstream_text).map_err(|e| format!("{}: {e}", upstream.display()))?;

    let mut candidates: BTreeMap<String, String> = BTreeMap::new();
    let zh_text = match uad_ng_zh {
        Some(path) => {
            std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?
        }
        None => http::get(UAD_NG_ZH, None)?,
    };
    candidates.extend(pick_translated(&zh_text, &upstream));
    if let Some(dir) = parts {
        candidates.extend(pick_parts(dir, &upstream)?);
    }

    let existing: Translations = read_json(out).unwrap_or_default();
    let mut entries: BTreeMap<String, String> = BTreeMap::new();
    let candidate_count = candidates.len();
    for (package, text) in candidates {
        if !is_valid_package(&package) {
            continue;
        }
        let keep_existing = !force && existing.entries.get(&package).is_some_and(|t| has_cjk(t));
        let text = if keep_existing {
            existing.entries[&package].clone()
        } else {
            text
        };
        entries.insert(package, text);
    }
    // 已有的条目即使这次没在候选里出现也保留（上游暂时移除的包，下次清单更新可能又回来）
    if !force {
        for (package, text) in &existing.entries {
            entries
                .entry(package.clone())
                .or_insert_with(|| text.clone());
        }
    }

    // `_meta` 放在最前面，其余按包名排序，方便审阅 diff
    let mut ordered = serde_json::Map::new();
    ordered.insert(
        "_meta".to_string(),
        json!({
            "source": "Heznc/uad-ng-zh（GPL-3.0）与本仓库贡献者的翻译",
            "upstream": UPSTREAM_KEY,
            "count": entries.len(),
            "updated": today(),
        }),
    );
    for (package, text) in &entries {
        ordered.insert(package.clone(), Value::String(text.clone()));
    }
    write_json(out, &Value::Object(ordered))?;
    println!(
        "已写入 {}：{} 条中文说明（候选 {} 条，{}）",
        out.display(),
        entries.len(),
        candidate_count,
        if force {
            "覆盖已有条目"
        } else {
            "保留人工修订"
        }
    );
    Ok(())
}

// ---------------------------------------------------------------- 回填到国内预装清单

/// 回填的来源标记（写进条目的 `sources`，方便日后审计）
const BACKFILL_SOURCE: &str = "uad-ng-zh（说明翻译回填）";

/// 把译文回填进国内预装清单。只补「说明还不是中文」的条目：
/// 说明已是中文的、人工核对过的简易模式条目一律不动。名称在缺中文或被截断时取译文首行。
/// 返回回填的条目数。同一份数据跑两遍，第二遍返回 0
#[must_use]
pub fn backfill(db: &mut ChinaVendorDb, translations: &HashMap<String, String>) -> usize {
    let mut filled = 0usize;
    for pkg in &mut db.packages {
        // 简易模式条目是人工核对过的，不碰
        if pkg.elder {
            continue;
        }
        let Some(text) = translations.get(&pkg.package) else {
            continue;
        };
        if !has_cjk(text) || has_cjk(&pkg.description) {
            continue;
        }
        if (!has_cjk(&pkg.name) || pkg.name.contains('…'))
            && let Some(line) = text
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty() && has_cjk(l))
        {
            pkg.name = line.to_string();
        }
        pkg.description = text.trim().to_string();
        if !pkg.sources.iter().any(|s| s == BACKFILL_SOURCE) {
            pkg.sources.push(BACKFILL_SOURCE.to_string());
        }
        filled += 1;
    }
    filled
}

/// `backfill-translations` 入口
pub fn backfill_run(data: &Path, translations_path: &Path) -> Result<(), String> {
    let mut db: ChinaVendorDb = read_json(data)?;
    let translations: Translations = read_json(translations_path)?;
    let filled = backfill(&mut db, &translations.entries);
    if filled == 0 {
        println!("没有需要回填的条目（说明都已是中文，或译文缺失）。");
        return Ok(());
    }
    db.updated = today();
    write_json(data, &db)?;
    println!("已把 {filled} 条英文说明回填成中文（来源：Heznc/uad-ng-zh）。");
    println!("下一步：cargo run -p cyp-tools -- promote-elder");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upstream() -> HashMap<String, UadListEntry> {
        [
            ("com.a.x", "desc a"),
            ("com.b.x", "desc b"),
            ("com.c.x", "desc c"),
        ]
        .into_iter()
        .map(|(p, d)| {
            (
                p.to_string(),
                UadListEntry {
                    description: d.to_string(),
                },
            )
        })
        .collect()
    }

    #[test]
    fn picks_only_translated_entries_that_still_exist() {
        let zh = r#"{"com.a.x":{"description":"甲（中文）"},"com.b.x":{"description":"still english"},"com.gone":{"description":"已移除的包"}}"#;
        let picked = pick_translated(zh, &upstream());
        assert_eq!(picked.len(), 1);
        assert_eq!(picked["com.a.x"], "甲（中文）");
    }

    #[test]
    fn packages_without_upstream_description_get_no_translation() {
        let mut list = upstream();
        list.insert(
            "com.empty.x".to_string(),
            UadListEntry {
                description: String::new(),
            },
        );
        let zh = r#"{"com.a.x":{"description":"甲"},"com.empty.x":{"description":"（原文未提供说明）"}}"#;
        let picked = pick_translated(zh, &list);
        assert_eq!(picked.len(), 1);
        assert!(!picked.contains_key("com.empty.x"));

        let dir = std::env::temp_dir().join(format!("cyp-tools-test-empty-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("tr_1.json"),
            r#"{"com.empty.x":"（原文未提供说明）"}"#,
        )
        .unwrap();
        assert_eq!(
            pick_parts(&dir, &list).unwrap(),
            HashMap::<String, String>::new()
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn parts_directory_is_read_in_name_order() {
        let dir = std::env::temp_dir().join(format!("cyp-tools-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("tr_1.json"), r#"{"com.b.x":"乙"}"#).unwrap();
        std::fs::write(dir.join("tr_2.json"), r#"{"com.c.x":"not translated"}"#).unwrap();
        std::fs::write(dir.join("ignore.json"), r#"{"com.a.x":"甲"}"#).unwrap();
        let picked = pick_parts(&dir, &upstream()).unwrap();
        assert_eq!(picked.len(), 1);
        assert_eq!(picked["com.b.x"], "乙");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // ---------------------------------------------------------------- 回填

    use cyp_core::cyp::rules::{ChinaPackage, ChinaVendorDb, Tier};

    fn vendor_pkg(package: &str, name: &str, description: &str) -> ChinaPackage {
        ChinaPackage {
            package: package.to_string(),
            name: name.to_string(),
            vendors: vec!["vivo".to_string()],
            roms: vec![],
            tier: Tier::Safe,
            never_touch: false,
            description: description.to_string(),
            sources: vec!["test".to_string()],
            elder: false,
            category: String::new(),
        }
    }

    fn db_of(packages: Vec<ChinaPackage>) -> ChinaVendorDb {
        ChinaVendorDb {
            schema: 1,
            updated: String::new(),
            sources: HashMap::new(),
            packages,
            upstream_overrides: Vec::new(),
            stores: HashMap::new(),
            third_party_stores: Vec::new(),
        }
    }

    fn translations_of(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(p, t)| ((*p).to_string(), (*t).to_string()))
            .collect()
    }

    #[test]
    fn backfill_fills_english_entries_and_marks_the_source() {
        let mut db = db_of(vec![
            vendor_pkg(
                "com.v.saver",
                "Super Battery Saver",
                "Super battery saver.\nNot sure if useful.",
            ),
            vendor_pkg("com.v.zh", "已是中文", "这个说明早就是中文的"),
        ]);
        let tr = translations_of(&[(
            "com.v.saver",
            "超级省电（Super Battery Saver）\n不确定是否有人用。",
        )]);
        assert_eq!(backfill(&mut db, &tr), 1);
        let saver = &db.packages[0];
        assert!(saver.description.starts_with("超级省电"));
        assert_eq!(saver.name, "超级省电（Super Battery Saver）");
        assert!(saver.sources.iter().any(|s| s.contains("翻译回填")));
        // 中文条目原样不动
        assert_eq!(db.packages[1].description, "这个说明早就是中文的");
        // 幂等：第二遍不再有可回填的
        assert_eq!(backfill(&mut db, &tr), 0);
    }

    #[test]
    fn backfill_never_touches_curated_elder_entries() {
        let mut db = db_of(vec![vendor_pkg(
            "com.v.e",
            "English name",
            "English description",
        )]);
        db.packages[0].elder = true;
        let tr = translations_of(&[("com.v.e", "中文说明（带广告）")]);
        assert_eq!(backfill(&mut db, &tr), 0);
        assert_eq!(db.packages[0].description, "English description");
    }
}

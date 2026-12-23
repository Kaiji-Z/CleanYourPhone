//! 把上游 UAD 清单按厂商合并进国内预装清单，补 OPPO / vivo / 华为 / 荣耀 / 三星 / 魅族 / 中兴的覆盖。
//!
//! `data/china_vendor.json` 里小米条目来自 `import-xiaomi`，其他厂商一直是空的。上游
//! `uad_lists.json`（GPL-3.0，仓库内 `resources/assets/uad_lists.json`）的 Oem 清单里
//! 国产厂商包不少，按**包名前缀**归到对应厂商即可补上这一块：
//!
//! | 前缀 | 厂商 |
//! |---|---|
//! | com.coloros / com.oppo / com.oppomarket / com.heytap / com.nearme / com.oplus / com.oneplus / com.realme | oppo |
//! | com.vivo / com.bbk / com.iqoo | vivo |
//! | com.huawei / com.hicloud | huawei |
//! | com.hihonor | honor |
//! | com.meizu / com.flyme | meizu |
//! | com.samsung / com.sec | samsung |
//! | com.zte / cn.nubia | zte |
//!
//! 保守映射（国行 ROM 的依赖关系上游并不了解）：
//! - `Recommended` → `caution`（上游认为可以安全移除 ≠ 国行上安全，先降一档待人确认）
//! - `Advanced` / `Expert` / `Unsafe` → `danger`
//! - **不自动设 `neverTouch`**：变砖证据是人工红线（AGENTS.md 红线 1），自动加会稀释
//!   这份名单的含义；`merge-upstream` 会把这些包在上游修正里降为 `danger`
//!
//! 名称优先用 `data/translations/uad_lists.zh.json` 的中文说明首行（去掉「中文说明」
//! 尾注），没有翻译就用上游英文说明首行（截断，同 `import-xiaomi` 的先例；validate
//! 对非 elder 条目只要求名称非空）。
//!
//! 合并语义：按包名**只补缺**，已存在条目一律不动。幂等。

use crate::util::{read_json, today, write_json};
use cyp_core::cyp::rules::{ChinaPackage, ChinaVendorDb, Tier, Translations};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;

const UPSTREAM_URL: &str = "https://github.com/Universal-Debloater-Alliance/universal-android-debloater-next-generation/blob/main/resources/assets/uad_lists.json";
const SOURCE_KEY: &str = "UAD-ng uad_lists.json";

/// (前缀, 厂商标识)；前缀按完整段匹配（`com.oppo` 不匹配 `com.oppox`）
const VENDOR_PREFIXES: &[(&str, &str)] = &[
    ("com.coloros", "oppo"),
    ("com.oppo", "oppo"),
    ("com.oppomarket", "oppo"),
    ("com.heytap", "oppo"),
    ("com.nearme", "oppo"),
    ("com.oplus", "oppo"),
    ("com.oneplus", "oppo"),
    ("com.realme", "oppo"),
    ("com.vivo", "vivo"),
    ("com.bbk", "vivo"),
    ("com.iqoo", "vivo"),
    ("com.huawei", "huawei"),
    ("com.hicloud", "huawei"),
    ("com.hihonor", "honor"),
    ("com.meizu", "meizu"),
    ("com.flyme", "meizu"),
    ("com.samsung", "samsung"),
    ("com.sec", "samsung"),
    // 中兴/努比亚（com.zte / cn.nubia）暂不收：validate 的 VENDOR_KEYS 还没有 zte，
    // 运行时的厂商识别也不认它；要支持时先加 vendor key，再放开这里
];

#[derive(Deserialize)]
pub(crate) struct UpstreamFile {
    #[serde(flatten)]
    entries: HashMap<String, UpstreamEntry>,
}

#[derive(Deserialize)]
pub(crate) struct UpstreamEntry {
    #[serde(default)]
    list: String,
    #[serde(default)]
    description: String,
    removal: String,
}

/// 包名属于哪个厂商（按前缀整段匹配）
#[must_use]
pub(crate) fn vendor_of(package: &str) -> Option<&'static str> {
    for (prefix, vendor) in VENDOR_PREFIXES {
        let seg_ok = package == *prefix || package.starts_with(&format!("{prefix}."));
        if seg_ok {
            return Some(vendor);
        }
    }
    None
}

/// 上游推荐档 → 国内分级（保守：Recommended 也不给 safe）
fn tier_of(removal: &str) -> Option<Tier> {
    match removal {
        "Recommended" => Some(Tier::Caution),
        "Advanced" | "Expert" | "Unsafe" => Some(Tier::Danger),
        _ => None,
    }
}

/// 名称：中文翻译首行优先，否则上游说明首行（截断，不产生空名称）
fn name_of(translation: Option<&str>, description: &str) -> String {
    let from_translation = translation
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(first_line);
    from_translation.unwrap_or_else(|| {
        let line = first_line(description);
        let mut out: String = line.chars().take(40).collect();
        if line.chars().count() > 40 {
            out.push('…');
        }
        out
    })
}

/// 首行，并去掉翻译尾注的「（中文说明：…）」前缀行后的空内容
fn first_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default()
        .to_string()
}

/// 合并语义：只补缺。返回按厂商统计的新增数与已存在跳过数
fn merge(
    db: &mut ChinaVendorDb,
    upstream: &HashMap<String, UpstreamEntry>,
    translations: &HashMap<String, String>,
) -> (HashMap<String, usize>, usize) {
    let known: std::collections::HashSet<&str> =
        db.packages.iter().map(|p| p.package.as_str()).collect();
    let mut added: HashMap<String, usize> = HashMap::new();
    let mut skipped_known = 0usize;
    let mut packages: Vec<ChinaPackage> = Vec::new();
    for (package, entry) in upstream {
        if entry.list != "Oem" {
            continue;
        }
        let Some(vendor) = vendor_of(package) else {
            continue;
        };
        if known.contains(package.as_str()) {
            skipped_known += 1;
            continue;
        }
        let Some(tier) = tier_of(&entry.removal) else {
            continue;
        };
        let name = name_of(
            translations.get(package).map(String::as_str),
            &entry.description,
        );
        if name.trim().is_empty() {
            continue;
        }
        packages.push(ChinaPackage {
            package: package.clone(),
            name,
            vendors: vec![vendor.to_string()],
            roms: Vec::new(),
            tier,
            never_touch: false,
            description: entry.description.clone(),
            sources: vec![SOURCE_KEY.to_string()],
            elder: false,
            category: String::new(),
        });
        *added.entry(vendor.to_string()).or_insert(0) += 1;
    }
    db.packages.extend(packages);
    (added, skipped_known)
}

/// `import-vendor` 入口
pub(crate) fn run(
    upstream_path: &Path,
    translations_path: &Path,
    out: &Path,
) -> Result<(), String> {
    let upstream: UpstreamFile =
        read_json(upstream_path).map_err(|e| format!("{}: {e}", upstream_path.display()))?;
    let translations: Translations = read_json(translations_path)
        .map_err(|e| format!("{}: {e}", translations_path.display()))?;

    let mut db: ChinaVendorDb = if out.exists() {
        read_json(out)?
    } else {
        ChinaVendorDb {
            schema: 1,
            updated: today(),
            sources: HashMap::new(),
            packages: Vec::new(),
            upstream_overrides: Vec::new(),
            stores: HashMap::new(),
            third_party_stores: Vec::new(),
        }
    };
    db.schema = 1;
    db.sources.insert(
        SOURCE_KEY.to_string(),
        format!("{UPSTREAM_URL}（GPL-3.0，按包名前缀合并 Oem 清单）"),
    );

    let (added, known_hits) = merge(&mut db, &upstream.entries, &translations.entries);

    db.packages
        .sort_by(|a, b| (&a.package, &a.vendors).cmp(&(&b.package, &b.vendors)));
    db.updated = today();
    write_json(out, &db)?;

    let mut total = 0usize;
    let mut vendors: Vec<&String> = added.keys().collect();
    vendors.sort();
    for vendor in vendors {
        let n = added[vendor];
        total += n;
        println!("{vendor}: 新增 {n} 条");
    }
    println!(
        "合计：新增 {total} 条（Oem 清单），已存在跳过 {known_hits} 条。tier 保守映射：上游 Recommended → caution，Advanced/Expert/Unsafe → danger；未自动设置 neverTouch。"
    );
    println!("下一步：cargo run -p cyp-tools -- merge-upstream 重新生成上游修正。");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vendor_prefixes_are_whole_segment_matches() {
        assert_eq!(vendor_of("com.coloros.weather.service"), Some("oppo"));
        assert_eq!(vendor_of("com.oppo"), Some("oppo"));
        // 前缀不能只匹配一半：com.oppox 不算 oppo
        assert_eq!(vendor_of("com.oppox.foo"), None);
        assert_eq!(vendor_of("com.oplus.battery"), Some("oppo"));
        assert_eq!(vendor_of("com.oneplus.gallery"), Some("oppo"));
        assert_eq!(vendor_of("com.bbk.launcher2"), Some("vivo"));
        assert_eq!(vendor_of("com.iqoo.secure"), Some("vivo"));
        assert_eq!(vendor_of("com.huawei.systemmanager"), Some("huawei"));
        assert_eq!(vendor_of("com.hihonor.cloud"), Some("honor"));
        assert_eq!(vendor_of("com.meizu.media.gallery"), Some("meizu"));
        assert_eq!(vendor_of("com.samsung.android.spay"), Some("samsung"));
        assert_eq!(vendor_of("com.sec.android.app.launcher"), Some("samsung"));
        // 中兴/努比亚暂不收（validate 的 VENDOR_KEYS 没有 zte）
        assert_eq!(vendor_of("com.zte.emode"), None);
        assert_eq!(vendor_of("cn.nubia.accounts"), None);
        // AOSP / Google 包不属于任何厂商
        assert_eq!(vendor_of("com.android.vending"), None);
        assert_eq!(vendor_of("com.google.android.gms"), None);
    }

    #[test]
    fn tier_mapping_is_conservative() {
        assert_eq!(tier_of("Recommended"), Some(Tier::Caution));
        assert_eq!(tier_of("Advanced"), Some(Tier::Danger));
        assert_eq!(tier_of("Expert"), Some(Tier::Danger));
        assert_eq!(tier_of("Unsafe"), Some(Tier::Danger));
        assert_eq!(tier_of("Unlisted"), None);
        assert_eq!(tier_of("Exception"), None);
    }

    #[test]
    fn name_prefers_translation_first_line() {
        // 中文翻译取首行
        assert_eq!(
            name_of(
                Some("应用市场，下载应用。\n（中文说明：本机整理）"),
                "OPPO App Market"
            ),
            "应用市场，下载应用。"
        );
        // 没有翻译用英文说明首行并截断
        let long =
            "A very long description that goes on and on and should be truncated gracefully here";
        let name = name_of(None, long);
        assert!(name.chars().count() <= 41, "name too long: {name}");
        assert!(name.ends_with('…'));
        assert_eq!(name_of(None, "Short description"), "Short description");
    }
}

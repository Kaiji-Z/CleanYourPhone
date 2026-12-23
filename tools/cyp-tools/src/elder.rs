//! 把描述里明确写着「广告 / 推广 / 信息流 / 数据上报」的预装条目晋升为简易模式可见。
//!
//! `elder` 标志的本意是「人工核对过中文名和说明」，种子数据只有 59 条（55 通用 + 4 小米），
//! 其它厂商的条目因此永远进不了简易模式的体检结果——真机上表现为：非小米手机一条预装都报不出来。
//!
//! 本命令用保守的关键词判定自动补一批，三条硬门槛：
//! - 描述里必须明确出现推广类关键词（见 [`HINTS`]）；账号、云服务这类「safe 但可能要用」的
//!   系统工具不进，避免把确认页刷成上百张卡
//! - 名称和说明都必须已带中文（英文截断名带 `…` 的一律不要）
//! - never_touch、tier=danger 的条目永远不进（校验器红线）
//!
//! 判定是确定性的：同一份数据跑两遍，第二遍晋升数为 0。只晋升、不降级；
//! 已有人工 `elder` 条目原样保留。晋升的条目在 `sources` 里留痕，方便日后人工复核。

use crate::util::{has_cjk, read_json, today, write_json};
use cyp_core::cyp::rules::{ChinaPackage, ChinaVendorDb, Tier};
use std::collections::BTreeMap;
use std::path::Path;

/// 推广内容的线索词（小写匹配），按优先级排列：先命中先定分类。
/// 分类取值必须都在 `rules::CATEGORIES` 里，否则校验器会拒收。
/// 刻意不收「push / 推送」：厂商推送服务停用会连累应用的消息通知
const HINTS: &[(&str, &str)] = &[
    // 广告组件
    ("广告", "ads"),
    ("advertis", "ads"),
    ("adservice", "ads"),
    // 推广推荐
    ("推广", "promo"),
    ("promot", "promo"),
    ("推荐", "promo"),
    ("精选", "promo"),
    // 信息流内容
    ("信息流", "feed"),
    ("资讯", "feed"),
    ("热榜", "feed"),
    ("头条", "feed"),
    ("feed", "feed"),
    // 数据上报
    ("数据上报", "data"),
    ("上报", "data"),
    ("埋点", "data"),
    ("analytic", "data"),
    ("telemetry", "data"),
    ("tracker", "data"),
    ("追踪", "data"),
];

/// 这条预装要不要晋升为简易模式可见？`Some(分类)` = 要，并给出分类
#[must_use]
pub fn candidate(pkg: &ChinaPackage) -> Option<&'static str> {
    // 校验器的硬约束，先挡掉
    if pkg.elder || pkg.never_touch || pkg.tier == Tier::Danger {
        return None;
    }
    // 简易模式条目的名称和说明都必须是中文；截断名（`…`）说明还没翻好
    if !has_cjk(&pkg.name) || !has_cjk(&pkg.description) || pkg.name.contains('…') {
        return None;
    }
    let lower = pkg.description.to_lowercase();
    HINTS
        .iter()
        .find(|(keyword, _)| lower.contains(keyword))
        .map(|(_, category)| *category)
}

/// 晋升并写回。返回（晋升数，本就可见数）
pub fn run(data: &Path) -> Result<(), String> {
    let mut db: ChinaVendorDb = read_json(data)?;
    let mut promoted = 0usize;
    let mut already = 0usize;
    let mut by_vendor: BTreeMap<String, usize> = BTreeMap::new();

    for pkg in &mut db.packages {
        if pkg.elder {
            already += 1;
            continue;
        }
        let Some(category) = candidate(pkg) else {
            continue;
        };
        pkg.elder = true;
        if pkg.category.is_empty() {
            pkg.category = category.to_string();
        }
        pkg.sources
            .push("elder-auto（关键词判定，待人工复核）".to_string());
        *by_vendor.entry(vendor_label(pkg)).or_insert(0usize) += 1;
        promoted += 1;
    }

    if promoted == 0 {
        println!("没有需要晋升的条目（简易模式可见 {already} 条，已是最新）。");
        return Ok(());
    }
    db.updated = today();
    write_json(data, &db)?;
    println!("晋升 {promoted} 条为简易模式可见（原有 {already} 条保留）：");
    for (vendor, count) in &by_vendor {
        println!("  {vendor}: {count} 条");
    }
    println!(
        "已写回 {}。校验：cargo run -p cyp-tools -- validate data/",
        data.display()
    );
    Ok(())
}

/// 打印用的厂商标签；多家厂商合并条目用第一个
fn vendor_label(pkg: &ChinaPackage) -> String {
    pkg.vendors
        .first()
        .cloned()
        .unwrap_or_else(|| "generic".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkg(name: &str, description: &str, tier: Tier) -> ChinaPackage {
        // 名称默认给中文：晋升门槛要求名称和说明都已翻译
        let name = if name.is_empty() { "某组件" } else { name };
        ChinaPackage {
            package: format!("com.v.{name}"),
            name: name.to_string(),
            vendors: vec!["vivo".to_string()],
            roms: vec![],
            tier,
            never_touch: false,
            description: description.to_string(),
            sources: vec![],
            elder: false,
            category: String::new(),
        }
    }

    #[test]
    fn junk_descriptions_are_promoted_with_the_right_category() {
        let cases = [
            ("广告组件，展示开屏与横幅广告", "ads"),
            ("向桌面推送推广和精选内容", "promo"),
            ("聚合资讯信息流", "feed"),
            ("为厂商采集数据上报与埋点", "data"),
            ("内置 third-party analytics sdk", "data"),
        ];
        for (description, want) in cases {
            let p = pkg("", description, Tier::Caution);
            assert_eq!(candidate(&p), Some(want), "描述：{description}");
        }
    }

    #[test]
    fn ordinary_utilities_and_blocked_entries_stay_out() {
        // safe 的普通系统工具：描述里没有推广词，不进
        assert_eq!(
            candidate(&pkg("云服务", "vivo 云服务，备份与查找手机", Tier::Safe)),
            None
        );
        assert_eq!(
            candidate(&pkg("人脸解锁", "用于人脸解锁", Tier::Caution)),
            None
        );
        // 红线：never_touch 和 danger 永远不进简易模式
        let mut p = pkg("顽固组件", "带广告的底层组件", Tier::Danger);
        assert_eq!(candidate(&p), None);
        p.tier = Tier::Caution;
        p.never_touch = true;
        assert_eq!(candidate(&p), None);
        // 没翻好的（英文名 / 截断名）不进
        assert_eq!(
            candidate(&pkg("Some English name", "广告组件", Tier::Safe)),
            None
        );
        let mut trunc = pkg("截断名", "带广告推荐", Tier::Safe);
        trunc.name = "很长的英文名被截断成省略号…".to_string();
        assert_eq!(candidate(&trunc), None);
    }

    #[test]
    fn promotion_is_additive_and_idempotent() {
        // 已是 elder 的条目原样跳过（不会重复加 sources）
        let mut p = pkg("已核对", "广告组件", Tier::Safe);
        p.elder = true;
        assert_eq!(candidate(&p), None);
    }
}

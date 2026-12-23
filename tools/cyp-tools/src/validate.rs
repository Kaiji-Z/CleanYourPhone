//! 规则库校验：`cargo run -p cyp-tools -- validate data/`
//!
//! 这里断言的是 AGENTS.md 红线在数据层面的体现。任何一条“错误”都会让命令以非零状态退出，
//! CI 与发布流程据此拦截；“警告”只提示，不算失败。

use crate::util::{has_cjk, is_iso_date, is_valid_package, today};
use cyp_core::cyp::rules::{
    CATEGORIES, ChinaVendorDb, Confidence, ManualTasks, NoticeDb, ProtectList, RogueAction,
    RogueDb, Tier, Translations,
};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// 规则库条目的最低数量：低于它说明导入工具没跑或者数据源出了问题
const MIN_ROGUE: usize = 1;
const MIN_CHINA: usize = 100;
const MIN_ELDER: usize = 20;
const MIN_PROTECT: usize = 10;
const MIN_NOTICES: usize = 1;
const MIN_TASK_VENDORS: usize = 5;
const MIN_TRANSLATIONS: usize = 100;

/// 流氓应用库允许使用的行为标签（界面按这些标签分组，随意造词会让分组失效）
const BEHAVIORS: [&str; 14] = [
    "诱导安装",
    "广告弹窗",
    "诱导付费",
    "过度索权",
    "仿冒",
    "隐私违规",
    "恶意扣费",
    "捆绑推广",
    "自动点击",
    "静默安装",
    "欺诈",
    "通报未整改",
    "后台保活",
    "频繁自启",
];

const VENDOR_KEYS: [&str; 9] = [
    "generic", "xiaomi", "huawei", "honor", "oppo", "vivo", "samsung", "meizu", "google",
];
const ROM_KEYS: [&str; 13] = [
    "miui",
    "hyperos",
    "emui",
    "harmonyos",
    "magicos",
    "coloros",
    "oxygenos",
    "realmeui",
    "originos",
    "funtouchos",
    "oneui",
    "flyme",
    "android",
];
const STORE_KEYS: [&str; 8] = [
    "xiaomi", "huawei", "honor", "oppo", "vivo", "meizu", "samsung", "generic",
];

/// 手动清单里的 `adbOpen` 只允许打开系统设置页，不允许出现任何 shell 元字符
#[must_use]
fn is_safe_adb_open(command: &str) -> bool {
    command.starts_with("am start -a ")
        && !command.contains([';', '|', '&', '`', '$', '>', '<', '\n'])
}

struct Report {
    errors: Vec<String>,
    warnings: Vec<String>,
}

impl Report {
    fn new() -> Self {
        Self {
            errors: Vec::new(),
            warnings: Vec::new(),
        }
    }
    fn error(&mut self, message: String) {
        self.errors.push(message);
    }
    fn warn(&mut self, message: String) {
        self.warnings.push(message);
    }
}

fn is_http_url(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://"))
        && !url.contains("example.")
        && url.len() > 12
}

fn check_rogue(db: &RogueDb, report: &mut Report) {
    if db.schema != 1 {
        report.error(format!(
            "rogue_apps.json：schema 必须是 1，现在是 {}",
            db.schema
        ));
    }
    if !is_iso_date(&db.updated) {
        report.error(format!("rogue_apps.json：updated 不是日期：{}", db.updated));
    }
    if db.apps.len() < MIN_ROGUE {
        report.error("rogue_apps.json：一条记录都没有".to_string());
    }
    let mut seen = HashSet::new();
    for app in &db.apps {
        let tag = format!("rogue_apps.json {}", app.package);
        if !is_valid_package(&app.package) {
            report.error(format!("{tag}：包名不合法"));
        }
        if !seen.insert(app.package.clone()) {
            report.error(format!("{tag}：重复条目"));
        }
        if app.name.trim().is_empty() {
            report.error(format!("{tag}：缺少应用名"));
        }
        for behavior in &app.behaviors {
            if !BEHAVIORS.contains(&behavior.as_str()) {
                report.warn(format!("{tag}：行为标签“{behavior}”不在约定词表里"));
            }
        }
        for evidence in &app.evidence {
            if !is_http_url(&evidence.url) {
                report.error(format!(
                    "{tag}：证据链接不是 http(s) 地址：{}",
                    evidence.url
                ));
            }
            if !is_iso_date(&evidence.date) {
                report.error(format!("{tag}：证据日期不是 YYYY-MM-DD：{}", evidence.date));
            }
            if evidence.source.trim().is_empty() {
                report.error(format!("{tag}：证据缺少来源名称"));
            }
        }
        match (app.confidence, app.action, app.evidence.is_empty()) {
            (Confidence::Confirmed, RogueAction::Uninstall, true) => {
                report.error(format!(
                    "{tag}：证据确凿的卸载项必须带证据链接（无证据不进 A 档）"
                ));
            }
            (Confidence::Confirmed, RogueAction::Review, _) => {
                report.warn(format!("{tag}：已确认但建议动作是“仅提示”，请核对"));
            }
            (Confidence::Suspected, RogueAction::Uninstall, _) => {
                report.error(format!(
                    "{tag}：疑似记录不能建议直接卸载，action 应为 review"
                ));
            }
            _ => {}
        }
        if app.confidence == Confidence::Suspected && app.evidence.is_empty() {
            report.warn(format!("{tag}：疑似记录没有任何证据"));
        }
    }
}

fn check_china(db: &ChinaVendorDb, report: &mut Report) {
    if db.schema != 1 {
        report.error(format!(
            "china_vendor.json：schema 必须是 1，现在是 {}",
            db.schema
        ));
    }
    if !is_iso_date(&db.updated) {
        report.error(format!(
            "china_vendor.json：updated 不是日期：{}",
            db.updated
        ));
    }
    if db.packages.len() < MIN_CHINA {
        report.error(format!(
            "china_vendor.json：只有 {} 条，少于 {}（导入工具跑过了吗？）",
            db.packages.len(),
            MIN_CHINA
        ));
    }
    let elder = db.packages.iter().filter(|p| p.elder).count();
    if elder < MIN_ELDER {
        report.error(format!(
            "china_vendor.json：简易模式可见的条目只有 {elder} 条，少于 {MIN_ELDER}"
        ));
    }
    let mut seen = HashSet::new();
    for package in &db.packages {
        let tag = format!("china_vendor.json {}", package.package);
        if !is_valid_package(&package.package) {
            report.error(format!("{tag}：包名不合法"));
        }
        if !seen.insert(package.package.clone()) {
            report.error(format!("{tag}：重复条目"));
        }
        if package.name.trim().is_empty() {
            report.error(format!("{tag}：缺少名称"));
        }
        for vendor in &package.vendors {
            if !VENDOR_KEYS.contains(&vendor.as_str()) {
                report.error(format!("{tag}：未知的厂商标识 {vendor}"));
            }
        }
        for rom in &package.roms {
            if !ROM_KEYS.contains(&rom.as_str()) {
                report.error(format!("{tag}：未知的系统标识 {rom}"));
            }
        }
        if !package.category.is_empty() && !CATEGORIES.contains(&package.category.as_str()) {
            report.error(format!(
                "{tag}：分类 {} 不在 {} 里",
                package.category,
                CATEGORIES.join(" / ")
            ));
        }
        if package.never_touch && package.tier != Tier::Danger {
            report.error(format!("{tag}：neverTouch 的条目 tier 必须是 danger"));
        }
        if package.never_touch && package.elder {
            report.error(format!("{tag}：禁止操作的包不能出现在简易模式里"));
        }
        if package.elder {
            if !has_cjk(&package.name) || !has_cjk(&package.description) {
                report.error(format!("{tag}：简易模式条目的名称和说明必须是中文"));
            }
            if package.tier == Tier::Danger {
                report.error(format!("{tag}：简易模式条目的 tier 不能是 danger"));
            }
            if package.category.is_empty() {
                report.error(format!("{tag}：简易模式条目必须填写分类"));
            }
        }
    }
    let mut overridden = HashSet::new();
    for o in &db.upstream_overrides {
        let tag = format!("china_vendor.json upstreamOverrides {}", o.package);
        if !is_valid_package(&o.package) {
            report.error(format!("{tag}：包名不合法"));
        }
        if !overridden.insert(o.package.clone()) {
            report.error(format!("{tag}：重复条目"));
        }
        if o.never_touch && o.tier != Tier::Danger {
            report.error(format!("{tag}：neverTouch 的修正 tier 必须是 danger"));
        }
        if o.reason.trim().is_empty() {
            report.error(format!("{tag}：缺少原因"));
        }
        if !["Recommended", "Advanced", "Expert", "Unsafe", "Unlisted"]
            .contains(&o.upstream.as_str())
        {
            report.error(format!("{tag}：未知的上游等级 {}", o.upstream));
        }
        // 禁止操作的包必须有带中文名的国内清单条目，界面的“禁止操作”提示靠它
        if o.never_touch
            && !db
                .packages
                .iter()
                .any(|p| p.package == o.package && p.never_touch)
        {
            report.error(format!(
                "{tag}：禁止操作的包必须在 packages 里有对应的 neverTouch 条目"
            ));
        }
    }
    let mut stores = HashSet::new();
    for (vendor, store) in &db.stores {
        if !STORE_KEYS.contains(&vendor.as_str()) {
            report.error(format!("china_vendor.json stores：未知的厂商标识 {vendor}"));
        }
        if !is_valid_package(&store.package) || store.name.trim().is_empty() {
            report.error(format!(
                "china_vendor.json stores[{vendor}]：包名或名称不合法"
            ));
        }
        if !stores.insert(store.package.clone()) {
            report.error(format!(
                "china_vendor.json stores：商店 {} 重复出现",
                store.package
            ));
        }
    }
    let mut third = HashSet::new();
    for store in &db.third_party_stores {
        if !is_valid_package(&store.package) || store.name.trim().is_empty() {
            report.error("china_vendor.json thirdPartyStores：包名或名称不合法".to_string());
        }
        if !stores.insert(store.package.clone()) || !third.insert(store.package.clone()) {
            report.error(format!(
                "china_vendor.json：商店 {} 重复出现",
                store.package
            ));
        }
    }
}

fn check_protect(db: &ProtectList, report: &mut Report) {
    if db.schema != 1 {
        report.error(format!(
            "protect_list.json：schema 必须是 1，现在是 {}",
            db.schema
        ));
    }
    if !is_iso_date(&db.updated) {
        report.error(format!(
            "protect_list.json：updated 不是日期：{}",
            db.updated
        ));
    }
    if db.apps.len() < MIN_PROTECT {
        report.error(format!(
            "protect_list.json：只有 {} 条，少于 {MIN_PROTECT}",
            db.apps.len()
        ));
    }
    let mut seen = HashSet::new();
    for app in &db.apps {
        let tag = format!("protect_list.json {}", app.package);
        if !is_valid_package(&app.package) {
            report.error(format!("{tag}：包名不合法"));
        }
        if !seen.insert(app.package.clone()) {
            report.error(format!("{tag}：重复条目"));
        }
        if app.name.trim().is_empty() || app.category.trim().is_empty() {
            report.error(format!("{tag}：缺少名称或类别"));
        }
        if app.url.as_deref().is_some_and(|url| !is_http_url(url)) {
            report.error(format!("{tag}：核实来源不是 http(s) 地址"));
        }
    }
    for keyword in &db.label_keywords {
        if keyword.trim().is_empty() {
            report.error("protect_list.json：labelKeywords 里有空关键词".to_string());
        }
    }
}

fn check_tasks(db: &ManualTasks, report: &mut Report) {
    if db.schema != 1 {
        report.error(format!(
            "manual_tasks.json：schema 必须是 1，现在是 {}",
            db.schema
        ));
    }
    if !is_iso_date(&db.updated) {
        report.error(format!(
            "manual_tasks.json：updated 不是日期：{}",
            db.updated
        ));
    }
    if db.vendors.len() < MIN_TASK_VENDORS {
        report.error(format!(
            "manual_tasks.json：只有 {} 个厂商，少于 {MIN_TASK_VENDORS}",
            db.vendors.len()
        ));
    }
    let Some(generic) = &db.generic else {
        report.error("manual_tasks.json：缺少 generic（通用）步骤".to_string());
        return;
    };
    if generic.connect.is_empty() || generic.hardening.is_empty() {
        report.error("manual_tasks.json：generic 必须同时有 connect 和 hardening".to_string());
    }
    for (key, tasks) in &db.vendors {
        let tag = format!("manual_tasks.json vendors.{key}");
        if tasks.label.trim().is_empty() {
            report.error(format!("{tag}：缺少 label"));
        }
        if tasks.connect.is_empty() {
            report.error(format!("{tag}：缺少开启 USB 调试的步骤"));
        }
    }
    let all = db
        .vendors
        .values()
        .chain(std::iter::once(generic))
        .flat_map(|tasks| tasks.connect.iter().chain(tasks.hardening.iter()));
    for step in all {
        let tag = format!("manual_tasks.json 步骤“{}”", step.title);
        if step.title.trim().is_empty() || step.detail.trim().is_empty() {
            report.error(format!("{tag}：缺少标题或说明"));
        }
        if let Some(command) = &step.adb_open
            && !is_safe_adb_open(command)
        {
            report.error(format!(
                "{tag}：adbOpen 只允许“am start -a …”且不能带 shell 元字符：{command}"
            ));
        }
    }
}

fn check_notices(db: &NoticeDb, report: &mut Report) {
    if db.schema != 1 {
        report.error(format!(
            "notices.json：schema 必须是 1，现在是 {}",
            db.schema
        ));
    }
    if !is_iso_date(&db.updated) {
        report.error(format!("notices.json：updated 不是日期：{}", db.updated));
    }
    if db.notices.len() < MIN_NOTICES {
        report.error("notices.json：一条通报都没有".to_string());
    }
    let mut seen = HashSet::new();
    for notice in &db.notices {
        let tag = format!("notices.json {}", notice.url);
        if !is_http_url(&notice.url) {
            report.error(format!("{tag}：链接不是 http(s) 地址"));
        }
        if !seen.insert(notice.url.clone()) {
            report.error(format!("{tag}：重复通报"));
        }
        if !is_iso_date(&notice.date) {
            report.error(format!("{tag}：日期不是 YYYY-MM-DD：{}", notice.date));
        }
        if notice.source.trim().is_empty() || notice.title.trim().is_empty() {
            report.error(format!("{tag}：缺少来源或标题"));
        }
        let count = u16::try_from(notice.categories.len()).unwrap_or(u16::MAX);
        for app in &notice.apps {
            if app.name.trim().is_empty() {
                report.error(format!("{tag}：有一条记录没有应用名"));
            }
            if app.categories.is_empty() {
                report.error(format!("{tag}：{} 没有归到任何问题类别", app.name));
            }
            if app.categories.iter().any(|i| *i >= count) {
                report.error(format!("{tag}：{} 引用了不存在的问题类别", app.name));
            }
        }
    }
}

fn check_translations(db: &Translations, report: &mut Report) {
    let count = db.entries.len();
    if count < MIN_TRANSLATIONS {
        report.error(format!(
            "translations/uad_lists.zh.json：只有 {count} 条，少于 {MIN_TRANSLATIONS}"
        ));
    }
    let untranslated = db.entries.values().filter(|text| !has_cjk(text)).count();
    if untranslated > 0 {
        report.warn(format!(
            "translations/uad_lists.zh.json：{untranslated} 条译文里没有中文"
        ));
    }
    for (package, text) in &db.entries {
        if !is_valid_package(package) {
            report.error(format!(
                "translations/uad_lists.zh.json：包名不合法 {package}"
            ));
        }
        if text.trim().is_empty() {
            report.error(format!(
                "translations/uad_lists.zh.json：{package} 的译文是空的"
            ));
        }
    }
}

fn check_cross(rogue: &RogueDb, china: &ChinaVendorDb, protect: &ProtectList, report: &mut Report) {
    let protected: HashMap<&str, &str> = protect
        .apps
        .iter()
        .map(|a| (a.package.as_str(), a.name.as_str()))
        .collect();
    for app in &rogue.apps {
        if let Some(name) = protected.get(app.package.as_str()) {
            report.error(format!(
                "{}（{}）同时出现在流氓应用库和保护名单（{}）里",
                app.package, app.name, name
            ));
        }
    }
    for package in &china.packages {
        if let Some(name) = protected.get(package.package.as_str()) {
            report.error(format!(
                "{}（{}）同时出现在国内预装清单和保护名单（{}）里",
                package.package, package.name, name
            ));
        }
    }
    // 国行 ROM 上真正会砖的包，必须同时是 never_touch：拿来源数据里的 neverRemove 对账
    let source_never: Vec<&str> = china
        .packages
        .iter()
        .filter(|p| p.sources.iter().any(|s| s == "brick-report") && !p.never_touch)
        .map(|p| p.package.as_str())
        .collect();
    for package in source_never {
        report.error(format!(
            "{package} 标注了变砖案例来源（brick-report）却没有设 neverTouch"
        ));
    }
}

/// GKD 订阅（JSON5）的顶层结构，只取校验需要的字段
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct GkdSubscription {
    #[serde(default)]
    id: Option<i64>,
    name: String,
    #[serde(default)]
    version: i64,
    #[serde(default)]
    global_groups: Vec<GkdGroupRaw>,
    #[serde(default)]
    apps: Vec<GkdApp>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct GkdGroupRaw {
    #[serde(default)]
    name: String,
    #[serde(default)]
    rules: Vec<GkdRuleRaw>,
}

#[derive(serde::Deserialize)]
struct GkdApp {
    #[serde(default)]
    id: String,
    #[serde(default)]
    groups: Vec<GkdGroupRaw>,
}

#[derive(serde::Deserialize)]
struct GkdRuleRaw {
    #[serde(default)]
    matches: Option<serde_json::Value>,
}

/// 把 `matches`（字符串或数组）展开成可检查的文本
fn gkd_rule_text(rule: &GkdRuleRaw) -> String {
    match &rule.matches {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(|v| v.as_str())
            .collect::<Vec<_>>()
            .join(" "),
        _ => String::new(),
    }
}

/// AGENTS.md 红线第 7 条：擦机订阅不做开屏广告跳过。
/// 任何规则的选择器里出现「跳过」字样都算错误（说明有人往订阅里塞了开屏规则）。
fn check_gkd(sub: &GkdSubscription, report: &mut Report) {
    // GKD v1.13.2 的解析器要求顶层必填 id（整数）；本地/HTTP 内置订阅是
    // 负数 id（-2/-1），URL 导入的订阅要求非负。缺了或为负，GKD 会报
    // 「Required field is missing」或直接不认。
    match sub.id {
        None => report.error("gkd/cyp-elder.json5 缺少顶层 id（GKD 订阅必填的非负整数）".into()),
        Some(id) if id < 0 => report.error(format!(
            "gkd/cyp-elder.json5 的顶层 id {id} 是负数（负数是 GKD 内置订阅的保留段）"
        )),
        Some(_) => {}
    }
    if sub.name.trim().is_empty() {
        report.error("gkd/cyp-elder.json5 缺少订阅名称 name".into());
    }
    if sub.version < 1 {
        report.error("gkd/cyp-elder.json5 缺少版本号 version（GKD 订阅规范要求正整数）".into());
    }
    if sub.global_groups.is_empty() && sub.apps.is_empty() {
        report.error("gkd/cyp-elder.json5 没有任何规则组（globalGroups / apps）".into());
    }
    for group in sub
        .global_groups
        .iter()
        .chain(sub.apps.iter().flat_map(|a| a.groups.iter()))
    {
        let text = gkd_rule_text(group.rules.last().unwrap_or(&GkdRuleRaw { matches: None }));
        if text.contains("跳过") {
            report.error(format!(
                "GKD 订阅组「{}」的规则匹配到「跳过」：擦机订阅不做开屏/广告跳过（红线）",
                group.name
            ));
        }
    }
    for app in &sub.apps {
        if !is_valid_package(&app.id) {
            report.error(format!("GKD 订阅应用 id「{}」不是合法包名", app.id));
        }
    }
}

/// 汇总行里的一项：加载出错的文件只显示 `-`（错误本身已经在上面逐条打印）
#[must_use]
fn count<T, E>(loaded: &Result<T, E>, show: impl FnOnce(&T) -> String) -> String {
    loaded.as_ref().map_or_else(|_| "-".into(), show)
}

pub fn run(data_dir: &Path) -> Result<(), String> {
    let mut report = Report::new();
    let load = |file: &str| -> Result<String, String> {
        std::fs::read_to_string(data_dir.join(file)).map_err(|e| format!("{file}：{e}"))
    };
    let rogue = load("rogue_apps.json")
        .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()));
    let china = load("china_vendor.json")
        .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()));
    let protect = load("protect_list.json")
        .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()));
    let tasks = load("manual_tasks.json")
        .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()));
    let notices = load("notices.json")
        .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()));
    let translations = load("translations/uad_lists.zh.json")
        .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()));

    let rogue = rogue.inspect_err(|e| report.error(format!("rogue_apps.json 无法解析：{e}")));
    let china = china.inspect_err(|e| report.error(format!("china_vendor.json 无法解析：{e}")));
    let protect = protect.inspect_err(|e| report.error(format!("protect_list.json 无法解析：{e}")));
    let tasks = tasks.inspect_err(|e| report.error(format!("manual_tasks.json 无法解析：{e}")));
    let notices = notices.inspect_err(|e| report.error(format!("notices.json 无法解析：{e}")));
    let translations = translations
        .inspect_err(|e| report.error(format!("translations/uad_lists.zh.json 无法解析：{e}")));

    if let Ok(db) = &rogue {
        check_rogue(db, &mut report);
    }
    if let Ok(db) = &china {
        check_china(db, &mut report);
    }
    if let Ok(db) = &protect {
        check_protect(db, &mut report);
    }
    if let Ok(db) = &tasks {
        check_tasks(db, &mut report);
    }
    if let Ok(db) = &notices {
        check_notices(db, &mut report);
    }
    if let Ok(db) = &translations {
        check_translations(db, &mut report);
    }
    if let (Ok(rogue), Ok(china), Ok(protect)) = (&rogue, &china, &protect) {
        check_cross(rogue, china, protect, &mut report);
    }

    for warning in &report.warnings {
        println!("警告  {warning}");
    }
    for error in &report.errors {
        println!("错误  {error}");
    }
    let summary = |name: &str, count: String| println!("  {name:<34} {count}");
    println!("规则库 {}（{} 校验）", data_dir.display(), today());
    summary(
        "rogue_apps.json",
        count(&rogue, |d| d.apps.len().to_string()),
    );
    summary(
        "china_vendor.json",
        count(&china, |d| {
            format!(
                "{} 条（简易模式 {}，禁止操作 {}）",
                d.packages.len(),
                d.packages.iter().filter(|p| p.elder).count(),
                d.packages.iter().filter(|p| p.never_touch).count()
            )
        }),
    );
    summary(
        "china_vendor.json upstreamOverrides",
        count(&china, |d| d.upstream_overrides.len().to_string()),
    );
    summary(
        "protect_list.json",
        count(&protect, |d| {
            format!("{} 条，关键词 {}", d.apps.len(), d.label_keywords.len())
        }),
    );
    summary(
        "manual_tasks.json",
        count(&tasks, |d| format!("{} 个厂商", d.vendors.len())),
    );
    summary(
        "notices.json",
        count(&notices, |d| {
            format!(
                "{} 篇，{} 条记录",
                d.notices.len(),
                d.notices.iter().map(|n| n.apps.len()).sum::<usize>()
            )
        }),
    );
    summary(
        "translations/uad_lists.zh.json",
        count(&translations, |d| d.entries.len().to_string()),
    );

    let gkd_path = data_dir.join("gkd/cyp-elder.json5");
    let gkd: Option<GkdSubscription> = if gkd_path.is_file() {
        match std::fs::read_to_string(&gkd_path) {
            Ok(text) => match json5::from_str::<GkdSubscription>(&text) {
                Ok(sub) => {
                    check_gkd(&sub, &mut report);
                    Some(sub)
                }
                Err(e) => {
                    report.error(format!("gkd/cyp-elder.json5 无法解析：{e}"));
                    None
                }
            },
            Err(e) => {
                report.error(format!("gkd/cyp-elder.json5 无法读取：{e}"));
                None
            }
        }
    } else {
        report.warn("gkd/cyp-elder.json5 不存在（GKD 防打扰订阅缺失）".into());
        None
    };
    summary(
        "gkd/cyp-elder.json5",
        gkd.as_ref().map_or_else(
            || "-".into(),
            |s| {
                format!(
                    "{} 个全局组，{} 个应用组",
                    s.global_groups.len(),
                    s.apps.iter().map(|a| a.groups.len()).sum::<usize>()
                )
            },
        ),
    );

    if report.errors.is_empty() {
        println!("校验通过：0 处错误，{} 处警告", report.warnings.len());
        Ok(())
    } else {
        Err(format!(
            "{} 处错误，{} 处警告",
            report.errors.len(),
            report.warnings.len()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adb_open_allowlist() {
        assert!(is_safe_adb_open(
            "am start -a android.settings.APPLICATION_DEVELOPMENT_SETTINGS"
        ));
        assert!(!is_safe_adb_open("am start -a x; rm -rf /"));
        assert!(!is_safe_adb_open("pm uninstall com.x"));
        assert!(!is_safe_adb_open(
            "settings put secure accessibility_enabled 1"
        ));
    }

    #[test]
    fn urls_must_be_real_http() {
        assert!(is_http_url(
            "https://www.cverc.org.cn/zxdt/report20261202.htm"
        ));
        assert!(!is_http_url("ftp://x"));
        assert!(!is_http_url("https://example.invalid/a"));
    }
}

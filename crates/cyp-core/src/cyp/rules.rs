//! `CleanYourPhone` 自有的规则库：上游 `uad_lists.json` 之外的全部数据。
//!
//! 每类数据是一个 JSON 文件，编译时内嵌一份作为兜底，运行时可从网络刷新并缓存到
//! [`CACHE_DIR`]`/data/`。所有文件都遵守同一个约定：`schema` 是格式版本，`updated` 是最后更新日期。

use crate::CACHE_DIR;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, RwLock};

// ---------------------------------------------------------------- 流氓应用库

/// `data/rogue_apps.json`
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct RogueDb {
    pub schema: u32,
    pub updated: String,
    #[serde(default)]
    pub apps: Vec<RogueApp>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RogueApp {
    /// Android 包名
    pub package: String,
    /// 应用名
    pub name: String,
    #[serde(default)]
    pub developer: Option<String>,
    /// 行为标签，例如 `诱导安装`、`广告弹窗`、`诱导付费`、`过度索权`、`仿冒`、`隐私违规`
    #[serde(default)]
    pub behaviors: Vec<String>,
    /// 证据。`confirmed` 的条目至少要有一条
    #[serde(default)]
    pub evidence: Vec<Evidence>,
    pub confidence: Confidence,
    pub action: RogueAction,
    #[serde(default)]
    pub notes: Option<String>,
}

/// 证据确凿的条目才会进入默认清理项。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Confirmed,
    Suspected,
}

/// 建议动作：`uninstall` 卸载，`review` 仅提示、由用户决定。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RogueAction {
    Uninstall,
    Review,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Evidence {
    /// 来源名称，例如 `CVERC`、`工信部`、`CVERC通报`
    pub source: String,
    /// 日期 `YYYY-MM-DD`
    pub date: String,
    pub url: String,
    #[serde(default)]
    pub note: Option<String>,
}

// ---------------------------------------------------------------- 国内预装清单

/// `data/china_vendor.json`
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct ChinaVendorDb {
    pub schema: u32,
    pub updated: String,
    /// 来源标识 → 说明/链接
    #[serde(default)]
    pub sources: HashMap<String, String>,
    #[serde(default)]
    pub packages: Vec<ChinaPackage>,
    /// 对上游清单建议等级的修正（主要是把国行 ROM 上的 Recommended 降级）
    #[serde(default, rename = "upstreamOverrides")]
    pub upstream_overrides: Vec<UpstreamOverride>,
    /// 各厂商自带的应用商店：厂商 key → 商店。从这些商店装的应用算“来源可信”
    #[serde(default)]
    pub stores: HashMap<String, AppStore>,
    /// 第三方分发平台（应用宝、360 手机助手、PP 助手……）。从这些渠道装的列入待确认
    #[serde(default, rename = "thirdPartyStores")]
    pub third_party_stores: Vec<AppStore>,
}

/// 一个应用分发渠道
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AppStore {
    /// 分发渠道自己的包名（即 `pm -i` 看到的 installer）
    pub package: String,
    pub name: String,
}

/// 简易模式体检项允许使用的分类
pub const CATEGORIES: [&str; 6] = ["ads", "data", "feed", "bloat", "promo", "other"];

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ChinaPackage {
    pub package: String,
    /// 中文名
    pub name: String,
    /// 适用的厂商，见 [`crate::cyp::device_info::Vendor::key`]；`generic` 表示通用
    #[serde(default)]
    pub vendors: Vec<String>,
    /// 适用的系统，例如 `miui`、`hyperos`、`emui`、`harmonyos`、`coloros`；为空表示不限
    #[serde(default)]
    pub roms: Vec<String>,
    pub tier: Tier,
    #[serde(default, rename = "neverTouch")]
    pub never_touch: bool,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub sources: Vec<String>,
    /// 进入简易模式的体检结果。只有人工核对过中文名和说明的条目才设为 `true`
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub elder: bool,
    /// 分类，取值见 [`CATEGORIES`]；为空表示 `other`
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub category: String,
}

/// 国内 ROM 上的风险分级：`safe` 默认处理，`caution` 列出待确认，`danger` 仅高级模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Safe,
    Caution,
    Danger,
}

impl Tier {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Safe => "safe",
            Self::Caution => "caution",
            Self::Danger => "danger",
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct UpstreamOverride {
    pub package: String,
    /// 上游 `uad_lists.json` 里的等级，仅作记录
    pub upstream: String,
    pub tier: Tier,
    #[serde(default, rename = "neverTouch")]
    pub never_touch: bool,
    pub reason: String,
}

/// 预装组件分类的中文名（简易模式按它分组、写进标题）
#[must_use]
pub fn category_label(category: &str) -> &'static str {
    match category {
        "ads" => "广告组件",
        "data" => "数据上报",
        "feed" => "信息流内容",
        "bloat" => "用不到的预装应用",
        "promo" => "推广推荐",
        _ => "其它预装",
    }
}

// ---------------------------------------------------------------- 保护名单

/// `data/protect_list.json`
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct ProtectList {
    pub schema: u32,
    pub updated: String,
    #[serde(default)]
    pub apps: Vec<ProtectedApp>,
    /// 应用名包含这些关键词时也按保护处理（银行、医院、政务等）
    #[serde(default, rename = "labelKeywords")]
    pub label_keywords: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ProtectedApp {
    pub package: String,
    pub name: String,
    /// 类别：通讯 / 支付 / 银行 / 政务 / 出行 / 医疗 / 运营商 / 工具 / 其他
    pub category: String,
    /// 包名的核实来源（应用商店页面等）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

// ---------------------------------------------------------------- 手动清单

/// `data/manual_tasks.json`
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct ManualTasks {
    pub schema: u32,
    pub updated: String,
    pub vendors: HashMap<String, VendorTasks>,
    #[serde(default)]
    pub generic: Option<VendorTasks>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct VendorTasks {
    pub label: String,
    /// 开启 USB 调试的步骤
    #[serde(default)]
    pub connect: Vec<ManualStep>,
    #[serde(default)]
    pub drivers: Option<String>,
    /// 无法自动完成的加固项
    #[serde(default)]
    pub hardening: Vec<ManualStep>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct ManualStep {
    #[serde(default)]
    pub id: String,
    pub title: String,
    pub detail: String,
    /// 设置路径，例如 `设置 → 我的设备 → 全部参数`
    #[serde(default)]
    pub path: Option<String>,
    /// 可选：用 `adb shell` 打开对应页面的命令
    #[serde(default, rename = "adbOpen")]
    pub adb_open: Option<String>,
}

// ---------------------------------------------------------------- 官方通报

/// `data/notices.json`
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct NoticeDb {
    pub schema: u32,
    pub updated: String,
    #[serde(default)]
    pub notices: Vec<Notice>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Notice {
    /// `CVERC`、`工信部` 等
    pub source: String,
    pub title: String,
    pub date: String,
    pub url: String,
    /// 本通报涉及的问题类别全文
    #[serde(default)]
    pub categories: Vec<String>,
    pub apps: Vec<NoticeApp>,
}

/// 通报里的一条记录。官方通报只公布应用名、版本和渠道，不公布包名，
/// 所以只能按「名称 + 版本」匹配；匹配到的结果只进 B 档。
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct NoticeApp {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// 在 [`Notice::categories`] 里的下标
    #[serde(default)]
    pub categories: Vec<u16>,
}

impl Notice {
    /// 某条记录对应的问题类别全文
    #[must_use]
    pub fn category_names(&self, app: &NoticeApp) -> Vec<&str> {
        app.categories
            .iter()
            .filter_map(|i| self.categories.get(usize::from(*i)).map(String::as_str))
            .collect()
    }
}

// ---------------------------------------------------------------- 上游说明的中文翻译

/// `data/translations/uad_lists.zh.json`：包名 → 中文说明
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Translations {
    #[serde(default, rename = "_meta")]
    pub meta: Option<serde_json::Value>,
    #[serde(flatten)]
    pub entries: HashMap<String, String>,
}

// ---------------------------------------------------------------- 装载

/// 全部规则库
#[derive(Debug, Clone, Default)]
pub struct Rules {
    pub rogue: RogueDb,
    pub china: ChinaVendorDb,
    pub protect: ProtectList,
    pub tasks: ManualTasks,
    pub notices: NoticeDb,
    pub translations: Translations,
}

pub const DATA_FILES: [&str; 6] = [
    "rogue_apps.json",
    "china_vendor.json",
    "protect_list.json",
    "manual_tasks.json",
    "notices.json",
    "translations/uad_lists.zh.json",
];

const EMBEDDED_ROGUE: &str = include_str!("../../../../data/rogue_apps.json");
const EMBEDDED_CHINA: &str = include_str!("../../../../data/china_vendor.json");
const EMBEDDED_PROTECT: &str = include_str!("../../../../data/protect_list.json");
const EMBEDDED_TASKS: &str = include_str!("../../../../data/manual_tasks.json");
const EMBEDDED_NOTICES: &str = include_str!("../../../../data/notices.json");
const EMBEDDED_TRANSLATIONS: &str = include_str!("../../../../data/translations/uad_lists.zh.json");

static RULES: LazyLock<RwLock<Arc<Rules>>> = LazyLock::new(|| RwLock::new(Arc::new(Rules::load())));

/// 当前生效的规则库
#[must_use]
pub fn rules() -> Arc<Rules> {
    RULES
        .read()
        .map_or_else(|_| Arc::new(Rules::default()), |guard| Arc::clone(&guard))
}

/// 用重新装载的结果替换当前规则库（刷新数据后调用）
pub fn replace(new: Rules) {
    if let Ok(mut guard) = RULES.write() {
        *guard = Arc::new(new);
    }
}

/// 测试专用：在一份指定的规则库下运行，结束后恢复。
///
/// 规则库是全局的，而测试是并行跑的：换规则库的测试之间、以及换规则库与读取规则库的测试之间，
/// 都要持有同一把锁，否则会互相看到对方临时装进去的数据
#[cfg(test)]
pub(crate) fn with_rules<T>(state: Rules, body: impl FnOnce() -> T) -> T {
    with_lock(|| {
        let saved = rules();
        replace(state);
        let result = body();
        replace((*saved).clone());
        result
    })
}

/// 测试专用：读全局规则库期间持有测试锁
///
/// 这把锁不可重入：同一个线程里嵌套获取会永远等下去，而其它要用锁的测试全排在后面，
/// 整套测试一起卡死（真出过一次）。所以嵌套时当场报错，指出是谁嵌套了
#[cfg(test)]
pub(crate) fn with_lock<T>(body: impl FnOnce() -> T) -> T {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    thread_local! {
        static HELD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    /// 离开时（包括 panic 展开）清掉「本线程持有」的标记
    struct Marked;
    impl Drop for Marked {
        fn drop(&mut self) {
            HELD.with(|held| held.set(false));
        }
    }
    assert!(
        !HELD.with(|held| held.replace(true)),
        "rules::with_lock 不能嵌套：这个线程已经持有规则库的测试锁，再等只会永远卡住"
    );
    let marked = Marked;
    let guard = LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let result = body();
    // 先放锁，再清标记
    drop(guard);
    drop(marked);
    result
}

fn cache_dir() -> PathBuf {
    CACHE_DIR.join("data")
}

/// 读取一份规则文件：缓存目录里有一份能解析的就用它，否则用内嵌的
fn load_one<T: serde::de::DeserializeOwned>(embedded: &str, file: &str) -> Option<T> {
    let cached = cache_dir().join(file);
    if let Ok(text) = fs::read_to_string(&cached)
        && let Ok(value) = serde_json::from_str::<T>(&text)
    {
        return Some(value);
    }
    match serde_json::from_str(embedded) {
        Ok(value) => Some(value),
        Err(e) => {
            log::error!("内嵌规则文件 {file} 无法解析：{e}");
            None
        }
    }
}

/// 把一份规则文件写进缓存目录（内容已校验过能解析）
pub fn store_cached(file: &str, text: &str) -> Result<(), String> {
    let path = cache_dir().join(file);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(path, text).map_err(|e| e.to_string())
}

/// 把内嵌数据里的 `never_touch` 条目补回当前数据：已有的重新标成 `never_touch`，
/// 被删掉的整条加回来
fn raise_never_touch_floor(current: &mut ChinaVendorDb, floor: &ChinaVendorDb) {
    for kept in floor.packages.iter().filter(|package| package.never_touch) {
        match current
            .packages
            .iter_mut()
            .find(|package| package.package == kept.package)
        {
            Some(package) => package.never_touch = true,
            None => current.packages.push(kept.clone()),
        }
    }
    for kept in floor
        .upstream_overrides
        .iter()
        .filter(|entry| entry.never_touch)
    {
        match current
            .upstream_overrides
            .iter_mut()
            .find(|entry| entry.package == kept.package)
        {
            Some(entry) => entry.never_touch = true,
            None => current.upstream_overrides.push(kept.clone()),
        }
    }
}

/// 把内嵌数据里的保护名单补回当前数据：按包名去重，名称关键词取并集
fn raise_protect_floor(current: &mut ProtectList, floor: &ProtectList) {
    for kept in &floor.apps {
        if !current.apps.iter().any(|app| app.package == kept.package) {
            current.apps.push(kept.clone());
        }
    }
    for keyword in &floor.label_keywords {
        if !current.label_keywords.contains(keyword) {
            current.label_keywords.push(keyword.clone());
        }
    }
}

impl Rules {
    /// 从缓存与内嵌数据装载规则库
    #[must_use]
    pub fn load() -> Self {
        let rogue = load_one::<RogueDb>(EMBEDDED_ROGUE, DATA_FILES[0]).unwrap_or_default();
        let mut china =
            load_one::<ChinaVendorDb>(EMBEDDED_CHINA, DATA_FILES[1]).unwrap_or_default();
        let mut protect =
            load_one::<ProtectList>(EMBEDDED_PROTECT, DATA_FILES[2]).unwrap_or_default();
        let tasks = load_one::<ManualTasks>(EMBEDDED_TASKS, DATA_FILES[3]).unwrap_or_default();
        let notices = load_one::<NoticeDb>(EMBEDDED_NOTICES, DATA_FILES[4]).unwrap_or_default();
        let translations =
            load_one::<Translations>(EMBEDDED_TRANSLATIONS, DATA_FILES[5]).unwrap_or_default();

        // 红线 1、2 的底线写死在程序里。缓存里的规则库来自网络，内容可能残缺、也可能被动手脚：
        // 它只能比编译进去的这份更严，不能更松——否则一次残缺的更新就能让
        // 禁止操作名单、保护名单整个失效。想放宽某一条，只能发新版本
        if let Ok(floor) = serde_json::from_str::<ChinaVendorDb>(EMBEDDED_CHINA) {
            raise_never_touch_floor(&mut china, &floor);
        }
        if let Ok(floor) = serde_json::from_str::<ProtectList>(EMBEDDED_PROTECT) {
            raise_protect_floor(&mut protect, &floor);
        }

        Self {
            rogue,
            china,
            protect,
            tasks,
            notices,
            translations,
        }
    }

    // ------------------------------------------------------------ 流氓应用库

    /// 按包名查流氓应用库
    #[must_use]
    pub fn rogue(&self, package: &str) -> Option<&RogueApp> {
        self.rogue.apps.iter().find(|a| a.package == package)
    }

    /// 该应用是否应进入默认清理项：证据确凿且建议动作是卸载
    #[must_use]
    pub fn is_confirmed_rogue(&self, package: &str) -> bool {
        self.rogue(package).is_some_and(|r| {
            r.confidence == Confidence::Confirmed
                && r.action == RogueAction::Uninstall
                && !r.evidence.is_empty()
        })
    }

    // ------------------------------------------------------------ 保护名单

    /// 是否在保护名单里（按包名）
    #[must_use]
    pub fn is_protected(&self, package: &str) -> bool {
        self.protect.apps.iter().any(|a| a.package == package)
    }

    /// 应用名是否命中保护关键词
    #[must_use]
    pub fn label_is_protected(&self, label: &str) -> bool {
        self.protect
            .label_keywords
            .iter()
            .any(|k| !k.is_empty() && label.contains(k.as_str()))
    }

    /// 综合判断：包名或名称命中任一条即视为受保护，不出现在任何清理建议里
    #[must_use]
    pub fn is_protected_app(&self, package: &str, label: Option<&str>) -> bool {
        self.is_protected(package) || label.is_some_and(|l| self.label_is_protected(l))
    }

    // ------------------------------------------------------------ 国内预装清单

    /// 查国内预装清单（不考虑厂商，调用方再判断适用性）
    #[must_use]
    pub fn china_package(&self, package: &str) -> Option<&ChinaPackage> {
        self.china.packages.iter().find(|p| p.package == package)
    }

    /// 对上游等级的修正
    #[must_use]
    pub fn upstream_override(&self, package: &str) -> Option<&UpstreamOverride> {
        self.china
            .upstream_overrides
            .iter()
            .find(|o| o.package == package)
    }

    /// 所有带 `neverTouch` 标记的包名（含上游修正里的）
    #[must_use]
    pub fn never_touch_set(&self) -> HashSet<String> {
        let mut set: HashSet<String> = self
            .china
            .packages
            .iter()
            .filter(|p| p.never_touch)
            .map(|p| p.package.clone())
            .collect();
        set.extend(
            self.china
                .upstream_overrides
                .iter()
                .filter(|o| o.never_touch)
                .map(|o| o.package.clone()),
        );
        set
    }

    /// 该包是否被标记为“任何情况下都不动”
    #[must_use]
    pub fn is_never_touch(&self, package: &str) -> bool {
        self.china_package(package).is_some_and(|p| p.never_touch)
            || self
                .upstream_override(package)
                .is_some_and(|o| o.never_touch)
    }

    /// 上游清单里该包的中文说明（没有翻译则返回 `None`）
    #[must_use]
    pub fn translated_description(&self, package: &str) -> Option<&str> {
        self.translations.entries.get(package).map(String::as_str)
    }

    // ------------------------------------------------------------ 官方通报

    /// 按应用名查找官方通报记录（不看版本）
    #[must_use]
    pub fn notices_for_label(&self, label: &str) -> Vec<(&Notice, &NoticeApp)> {
        let key = normalize_label(label);
        if key.is_empty() {
            return vec![];
        }
        let mut hits = Vec::new();
        for notice in &self.notices.notices {
            for app in &notice.apps {
                if normalize_label(&app.name) == key {
                    hits.push((notice, app));
                }
            }
        }
        hits
    }

    /// 按「应用名 + 版本」查找官方通报记录。
    ///
    /// 官方通报针对的是某一个具体版本，应用更新后问题可能已经整改，所以只有
    /// 版本号（归一化后）一致才算命中；`version` 为 `None` 时退化为只比名称。
    #[must_use]
    pub fn notices_for(&self, label: &str, version: Option<&str>) -> Vec<(&Notice, &NoticeApp)> {
        self.notices_for_label(label)
            .into_iter()
            .filter(|(_, app)| match (version, app.version.as_deref()) {
                (Some(installed), Some(noticed)) => {
                    normalize_version(installed) == normalize_version(noticed)
                }
                (None, _) | (_, None) => true,
            })
            .collect()
    }

    /// 该安装来源是否为设备厂商自己的应用商店（或 Google Play）。
    /// 厂商识别不出来时，任何一家厂商的官方商店都算可信。
    #[must_use]
    pub fn is_trusted_installer(&self, installer: &str, vendor_key: &str) -> bool {
        installer == "com.android.vending"
            || self.china.stores.iter().any(|(vendor, store)| {
                store.package == installer && (*vendor == vendor_key || vendor_key == "generic")
            })
    }

    /// 第三方分发平台的名称（不是第三方渠道则返回 `None`）
    #[must_use]
    pub fn third_party_store(&self, installer: &str) -> Option<&AppStore> {
        self.china
            .third_party_stores
            .iter()
            .find(|s| s.package == installer)
    }
}

/// 版本号的归一化：去掉开头的 `v`/`V`、首尾空白，统一小写，用于与通报里的版本比对
#[must_use]
pub fn normalize_version(version: &str) -> String {
    version
        .trim()
        .trim_start_matches(['v', 'V'])
        .trim()
        .to_lowercase()
}

/// 应用名的归一化：去掉空白和常见标点，转小写，用于与通报名称比对
#[must_use]
pub fn normalize_label(label: &str) -> String {
    label
        .chars()
        .filter(|c| {
            !c.is_whitespace()
                && !matches!(
                    c,
                    '-' | '_'
                        | '—'
                        | '·'
                        | '•'
                        | '.'
                        | '。'
                        | '（'
                        | '）'
                        | '('
                        | ')'
                        | '【'
                        | '】'
                        | '《'
                        | '》'
                        | '!'
                        | '！'
                        | ':'
                        | '：'
                )
        })
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_rule_files_parse() {
        let rules = Rules::load();
        for app in &rules.rogue.apps {
            assert!(!app.package.is_empty(), "rogue entry without package");
            assert!(
                !app.name.is_empty(),
                "rogue entry without name: {}",
                app.package
            );
            assert!(
                app.confidence == Confidence::Suspected || !app.evidence.is_empty(),
                "confirmed rogue entry without evidence: {}",
                app.package
            );
            for ev in &app.evidence {
                assert!(ev.url.starts_with("http"), "evidence url: {}", ev.url);
            }
        }
        for p in &rules.china.packages {
            assert_ne!(p.package, "");
            assert!(
                !p.name.is_empty(),
                "china entry without name: {}",
                p.package
            );
        }
        for a in &rules.protect.apps {
            assert_ne!(a.package, "");
        }
        assert!(rules.china.schema >= 1);
        assert!(rules.rogue.schema >= 1);
        assert!(rules.protect.schema >= 1);
        assert!(rules.notices.schema >= 1);
    }

    #[test]
    fn never_touch_includes_overrides() {
        let mut rules = Rules::default();
        rules.china.packages = vec![ChinaPackage {
            package: "com.a.never".into(),
            name: "a".into(),
            vendors: vec![],
            roms: vec![],
            tier: Tier::Danger,
            never_touch: true,
            description: String::new(),
            sources: vec![],
            elder: false,
            category: String::new(),
        }];
        rules.china.upstream_overrides = vec![UpstreamOverride {
            package: "com.b.never".into(),
            upstream: "Recommended".into(),
            tier: Tier::Caution,
            never_touch: true,
            reason: "test".into(),
        }];
        assert!(rules.is_never_touch("com.a.never"));
        assert!(rules.is_never_touch("com.b.never"));
        assert!(!rules.is_never_touch("com.c.ok"));
        assert_eq!(rules.never_touch_set().len(), 2);
    }

    #[test]
    fn confirmed_rogue_requires_evidence_and_uninstall_action() {
        let evidence = vec![Evidence {
            source: "CVERC".into(),
            date: "2026-01-01".into(),
            url: "https://example.invalid/a".into(),
            note: None,
        }];
        let mut rules = Rules::default();
        rules.rogue.apps = vec![
            RogueApp {
                package: "com.x.bad".into(),
                name: "bad".into(),
                developer: None,
                behaviors: vec![],
                evidence: evidence.clone(),
                confidence: Confidence::Confirmed,
                action: RogueAction::Uninstall,
                notes: None,
            },
            RogueApp {
                package: "com.x.noev".into(),
                name: "noev".into(),
                developer: None,
                behaviors: vec![],
                evidence: vec![],
                confidence: Confidence::Confirmed,
                action: RogueAction::Uninstall,
                notes: None,
            },
            RogueApp {
                package: "com.x.review".into(),
                name: "review".into(),
                developer: None,
                behaviors: vec![],
                evidence,
                confidence: Confidence::Confirmed,
                action: RogueAction::Review,
                notes: None,
            },
        ];
        assert!(rules.is_confirmed_rogue("com.x.bad"));
        assert!(!rules.is_confirmed_rogue("com.x.noev"));
        assert!(!rules.is_confirmed_rogue("com.x.review"));
        assert!(!rules.is_confirmed_rogue("com.x.missing"));
    }

    #[test]
    fn protected_by_package_or_label_keyword() {
        let mut rules = Rules::default();
        rules.protect.apps = vec![ProtectedApp {
            package: "com.tencent.mm".into(),
            name: "微信".into(),
            category: "通讯".into(),
            url: None,
        }];
        rules.protect.label_keywords = vec!["银行".into(), "医院".into()];
        assert!(rules.is_protected_app("com.tencent.mm", None));
        assert!(rules.is_protected_app("com.other.bank", Some("某某银行")));
        assert!(rules.is_protected_app("com.other.hosp", Some("XX医院挂号")));
        assert!(!rules.is_protected_app("com.other.app", Some("清理大师")));
    }

    #[test]
    fn notice_lookup_uses_normalized_labels() {
        let mut rules = Rules::default();
        rules.notices.notices = vec![Notice {
            source: "CVERC".into(),
            title: "t".into(),
            date: "2026-12-02".into(),
            url: "https://example.invalid/n".into(),
            categories: vec!["隐私政策未逐一列出".into()],
            apps: vec![NoticeApp {
                name: "示例清理大师".into(),
                version: Some("V1.0".into()),
                channel: Some("OPPO软件商店".into()),
                categories: vec![0],
            }],
        }];
        assert_eq!(rules.notices_for_label("示例清理大师").len(), 1);
        assert_eq!(rules.notices_for_label(" 示例 清理·大师 ").len(), 1);
        assert!(rules.notices_for_label("别的应用").is_empty());
        assert!(rules.notices_for_label("").is_empty());
        assert_eq!(normalize_label("A-B C"), "abc");
    }

    #[test]
    fn notice_lookup_compares_versions() {
        let mut rules = Rules::default();
        rules.notices.notices = vec![Notice {
            source: "CVERC".into(),
            title: "t".into(),
            date: "2026-12-02".into(),
            url: "https://example.invalid/n".into(),
            categories: vec!["隐私政策未逐一列出".into()],
            apps: vec![NoticeApp {
                name: "示例清理大师".into(),
                version: Some("V1.0".into()),
                channel: None,
                categories: vec![0],
            }],
        }];
        // 通报的是 1.0，手机上也是 1.0（前缀大小写不同）→ 命中
        assert_eq!(rules.notices_for("示例清理大师", Some("1.0")).len(), 1);
        assert_eq!(rules.notices_for("示例清理大师", Some("v1.0 ")).len(), 1);
        // 手机上已更新到 2.0 → 不命中
        assert!(rules.notices_for("示例清理大师", Some("2.0")).is_empty());
        // 不知道版本 → 退化为只比名称
        assert_eq!(rules.notices_for("示例清理大师", None).len(), 1);
        assert_eq!(normalize_version("V5.10.17"), "5.10.17");
    }

    #[test]
    fn installer_classification() {
        let mut rules = Rules::default();
        rules.china.stores.insert(
            "xiaomi".into(),
            AppStore {
                package: "com.xiaomi.market".into(),
                name: "小米应用商店".into(),
            },
        );
        rules.china.third_party_stores.push(AppStore {
            package: "com.tencent.android.qqdownloader".into(),
            name: "应用宝".into(),
        });
        assert!(rules.is_trusted_installer("com.android.vending", "huawei"));
        assert!(rules.is_trusted_installer("com.xiaomi.market", "xiaomi"));
        // 别家厂商的商店不算可信来源
        assert!(!rules.is_trusted_installer("com.xiaomi.market", "huawei"));
        assert!(rules.is_trusted_installer("com.xiaomi.market", "generic"));
        assert_eq!(
            rules
                .third_party_store("com.tencent.android.qqdownloader")
                .map(|s| s.name.as_str()),
            Some("应用宝")
        );
        assert!(rules.third_party_store("com.other").is_none());
    }

    #[test]
    fn tier_strings_round_trip() {
        for (tier, text) in [
            (Tier::Safe, "\"safe\""),
            (Tier::Caution, "\"caution\""),
            (Tier::Danger, "\"danger\""),
        ] {
            assert_eq!(serde_json::to_string(&tier).unwrap(), text);
            assert_eq!(tier.as_str().to_string(), text.trim_matches('"'));
            let back: Tier = serde_json::from_str(text).unwrap();
            assert_eq!(back, tier);
        }
    }

    fn china_package(package: &str, never_touch: bool) -> ChinaPackage {
        ChinaPackage {
            package: package.to_string(),
            name: package.to_string(),
            vendors: Vec::new(),
            roms: Vec::new(),
            tier: Tier::Caution,
            never_touch,
            description: String::new(),
            sources: Vec::new(),
            elder: false,
            category: String::new(),
        }
    }

    /// 红线 1、2 的底线：缓存（远程更新）的规则库只能比内嵌的更严。
    /// 缓存里被放开、被删掉的禁止操作条目和保护条目，装载时都要补回来
    #[test]
    fn cached_rules_can_only_be_stricter_than_the_embedded_ones() {
        let mut current = ChinaVendorDb {
            packages: vec![
                china_package("com.a.never", false),
                china_package("com.c.ok", false),
            ],
            ..ChinaVendorDb::default()
        };
        let mut floor = ChinaVendorDb {
            packages: vec![
                china_package("com.a.never", true),
                china_package("com.b.never", true),
            ],
            ..ChinaVendorDb::default()
        };
        floor.upstream_overrides.push(UpstreamOverride {
            package: "com.d.never".to_string(),
            upstream: "recommended".to_string(),
            tier: Tier::Danger,
            never_touch: true,
            reason: "变砖案例".to_string(),
        });

        raise_never_touch_floor(&mut current, &floor);
        let is_never = |name: &str| {
            current
                .packages
                .iter()
                .find(|p| p.package == name)
                .is_some_and(|p| p.never_touch)
        };
        assert!(is_never("com.a.never"), "缓存里放开的要改回禁止操作");
        assert!(is_never("com.b.never"), "缓存里删掉的要加回来");
        assert!(!is_never("com.c.ok"), "内嵌数据没标的，缓存说了算");
        assert_eq!(current.packages.len(), 3, "不重复添加");
        assert!(
            current
                .upstream_overrides
                .iter()
                .any(|o| o.package == "com.d.never" && o.never_touch)
        );

        let mut protect = ProtectList {
            apps: vec![ProtectedApp {
                package: "com.x.bank".to_string(),
                name: "某银行".to_string(),
                category: "银行".to_string(),
                url: None,
            }],
            label_keywords: vec!["银行".to_string()],
            ..ProtectList::default()
        };
        let floor_protect = ProtectList {
            apps: vec![
                ProtectedApp {
                    package: "com.tencent.mm".to_string(),
                    name: "微信".to_string(),
                    category: "通讯".to_string(),
                    url: None,
                },
                ProtectedApp {
                    package: "com.x.bank".to_string(),
                    name: "某银行".to_string(),
                    category: "银行".to_string(),
                    url: None,
                },
            ],
            label_keywords: vec!["银行".to_string(), "医院".to_string()],
            ..ProtectList::default()
        };
        raise_protect_floor(&mut protect, &floor_protect);
        assert_eq!(protect.apps.len(), 2, "按包名去重");
        assert_eq!(protect.label_keywords, vec!["银行", "医院"]);
    }

    /// 不管这台电脑的缓存目录里躺着什么规则库，装载出来的保护都不会少于编译进去的那份
    #[test]
    fn loaded_rules_keep_every_embedded_protection() {
        with_lock(|| {
            let loaded = Rules::load();
            let embedded_china: ChinaVendorDb = serde_json::from_str(EMBEDDED_CHINA).unwrap();
            let embedded_protect: ProtectList = serde_json::from_str(EMBEDDED_PROTECT).unwrap();
            for package in embedded_china.packages.iter().filter(|p| p.never_touch) {
                assert!(
                    loaded.is_never_touch(&package.package),
                    "{} 在内嵌数据里是禁止操作，装载后也必须是",
                    package.package
                );
            }
            for entry in embedded_china
                .upstream_overrides
                .iter()
                .filter(|o| o.never_touch)
            {
                assert!(loaded.is_never_touch(&entry.package));
            }
            for app in &embedded_protect.apps {
                assert!(
                    loaded.is_protected(&app.package),
                    "{} 在内嵌数据里是受保护应用，装载后也必须是",
                    app.package
                );
            }
            for keyword in &embedded_protect.label_keywords {
                assert!(loaded.label_is_protected(keyword));
            }
        });
    }

    /// 这把测试锁不可重入：嵌套获取要当场报错，不能让整套测试一起卡死
    #[test]
    fn nested_rules_lock_fails_fast_instead_of_hanging() {
        let result = std::panic::catch_unwind(|| with_lock(|| with_lock(|| ())));
        assert!(result.is_err(), "嵌套获取测试锁应当 panic");
        // 报错之后锁还能正常用
        assert_eq!(with_lock(|| 42), 42);
    }
}

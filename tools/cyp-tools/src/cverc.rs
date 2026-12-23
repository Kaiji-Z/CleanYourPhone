//! 从国家计算机病毒应急处理中心（CVERC）网站导入官方通报。
//!
//! 通报页是静态 HTML，格式稳定：
//!
//! ```text
//! <h2 class="subject">……检测发现86款违法违规收集使用个人信息的移动应用</h2>
//! <p class="subject">1、<问题类别全文>涉及9款移动应用如下：</p>
//! <p class="subject">《Grab》（版本5.432.200，OPPO软件商店）、《风韵出行》（版本V5.10.17，PP助手）……</p>
//! ```
//!
//! 通报只公布应用名、版本和渠道，**不公布包名**，所以这里只做结构化，不做任何定性。
//! 小程序、服务号、公众号不是安装到手机上的应用，直接跳过。

use crate::http;
use crate::util::{html_text, is_iso_date, today, write_json};
use cyp_core::cyp::rules::{Notice, NoticeApp, NoticeDb};
use regex::Regex;
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::LazyLock;

const LIST_URL: &str = "http://www.cverc.org.cn/zxdt/zhongxindongtaia.html";
const SITE: &str = "http://www.cverc.org.cn";
const SOURCE: &str = "国家计算机病毒应急处理中心";

// 站点把 `</a >` 的 `>` 写在了下一行，所以闭标签允许中间有空白
static LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<a\b[^>]*href\s*=\s*["']([^"']*report[^"']*\.htm)["'][^>]*>(.*?)</a\s*>"#)
        .expect("static regex")
});
static PARAGRAPH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<p\b[^>]*>(.*?)</p>").expect("static regex"));
static HEADING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<h[12]\b[^>]*>(.*?)</h[12]>").expect("static regex"));
// 包裹描述的括号成对出现（全角或半角），而描述里的版本号可能自带另一种括号，
// 如 `（版本6.8.0.101(10003)，应用宝）`，所以只在遇到与开括号配对的闭括号时才结束
static ITEM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"《(.+?)》\s*(?:（(.+?)）|\((.+?)\))").expect("static regex"));
static CATEGORY_HEAD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(.*?)\s*涉及\s*\d+\s*款.*?如下\s*[:：]?\s*$").expect("static regex")
});
static NUMBERED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*\d+\s*[、.．]\s*(.*)$").expect("static regex"));
static LIST_DATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[（(]\s*(\d{4})[.．](\d{1,2})[.．](\d{1,2})\s*[）)]\s*$").expect("static regex")
});
static URL_DATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"report(\d{8})").expect("static regex"));

/// 不是安装到手机上的应用
/// 不是安装在安卓手机上的应用：小程序、服务号、iOS 应用
#[must_use]
fn is_not_android_app(channel: &str) -> bool {
    [
        "小程序",
        "服务号",
        "公众号",
        "快应用",
        "H5",
        "苹果",
        "App Store",
        "iOS",
    ]
    .iter()
    .any(|k| channel.contains(k))
}

/// 目录页里的全部通报：`(URL, 标题, 日期)`
#[must_use]
pub fn parse_list(html: &str, date_hint: Option<&str>) -> Vec<(String, String, String)> {
    let mut found = Vec::new();
    LINK.captures_iter(html).for_each(|caps| {
        let href = caps[1].trim().to_string();
        let title = html_text(&caps[2]);
        if title.chars().count() < 8 {
            return;
        }
        let date = LIST_DATE
            .captures(&title)
            .map(|d| {
                format!(
                    "{}-{:0>2}-{:0>2}",
                    &d[1],
                    d[2].parse::<u8>().unwrap_or(0),
                    d[3].parse::<u8>().unwrap_or(0)
                )
            })
            .or_else(|| {
                URL_DATE
                    .captures(&href)
                    .map(|d| format!("{}-{}-{}", &d[1][0..4], &d[1][4..6], &d[1][6..8]))
            })
            .or_else(|| date_hint.map(std::string::ToString::to_string))
            .unwrap_or_default();
        // 目录页在 `/zxdt/` 下，不带斜杠的相对链接也相对于它
        let url = if href.starts_with("http") {
            href
        } else if href.starts_with('/') {
            format!("{SITE}{href}")
        } else {
            format!("{SITE}/zxdt/{href}")
        };
        found.push((url, title, date));
    });
    found
}

/// 解析一篇通报。`date_hint` 在页面里找不到日期时使用。
#[must_use]
pub fn parse_notice(html: &str, url: &str, date_hint: &str) -> Option<Notice> {
    let body = html
        .split("<!--内容部分开始-->")
        .nth(1)
        .and_then(|rest| rest.split("<!--内容部分结束-->").next())
        .unwrap_or(html);

    let mut paragraphs = PARAGRAPH
        .captures_iter(body)
        .map(|caps| html_text(&caps[1]))
        .filter(|text| !text.is_empty());
    // 标题在 `<h2>` 里；没有标题的段落不算通报
    let title = match HEADING.captures(body) {
        Some(caps) => html_text(&caps[1]),
        None => paragraphs.next()?,
    };
    if !title.contains("移动应用") {
        return None;
    }

    let mut categories: Vec<String> = Vec::new();
    // `current` 为 `None` 表示还没遇到任何问题类别；此时出现的条目不归属任何类别
    let mut current: Option<u16> = None;
    let mut apps: Vec<NoticeApp> = Vec::new();
    for text in paragraphs {
        // 带编号的段落开启一个新的问题类别（类别全文到“涉及 N 款移动应用如下”为止）
        if let Some(rest) = NUMBERED.captures(&text).map(|c| c[1].to_string()) {
            let full = CATEGORY_HEAD
                .captures(&rest)
                .map(|c| c[1].to_string())
                .unwrap_or(rest);
            let full = full.trim().trim_end_matches('。').to_string();
            let index = match categories.iter().position(|c| *c == full) {
                Some(i) => u16::try_from(i).ok(),
                None => {
                    categories.push(full);
                    u16::try_from(categories.len() - 1).ok()
                }
            };
            current = index;
        }
        for caps in ITEM.captures_iter(&text) {
            let name = caps[1].trim().to_string();
            if name.is_empty() {
                continue;
            }
            let descriptor = caps
                .get(2)
                .or_else(|| caps.get(3))
                .map_or("", |m| m.as_str())
                .trim();
            let mut parts = descriptor.split(['，', ',']).map(str::trim);
            let (version, channel) = match parts.next() {
                Some(first) if first.starts_with("版本") => {
                    let version = first
                        .trim_start_matches("版本")
                        .trim_start_matches([':', '：', '号'])
                        .trim();
                    (
                        Some(version.to_string()),
                        parts.collect::<Vec<_>>().join("，"),
                    )
                }
                _ => (None, descriptor.to_string()),
            };
            if is_not_android_app(&channel) {
                continue;
            }
            let belongs: Vec<u16> = current.into_iter().collect();
            let found = apps.iter_mut().find(|a| a.name == name);
            match found {
                Some(existing) => existing.categories.extend(belongs),
                None => apps.push(NoticeApp {
                    name,
                    version: version.filter(|v| !v.is_empty()),
                    channel: (!channel.is_empty()).then_some(channel),
                    categories: belongs,
                }),
            }
        }
    }
    if apps.is_empty() {
        return None;
    }
    for app in &mut apps {
        app.categories.sort_unstable();
        app.categories.dedup();
        app.categories
            .retain(|i| usize::from(*i) < categories.len());
    }
    Some(Notice {
        source: SOURCE.to_string(),
        title,
        date: if is_iso_date(date_hint) {
            date_hint.to_string()
        } else {
            today()
        },
        url: url.to_string(),
        categories,
        apps,
    })
}

/// 抓取并合并通报
pub fn run(
    out: &Path,
    refresh: bool,
    limit: Option<usize>,
    cache_dir: Option<&Path>,
) -> Result<(), String> {
    let mut db: NoticeDb = match fs::read_to_string(out) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| format!("{}: {e}", out.display()))?,
        Err(_) => NoticeDb {
            schema: 1,
            updated: today(),
            notices: Vec::new(),
        },
    };
    let known: HashSet<String> = db.notices.iter().map(|n| n.url.clone()).collect();

    let list_html = http::get(LIST_URL, Some(SITE))?;
    let mut listing = parse_list(&list_html, None);
    listing.dedup_by(|a, b| a.0 == b.0);
    let listing: Vec<_> = listing
        .into_iter()
        .filter(|(_, title, _)| {
            title.contains("移动应用")
                && ["通报", "检测发现", "监测发现"]
                    .iter()
                    .any(|k| title.contains(k))
        })
        .collect();
    println!("目录页上共有 {} 篇应用通报", listing.len());

    let mut fetched = 0;
    let mut skipped = 0;
    let mut unavailable = 0;
    let mut failed = 0;
    for (url, _title, date) in &listing {
        if !refresh && known.contains(url) {
            skipped += 1;
            continue;
        }
        if limit.is_some_and(|n| fetched >= n) {
            break;
        }
        let file_name = url.rsplit('/').next().unwrap_or("notice.htm").to_string();
        let cache = cache_dir.map(|dir| dir.join(&file_name));
        let html = match cache.as_deref().filter(|p| p.is_file()) {
            Some(path) => fs::read_to_string(path).map_err(|e| e.to_string())?,
            None => {
                let text = match http::get(url, Some(LIST_URL)) {
                    Ok(text) => text,
                    Err(e) if e.contains("404") => {
                        // 站点自己把旧页面下线了，不算我们的失败
                        eprintln!("  站点已下线：{url}");
                        unavailable += 1;
                        continue;
                    }
                    Err(e) => {
                        eprintln!("  抓取失败：{e}");
                        failed += 1;
                        continue;
                    }
                };
                if let Some(path) = cache.as_ref() {
                    if let Some(parent) = path.parent() {
                        let _ignored = fs::create_dir_all(parent);
                    }
                    if let Err(e) = fs::write(path, &text) {
                        eprintln!("  缓存写入失败：{e}");
                    }
                }
                text
            }
        };
        match parse_notice(&html, url, date) {
            Some(notice) => {
                println!(
                    "  {} {} 条应用记录  {}",
                    notice.date,
                    notice.apps.len(),
                    notice.title
                );
                db.notices.retain(|n| n.url != notice.url);
                db.notices.push(notice);
                fetched += 1;
            }
            // 2024 年的部分通报正文在 PDF 附件里，网页本身没有条目
            None if html.contains("详见附件") => {
                eprintln!("  正文在附件里，暂不导入：{url}");
                unavailable += 1;
            }
            None => {
                eprintln!("  无法解析：{url}");
                failed += 1;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(400));
    }

    db.notices
        .sort_by(|a, b| a.date.cmp(&b.date).then(a.url.cmp(&b.url)));
    db.updated = today();
    let entries: usize = db.notices.iter().map(|n| n.apps.len()).sum();
    write_json(out, &db)?;
    println!(
        "已写入 {}：{} 篇通报，{} 条应用记录（本次新抓 {}，已存在 {}，站点下线或仅在附件里 {}，失败 {}）",
        out.display(),
        db.notices.len(),
        entries,
        fetched,
        skipped,
        unavailable,
        failed
    );
    if failed > 0 {
        return Err(format!("{failed} 篇通报抓取或解析失败，请重跑"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
<h2 class="subject">国家计算机病毒应急处理中心检测发现86款违法违规收集使用个人信息的移动应用</h2>
<p class="subject">根据中央网信办……现通报如下。</p>
<p class="subject">1、在App首次运行时未通过弹窗等明显方式提示用户阅读隐私政策等收集使用规则；隐私政策难以访问。涉及9款移动应用如下：</p>
<p class="subject">《Grab》（版本5.432.200，OPPO软件商店）、《风韵出行》（版本V5.10.17，PP助手）、《国铁吉讯》（微信小程序）、《天津市第五中心医院》（微信服务号）。</p>
<p class="subject">11、未能采取有效安全技术措施，防止未经授权的访问以及个人信息泄露、篡改、丢失。涉及29款移动应用如下：</p>
<p class="subject">《Grab》（版本5.432.200，OPPO软件商店）、《魔方星球》（版本6.8.0.202611051727.101(10003)，应用宝）、《火山融》（版本1.1.9，360手机助手）。</p>
<p class="subject">13、无隐私政策。涉及6款移动应用如下：</p>
<p class="subject">《车主之家汽车团购》（百度小程序）、《火山融》（版本1.1.9，360手机助手）。</p>
<p>（注：文中所列移动应用检测时间为2026年10月16日至2026年11月9日）</p>
"#;

    #[test]
    fn parses_categories_items_and_versions() {
        let notice = parse_notice(SAMPLE, "http://x/report20261202.htm", "2026-12-02").unwrap();
        assert_eq!(notice.date, "2026-12-02");
        assert_eq!(notice.source, SOURCE);
        assert_eq!(notice.categories.len(), 3);
        assert_eq!(notice.categories[2], "无隐私政策");
        // 小程序/服务号被跳过
        let names: Vec<_> = notice.apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Grab", "风韵出行", "魔方星球", "火山融"]);
        let grab = &notice.apps[0];
        assert_eq!(grab.version.as_deref(), Some("5.432.200"));
        assert_eq!(grab.channel.as_deref(), Some("OPPO软件商店"));
        assert_eq!(grab.categories, [0, 1]);
        let magic = &notice.apps[2];
        assert_eq!(
            magic.version.as_deref(),
            Some("6.8.0.202611051727.101(10003)")
        );
        assert_eq!(
            notice.category_names(&notice.apps[3]),
            [notice.categories[1].as_str(), notice.categories[2].as_str()]
        );
        assert!(notice.categories[1].starts_with("未能采取有效安全技术措施"));
    }

    #[test]
    fn list_page_yields_urls_titles_and_dates() {
        let html = r#"<a href="/zxdt/report20261202.htm">国家计算机病毒应急处理中心检测发现86款违法违规收集使用个人信息的移动应用（2026.12.2）</a>
        <a href="/zxdt/report20240228.htm">国家计算机病毒应急处理中心2024年部门预算（2024-02-28）</a>"#;
        let items = parse_list(html, None);
        assert_eq!(items.len(), 2);
        assert_eq!(
            items[0].0,
            "http://www.cverc.org.cn/zxdt/report20261202.htm"
        );
        assert_eq!(items[0].2, "2026-12-02");
        assert!(items[0].1.contains("移动应用"));
    }
}

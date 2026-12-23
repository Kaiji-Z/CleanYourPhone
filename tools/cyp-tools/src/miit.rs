//! 从工业和信息化部《关于涉诈情况突出APP的通报》附件 PDF 导入流氓应用记录。
//!
//! 通报附件是文本型 PDF，表格规整（序号 / APP 名称 / 所属企业 / 包名 [ / 处置措施]），
//! 可以程序化解析。夹具取自 2026 年第三批、第四批的真实附件（`pdf-extract` 提取文本），
//! 断行位置与官方 PDF 一致。
//!
//! 已知的两类附件（一份 PDF 可以同时包含，按标题自动区分）：
//! - 《涉诈情况突出的APP名单》：涉诈 APP
//! - 《已处置的APP名单》：官方已处置（取消备案 / 行政约谈 / 下架）。「处置措施」列是
//!   合并单元格，提取文本里表现为独立一行，从该行起生效，直到下一个措施
//!
//! 解析只做结构化，不猜测：
//! - 跨行断开的包名按原文无缝拼接（`best_colle` + `ction_im_mobile`），拼接过的条目
//!   会在报告里列出，请对照原文人工核对
//! - `APPID：…` 是应用商店 ID，无法用 adb 定位，跳过
//! - `——`（通报未公布包名）跳过
//! - 拼接结果必须通过 `is_valid_package`，否则不导入并列入人工核对清单
//!
//! 只写 `rogue_apps.json`，不写 `notices.json`：通报附件带包名，包名级证据已经完整
//! （判定走 `Rules::rogue()`），再按名称进 notices 会给同一应用叠加重复的 B 档发现。
//!
//! 批次通报是低频官方发布，附件 URL 目前人工发现（通报文章页或媒体转载页里右键附件）：
//!
//! ```text
//! cargo run -p cyp-tools -- import-miit \
//!   --pdf https://.../attach.pdf --article https://.../art_xxx.html --date 2026-12-16
//! cargo run -p cyp-tools -- import-miit --html https://media.example/news.html \
//!   --date 2026-12-16        # 从转载页里自动找 .pdf 附件
//! cargo run -p cyp-tools -- import-miit --file local.pdf --pdf-url https://.../attach.pdf \
//!   --article https://.../art_xxx.html --date 2026-12-16
//! ```
//!
//! 合并语义：按包名**只补缺**；已存在的条目只追加缺失的证据对（文章页 + 附件各一条，
//! 去重键 = URL + 注记），其余字段一律不动。幂等：同一 PDF 跑两遍第二遍零新增。

use crate::http;
use crate::util::{is_iso_date, is_valid_package, read_json, today, write_json};
use cyp_core::cyp::rules::{Confidence, Evidence, RogueAction, RogueApp, RogueDb};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

/// 附件类型（按附件标题自动识别）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// 涉诈情况突出的APP名单
    Shezha,
    /// 已处置的APP名单
    Chuzhi,
}

impl Kind {
    fn title(self) -> &'static str {
        match self {
            Kind::Shezha => "涉诈情况突出的APP名单",
            Kind::Chuzhi => "已处置的APP名单",
        }
    }

    /// 证据注记里对附件的称呼；单附件 PDF 用「附件《…》」，多附件带序号
    fn cite(self, multi: bool, ordinal: usize) -> String {
        if multi {
            format!("附件{ordinal}《{}》", self.title())
        } else {
            format!("附件《{}》", self.title())
        }
    }
}

/// 一行通报记录（结构化结果）
#[derive(Debug, Clone)]
pub(crate) struct Row {
    pub(crate) seq: u32,
    pub(crate) name: String,
    pub(crate) developer: String,
    pub(crate) package: Option<String>,
    /// 包名在 PDF 里跨行，导入时做了拼接（报告里列出，供人工核对）
    pub(crate) joined_package: bool,
    /// 处置措施（只有《已处置的APP名单》有），如 `已取消备案`
    pub(crate) measure: Option<String>,
}

/// 一份 PDF 里的一个附件
#[derive(Debug)]
pub(crate) struct Attachment {
    pub(crate) kind: Option<Kind>,
    /// 从「（2026年第N批）」解析出的批次，如 `2026年第三批`
    pub(crate) batch: Option<String>,
    pub(crate) rows: Vec<Row>,
}

static PAGE_FOOTER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^-\s*\d+\s*-\s*$").expect("static regex"));
static ATTACH_HEAD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^附件\s*\d*$").expect("static regex"));
static ROW_START: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d{1,3})\s+(\S.*)$").expect("static regex"));
static MEASURE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^已[\x{4e00}-\x{9fa5}]{2,8}$").expect("static regex"));
static APPID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^APPID[：:]").expect("static regex"));
static BATCH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^（(\d{4}年第[\d一二三四五六七八九十]+批)）$").expect("static regex")
});
static ASCII_PIECE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9._-]+$").expect("static regex"));
static DASHES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[-—–]+$").expect("static regex"));
static PDF_LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"href="([^"]+\.pdf)""#).expect("static regex"));

/// PDF 提取文本里的 CJK 判断（拼接两段文字时要不要留空格）
fn is_cjk_char(c: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&c)
}

/// 按中英文边界拼接词元：两侧都是 CJK 就无缝连上，否则留一个空格
fn join_tokens(tokens: &[&str]) -> String {
    let mut out = String::new();
    for (i, t) in tokens.iter().enumerate() {
        if i > 0 {
            let glue = match (out.chars().next_back(), t.chars().next()) {
                (Some(p), Some(n)) => !(is_cjk_char(p) && is_cjk_char(n)),
                _ => true,
            };
            if glue {
                out.push(' ');
            }
        }
        out.push_str(t);
    }
    out
}

/// 把可能断成多行的行块切成字段，返回（记录，人工核对提示）。
///
/// 名企分界规则：优先找最后一个以「公司」结尾的词元作为企业开头；公司名自己断行
/// （「…科技有限公」+「司」）时退一步：除首词元外拼起来以「公司」结尾就算成功；
/// 都不中就首词元作应用名、其余作企业，并记入人工核对清单。
fn split_row(seq: u32, mut tokens: Vec<&str>, measure: Option<String>) -> (Row, Option<String>) {
    let mut warn: Option<String> = None;

    // 应用商店 ID 不是包名，单独摘出来
    let mut appid: Option<String> = None;
    tokens.retain(|t| {
        if APPID.is_match(t) {
            appid = Some((*t).to_string());
            false
        } else {
            true
        }
    });

    // 从尾部收集包名词元（ASCII 片段；「——」表示无包名）
    let mut pkg_parts: Vec<String> = Vec::new();
    while let Some(last) = tokens.last() {
        if DASHES.is_match(last) {
            tokens.pop();
            break;
        }
        if ASCII_PIECE.is_match(last) {
            pkg_parts.push(tokens.pop().expect("just checked").to_string());
        } else {
            break;
        }
    }
    pkg_parts.reverse();
    let joined_package = pkg_parts.len() > 1;
    let package = if pkg_parts.is_empty() {
        None
    } else {
        let joined = pkg_parts.concat();
        if is_valid_package(&joined) {
            Some(joined)
        } else {
            warn = Some(format!("包名不合法：{joined}（原文词元：{pkg_parts:?}）"));
            None
        }
    };

    // 应用名 / 企业名分界
    let (mut name, developer) = split_name_developer(&tokens, &mut warn);
    // 官方名单在应用名的中英文边界插的空格是排版产物（库里惯例是「蓝莺IM」不是
    // 「蓝莺 IM」），运行时匹配也会归一化，这里直接去掉
    name = name.replace([' ', '\u{3000}'], "");

    (
        Row {
            seq,
            name,
            developer,
            package,
            joined_package,
            measure,
        },
        appid.or(warn),
    )
}

fn split_name_developer(tokens: &[&str], warn: &mut Option<String>) -> (String, String) {
    // 应用名一般占 1–2 个词元（可能断行，如「轻言」+「IM」）；企业名在后面、以「公司」
    // 结尾。从最短的应用名试起：企业名 = 其余词元拼接，要像一家公司（以「公司」结尾、
    // 足够长，免得把「限公司」这类断行碎片当企业名）。都不中就兜底首词元。
    let max_name = tokens.len().saturating_sub(1).min(2);
    for n in (1..=max_name).rev() {
        let developer = join_tokens(&tokens[n..]);
        let looks_company = developer.ends_with("公司") && developer.chars().count() >= 6;
        if looks_company {
            return (join_tokens(&tokens[..n]), developer);
        }
    }
    if warn.is_none() {
        *warn = Some("没找到「公司」结尾的企业名，请人工核对".to_string());
    }
    (
        tokens.first().copied().unwrap_or_default().to_string(),
        join_tokens(tokens.get(1..).unwrap_or(&[])),
    )
}

/// 把一行块落成记录并挂到当前附件上
fn flush_row(
    pending: &mut Option<(u32, Vec<String>)>,
    measure: &mut Option<String>,
    cur: &mut Option<Attachment>,
) {
    let Some((seq, owned)) = pending.take() else {
        return;
    };
    let Some(att) = cur.as_mut() else {
        return;
    };
    let tokens: Vec<&str> = owned.iter().map(String::as_str).collect();
    let (row, hint) = split_row(seq, tokens, measure.clone());
    if let Some(h) = hint {
        println!("  第{seq}行：{h}");
    }
    att.rows.push(row);
}

/// 把整份 PDF 提取文本切成附件并解析出记录
#[must_use]
pub(crate) fn parse_text(text: &str) -> Vec<Attachment> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !PAGE_FOOTER.is_match(l))
        .collect();

    let mut out: Vec<Attachment> = Vec::new();
    let mut cur: Option<Attachment> = None;
    let mut pending: Option<(u32, Vec<String>)> = None; // (seq, tokens)
    let mut measure: Option<String> = None;

    for line in lines {
        // 附件分隔（「附件」「附件 1」）；措施列跟着附件走，这里一并复位
        if ATTACH_HEAD.is_match(line) {
            flush_row(&mut pending, &mut measure, &mut cur);
            measure = None;
            if let Some(att) = cur.take() {
                out.push(att);
            }
            cur = Some(Attachment {
                kind: None,
                batch: None,
                rows: Vec::new(),
            });
            continue;
        }
        // 附件标题行（紧跟在「附件」后面）
        if cur.as_ref().is_some_and(|a| a.kind.is_none()) && !line.starts_with("序号") {
            let kind = if line.contains("涉诈情况突出") {
                Some(Kind::Shezha)
            } else if line.contains("已处置") {
                Some(Kind::Chuzhi)
            } else {
                println!("  未识别的附件标题「{line}」，按涉诈名单处理");
                Some(Kind::Shezha)
            };
            if let Some(att) = cur.as_mut() {
                att.kind = kind;
            }
            continue;
        }
        // 批次行
        if let Some(cap) = BATCH.captures(line) {
            if let Some(att) = cur.as_mut() {
                att.batch = Some(cap[1].to_string());
            }
            continue;
        }
        // 表头行
        if line.starts_with("序号") {
            continue;
        }
        // 处置措施（合并单元格）：从当前行起生效
        if MEASURE.is_match(line) {
            measure = Some(line.to_string());
            continue;
        }
        // 行起始
        if let Some(cap) = ROW_START.captures(line) {
            flush_row(&mut pending, &mut measure, &mut cur);
            let seq: u32 = cap[1].parse().unwrap_or(0);
            let tokens: Vec<String> = cap[2].split_whitespace().map(str::to_string).collect();
            // 行号应当连续；跳变说明断行识别有误，打印出来人工核对
            if let Some(last) = cur.as_ref().and_then(|a| a.rows.last())
                && seq != last.seq + 1
            {
                println!("  行号跳变 {} → {seq}，请人工核对该行附近", last.seq);
            }
            pending = Some((seq, tokens));
            continue;
        }
        // 续行：并进当前行块
        if let Some((_, tokens)) = pending.as_mut() {
            tokens.extend(line.split_whitespace().map(str::to_string));
        }
    }
    flush_row(&mut pending, &mut measure, &mut cur);
    if let Some(att) = cur.take() {
        out.push(att);
    }
    out
}

/// 证据上下文：一篇文章页（可选）+ 一份附件 PDF + 通报标题/批次/日期
struct EvidenceCtx<'a> {
    article: Option<&'a str>,
    pdf_url: &'a str,
    title: &'a str,
    batch: Option<&'a str>,
    date: &'a str,
}

fn evidence_pair(row: &Row, cite: &str, ctx: &EvidenceCtx) -> [Evidence; 2] {
    let full_title = match ctx.batch {
        Some(b) => format!("《{}（{}）》", ctx.title, b),
        None => format!("《{}》", ctx.title),
    };
    let package = row.package.as_deref().unwrap_or_default();
    [
        Evidence {
            source: "工业和信息化部".to_string(),
            date: ctx.date.to_string(),
            url: ctx.article.unwrap_or(ctx.pdf_url).to_string(),
            note: Some(format!("{full_title}，{cite}列有此应用的包名")),
        },
        Evidence {
            source: "工业和信息化部（名单附件）".to_string(),
            date: ctx.date.to_string(),
            url: ctx.pdf_url.to_string(),
            note: Some(format!(
                "{}｜{}｜包名：{}",
                row.name, row.developer, package
            )),
        },
    ]
}

fn notes_for(row: &Row, ctx: &EvidenceCtx) -> String {
    let mut out = match ctx.batch {
        Some(b) => format!("已列入《{}（{}）》。\n", ctx.title, b),
        None => format!("已列入《{}》。\n", ctx.title),
    };
    if let Some(m) = &row.measure {
        out.push_str(&format!("工业和信息化部已对该应用作出处置（{m}）。"));
    }
    out
}

/// 证据去重键：URL + 注记（同一 PDF 里两个附件可能同 URL，注记不同）
fn evidence_key(e: &Evidence) -> String {
    format!("{}\n{}", e.url, e.note.as_deref().unwrap_or(""))
}

/// 合并语义：只补缺。返回（新增条数，追加的证据条数）
fn merge(db: &mut RogueDb, atts: &[Attachment], ctx: &EvidenceCtx) -> (usize, usize) {
    let multi = atts.len() > 1;
    // 批次按整份 PDF 解析：《已处置的APP名单》自己没有批次行，跟着别的附件走
    let pdf_batch = atts.iter().find_map(|a| a.batch.as_deref()).or(ctx.batch);
    let mut index: HashMap<String, usize> = db
        .apps
        .iter()
        .enumerate()
        .map(|(i, a)| (a.package.clone(), i))
        .collect();
    let mut added = 0;
    let mut appended = 0;
    for (ord, att) in atts.iter().enumerate() {
        let kind = att.kind.unwrap_or(Kind::Shezha);
        let cite = kind.cite(multi, ord + 1);
        let att_ctx = EvidenceCtx {
            article: ctx.article,
            pdf_url: ctx.pdf_url,
            title: ctx.title,
            batch: pdf_batch,
            date: ctx.date,
        };
        for row in &att.rows {
            let Some(package) = &row.package else {
                continue;
            };
            let pair = evidence_pair(row, &cite, &att_ctx);
            if let Some(&i) = index.get(package) {
                // 已有条目：只追加缺失的证据
                let mut known: HashSet<String> =
                    db.apps[i].evidence.iter().map(evidence_key).collect();
                for ev in pair {
                    if known.insert(evidence_key(&ev)) {
                        db.apps[i].evidence.push(ev);
                        appended += 1;
                    }
                }
            } else {
                let app = RogueApp {
                    package: package.clone(),
                    name: row.name.clone(),
                    developer: (!row.developer.is_empty()).then(|| row.developer.clone()),
                    behaviors: vec!["欺诈".to_string()],
                    evidence: pair.to_vec(),
                    confidence: Confidence::Confirmed,
                    action: RogueAction::Uninstall,
                    notes: Some(notes_for(row, &att_ctx)),
                };
                index.insert(package.clone(), db.apps.len());
                db.apps.push(app);
                added += 1;
            }
        }
    }
    (added, appended)
}

/// 从转载页 HTML 里找附件 PDF 链接（相对地址按页面地址补全）
#[must_use]
pub(crate) fn pdf_links_in(html: &str, page_url: &str) -> Vec<String> {
    let origin: String = {
        let parts: Vec<&str> = page_url.split('/').collect();
        if parts.len() >= 3 {
            parts[..3].join("/")
        } else {
            page_url.to_string()
        }
    };
    let mut out = Vec::new();
    for cap in PDF_LINK.captures_iter(html) {
        let raw = cap[1].to_string();
        let abs = if raw.starts_with("http://") || raw.starts_with("https://") {
            raw
        } else if let Some(rest) = raw.strip_prefix("//") {
            format!("https:{rest}")
        } else if raw.starts_with('/') {
            format!("{origin}{raw}")
        } else {
            let base = page_url
                .rsplit_once('/')
                .map_or(origin.as_str(), |(d, _)| d);
            format!("{base}/{raw}")
        };
        if !out.contains(&abs) {
            out.push(abs);
        }
    }
    out
}

/// `import-miit` 的输入（命令行解析结果）
pub(crate) struct MiitInput<'a> {
    pub pdfs: &'a [String],
    pub articles: &'a [String],
    pub html_pages: &'a [String],
    pub file: Option<&'a Path>,
    pub pdf_url: Option<&'a str>,
    pub title: Option<&'a str>,
    pub batch: Option<&'a str>,
    pub date: &'a str,
    pub out: &'a Path,
    pub cache_dir: Option<&'a Path>,
}

/// `import-miit` 入口
pub(crate) fn run(
    MiitInput {
        pdfs,
        articles,
        html_pages,
        file,
        pdf_url,
        title,
        batch,
        date,
        out,
        cache_dir,
    }: MiitInput,
) -> Result<(), String> {
    if !is_iso_date(date) {
        return Err(format!("--date 需要是 YYYY-MM-DD，现在是 {date}"));
    }
    if pdfs.is_empty() && html_pages.is_empty() && file.is_none() {
        return Err("需要 --pdf <url>、--html <url> 或 --file <本地PDF> 至少一个来源".to_string());
    }
    if file.is_some() != pdf_url.is_some() {
        return Err(
            "--file 和 --pdf-url 必须一起给（本地 PDF 也要有写进证据的附件地址）".to_string(),
        );
    }

    // 汇总要解析的来源：(附件地址, PDF 字节, 配对的通报文章页)
    let mut sources: Vec<(String, Vec<u8>, Option<String>)> = Vec::new();
    if let (Some(path), Some(url)) = (file, pdf_url) {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        sources.push((url.to_string(), bytes, articles.first().cloned()));
    }
    for page_url in html_pages {
        let page = http::get(page_url, None)?;
        let links = pdf_links_in(&page, page_url);
        if links.is_empty() {
            println!("--html {page_url}：页面里没有找到 .pdf 附件链接");
        }
        for link in links {
            if sources.iter().any(|(u, _, _)| u == &link) {
                continue;
            }
            let bytes = download_pdf(&link, cache_dir)?;
            sources.push((link, bytes, Some(page_url.clone())));
        }
    }
    for (i, url) in pdfs.iter().enumerate() {
        if sources.iter().any(|(u, _, _)| u == url) {
            continue;
        }
        let bytes = download_pdf(url, cache_dir)?;
        // 文章页与 PDF 按顺序配对；只给了一个文章页时所有 PDF 共用
        let article = if articles.len() == 1 {
            articles.first().cloned()
        } else {
            articles.get(i).cloned()
        };
        sources.push((url.clone(), bytes, article));
    }

    let title = title.unwrap_or("关于涉诈情况突出APP的通报");
    let mut db: RogueDb = if out.exists() {
        read_json(out)?
    } else {
        RogueDb {
            schema: 1,
            updated: today(),
            apps: Vec::new(),
        }
    };
    db.schema = 1;

    let mut total_rows = 0usize;
    let mut total_added = 0usize;
    let mut total_appended = 0usize;
    let mut total_no_package = 0usize;

    for (url, bytes, article) in &sources {
        let text = pdf_text(bytes)?;
        let atts = parse_text(&text);
        if atts.iter().all(|a| a.rows.is_empty()) {
            return Err(format!(
                "{url}：没有解析出任何记录行，请确认这是通报附件 PDF"
            ));
        }
        let ctx = EvidenceCtx {
            article: article.as_deref(),
            pdf_url: url,
            title,
            batch,
            date,
        };
        let rows: usize = atts.iter().map(|a| a.rows.len()).sum();
        let no_pkg = atts
            .iter()
            .flat_map(|a| a.rows.iter())
            .filter(|r| r.package.is_none())
            .count();
        // 跨行拼接过的包名逐条列出，供对照原文人工核对
        for row in atts.iter().flat_map(|a| a.rows.iter()) {
            if row.joined_package
                && let Some(package) = &row.package
            {
                println!("  跨行拼接：{} → {package}（请对照通报原文核对）", row.name);
            }
        }
        total_rows += rows;
        total_no_package += no_pkg;
        let (added, appended) = merge(&mut db, &atts, &ctx);
        total_added += added;
        total_appended += appended;
        println!(
            "{url}：{} 个附件 / {rows} 行 / 新增 {added} 条 / 追加证据 {appended} 条 / 无包名或 APPID 跳过 {no_pkg} 行",
            atts.len()
        );
    }

    db.updated = today();
    write_json(out, &db)?;
    println!(
        "合计：{total_rows} 行 → 新增 {total_added} 条、追加证据 {total_appended} 条、{total_no_package} 行未导入（无包名或只有 APPID）"
    );
    println!("跨行拼接过的包名已在上方逐条列出，请对照通报原文人工核对。");
    Ok(())
}

fn download_pdf(url: &str, cache_dir: Option<&Path>) -> Result<Vec<u8>, String> {
    let bytes = http::get_bytes(url)?;
    if let Some(dir) = cache_dir {
        let name = url.rsplit('/').next_back().unwrap_or("notice.pdf");
        let path = dir.join(name);
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        std::fs::write(&path, &bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("已缓存原始 PDF：{}", path.display());
    }
    Ok(bytes)
}

fn pdf_text(bytes: &[u8]) -> Result<String, String> {
    pdf_extract::extract_text_from_mem(bytes).map_err(|e| format!("PDF 文本提取失败：{e}"))
}

// ---------------------------------------------------------------- 真实附件夹具

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026 年第三批附件《涉诈情况突出的APP名单》，46 行（`pdf-extract` 实测提取）
    const FIXTURE_2026_3: &str = include_str!("miit_fixture_2026_3.txt");
    /// 2026 年第四批：附件1《涉诈情况突出的APP名单》+ 附件2《已处置的APP名单》
    const FIXTURE_2026_4: &str = include_str!("miit_fixture_2026_4.txt");

    fn row_by_name<'a>(atts: &'a [Attachment], name: &str) -> &'a Row {
        atts.iter()
            .flat_map(|a| a.rows.iter())
            .find(|r| r.name == name)
            .unwrap_or_else(|| panic!("没有名为 {name} 的行"))
    }

    #[test]
    fn batch3_parses_all_46_rows() {
        let atts = parse_text(FIXTURE_2026_3);
        assert_eq!(atts.len(), 1, "第三批只有一个附件");
        let att = &atts[0];
        assert_eq!(att.kind, Some(Kind::Shezha));
        assert_eq!(att.batch.as_deref(), Some("2026年第三批"));
        assert_eq!(att.rows.len(), 46);
        // 4 行无包名（BubbleX、语达、康益荟、语乐乐）
        assert_eq!(att.rows.iter().filter(|r| r.package.is_none()).count(), 4);
        // 其余 42 行包名全部合法
        assert!(
            att.rows
                .iter()
                .filter_map(|r| r.package.as_deref())
                .all(is_valid_package)
        );
    }

    #[test]
    fn batch3_wrapped_packages_match_curated_db() {
        let atts = parse_text(FIXTURE_2026_3);
        // 与 data/rogue_apps.json 人工核对过的包名逐字一致
        assert_eq!(
            row_by_name(&atts, "长聊").package.as_deref(),
            Some("com.best_collection.best_collection_im_mobile")
        );
        assert_eq!(
            row_by_name(&atts, "云八赚").package.as_deref(),
            Some("com.qihoo.magic.dAb1t2cldnL1lnLt92Yk_101")
        );
        // 页脚不能混进包名
        assert_eq!(
            row_by_name(&atts, "知了汇").package.as_deref(),
            Some("com.zhiliaohui.im")
        );
        // 两段拼接要打上人工核对标记
        assert!(row_by_name(&atts, "长聊").joined_package);
        assert!(!row_by_name(&atts, "知了汇").joined_package);
    }

    #[test]
    fn batch3_name_and_developer_split() {
        let atts = parse_text(FIXTURE_2026_3);
        // 应用名带英文尾巴
        assert_eq!(
            row_by_name(&atts, "轻言IM").package.as_deref(),
            Some("com.lightalk.im.app")
        );
        // 公司名断行（「网络科技集团」+「有限公司」）
        let yunba = row_by_name(&atts, "云八赚");
        assert_eq!(yunba.developer, "国富（郑州）网络科技集团有限公司");
        assert_eq!(yunba.name, "云八赚");
    }

    #[test]
    fn batch4_parses_both_attachments() {
        let atts = parse_text(FIXTURE_2026_4);
        assert_eq!(atts.len(), 2);
        assert_eq!(atts[0].kind, Some(Kind::Shezha));
        assert_eq!(atts[0].batch.as_deref(), Some("2026年第四批"));
        assert_eq!(atts[0].rows.len(), 26);
        assert_eq!(atts[1].kind, Some(Kind::Chuzhi));
        assert_eq!(atts[1].batch, None, "已处置名单没有批次行");
        assert_eq!(atts[1].rows.len(), 25);
        // 附件1 无包名的 3 行：瑞云信（APPID）+ 语达、康益荟（——）
        assert_eq!(
            atts[0].rows.iter().filter(|r| r.package.is_none()).count(),
            3
        );
        // 附件2 全部带包名
        assert!(atts[1].rows.iter().all(|r| r.package.is_some()));
    }

    #[test]
    fn batch4_measures_follow_merged_cells() {
        let atts = parse_text(FIXTURE_2026_4);
        let disposed = &atts[1];
        assert_eq!(disposed.rows[0].measure.as_deref(), Some("已取消备案"));
        assert_eq!(disposed.rows[10].measure.as_deref(), Some("已行政约谈"));
        assert_eq!(disposed.rows[24].measure.as_deref(), Some("已行政约谈"));
        // 涉诈附件没有处置措施
        assert!(atts[0].rows.iter().all(|r| r.measure.is_none()));
    }

    #[test]
    fn batch4_wrapped_package_and_developer_match_curated_db() {
        let atts = parse_text(FIXTURE_2026_4);
        // 三段拼接，与 data/rogue_apps.json 一致
        assert_eq!(
            row_by_name(&atts, "雅言慧读").package.as_deref(),
            Some("app.yayanhuiread.im.cipherlink.a20260629.k9m7x4q2r8v6n3p1")
        );
        // 公司名断在「有限公 / 司」中间（附件2 飞舟）
        let feizhou = atts[1]
            .rows
            .iter()
            .find(|r| r.name == "飞舟")
            .expect("附件2 应有飞舟");
        assert_eq!(feizhou.developer, "巧夺天宫（深圳）科技有限公司");
        assert_eq!(feizhou.package.as_deref(), Some("com.tgkw.imflutter"));
        // 续行同时带公司尾巴和包名（附件1 趣创云）
        let quchuangyun = row_by_name(&atts, "趣创云");
        assert_eq!(quchuangyun.developer, "吃不饱（宁波）信息技术服务有限公司");
        assert_eq!(quchuangyun.package.as_deref(), Some("com.nov.crow"));
    }

    #[test]
    fn merge_adds_only_and_is_idempotent() {
        let atts = parse_text(FIXTURE_2026_3);
        let ctx = EvidenceCtx {
            article: Some("https://example.gov/art.html"),
            pdf_url: "https://example.gov/attach.pdf",
            title: "关于涉诈情况突出APP的通报",
            batch: Some("2026年第三批"),
            date: "2026-11-16",
        };
        let mut db = RogueDb {
            schema: 1,
            updated: String::new(),
            apps: Vec::new(),
        };
        let (added1, appended1) = merge(&mut db, &atts, &ctx);
        assert_eq!(added1, 42);
        assert_eq!(appended1, 0);
        assert_eq!(db.apps.len(), 42);
        // 新条目的基本形态
        let mchat = db
            .apps
            .iter()
            .find(|a| a.name == "MChat")
            .expect("应有 MChat");
        assert_eq!(mchat.confidence, Confidence::Confirmed);
        assert_eq!(mchat.action, RogueAction::Uninstall);
        assert_eq!(mchat.behaviors, vec!["欺诈"]);
        assert_eq!(mchat.evidence.len(), 2);

        // 第二遍零新增
        let (added2, appended2) = merge(&mut db, &atts, &ctx);
        assert_eq!((added2, appended2), (0, 0));

        // 已有条目：人工备注不动，缺的证据补上
        let mut hand = RogueDb {
            schema: 1,
            updated: String::new(),
            apps: vec![RogueApp {
                package: "cjiaop.vnapd.navodeqw".to_string(),
                name: "MChat".to_string(),
                developer: Some("一起看（海口）科技有限公司".to_string()),
                behaviors: vec!["欺诈".to_string()],
                evidence: Vec::new(),
                confidence: Confidence::Confirmed,
                action: RogueAction::Uninstall,
                notes: Some("人工核对的备注，不许动".to_string()),
            }],
        };
        let (added3, appended3) = merge(&mut hand, &atts, &ctx);
        // 其余 41 个包照常新增；MChat 只追加证据
        assert_eq!((added3, appended3), (41, 2));
        assert_eq!(
            hand.apps[0].notes.as_deref(),
            Some("人工核对的备注，不许动")
        );
        assert_eq!(hand.apps[0].evidence.len(), 2);
    }

    #[test]
    fn html_probe_finds_pdf_links() {
        let page =
            r#"<a href="/pp/att/2026-12/xxx.pdf">附件</a><a href="https://other.site/y.pdf">x</a>"#;
        let links = pdf_links_in(page, "https://www.cqn.com.cn/pp/2026/12/art.html");
        assert_eq!(
            links,
            vec![
                "https://www.cqn.com.cn/pp/att/2026-12/xxx.pdf".to_string(),
                "https://other.site/y.pdf".to_string()
            ]
        );
    }
}

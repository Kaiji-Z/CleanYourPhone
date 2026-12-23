//! CleanYourPhone 规则库工具。
//!
//! 规则库（`data/`）是给普通用户看的数据，改动必须机器可查证：
//!
//! ```text
//! cargo run -p cyp-tools -- validate data/
//! cargo run -p cyp-tools -- import-cverc            # 抓取官方通报 → data/notices.json
//! cargo run -p cyp-tools -- import-miit             # 工信部涉诈通报 PDF → data/rogue_apps.json
//! cargo run -p cyp-tools -- import-xiaomi           # 合并 MIUI/HyperOS 清单 → data/china_vendor.json
//! cargo run -p cyp-tools -- import-vendor           # 上游 Oem 清单按厂商前缀 → data/china_vendor.json
//! cargo run -p cyp-tools -- import-translations     # 合并上游说明的中文翻译
//! cargo run -p cyp-tools -- merge-upstream          # 按国内清单重新生成对上游等级的修正
//! cargo run -p cyp-tools -- promote-elder           # 推广类预装条目晋升简易模式可见
//! ```
//!
//! 所有导入工具都是幂等的，并且**不会覆盖人工维护的内容**：已存在的条目保持原样。

mod cverc;
mod elder;
mod http;
mod miit;
mod translations;
mod upstream;
mod util;
mod validate;
mod vendor;
mod xiaomi;

use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "cyp-tools",
    version,
    about = "CleanYourPhone 规则库工具：校验、官方通报导入、第三方清单合并"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 校验规则库目录，任何一条不满足约束就以非零状态退出
    Validate {
        /// 规则库目录
        #[arg(default_value = "data")]
        data_dir: PathBuf,
    },
    /// 从国家计算机病毒应急处理中心网站导入官方通报
    ImportCverc {
        /// 输出文件
        #[arg(long, default_value = "data/notices.json")]
        out: PathBuf,
        /// 已入库的通报也重新抓取
        #[arg(long)]
        refresh: bool,
        /// 只处理最早入库时间之外的 N 篇（调试用）
        #[arg(long)]
        limit: Option<usize>,
        /// 保存原始网页的目录，便于离线重放
        #[arg(long)]
        cache_dir: Option<PathBuf>,
    },
    /// 合并 fadeltd/xiaomi-debloater 的 MIUI/HyperOS 清单
    ImportXiaomi {
        /// 本地 bloatware.json（不填则从 jsDelivr 下载）
        #[arg(long)]
        file: Option<PathBuf>,
        /// 输出文件
        #[arg(long, default_value = "data/china_vendor.json")]
        out: PathBuf,
    },
    /// 合并上游清单说明的中文翻译（uad-ng-zh 已译条目 + 人工翻译分片）
    ImportTranslations {
        /// 本地的 uad-ng-zh `uad_lists.zh.json`
        #[arg(long)]
        uad_ng_zh: Option<PathBuf>,
        /// 人工翻译分片目录（`tr_*.json`，包名 → 中文）
        #[arg(long)]
        parts: Option<PathBuf>,
        /// 上游清单，用来过滤掉已经不存在的包
        #[arg(long, default_value = "resources/assets/uad_lists.json")]
        upstream: PathBuf,
        /// 输出文件
        #[arg(long, default_value = "data/translations/uad_lists.zh.json")]
        out: PathBuf,
        /// 覆盖已有翻译（默认保留人工修改过的条目）
        #[arg(long)]
        force: bool,
    },
    /// 按国内预装清单重新生成对上游等级的修正
    MergeUpstream {
        /// 国内预装清单
        #[arg(long, default_value = "data/china_vendor.json")]
        data: PathBuf,
        /// 上游清单
        #[arg(long, default_value = "resources/assets/uad_lists.json")]
        upstream: PathBuf,
    },
    /// 把上游 UAD 清单按厂商合并进国内预装清单（OPPO/vivo/华为/荣耀/三星/魅族/中兴）
    ImportVendor {
        /// 上游清单
        #[arg(long, default_value = "resources/assets/uad_lists.json")]
        upstream: PathBuf,
        /// 中文翻译（有翻译的条目用中文名）
        #[arg(long, default_value = "data/translations/uad_lists.zh.json")]
        translations: PathBuf,
        /// 输出文件
        #[arg(long, default_value = "data/china_vendor.json")]
        out: PathBuf,
    },
    /// 把描述明确是广告 / 推广 / 信息流 / 数据上报的预装条目晋升为简易模式可见
    /// （幂等，只晋升不降级；判定标准见 `elder.rs` 的模块注释）
    PromoteElder {
        /// 国内预装清单
        #[arg(long, default_value = "data/china_vendor.json")]
        data: PathBuf,
    },
    /// 把译文回填进国内预装清单里还是英文的说明（幂等，只补缺；简易模式条目不动）
    BackfillTranslations {
        /// 国内预装清单
        #[arg(long, default_value = "data/china_vendor.json")]
        data: PathBuf,
        /// 中文译文
        #[arg(long, default_value = "data/translations/uad_lists.zh.json")]
        translations: PathBuf,
    },
    /// 从工业和信息化部涉诈APP通报附件 PDF 导入流氓应用记录
    ImportMiit {
        /// 通报附件 PDF 的下载地址（可多次）
        #[arg(long)]
        pdf: Vec<String>,
        /// 通报文章页地址（可多次；与 --pdf 按顺序配对，只给一个则共用）
        #[arg(long)]
        article: Vec<String>,
        /// 转载页地址（可多次；自动从页面 HTML 里找 .pdf 附件链接）
        #[arg(long)]
        html: Vec<String>,
        /// 本地 PDF 文件（调试/离线导入，需配 --pdf-url）
        #[arg(long)]
        file: Option<PathBuf>,
        /// 与 --file 搭配的附件下载地址（写进证据）
        #[arg(long)]
        pdf_url: Option<String>,
        /// 通报标题（默认「关于涉诈情况突出APP的通报」）
        #[arg(long)]
        title: Option<String>,
        /// 批次，如「2026年第五批」（默认从附件里解析）
        #[arg(long)]
        batch: Option<String>,
        /// 通报发布日期 YYYY-MM-DD
        #[arg(long)]
        date: String,
        /// 输出文件
        #[arg(long, default_value = "data/rogue_apps.json")]
        out: PathBuf,
        /// 保存原始 PDF 的目录，便于离线重放
        #[arg(long)]
        cache_dir: Option<PathBuf>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Validate { data_dir } => validate::run(&data_dir),
        Command::ImportCverc {
            out,
            refresh,
            limit,
            cache_dir,
        } => cverc::run(&out, refresh, limit, cache_dir.as_deref()),
        Command::ImportXiaomi { file, out } => xiaomi::run(file.as_deref(), &out),
        Command::ImportTranslations {
            uad_ng_zh,
            parts,
            upstream,
            out,
            force,
        } => translations::run(
            uad_ng_zh.as_deref(),
            parts.as_deref(),
            &upstream,
            &out,
            force,
        ),
        Command::MergeUpstream { data, upstream } => upstream::run(&data, &upstream),
        Command::ImportVendor {
            upstream,
            translations,
            out,
        } => vendor::run(&upstream, &translations, &out),
        Command::PromoteElder { data } => elder::run(&data),
        Command::BackfillTranslations { data, translations } => {
            translations::backfill_run(&data, &translations)
        }
        Command::ImportMiit {
            pdf,
            article,
            html,
            file,
            pdf_url,
            title,
            batch,
            date,
            out,
            cache_dir,
        } => miit::run(miit::MiitInput {
            pdfs: &pdf,
            articles: &article,
            html_pages: &html,
            file: file.as_deref(),
            pdf_url: pdf_url.as_deref(),
            title: title.as_deref(),
            batch: batch.as_deref(),
            date: &date,
            out: &out,
            cache_dir: cache_dir.as_deref(),
        }),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("错误：{message}");
            ExitCode::FAILURE
        }
    }
}

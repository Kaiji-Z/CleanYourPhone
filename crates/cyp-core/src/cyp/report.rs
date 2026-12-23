//! 体检报告：给人看（Markdown），给机器存（JSON）。
//!
//! 报告是“复检”的基础：下次体检时对比本次记录，就能发现“又装了什么新东西”。

use super::checkup::{CheckupResult, Severity};
use super::fixup::ExecutionReport;
use super::hardening::{ManualStep, VendorGuide};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// 一次体检 + 清理的完整记录
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub generated_at: String,
    pub device_summary: String,
    pub scanned_apps: usize,
    #[serde(default)]
    pub findings: Vec<super::checkup::Finding>,
    #[serde(default)]
    pub execution: Option<ExecutionSummary>,
    #[serde(default)]
    pub manual_steps: Vec<ManualStep>,
    #[serde(default)]
    pub notes: Vec<String>,
}

/// 执行摘要（完整结果存在旁边，报告里只放人要看的部分）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionSummary {
    pub dry_run: bool,
    pub ok: usize,
    pub failed: usize,
    pub backup_path: Option<String>,
}

impl From<&ExecutionReport> for ExecutionSummary {
    fn from(report: &ExecutionReport) -> Self {
        Self {
            dry_run: report.dry_run,
            ok: report.applied.iter().filter(|a| a.ok).count(),
            failed: report.applied.iter().filter(|a| !a.ok).count(),
            backup_path: report.backup_path.clone(),
        }
    }
}

/// HTML 转义。应用名来自手机上的任意 APK，必须当不可信输入处理
fn esc(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

impl Report {
    /// HTML 报告的内嵌样式
    const CSS: &str = "body{font-family:\"Noto Sans SC\",\"Microsoft YaHei\",system-ui,sans-serif;max-width:820px;margin:32px auto;padding:0 20px;color:#222;line-height:1.6}
h1{font-size:22px;margin:0 0 4px}
.sub{color:#666;font-size:13px;margin-bottom:20px}
table{border-collapse:collapse;width:100%;font-size:14px}
th,td{border:1px solid #ddd;padding:8px;text-align:left;vertical-align:top}
th{background:#f5f5f5}
.a{color:#0a7;font-weight:600}
.b{color:#c80;font-weight:600}
.hi{color:#c00;font-weight:600}
ol{padding-left:22px}
.ev{color:#555;font-size:12px;word-break:break-all}
@media print{body{margin:0;max-width:none;font-size:12px}h1{font-size:18px}tr{page-break-inside:avoid}}
";

    /// 从体检与执行结果组装报告
    #[must_use]
    pub fn new(
        checkup: &CheckupResult,
        execution: Option<&ExecutionReport>,
        guide: Option<&VendorGuide>,
    ) -> Self {
        Self {
            generated_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            device_summary: checkup.device_summary.clone(),
            scanned_apps: checkup.scanned_apps,
            findings: checkup.findings.clone(),
            execution: execution.map(ExecutionSummary::from),
            manual_steps: guide.map_or_else(Vec::new, |g| g.hardening.clone()),
            notes: checkup.warnings.clone(),
        }
    }

    fn severity_label(severity: Severity) -> &'static str {
        match severity {
            Severity::High => "高",
            Severity::Medium => "中",
            Severity::Low => "低",
        }
    }

    fn tier_label(tier: super::plan::Tier) -> &'static str {
        match tier {
            super::plan::Tier::A => "A（默认处理）",
            super::plan::Tier::B => "B（建议确认）",
            super::plan::Tier::C => "C（高级）",
        }
    }

    /// 给人看的 Markdown 报告
    #[must_use]
    pub fn markdown(&self) -> String {
        use std::fmt::Write as _;
        // Markdown 用 LF 换行，Windows 上打印出来也一样
        const NL: &str = "\n";
        let mut out = String::new();
        let _ = write!(
            out,
            "# 擦机 体检报告{nl}{nl}- 时间：{}{nl}- 设备：{}{nl}- 检查应用数：{}{nl}",
            self.generated_at,
            self.device_summary,
            self.scanned_apps,
            nl = NL
        );
        if let Some(execution) = &self.execution {
            if execution.dry_run {
                let _ = write!(out, "- 本次为演练，未修改设备{nl}", nl = NL);
            } else {
                let _ = write!(
                    out,
                    "- 已处理 {} 项（失败 {} 项）{nl}",
                    execution.ok,
                    execution.failed,
                    nl = NL
                );
            }
            if let Some(path) = &execution.backup_path {
                let _ = write!(out, "- 快照：`{path}`{nl}", nl = NL);
            }
        }
        let _ = write!(out, "{nl}", nl = NL);

        let _ = write!(out, "## 发现项{nl}{nl}", nl = NL);
        if self.findings.is_empty() {
            let _ = write!(out, "没有发现问题，继续保持。{nl}", nl = NL);
        } else {
            let _ = writeln!(
                out,
                "| 严重度 | 档位 | 应用 | 问题 | 说明 |{nl}|---|---|---|---|---|",
                nl = NL
            );
            for f in &self.findings {
                // 应用名来自手机上的 APK，里面什么字符都可能有；`|` 和换行会把表格这一行撑破
                let name = f
                    .label
                    .as_deref()
                    .unwrap_or(&f.package)
                    .replace('|', "／")
                    .replace('\n', " ");
                let detail = f.detail.replace('|', "／").replace('\n', " ");
                let title = f.title.replace('|', "／").replace('\n', " ");
                let _ = writeln!(
                    out,
                    "| {} | {} | {name} | {title} | {detail} |",
                    Self::severity_label(f.severity),
                    Self::tier_label(f.tier),
                );
            }
            let _ = write!(out, "{nl}### 证据与出处{nl}{nl}", nl = NL);
            for f in &self.findings {
                for e in &f.evidence {
                    let _ = writeln!(out, "- {e}");
                }
            }
        }

        if !self.manual_steps.is_empty() {
            let _ = write!(out, "{nl}## 还需要手动完成的事{nl}{nl}", nl = NL);
            for (i, step) in self.manual_steps.iter().enumerate() {
                match &step.path {
                    Some(path) => {
                        let _ = writeln!(
                            out,
                            "{}. **{}**（{path}）：{}",
                            i + 1,
                            step.title,
                            step.detail
                        );
                    }
                    None => {
                        let _ = writeln!(out, "{}. **{}**：{}", i + 1, step.title, step.detail);
                    }
                }
            }
        }

        if !self.notes.is_empty() {
            let _ = write!(out, "{nl}## 备注{nl}{nl}", nl = NL);
            for note in &self.notes {
                let _ = writeln!(out, "- {note}");
            }
        }
        out
    }

    /// 可打印的 HTML 报告（样式内嵌，单文件，双击即可在浏览器里打开或打印）
    #[must_use]
    pub fn html(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        let _ = write!(
            out,
            "<!doctype html>\n<html lang=\"zh-CN\">\n<head>\n<meta charset=\"utf-8\">\n\
             <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
             <title>擦机 体检报告</title>\n<style>\n{}",
            Self::CSS
        );
        let _ = write!(
            out,
            "</style>\n</head>\n<body>\n<h1>擦机 体检报告</h1>\n\
             <div class=\"sub\">时间：{} · 设备：{} · 检查应用数：{}</div>\n",
            esc(&self.generated_at),
            esc(&self.device_summary),
            self.scanned_apps
        );
        if let Some(execution) = &self.execution {
            if execution.dry_run {
                let _ = writeln!(out, "<p>本次为演练，未修改设备。</p>");
            } else {
                let snapshot = execution
                    .backup_path
                    .as_ref()
                    .map_or_else(String::new, |p| format!(" · 快照：<code>{}</code>", esc(p)));
                let _ = writeln!(
                    out,
                    "<p>已处理 {} 项（失败 {} 项）{}<button onclick=\"window.print()\">打印</button></p>",
                    execution.ok, execution.failed, snapshot
                );
            }
        }
        self.html_findings(&mut out);
        self.html_manual_and_notes(&mut out);
        let _ = writeln!(
            out,
            "<p class=\"sub\">报告由 CleanYourPhone（擦机）生成。通报信息来自官方公开内容，仅陈述事实；如与实际情况不符，以官方最新发布为准。</p>\n</body>\n</html>"
        );
        out
    }

    /// HTML 报告的发现项表格与证据列表
    fn html_findings(&self, out: &mut String) {
        use std::fmt::Write as _;
        let _ = writeln!(out, "<h2>发现项</h2>");
        if self.findings.is_empty() {
            let _ = writeln!(out, "<p>没有发现问题，继续保持。</p>");
            return;
        }
        let _ = writeln!(
            out,
            "<table><tr><th>严重度</th><th>档位</th><th>应用</th><th>问题</th><th>说明</th></tr>"
        );
        for f in &self.findings {
            let name = esc(f.label.as_deref().unwrap_or(&f.package));
            let (tier, class) = match f.tier {
                super::plan::Tier::A => ("A 默认处理", "a"),
                super::plan::Tier::B => ("B 建议确认", "b"),
                super::plan::Tier::C => ("C 高级", ""),
            };
            let severity = match f.severity {
                Severity::High => "<span class=\"hi\">高</span>",
                Severity::Medium => "中",
                Severity::Low => "低",
            };
            let _ = writeln!(
                out,
                "<tr><td>{severity}</td><td class=\"{class}\">{tier}</td><td>{name}</td><td>{}</td><td>{}</td></tr>",
                esc(&f.title),
                esc(&f.detail)
            );
        }
        let _ = writeln!(out, "</table>\n<h3>证据与出处</h3><ul>");
        for f in &self.findings {
            for e in &f.evidence {
                let _ = writeln!(out, "<li class=\"ev\">{}</li>", esc(e));
            }
        }
        let _ = writeln!(out, "</ul>");
    }

    /// HTML 报告的手动步骤与备注
    fn html_manual_and_notes(&self, out: &mut String) {
        use std::fmt::Write as _;
        if !self.manual_steps.is_empty() {
            let _ = writeln!(out, "<h2>还需要手动完成的事</h2><ol>");
            for step in &self.manual_steps {
                let path = step
                    .path
                    .as_ref()
                    .map_or_else(String::new, |p| format!("（{}）", esc(p)));
                let _ = writeln!(
                    out,
                    "<li><strong>{}</strong>{}：{}</li>",
                    esc(&step.title),
                    path,
                    esc(&step.detail)
                );
            }
            let _ = writeln!(out, "</ol>");
        }
        if !self.notes.is_empty() {
            let _ = writeln!(out, "<h2>备注</h2><ul>");
            for note in &self.notes {
                let _ = writeln!(out, "<li>{}</li>", esc(note));
            }
            let _ = writeln!(out, "</ul>");
        }
    }

    /// 与 Markdown 报告同名的 HTML 报告路径
    #[must_use]
    pub fn html_path(markdown_path: &std::path::Path) -> PathBuf {
        markdown_path.with_extension("html")
    }

    /// 保存 JSON、Markdown 与 HTML，返回 `(json 路径, markdown 路径)`
    pub fn save(&self, dir: &std::path::Path) -> Result<(PathBuf, PathBuf), String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
        let json_path = dir.join(format!("report_{stamp}.json"));
        let md_path = dir.join(format!("report_{stamp}.md"));
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&json_path, json).map_err(|e| e.to_string())?;
        std::fs::write(&md_path, self.markdown()).map_err(|e| e.to_string())?;
        std::fs::write(Self::html_path(&md_path), self.html()).map_err(|e| e.to_string())?;
        Ok((json_path, md_path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cyp::checkup::Finding;
    use crate::cyp::plan::{Action, Tier};

    fn sample_report() -> Report {
        let checkup = CheckupResult {
            device_summary: "Redmi K40 · HyperOS 2.0 · Android 14 · 国行".to_string(),
            scanned_apps: 42,
            findings: vec![Finding {
                id: "rogue:com.x".to_string(),
                package: "com.x".to_string(),
                label: Some("清理大师".to_string()),
                kind: "rogue_app".to_string(),
                tier: Tier::A,
                severity: Severity::High,
                title: "清理大师：有官方记录的流氓应用".to_string(),
                detail: "记录的行为：广告弹窗、诱导安装。".to_string(),
                evidence: vec![
                    "CVERC（2026-12-02）：http://www.cverc.org.cn/zxdt/report20261202.htm"
                        .to_string(),
                ],
                suggested: Action::Uninstall("com.x".to_string()),
            }],
            ..CheckupResult::default()
        };
        Report::new(&checkup, None, None)
    }

    #[test]
    fn markdown_contains_findings_and_evidence() {
        let report = sample_report();
        let md = report.markdown();
        assert!(md.contains("体检报告"));
        assert!(md.contains("清理大师"));
        assert!(md.contains("report20261202.htm"));
        assert!(md.contains("Redmi K40"));
    }

    #[test]
    fn saves_json_markdown_and_printable_html() {
        let dir = tempfile::tempdir().unwrap();
        let report = sample_report();
        let (json, md) = report.save(dir.path()).unwrap();
        assert!(json.is_file());
        assert!(md.is_file());
        let text = std::fs::read_to_string(json).unwrap();
        let parsed: Report = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed.scanned_apps, 42);
        assert!(std::fs::read_to_string(&md).unwrap().contains("体检报告"));
        let html_path = Report::html_path(&md);
        assert!(html_path.is_file(), "HTML 报告应当与 Markdown 一起生成");
        let html = std::fs::read_to_string(&html_path).unwrap();
        assert!(html.contains("<!doctype html>") && html.contains("清理大师"));
        assert!(html.contains("A 默认处理") && html.contains("report20261202.htm"));
        // 文本里的尖括号必须转义，否则报告里的应用名可以注入脚本
        let mut evil = sample_report();
        evil.findings[0].label = Some("<script>alert(1)</script>".into());
        let rendered = evil.html();
        assert!(!rendered.contains("<script>alert"));
        assert!(rendered.contains("&lt;script&gt;"));
    }

    #[test]
    fn execution_summary_counts() {
        let report = ExecutionReport {
            dry_run: false,
            applied: vec![
                crate::cyp::fixup::AppliedAction {
                    action: Action::Uninstall("a".to_string()),
                    ok: true,
                    output: String::new(),
                    verified: Some(true),
                },
                crate::cyp::fixup::AppliedAction {
                    action: Action::Disable("b".to_string()),
                    ok: false,
                    output: "boom".to_string(),
                    verified: None,
                },
            ],
            backup_path: None,
            warnings: vec![],
        };
        let summary = ExecutionSummary::from(&report);
        assert_eq!(summary.ok, 1);
        assert_eq!(summary.failed, 1);
    }
}

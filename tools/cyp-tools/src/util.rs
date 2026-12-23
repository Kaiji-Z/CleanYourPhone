//! 读写与小工具

use chrono::{Datelike, NaiveDate};
use std::fs;
use std::path::Path;

/// 今天的日期 `YYYY-MM-DD`
pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// 是否是合法的安卓包名（至少两段；`android` 是包管理器里的特例）
#[must_use]
pub fn is_valid_package(package: &str) -> bool {
    if package == "android" {
        return true;
    }
    let mut parts = package.split('.');
    let valid = |part: &str| {
        part.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            && part
                .as_bytes()
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || *b == b'_')
    };
    parts.next().is_some_and(valid) && parts.next().is_some_and(valid) && parts.all(valid)
}

/// 是否含中日韩文字
#[must_use]
pub fn has_cjk(text: &str) -> bool {
    text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
}

/// 是否是 `YYYY-MM-DD` 形式的合法日期（2010 年以前视为解析错误：通报和曝光最早追溯到 2014 年）
#[must_use]
pub fn is_iso_date(text: &str) -> bool {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").is_ok_and(|d| d.year() >= 2010)
}

/// 解析 JSON 文件
pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// 以两空格缩进写出 JSON 文件（末尾带换行）
pub fn write_json<T: serde::Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let mut text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    text.push('\n');
    fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// 去掉 HTML 标签并还原常见实体，压缩空白
#[must_use]
pub fn html_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    // `&amp;` 必须最后还原，否则会把后面实体的 `&` 也拆掉
    let replaced = out
        .replace("&nbsp;", " ")
        .replace("&ldquo;", "“")
        .replace("&rdquo;", "”")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    replaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_names() {
        for ok in ["com.tencent.mm", "cn.com.spdb.x", "com_MIUI.a1", "android"] {
            assert!(is_valid_package(ok), "{ok}");
        }
        for bad in ["", "com..x", "com.x y", "1com.x", "com.x-", "nodots"] {
            assert!(!is_valid_package(bad), "{bad}");
        }
    }

    #[test]
    fn html_unescape() {
        assert_eq!(html_text("<p>a&nbsp;&amp;b</p>"), "a &b");
        assert_eq!(html_text("《Grab》（版本1）"), "《Grab》（版本1）");
    }

    #[test]
    fn dates() {
        assert!(is_iso_date("2026-12-02"));
        assert!(is_iso_date("2014-03-15"));
        assert!(!is_iso_date("2009-12-31"));
        assert!(!is_iso_date("2026-13-02"));
        assert!(!is_iso_date("2026/12/02"));
    }
}

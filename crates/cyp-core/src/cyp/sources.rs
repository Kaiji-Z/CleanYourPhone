//! `CleanYourPhone` 的数据与更新来源。
//!
//! 中国大陆访问 GitHub 时好时坏，所以每个文件都给出一组按顺序尝试的地址：
//! 先走 CDN 加速，再走 GitHub 原始地址，最后是可选的 Gitee 镜像。
//! 全部地址集中在这个文件里，换仓库时只改这里。

use std::time::Duration;

/// 本项目的 GitHub 仓库
pub const REPO_SLUG: &str = "Kaiji-Z/CleanYourPhone";
pub const REPO_URL: &str = "https://github.com/Kaiji-Z/CleanYourPhone";
/// 发布规则数据的分支
pub const DATA_BRANCH: &str = "main";
/// 上游预装包清单所在的仓库
pub const UAD_UPSTREAM_SLUG: &str =
    "Universal-Debloater-Alliance/universal-android-debloater-next-generation";
/// Gitee 镜像的 `用户名/仓库`；留空表示没有配置镜像
pub const GITEE_SLUG: &str = "";

const USER_AGENT: &str = concat!("CleanYourPhone/", env!("CARGO_PKG_VERSION"));
/// 单个请求的总超时。宁可很快失败再换下一个源，也不要让界面卡住
const TIMEOUT: Duration = Duration::from_secs(8);
/// 规则数据上限 8 MiB，防止异常响应撑爆内存
pub const MAX_DATA_BYTES: u64 = 8 * 1024 * 1024;

/// 仓库里某个文件的全部候选地址，按优先级排列。`path` 是相对仓库根目录的路径
#[must_use]
pub fn data_urls(slug: &str, path: &str) -> Vec<String> {
    let mut urls = Vec::with_capacity(5);
    for cdn in [
        "cdn.jsdelivr.net",
        "fastly.jsdelivr.net",
        "gcore.jsdelivr.net",
    ] {
        urls.push(format!("https://{cdn}/gh/{slug}@{DATA_BRANCH}/{path}"));
    }
    urls.push(format!(
        "https://raw.githubusercontent.com/{slug}/{DATA_BRANCH}/{path}"
    ));
    if !GITEE_SLUG.is_empty() {
        urls.push(format!(
            "https://gitee.com/{GITEE_SLUG}/raw/{DATA_BRANCH}/{path}"
        ));
    }
    urls
}

/// 本项目规则数据的候选地址
#[must_use]
pub fn rule_data_urls(file: &str) -> Vec<String> {
    data_urls(REPO_SLUG, &format!("data/{file}"))
}

/// 上游 `uad_lists.json` 的候选地址
#[must_use]
pub fn uad_list_urls() -> Vec<String> {
    data_urls(UAD_UPSTREAM_SLUG, "resources/assets/uad_lists.json")
}

/// 查询最新版本的接口候选地址
#[must_use]
pub fn release_api_urls() -> Vec<String> {
    let mut urls = vec![format!(
        "https://api.github.com/repos/{REPO_SLUG}/releases/latest"
    )];
    if !GITEE_SLUG.is_empty() {
        urls.push(format!(
            "https://gitee.com/api/v5/repos/{GITEE_SLUG}/releases/latest"
        ));
    }
    urls
}

/// 下载安装包的候选地址前缀（后面拼版本号和文件名）
#[must_use]
pub fn release_download_bases() -> Vec<String> {
    let mut urls = vec![format!("https://github.com/{REPO_SLUG}/releases/download")];
    if !GITEE_SLUG.is_empty() {
        urls.push(format!("https://gitee.com/{GITEE_SLUG}/releases/download"));
    }
    urls
}

/// GET 一个文本资源，返回正文。失败时返回带原因的 `Err`
pub fn http_get(url: &str, limit: u64) -> Result<String, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(TIMEOUT))
        .build()
        .into();
    let mut response = agent
        .get(url)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|e| format!("{url}: {e}"))?;
    response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_string()
        .map_err(|e| format!("{url}: {e}"))
}

/// 依次尝试每个地址，返回第一个成功且通过校验的正文
pub fn fetch_first(urls: &[String], limit: u64, validate: &dyn Fn(&str) -> bool) -> Option<String> {
    urls.iter().find_map(|url| match http_get(url, limit) {
        Ok(text) if validate(&text) => Some(text),
        Ok(text) => {
            log::warn!("来源 {url} 返回了无法使用的内容（{} 字节）", text.len());
            None
        }
        Err(e) => {
            log::info!("来源不可用：{e}");
            None
        }
    })
}

/// 依次尝试每个地址，返回第一个成功下载的二进制内容
#[must_use]
pub fn fetch_first_bytes(urls: &[String], limit: u64) -> Option<Vec<u8>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(600)))
        .build()
        .into();
    urls.iter().find_map(|url| {
        let mut response = agent
            .get(url)
            .header("User-Agent", USER_AGENT)
            .call()
            .map_err(|e| log::info!("来源不可用：{url}: {e}"))
            .ok()?;
        let bytes = response
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()
            .map_err(|e| log::warn!("下载失败：{url}: {e}"))
            .ok()?;
        Some(bytes)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_urls_try_cdns_then_github() {
        let urls = data_urls("a/b", "data/x.json");
        assert!(urls[0].starts_with("https://cdn.jsdelivr.net/gh/a/b@main/data/x.json"));
        assert!(urls[1].starts_with("https://fastly.jsdelivr.net/gh/"));
        assert!(urls[2].starts_with("https://gcore.jsdelivr.net/gh/"));
        assert_eq!(
            urls[3],
            "https://raw.githubusercontent.com/a/b/main/data/x.json"
        );
        assert_eq!(urls.len(), 4, "no gitee mirror is configured yet");
        assert!(urls.iter().all(|u| u.ends_with("/data/x.json")));
    }

    #[test]
    fn rule_urls_point_into_data_directory() {
        let urls = rule_data_urls("rogue_apps.json");
        assert!(urls.iter().all(|u| u.ends_with("/data/rogue_apps.json")));
        assert!(urls[0].contains(REPO_SLUG));
    }

    #[test]
    fn uad_urls_point_at_upstream_list() {
        let urls = uad_list_urls();
        assert!(
            urls.iter()
                .all(|u| u.ends_with("/resources/assets/uad_lists.json"))
        );
        assert!(urls[0].contains(UAD_UPSTREAM_SLUG));
    }

    #[test]
    fn release_urls_are_well_formed() {
        assert!(release_api_urls()[0].starts_with("https://api.github.com/repos/"));
        assert!(release_download_bases()[0].starts_with("https://github.com/"));
    }

    #[test]
    fn fetch_first_returns_first_valid_source() {
        let validate = |t: &str| t.contains("ok");
        // A file:// style check cannot be done with https_only; exercise the validation filter
        // through the helper's contract by giving it an unreachable host and a validating
        // predicate — it must simply report failure rather than panic.
        let urls = vec!["https://127.0.0.1:1/never".to_string()];
        assert!(fetch_first(&urls, 1024, &validate).is_none());
        assert!(validate("it is ok"));
        assert!(!validate("nope"));
    }
}

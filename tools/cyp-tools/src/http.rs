//! 带 gzip、浏览器 UA 的最小 HTTP 客户端（只给数据工具用，运行时用 `cyp_core::cyp::sources`）

use std::time::Duration;

pub const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36";

const MAX_BYTES: u64 = 16 * 1024 * 1024;

/// GET 一个地址，返回解码后的正文
pub fn get(url: &str, referer: Option<&str>) -> Result<String, String> {
    let mut request = agent().get(url).header("User-Agent", BROWSER_UA);
    if let Some(referer) = referer {
        request = request.header("Referer", referer);
    }
    let mut response = request.call().map_err(|e| format!("{url}: {e}"))?;
    response
        .body_mut()
        .with_config()
        .limit(MAX_BYTES)
        .read_to_string()
        .map_err(|e| format!("{url}: {e}"))
}

/// GET 一个地址，返回原始字节（给 PDF 附件用）
pub fn get_bytes(url: &str) -> Result<Vec<u8>, String> {
    let mut response = agent()
        .get(url)
        .header("User-Agent", BROWSER_UA)
        .call()
        .map_err(|e| format!("{url}: {e}"))?;
    response
        .body_mut()
        .with_config()
        .limit(MAX_BYTES)
        .read_to_vec()
        .map_err(|e| format!("{url}: {e}"))
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(40)))
        .max_redirects(5)
        .build()
        .into()
}

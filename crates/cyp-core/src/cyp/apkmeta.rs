//! 从手机上的 APK 里读出应用显示名和图标。
//!
//! `pm list packages` 只给包名，`dumpsys package` 也没有应用名，而老人和子女只认名字。
//! 设备上不需要任何辅助程序：拿到 APK 路径后，用每台安卓都有的 toybox `tail` / `head`
//! 只读出文件末尾的 zip 目录，再读出 `AndroidManifest.xml` 和 `resources.arsc` 两个条目，
//! 解析在电脑上完成（见 [`super::apkparse`]）。一个应用通常只要 3 次 adb 调用，不用把
//! 几十上百 MB 的整包拉回来。
//!
//! 读出来的名字按 `包名 + APK 路径` 缓存在配置目录里：应用没有更新（路径没变）就直接复用。

use super::apkparse::{ApkMeta, ByteSource, read_apk};
use crate::CONFIG_DIR;
use crate::adb::ACommand;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};

/// 一次 `exec-out` 里读多个区间时，区间之间的分隔标记
const SPLIT: &[u8] = b"\n--CYP--\n";
/// 同时读取的应用数。adb 服务端支持多个客户端并发，4 路能把总耗时压到四分之一
const WORKERS: usize = 4;
/// 名字缓存的条目上限，超过就清空重来
const MAX_CACHE: usize = 8000;

/// 手机上的一个 APK
struct DeviceApk<'a> {
    serial: &'a str,
    path: &'a str,
    size: u64,
}

impl ByteSource for DeviceApk<'_> {
    fn len(&self) -> u64 {
        self.size
    }

    fn read_many(&mut self, ranges: &[(u64, u64)]) -> Result<Vec<Vec<u8>>, String> {
        if ranges.is_empty() {
            return Ok(Vec::new());
        }
        // `tail -c +N` 从第 N 个字节开始输出（从 1 数），`head -c M` 只取 M 个字节。
        // 多个区间在同一次调用里顺序输出，用分隔标记切开
        let script = ranges
            .iter()
            .map(|(start, len)| format!("tail -c +{} '{}' | head -c {}", start + 1, self.path, len))
            .collect::<Vec<_>>()
            .join("; echo; echo --CYP--; ");
        let out = ACommand::new().exec_out(self.serial).raw(&script)?;
        let parts = split_bytes(&out, SPLIT);
        if parts.len() != ranges.len() {
            return Err(format!(
                "读取 APK 片段失败：期望 {} 段，实际 {} 段",
                ranges.len(),
                parts.len()
            ));
        }
        for (part, (_, len)) in parts.iter().zip(ranges) {
            if u64::try_from(part.len()).unwrap_or(u64::MAX) > *len {
                return Err("读取 APK 片段失败：返回的数据比请求的长".to_string());
            }
        }
        Ok(parts)
    }
}

/// 按多字节分隔符切开字节串
fn split_bytes(data: &[u8], separator: &[u8]) -> Vec<Vec<u8>> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut position = 0;
    while position + separator.len() <= data.len() {
        if &data[position..position + separator.len()] == separator {
            parts.push(data[start..position].to_vec());
            position += separator.len();
            start = position;
        } else {
            position += 1;
        }
    }
    parts.push(data[start..].to_vec());
    parts
}

/// APK 文件的长度
fn file_size(serial: &str, path: &str) -> Result<u64, String> {
    // toybox 的 stat 支持 `-c %s`；个别老系统不支持时退回到 wc
    for script in [format!("stat -c %s '{path}'"), format!("wc -c < '{path}'")] {
        if let Ok(out) = ACommand::new().shell(serial).raw(&script)
            && let Some(size) = out.split_whitespace().next()
            && let Ok(size) = size.parse::<u64>()
        {
            return Ok(size);
        }
    }
    Err(format!("读不到 APK 的长度：{path}"))
}

fn device_apk<'a>(serial: &'a str, path: &'a str) -> Result<DeviceApk<'a>, String> {
    Ok(DeviceApk {
        serial,
        path,
        size: file_size(serial, path)?,
    })
}

/// 读取一个应用的名字（可选连图标一起）
pub fn read_meta(serial: &str, apk_path: &str, want_icon: bool) -> Result<ApkMeta, String> {
    read_apk(&mut device_apk(serial, apk_path)?, want_icon)
}

/// 一个待读取的应用：包名与它的 APK 路径
#[derive(Debug, Clone)]
pub struct ApkRef {
    pub package: String,
    pub apk_path: String,
}

/// 名字缓存：`包名|APK 路径` → 显示名
static LABEL_CACHE: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(|| {
    let labels = std::fs::read_to_string(cache_path())
        .ok()
        .and_then(|text| serde_json::from_str::<HashMap<String, String>>(&text).ok())
        .unwrap_or_default();
    Mutex::new(labels)
});

fn cache_path() -> PathBuf {
    CONFIG_DIR.join("cyp").join("labels.json")
}

fn cache_key(package: &str, apk_path: &str) -> String {
    format!("{package}|{apk_path}")
}

/// 清空名字缓存
pub fn clear_label_cache() {
    LABEL_CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
    let _ignored = std::fs::remove_file(cache_path());
}

/// 读一批应用的名字，返回 `包名 → 显示名`。读不到的应用不出现在结果里，调用方用包名兜底。
///
/// `progress` 在每处理完一个应用时被调用一次：`(已完成, 总数)`。
pub fn read_labels<I>(
    serial: &str,
    apks: I,
    progress: &(dyn Fn(usize, usize) + Send + Sync),
) -> HashMap<String, String>
where
    I: IntoIterator<Item = ApkRef> + Send,
{
    let apks: Vec<ApkRef> = apks.into_iter().collect();
    let total = apks.len();
    let cached = {
        let mut cache = LABEL_CACHE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if cache.len() > MAX_CACHE {
            cache.clear();
        }
        cache.clone()
    };

    // 命中缓存的不用连手机
    let pending: Vec<ApkRef> = apks
        .iter()
        .filter(|apk| !cached.contains_key(&cache_key(&apk.package, &apk.apk_path)))
        .cloned()
        .collect();
    let skipped = apks.len() - pending.len();
    if skipped > 0 {
        progress(skipped, total);
    }

    let fresh: Mutex<HashMap<String, String>> = Mutex::new(HashMap::new());
    let done = AtomicUsize::new(0);
    let chunk_size = pending.len().div_ceil(WORKERS).max(1);
    std::thread::scope(|scope| {
        for chunk in pending.chunks(chunk_size) {
            let (fresh, done) = (&fresh, &done);
            scope.spawn(move || {
                for apk in chunk {
                    let key = cache_key(&apk.package, &apk.apk_path);
                    if let Ok(meta) = read_meta(serial, &apk.apk_path, false)
                        && let Some(label) = meta.label
                    {
                        fresh
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .insert(key, label);
                    }
                    let finished = skipped + done.fetch_add(1, Ordering::Relaxed) + 1;
                    progress(finished.min(total), total);
                }
            });
        }
    });

    let fresh = fresh
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut result = HashMap::new();
    for apk in &apks {
        let key = cache_key(&apk.package, &apk.apk_path);
        if let Some(label) = fresh.get(&key).or_else(|| cached.get(&key)) {
            result.insert(apk.package.clone(), label.clone());
        }
    }
    if !fresh.is_empty() {
        let mut cache = LABEL_CACHE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        cache.extend(fresh);
        if let Some(parent) = cache_path().parent() {
            let _ignored = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string(&*cache) {
            let _ignored = std::fs::write(cache_path(), text);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_handles_binary_and_empty_parts() {
        let data = [b"abc".as_slice(), SPLIT, b"".as_slice(), SPLIT, b"de\nf"].concat();
        let parts = split_bytes(&data, SPLIT);
        assert_eq!(
            parts,
            [b"abc".to_vec(), Vec::<u8>::new(), b"de\nf".to_vec()]
        );
        assert_eq!(
            split_bytes(b"no separator", SPLIT),
            [b"no separator".to_vec()]
        );
        assert_eq!(split_bytes(b"", SPLIT), [Vec::<u8>::new()]);
    }

    #[test]
    fn cache_key_separates_package_and_path() {
        assert_eq!(cache_key("com.a", "/x/base.apk"), "com.a|/x/base.apk");
        assert_ne!(
            cache_key("com.a", "/x/base.apk"),
            cache_key("com.a", "/y/base.apk")
        );
    }
}

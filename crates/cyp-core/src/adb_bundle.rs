//! 内置的 Android platform-tools。
//!
//! 上游只从 `PATH` 里找 `adb`，普通用户装不上。CleanYourPhone 把固定版本（见 `build.rs`）
//! 的 `adb` 和许可声明嵌进可执行文件，第一次运行时释放到缓存目录。
//! 用户的查找顺序见 [`crate::adb::adb_program`]。

use crate::CACHE_DIR;
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use zip::ZipArchive;

/// 内置的 platform-tools 版本号，由 `build.rs` 从官方归档里读出后写入
pub const VERSION: &str = env!("CYP_PLATFORM_TOOLS_VERSION");

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[allow(
    clippy::large_include_file,
    reason = "bundling adb is the whole point of this module"
)]
const ZIP_BYTES: &[u8] = include_bytes!(env!("CYP_PLATFORM_TOOLS_ZIP"));

/// 当前平台上 adb 可执行文件的名字
#[must_use]
pub const fn adb_file_name() -> &'static str {
    if cfg!(windows) { "adb.exe" } else { "adb" }
}

#[derive(Debug)]
pub enum BundleError {
    /// 这个平台没有内置 adb
    NotBundled,
    Io(String),
    Corrupt(String),
}

impl std::fmt::Display for BundleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotBundled => f.write_str("这个平台没有内置 adb"),
            Self::Io(e) => write!(f, "无法写入缓存目录：{e}"),
            Self::Corrupt(e) => write!(f, "内置的 platform-tools 损坏：{e}"),
        }
    }
}

impl std::error::Error for BundleError {}

/// 是否带内置 adb
#[must_use]
pub const fn is_bundled() -> bool {
    cfg!(any(windows, target_os = "macos", target_os = "linux")) && !VERSION.is_empty()
}

/// 确保内置的 platform-tools 已经释放到缓存目录，返回它所在的目录。
/// 重复调用是廉价的：释放过一次之后只做两次文件存在性检查
pub fn ensure_bundled() -> Result<PathBuf, BundleError> {
    if !is_bundled() {
        return Err(BundleError::NotBundled);
    }
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    {
        let root = CACHE_DIR.join("platform-tools");
        let dir = root.join(VERSION);
        if dir.join(".complete").is_file() && dir.join(adb_file_name()).is_file() {
            return Ok(dir);
        }
        fs::create_dir_all(&root).map_err(|e| BundleError::Io(e.to_string()))?;
        // 先在临时目录里解压，成功后再整体换上去，中断不会留下半截文件
        let staging = root.join(format!(".staging-{}", std::process::id()));
        let _ = fs::remove_dir_all(&staging);
        let result = (|| {
            extract(ZIP_BYTES, &staging)?;
            let extracted = staging.join("platform-tools");
            if !extracted.join(adb_file_name()).is_file() {
                return Err(BundleError::Corrupt("归档里没有 adb".to_string()));
            }
            fs::write(extracted.join(".complete"), VERSION)
                .map_err(|e| BundleError::Io(e.to_string()))?;
            if dir.exists() {
                let _ = fs::remove_dir_all(&dir);
            }
            fs::rename(&extracted, &dir).map_err(|e| BundleError::Io(e.to_string()))?;
            Ok(dir)
        })();
        let _ = fs::remove_dir_all(&staging);
        result
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        Err(BundleError::NotBundled)
    }
}

fn extract(bytes: &[u8], dest: &Path) -> Result<(), BundleError> {
    let mut archive =
        ZipArchive::new(io::Cursor::new(bytes)).map_err(|e| BundleError::Corrupt(e.to_string()))?;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| BundleError::Corrupt(e.to_string()))?;
        // `enclosed_name` rejects absolute paths and `..`, so an archive cannot escape `dest`.
        let Some(relative) = entry.enclosed_name() else {
            return Err(BundleError::Corrupt(format!(
                "不安全的路径：{}",
                entry.name()
            )));
        };
        let out = dest.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&out).map_err(|e| BundleError::Io(e.to_string()))?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(|e| BundleError::Io(e.to_string()))?;
        }
        let mut file = fs::File::create(&out).map_err(|e| BundleError::Io(e.to_string()))?;
        io::copy(&mut entry, &mut file).map_err(|e| BundleError::Io(e.to_string()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Some(mode) = entry.unix_mode() {
                let _ = fs::set_permissions(&out, fs::Permissions::from_mode(mode));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_version_is_recorded() {
        assert_eq!(VERSION, "37.0.4");
        assert!(is_bundled(), "adb is bundled on windows, macos and linux");
    }

    #[test]
    fn bundle_extracts_to_the_cache_directory() {
        let dir = ensure_bundled().expect("bundled adb");
        assert_eq!(dir, CACHE_DIR.join("platform-tools").join(VERSION));
        let adb = dir.join(adb_file_name());
        assert!(adb.is_file());
        // NOTICE.txt must ship with the binary: Apache-2.0 requires it
        assert!(dir.join("NOTICE.txt").is_file());
        // Repeated calls are cheap and idempotent
        assert_eq!(ensure_bundled().expect("bundled adb"), dir);
    }

    #[test]
    fn archive_with_path_traversal_is_rejected() {
        use std::io::Write as _;
        let dir = tempfile::tempdir().unwrap();
        let mut zip = zip::ZipWriter::new(fs::File::create(dir.path().join("evil.zip")).unwrap());
        zip.start_file("../escape.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"x").unwrap();
        zip.finish().unwrap();
        let bytes = fs::read(dir.path().join("evil.zip")).unwrap();
        let out = dir.path().join("out");
        fs::create_dir_all(&out).unwrap();
        let err = extract(&bytes, &out).expect_err("must reject");
        assert!(matches!(err, BundleError::Corrupt(_)));
        assert!(!dir.path().join("escape.txt").exists());
        assert!(!out.join("escape.txt").exists());
    }
}

//! Build script of `cyp-core`.
//!
//! It makes sure a pinned Android `platform-tools` archive is available at compile time and
//! packs the files `CleanYourPhone` needs (adb plus the license notices) into a small zip that
//! [`adb_bundle`] embeds into the executable.
//!
//! Sources, in order:
//! 1. `CYP_PLATFORM_TOOLS_ZIP`: a local zip, for offline builds.
//! 2. `<OUT_DIR>/cyp-cache/<archive>`: a copy downloaded by an earlier build.
//! 3. The official download URL, then mirrors.

#![allow(
    clippy::missing_panics_doc,
    clippy::missing_errors_doc,
    clippy::unwrap_used,
    reason = "a build script may simply fail with a readable message"
)]

use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

/// Android platform-tools version that gets embedded
const VERSION: &str = "37.0.4";
const OFFICIAL: &str = "https://dl.google.com/android/repository";
/// Serves byte-identical copies; the SHA-256 check below proves it
const MIRROR: &str = "https://mirrors.cloud.tencent.com/AndroidSDK";

/// GKD（gkd.li，GPL-3.0）的固定版本：加固页「一键安装」直接把这个 APK 装到手机上。
/// 固定版本 = 固定界面，订阅导入的界面自动化才能可靠。
/// 升级时同步更新这里的版本号、SHA-256 与 `cyp/gkd.rs` 里的界面常量。
const GKD_VERSION: &str = "1.13.2";
const GKD_APK_SHA256: &str = "1f66ec8f832dafcb32f97c501aad964398a335862691752fa29a15fa91d724e2";
const GKD_URL: &str = "https://github.com/gkd-kit/gkd/releases/download/v1.13.2/gkd-v1.13.2.apk";

/// Everything the build needs to know about one platform's archive
struct Pinned {
    /// Suffix of the archive name: `win`, `darwin` or `linux`
    os: &'static str,
    sha256: &'static str,
}

fn pinned_for(target_os: &str) -> Option<Pinned> {
    let (os, sha256) = match target_os {
        "windows" => (
            "win",
            "03970b47fa3fa4115287c1ed1a47226bbee4d7af467abf42b31ddcdbac02722a",
        ),
        "macos" => (
            "darwin",
            "afc79bd65189cd57bbd55ee86cecbf5ceac7df986eb44c089fe20b2797112045",
        ),
        "linux" => (
            "linux",
            "dc3b78d8707b2163a510bc6a4715315e7735df71282d5112544fceeb96ad9ec8",
        ),
        _ => return None,
    };
    Some(Pinned { os, sha256 })
}

impl Pinned {
    fn archive_name(&self) -> String {
        format!("platform-tools_r{VERSION}-{}.zip", self.os)
    }

    fn urls(&self) -> [String; 2] {
        let name = self.archive_name();
        [format!("{OFFICIAL}/{name}"), format!("{MIRROR}/{name}")]
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=CYP_PLATFORM_TOOLS_ZIP");
    println!("cargo:rerun-if-env-changed=CYP_PLATFORM_TOOLS_ALLOW_UNPINNED");
    println!("cargo:rerun-if-env-changed=CYP_GKD_APK");
    println!("cargo:rerun-if-env-changed=CYP_GKD_ALLOW_UNPINNED");
    println!("cargo:rerun-if-changed=build.rs");
    // 规则库经 `include_str!` 编进 `cyp/rules.rs`。cargo 只跟踪源码文件，
    // 不声明这一行的话，改了 data/ 下的 JSON 也不会触发重编译——
    // 跑出来的程序内嵌的还是旧规则（「改了数据怎么没生效」的元凶）
    println!("cargo:rerun-if-changed=../../data");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let Some(pinned) = pinned_for(&target_os) else {
        // No adb build exists for this platform; the app falls back to `adb` from PATH.
        println!("cargo:rustc-env=CYP_PLATFORM_TOOLS_ZIP=");
        println!("cargo:rustc-env=CYP_PLATFORM_TOOLS_VERSION=");
        return;
    };

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by cargo"));
    let archive = match env::var_os("CYP_PLATFORM_TOOLS_ZIP").filter(|p| !p.is_empty()) {
        Some(path) => PathBuf::from(path),
        None => fetch(&pinned, &out_dir.join("cyp-cache")),
    };

    let bytes =
        fs::read(&archive).unwrap_or_else(|e| panic!("cannot read {}: {e}", archive.display()));
    let actual = hex(&Sha256::digest(&bytes));
    if actual != pinned.sha256 {
        if env::var_os("CYP_PLATFORM_TOOLS_ALLOW_UNPINNED").is_none() {
            // 构建脚本里没有更好的失败方式：嵌入错误版本的 adb 是安全问题，必须硬失败
            let message = format!(
                "{} has SHA-256 {actual}, expected {}\n\
                 Refusing to embed an archive that is not the pinned official build. To use it \
                 anyway set CYP_PLATFORM_TOOLS_ALLOW_UNPINNED=1.",
                archive.display(),
                pinned.sha256
            );
            panic!("{message}");
        }
        println!(
            "cargo:warning=embedding an unpinned platform-tools archive ({actual}); \
             official builds have {}",
            pinned.sha256
        );
    }

    let min_zip = out_dir.join("platform-tools-min.zip");
    let version = repack(&archive, &min_zip);
    println!(
        "cargo:rustc-env=CYP_PLATFORM_TOOLS_ZIP={}",
        min_zip.display()
    );
    println!("cargo:rustc-env=CYP_PLATFORM_TOOLS_VERSION={version}");

    let gkd_apk = fetch_gkd(&out_dir.join("cyp-cache"));
    println!("cargo:rustc-env=CYP_GKD_APK={}", gkd_apk.display());
    println!("cargo:rustc-env=CYP_GKD_VERSION={GKD_VERSION}");
}

/// GKD APK 的缓存文件名
fn gkd_archive_name() -> String {
    format!("gkd-v{GKD_VERSION}.apk")
}

/// 找到（必要时下载）GKD APK，校验 SHA-256 后返回其路径。
///
/// 与 platform-tools 同一套规则：`CYP_GKD_APK` 指定的本地文件优先，
/// 其次是构建缓存目录，最后从 GitHub Releases 下载。
/// 项目自身的 `target/cyp-cache/gkd/` 也可作为缓存位置（对本机构建最省事）。
fn fetch_gkd(cache_dir: &Path) -> PathBuf {
    let name = gkd_archive_name();
    let mut candidates = vec![cache_dir.join(&name)];
    if let Some(project_target) =
        PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo"))
            .ancestors()
            .nth(2)
            .map(std::path::Path::to_path_buf)
    {
        candidates.push(project_target.join("target/cyp-cache/gkd").join(&name));
    }
    if let Some(path) = env::var_os("CYP_GKD_APK").filter(|p| !p.is_empty()) {
        candidates.insert(0, PathBuf::from(path));
    }
    for cached in &candidates {
        if cached.is_file() && verify_gkd(cached, false) {
            return cached.clone();
        }
    }

    // 缓存里没有：下载到构建缓存目录
    let cached = &candidates[0];
    fs::create_dir_all(cache_dir)
        .unwrap_or_else(|e| panic!("cannot create {}: {e}", cache_dir.display()));
    let tmp = cache_dir.join(format!("{name}.part"));
    println!("cargo:warning=downloading {GKD_URL}");
    let status = Command::new("curl")
        .args([
            "--fail",
            "--location",
            "--silent",
            "--show-error",
            "--retry",
            "2",
            "--connect-timeout",
            "20",
            "--max-time",
            "900",
            "--output",
        ])
        .arg(&tmp)
        .arg(GKD_URL)
        .status();
    if matches!(&status, Ok(s) if s.success()) && tmp.is_file() && verify_gkd(&tmp, true) {
        fs::rename(&tmp, cached)
            .unwrap_or_else(|e| panic!("cannot store {}: {e}", cached.display()));
        return cached.clone();
    }
    let _ = fs::remove_file(&tmp);
    panic!(
        "could not download {name}. Download it yourself from {GKD_URL} and point \
         CYP_GKD_APK at the file."
    );
}

/// 校验 GKD APK 的 SHA-256。哈希不匹配默认硬失败——嵌错 APK 是供应链事故；
/// `CYP_GKD_ALLOW_UNPINNED=1` 仅用于本地调试非官方构建。
fn verify_gkd(path: &Path, just_downloaded: bool) -> bool {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) => panic!("cannot read {}: {e}", path.display()),
    };
    let actual = hex(&Sha256::digest(&bytes));
    if actual == GKD_APK_SHA256 {
        return true;
    }
    if env::var_os("CYP_GKD_ALLOW_UNPINNED").is_some() {
        println!(
            "cargo:warning=embedding an unpinned GKD APK ({actual}); \
             official builds have {GKD_APK_SHA256}"
        );
        return true;
    }
    if just_downloaded {
        // 下载下来的哈希不对是硬错误：宁可不编译，也不嵌一个来路不明的 APK
        assert!(
            actual == GKD_APK_SHA256,
            "{} has SHA-256 {actual}, expected {GKD_APK_SHA256}\
             \nRefusing to embed an archive that is not the pinned official build.",
            path.display()
        );
    }
    false
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        use std::fmt::Write as _;
        let _ignored = write!(out, "{byte:02x}");
        out
    })
}

/// Returns a cached or freshly downloaded official archive
fn fetch(pinned: &Pinned, cache_dir: &Path) -> PathBuf {
    let name = pinned.archive_name();
    let cached = cache_dir.join(&name);
    if cached.is_file() {
        return cached;
    }
    fs::create_dir_all(cache_dir)
        .unwrap_or_else(|e| panic!("cannot create {}: {e}", cache_dir.display()));
    let tmp = cache_dir.join(format!("{name}.part"));
    for url in pinned.urls() {
        println!("cargo:warning=downloading {url}");
        let status = Command::new("curl")
            .args([
                "--fail",
                "--location",
                "--silent",
                "--show-error",
                "--retry",
                "2",
                "--connect-timeout",
                "20",
                "--max-time",
                "900",
                "--output",
            ])
            .arg(&tmp)
            .arg(&url)
            .status();
        if matches!(&status, Ok(s) if s.success()) && tmp.is_file() {
            fs::rename(&tmp, &cached)
                .unwrap_or_else(|e| panic!("cannot store {}: {e}", cached.display()));
            return cached;
        }
        let _ = fs::remove_file(&tmp);
    }
    panic!(
        "could not download {name}. Download it yourself from {} and point \
         CYP_PLATFORM_TOOLS_ZIP at the file.",
        pinned.urls()[0]
    );
}

/// Copies adb, its Windows DLLs and the license notices into a small zip.
/// Returns the platform-tools revision read from `source.properties`.
fn repack(archive: &Path, dest: &Path) -> String {
    let file = fs::File::open(archive)
        .unwrap_or_else(|e| panic!("cannot open {}: {e}", archive.display()));
    let mut source =
        ZipArchive::new(file).unwrap_or_else(|e| panic!("{} is not a zip: {e}", archive.display()));
    let out =
        fs::File::create(dest).unwrap_or_else(|e| panic!("cannot create {}: {e}", dest.display()));
    let mut zip = ZipWriter::new(out);

    let keep = |name: &str| {
        matches!(
            name,
            "platform-tools/adb"
                | "platform-tools/adb.exe"
                | "platform-tools/AdbWinApi.dll"
                | "platform-tools/AdbWinUsbApi.dll"
                | "platform-tools/NOTICE.txt"
                | "platform-tools/source.properties"
        )
    };

    let mut version = String::from("unknown");
    let mut kept_adb = false;
    for i in 0..source.len() {
        let mut entry = source
            .by_index(i)
            .unwrap_or_else(|e| panic!("corrupt zip entry {i}: {e}"));
        let name = entry.name().to_string();
        if !keep(&name) {
            continue;
        }
        let mut data = Vec::new();
        entry
            .read_to_end(&mut data)
            .unwrap_or_else(|e| panic!("cannot read {name}: {e}"));
        if name.ends_with("source.properties") {
            version = String::from_utf8_lossy(&data)
                .lines()
                .find_map(|line| line.strip_prefix("Pkg.Revision="))
                .unwrap_or("unknown")
                .trim()
                .to_string();
        }
        let is_adb = name.ends_with("adb") || name.ends_with("adb.exe");
        // Executables keep their mode bit so the extracted adb is runnable on Unix.
        let mode = entry.unix_mode().unwrap_or(0o644);
        let mode = if is_adb && mode & 0o111 == 0 {
            0o755
        } else {
            mode
        };
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .unix_permissions(mode);
        if let Err(e) = zip.start_file(name.clone(), options) {
            panic!("cannot write {name}: {e}");
        }
        if let Err(e) = zip.write_all(&data) {
            panic!("cannot write {name}: {e}");
        }
        kept_adb |= is_adb;
    }
    zip.finish()
        .unwrap_or_else(|e| panic!("cannot finish {}: {e}", dest.display()));
    assert!(kept_adb, "the archive does not contain adb");
    version
}

//! 识别手机的厂商、系统和地区，用来决定套用哪份预装清单和哪套操作指引。

use crate::adb::ACommand;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 手机厂商。OPPO / 一加 / 真我同属一个体系，vivo / iQOO 同属一个体系
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Vendor {
    #[default]
    Unknown,
    Xiaomi,
    Huawei,
    Honor,
    Oplus,
    Vivo,
    Samsung,
    Meizu,
    Google,
    Other,
}

impl Vendor {
    pub const ALL: [Self; 10] = [
        Self::Xiaomi,
        Self::Huawei,
        Self::Honor,
        Self::Oplus,
        Self::Vivo,
        Self::Samsung,
        Self::Meizu,
        Self::Google,
        Self::Other,
        Self::Unknown,
    ];

    /// 给用户看的中文名
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Xiaomi => "小米 / 红米 / POCO",
            Self::Huawei => "华为",
            Self::Honor => "荣耀",
            Self::Oplus => "OPPO / 一加 / 真我",
            Self::Vivo => "vivo / iQOO",
            Self::Samsung => "三星",
            Self::Meizu => "魅族",
            Self::Google => "Google / Pixel",
            Self::Other => "其他品牌",
            Self::Unknown => "未识别",
        }
    }

    /// 规则库里使用的标识，也是 `data/manual_tasks.json` 里的键
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Xiaomi => "xiaomi",
            Self::Huawei => "huawei",
            Self::Honor => "honor",
            Self::Oplus => "oppo",
            Self::Vivo => "vivo",
            Self::Samsung => "samsung",
            Self::Meizu => "meizu",
            Self::Google => "google",
            Self::Other => "other",
            Self::Unknown => "unknown",
        }
    }

    /// 国产品牌：只有这些厂商的系统才套用国内预装清单
    #[must_use]
    pub const fn is_chinese(self) -> bool {
        matches!(
            self,
            Self::Xiaomi | Self::Huawei | Self::Honor | Self::Oplus | Self::Vivo | Self::Meizu
        )
    }

    /// 根据 `ro.product.brand` 与 `ro.product.manufacturer` 判断
    #[must_use]
    pub fn from_brand(brand: &str, manufacturer: &str) -> Self {
        let haystack = format!(
            "{} {}",
            brand.to_ascii_lowercase(),
            manufacturer.to_ascii_lowercase()
        );
        let has = |needles: &[&str]| needles.iter().any(|n| haystack.contains(n));
        if has(&["xiaomi", "redmi", "poco", "blackshark"]) {
            Self::Xiaomi
        } else if has(&["honor"]) {
            // 荣耀独立前的老机型厂商字段仍写着 Huawei，以品牌里的 honor 为准
            Self::Honor
        } else if has(&["huawei"]) {
            Self::Huawei
        } else if has(&["oppo", "oneplus", "realme", "oplus"]) {
            Self::Oplus
        } else if has(&["vivo", "iqoo", "bbk"]) {
            Self::Vivo
        } else if has(&["samsung"]) {
            Self::Samsung
        } else if has(&["meizu"]) {
            Self::Meizu
        } else if has(&["google", "pixel"]) {
            Self::Google
        } else if brand.trim().is_empty() || haystack.trim().is_empty() {
            Self::Unknown
        } else {
            // 通用占位名：`Android`、`unknown`、`no brand xxx`、`generic`
            let trimmed = haystack.trim();
            let sentinel = trimmed == "android"
                || trimmed == "unknown"
                || trimmed == "generic"
                || trimmed.starts_with("no brand")
                || trimmed.contains(" unknown")
                || trimmed.contains(" generic");
            if sentinel { Self::Unknown } else { Self::Other }
        }
    }
}

/// 手机系统
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rom {
    #[default]
    Unknown,
    Miui,
    Hyperos,
    Emui,
    HarmonyOs,
    MagicOs,
    ColorOs,
    OxygenOs,
    RealmeUi,
    OriginOs,
    FuntouchOs,
    OneUi,
    Flyme,
    Android,
}

impl Rom {
    /// 规则库里使用的标识
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Miui => "miui",
            Self::Hyperos => "hyperos",
            Self::Emui => "emui",
            Self::HarmonyOs => "harmonyos",
            Self::MagicOs => "magicos",
            Self::ColorOs => "coloros",
            Self::OxygenOs => "oxygenos",
            Self::RealmeUi => "realmeui",
            Self::OriginOs => "originos",
            Self::FuntouchOs => "funtouchos",
            Self::OneUi => "oneui",
            Self::Flyme => "flyme",
            Self::Android => "android",
        }
    }

    /// 给用户看的名字，带版本号时形如 `HyperOS 2.0`
    #[must_use]
    pub fn label(self, version: Option<&str>) -> String {
        let name = match self {
            Self::Unknown | Self::Android => "Android",
            Self::Miui => "MIUI",
            Self::Hyperos => "HyperOS",
            Self::Emui => "EMUI",
            Self::HarmonyOs => "HarmonyOS",
            Self::MagicOs => "MagicOS",
            Self::ColorOs => "ColorOS",
            Self::OxygenOs => "OxygenOS",
            Self::RealmeUi => "realme UI",
            Self::OriginOs => "OriginOS",
            Self::FuntouchOs => "FuntouchOS",
            Self::OneUi => "One UI",
            Self::Flyme => "Flyme",
        };
        match version {
            Some(v) if !v.is_empty() => format!("{name} {v}"),
            _ => name.to_string(),
        }
    }
}

/// 销售地区。国行 ROM 的预装软件和全球版差别很大
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Region {
    #[default]
    Unknown,
    China,
    Global,
}

impl Region {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Unknown => "未知",
            Self::China => "国行",
            Self::Global => "国际版",
        }
    }
}

/// 一台手机的身份信息
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub vendor: Vendor,
    pub rom: Rom,
    pub rom_version: Option<String>,
    pub region: Region,
    pub brand: String,
    pub manufacturer: String,
    pub model: String,
    /// 面向市场的名字，例如 `M2012K11AC` 对应的 `Redmi K40`；很多手机读不到
    pub market_name: Option<String>,
    pub android_version: String,
    pub sdk: u8,
    pub security_patch: Option<String>,
    pub abi: Option<String>,
    /// 是否能通过 ADB 工作（纯血鸿蒙等不暴露 ADB 的系统会被识别为不可用）
    pub adb_capable: bool,
}

impl DeviceInfo {
    /// 是否套用国内预装清单。国产品牌无论国行还是国际版都套用，
    /// 因为上游清单的推荐等级没有在这些系统上验证过
    #[must_use]
    pub fn uses_china_rules(&self) -> bool {
        self.vendor.is_chinese()
    }

    /// 给用户看的完整描述，例如 `Redmi K40 · HyperOS 2.0 · Android 14 · 国行`
    #[must_use]
    pub fn summary(&self) -> String {
        let name = self
            .market_name
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.model);
        let mut parts: Vec<String> = vec![name.to_string()];
        if self.rom != Rom::Unknown && self.rom != Rom::Android {
            parts.push(self.rom.label(self.rom_version.as_deref()));
        }
        if !self.android_version.is_empty() {
            parts.push(format!("Android {}", self.android_version));
        }
        if self.region != Region::Unknown && self.vendor.is_chinese() {
            parts.push(self.region.label().to_string());
        }
        parts.join(" · ")
    }
}

/// 读取设备的全部系统属性
fn read_props(serial: &str) -> HashMap<String, String> {
    let mut props = HashMap::new();
    let Ok(raw) = ACommand::new().shell(serial).raw("getprop") else {
        return props;
    };
    for line in raw.lines() {
        let Some(rest) = line.strip_prefix('[') else {
            continue;
        };
        let Some((key, value)) = rest.split_once("]: [") else {
            continue;
        };
        let value = value.strip_suffix(']').unwrap_or(value);
        props.insert(key.to_string(), value.to_string());
    }
    props
}

fn first_non_empty<'a, S: std::hash::BuildHasher>(
    props: &'a HashMap<String, String, S>,
    keys: &[&str],
) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| props.get(*k).map(String::as_str).filter(|v| !v.is_empty()))
}

/// 判断系统类型与版本
fn detect_rom<S: std::hash::BuildHasher>(
    vendor: Vendor,
    props: &HashMap<String, String, S>,
) -> (Rom, Option<String>) {
    let get = |k: &str| props.get(k).map(String::as_str).filter(|v| !v.is_empty());
    let lower_contains =
        |k: &str, needle: &str| get(k).is_some_and(|v| v.to_ascii_lowercase().contains(needle));
    match vendor {
        Vendor::Xiaomi => {
            if get("ro.mi.os.version.name").is_some()
                || get("ro.mi.os.version.incremental").is_some()
            {
                let v = get("ro.mi.os.version.name").map(|v| v.trim_start_matches('V').to_string());
                (Rom::Hyperos, v)
            } else {
                let v =
                    get("ro.miui.ui.version.name").map(|v| v.trim_start_matches('V').to_string());
                (Rom::Miui, v)
            }
        }
        Vendor::Huawei => {
            if lower_contains("hw_sc.build.os.version", "harmony")
                || lower_contains("ro.build.version.emui", "harmony")
            {
                let v = get("hw_sc.build.os.version").and_then(|s| s.split_whitespace().nth(1));
                (Rom::HarmonyOs, v.map(str::to_string))
            } else {
                let v = get("ro.build.version.emui")
                    .and_then(|s| s.split('_').nth(1))
                    .map(str::to_string);
                (Rom::Emui, v)
            }
        }
        Vendor::Honor => {
            let v = get("ro.build.version.magic").and_then(|s| s.split_whitespace().nth(1));
            (Rom::MagicOs, v.map(str::to_string))
        }
        Vendor::Oplus => {
            let rom_name = get("ro.build.version.oplusrom")
                .or_else(|| get("ro.build.version.opporom"))
                .unwrap_or("");
            let (rom, rest) = if rom_name.to_ascii_lowercase().contains("coloros") {
                (Rom::ColorOs, rom_name.trim_start_matches("ColorOS"))
            } else if rom_name.to_ascii_lowercase().contains("oxygen") {
                (Rom::OxygenOs, rom_name.trim_start_matches("Oxygen OS "))
            } else if rom_name.to_ascii_lowercase().contains("realme") {
                (Rom::RealmeUi, rom_name.trim_start_matches("realme UI "))
            } else {
                (Rom::Unknown, rom_name)
            };
            (rom, Some(rest.trim().to_string()).filter(|s| !s.is_empty()))
        }
        Vendor::Vivo => {
            let rom_name = get("ro.vivo.os.version").unwrap_or("");
            let (rom, rest) = if rom_name.to_ascii_lowercase().contains("origin") {
                (Rom::OriginOs, rom_name.trim_start_matches("OriginOS "))
            } else if !rom_name.is_empty() {
                (Rom::FuntouchOs, rom_name.trim_start_matches("Funtouch OS_"))
            } else {
                (Rom::Unknown, rom_name)
            };
            (rom, Some(rest.trim().to_string()).filter(|s| !s.is_empty()))
        }
        Vendor::Samsung => {
            let v = get("ro.build.version.oneui").map(str::to_string);
            (Rom::OneUi, v)
        }
        Vendor::Meizu => {
            let v = get("ro.build.version.flyme")
                .and_then(|s| s.trim_start_matches("Flyme ").split_whitespace().next())
                .map(str::to_string);
            (Rom::Flyme, v)
        }
        _ => (Rom::Android, None),
    }
}

/// 判断销售地区
fn detect_region<S: std::hash::BuildHasher>(
    _vendor: Vendor,
    props: &HashMap<String, String, S>,
) -> Region {
    let eq = |k: &str, expected: &str| {
        props
            .get(k)
            .is_some_and(|v| v.trim().eq_ignore_ascii_case(expected))
    };
    if eq("ro.miui.ui.region.name", "CN")
        || eq("ro.config.hw_optb", "156")
        || eq("ro.oplus.pipeline_region", "CN")
        || eq("persist.sys.oplus.region_code", "CN")
        || eq("ro.vendor.oplus.region_code", "CN")
    {
        return Region::China;
    }
    let locale = first_non_empty(
        props,
        &[
            "persist.sys.locale",
            "ro.product.locale",
            "ro.product.locale.region",
        ],
    )
    .unwrap_or("")
    .to_ascii_lowercase();
    if locale.starts_with("zh-cn") || locale.starts_with("cn") || locale == "zh-hans-cn" {
        Region::China
    } else if locale.starts_with("zh") || locale.is_empty() {
        Region::Unknown
    } else {
        Region::Global
    }
}

/// 根据 `getprop` 的结果组装设备信息，便于单元测试
#[must_use]
pub fn device_info_from_props<S: std::hash::BuildHasher>(
    props: &HashMap<String, String, S>,
) -> DeviceInfo {
    let get = |k: &str| props.get(k).cloned().unwrap_or_default();
    let brand = get("ro.product.brand");
    let manufacturer = get("ro.product.manufacturer");
    let vendor = Vendor::from_brand(&brand, &manufacturer);
    let (rom, rom_version) = detect_rom(vendor, props);
    DeviceInfo {
        vendor,
        rom,
        rom_version,
        region: detect_region(vendor, props),
        brand,
        manufacturer,
        model: get("ro.product.model"),
        market_name: first_non_empty(
            props,
            &[
                "ro.product.marketname",
                "ro.config.marketing_name",
                "ro.vendor.marketing_name",
            ],
        )
        .map(str::to_string),
        android_version: get("ro.build.version.release"),
        sdk: get("ro.build.version.sdk").parse().unwrap_or(0),
        security_patch: first_non_empty(props, &["ro.build.version.security_patch"])
            .map(str::to_string),
        abi: first_non_empty(props, &["ro.product.cpu.abi"]).map(str::to_string),
        adb_capable: true,
    }
}

/// 识别一台已连接的手机
#[must_use]
pub fn detect(serial: &str) -> DeviceInfo {
    let props = read_props(serial);
    device_info_from_props(&props)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    #[test]
    fn detects_xiaomi_hyperos_china() {
        let p = props(&[
            ("ro.product.brand", "Redmi"),
            ("ro.product.manufacturer", "Xiaomi"),
            ("ro.product.model", "23113RKC6C"),
            ("ro.miui.ui.region.name", "CN"),
            ("ro.mi.os.version.name", "OS2.0.5.0.VNKCNXM"),
            ("ro.build.version.release", "14"),
            ("ro.build.version.sdk", "34"),
        ]);
        let info = device_info_from_props(&p);
        assert_eq!(info.vendor, Vendor::Xiaomi);
        assert_eq!(info.rom, Rom::Hyperos);
        assert_eq!(info.rom_version.as_deref(), Some("OS2.0.5.0.VNKCNXM"));
        assert_eq!(info.region, Region::China);
        assert!(info.uses_china_rules());
        assert_eq!(info.sdk, 34);
        assert!(info.summary().contains("Android 14"));
    }

    #[test]
    fn detects_miui_global() {
        let p = props(&[
            ("ro.product.brand", "Xiaomi"),
            ("ro.product.manufacturer", "Xiaomi"),
            ("ro.product.model", "M2004J19AG"),
            ("ro.miui.ui.version.name", "V12.5"),
            ("persist.sys.locale", "en-US"),
        ]);
        let info = device_info_from_props(&p);
        assert_eq!(info.vendor, Vendor::Xiaomi);
        assert_eq!(info.rom, Rom::Miui);
        assert_eq!(info.rom_version.as_deref(), Some("12.5"));
        assert_eq!(info.region, Region::Global);
        assert!(
            info.uses_china_rules(),
            "Chinese vendor rules apply regardless of region"
        );
    }

    #[test]
    fn detects_huawei_harmonyos_and_honor() {
        let hw = device_info_from_props(&props(&[
            ("ro.product.brand", "HUAWEI"),
            ("ro.product.manufacturer", "HUAWEI"),
            ("hw_sc.build.os.version", "HarmonyOS 4.2.0"),
            ("ro.config.hw_optb", "156"),
        ]));
        assert_eq!(hw.vendor, Vendor::Huawei);
        assert_eq!(hw.rom, Rom::HarmonyOs);
        assert_eq!(hw.rom_version.as_deref(), Some("4.2.0"));
        assert_eq!(hw.region, Region::China);

        let emui = device_info_from_props(&props(&[
            ("ro.product.brand", "HUAWEI"),
            ("ro.product.manufacturer", "HUAWEI"),
            ("ro.build.version.emui", "EmotionUI_12.0.0"),
        ]));
        assert_eq!(emui.rom, Rom::Emui);
        assert_eq!(emui.rom_version.as_deref(), Some("12.0.0"));

        let honor = device_info_from_props(&props(&[
            ("ro.product.brand", "HONOR"),
            ("ro.product.manufacturer", "HONOR"),
            ("ro.build.version.magic", "MagicOS 7.0.1"),
        ]));
        assert_eq!(honor.vendor, Vendor::Honor);
        assert_eq!(honor.rom, Rom::MagicOs);
    }

    #[test]
    fn detects_oplus_vivo_samsung_meizu() {
        let oppo = device_info_from_props(&props(&[
            ("ro.product.brand", "OPPO"),
            ("ro.product.manufacturer", "OPPO"),
            ("ro.build.version.oplusrom", "ColorOS 14.0"),
        ]));
        assert_eq!(oppo.vendor, Vendor::Oplus);
        assert_eq!(oppo.rom, Rom::ColorOs);
        assert_eq!(oppo.rom_version.as_deref(), Some("14.0"));

        let oneplus = device_info_from_props(&props(&[
            ("ro.product.brand", "OnePlus"),
            ("ro.product.manufacturer", "OnePlus"),
            ("ro.build.version.oplusrom", "Oxygen OS 14.0"),
        ]));
        assert_eq!(oneplus.vendor, Vendor::Oplus);
        assert_eq!(oneplus.rom, Rom::OxygenOs);

        let vivo = device_info_from_props(&props(&[
            ("ro.product.brand", "vivo"),
            ("ro.product.manufacturer", "vivo"),
            ("ro.vivo.os.version", "OriginOS 4"),
            ("persist.sys.locale", "zh-CN"),
        ]));
        assert_eq!(vivo.vendor, Vendor::Vivo);
        assert_eq!(vivo.rom, Rom::OriginOs);
        assert_eq!(vivo.region, Region::China);

        let samsung = device_info_from_props(&props(&[
            ("ro.product.brand", "samsung"),
            ("ro.product.manufacturer", "samsung"),
            ("ro.build.version.oneui", "6.0"),
        ]));
        assert_eq!(samsung.vendor, Vendor::Samsung);
        assert_eq!(samsung.rom, Rom::OneUi);
        assert!(!samsung.uses_china_rules());
    }

    #[test]
    fn detects_google_emulator_like_devices() {
        let p = props(&[
            ("ro.product.brand", "google"),
            ("ro.product.manufacturer", "Google"),
            ("ro.product.model", "sdk_gphone64_x86_64"),
            ("ro.build.version.release", "16"),
            ("ro.build.version.sdk", "36"),
            ("ro.product.locale", "en-US"),
        ]);
        let info = device_info_from_props(&p);
        assert_eq!(info.vendor, Vendor::Google);
        assert_eq!(info.rom, Rom::Android);
        assert_eq!(info.sdk, 36);
        assert_eq!(info.region, Region::Global);
    }

    #[test]
    fn unknown_and_other_brands() {
        assert_eq!(Vendor::from_brand("", ""), Vendor::Unknown);
        assert_eq!(Vendor::from_brand("Android", ""), Vendor::Unknown);
        assert_eq!(Vendor::from_brand("No brand", "unknown"), Vendor::Unknown);
        assert_eq!(Vendor::from_brand("motorola", "motorola"), Vendor::Other);
        assert_eq!(Vendor::from_brand("HONOR", "HONOR"), Vendor::Honor);
        assert_eq!(Vendor::from_brand("realme", "realme"), Vendor::Oplus);
        assert_eq!(Vendor::from_brand("iQOO", "vivo"), Vendor::Vivo);
    }

    #[test]
    fn vendor_keys_match_rule_files() {
        for v in Vendor::ALL {
            assert_ne!(v.key(), "");
            assert_ne!(v.label(), "");
        }
        assert_eq!(Vendor::Xiaomi.key(), "xiaomi");
        // 与规则库文件里的厂商标识一致（manual_tasks.json、china_vendor.json 用的都是 oppo）
        assert_eq!(Vendor::Oplus.key(), "oppo");
    }

    #[test]
    fn rom_labels_include_version() {
        assert_eq!(Rom::Hyperos.label(Some("2.0")), "HyperOS 2.0");
        assert_eq!(Rom::Miui.label(None), "MIUI");
        assert_eq!(Rom::HarmonyOs.key(), "harmonyos");
    }

    #[test]
    fn serializes_to_snake_case_for_reports() {
        let vendor = serde_json::to_string(&Vendor::Oplus).unwrap();
        assert_eq!(vendor, "\"oplus\"");
        let region = serde_json::to_string(&Region::China).unwrap();
        assert_eq!(region, "\"china\"");
    }
}

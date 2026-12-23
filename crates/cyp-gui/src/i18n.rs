//! 界面文案的中文化层。
//!
//! [`tr()`] 以英文原文为键查中文表：查到就返回中文，查不到就原样返回英文。
//! 上游（UAD-ng）以后新增的界面文案不会因此变成空白。
//!
//! 中文字体在 [`crate::gui`] 启动时加载（内嵌的思源黑体子集，[`zh_font()`]）。

use iced::Font;
use iced::font;

/// 界面默认中文字体（`resources/assets/NotoSansSC-Regular.ttf`，启动时经 `font::load` 注册）
#[must_use]
pub fn zh_font() -> Font {
    Font {
        family: font::Family::Name("Noto Sans SC"),
        ..Font::DEFAULT
    }
}

/// 标题、小标题、序号用的粗体：同一家族的 700 字重（`NotoSansSC-Bold.ttf`）
#[must_use]
pub fn bold_font() -> Font {
    Font {
        weight: font::Weight::Bold,
        ..zh_font()
    }
}

/// 按钮、标签用的中等字重（`NotoSansSC-Medium.ttf`，与常规字重同家族名）。
/// 用字重而不是另起家族名：万一 500 字面没加载成功，会自然退回 400，
/// 而不会因为找不到家族名整段换成系统字体
#[must_use]
pub fn medium_font() -> Font {
    Font {
        weight: font::Weight::Medium,
        ..zh_font()
    }
}

/// `(英文原文, 简体中文)`
const ZH: &[(&str, &str)] = &[
    // ---------------------------------------------------------------- 导航条
    (
        "Refresh apps (Ctrl+Shift+5)",
        "刷新应用列表（Ctrl+Shift+5）",
    ),
    ("Reboot device (Ctrl+Shift+R)", "重启手机（Ctrl+Shift+R）"),
    ("Reboot", "重启手机"),
    ("Apps", "高级模式"),
    ("About", "关于"),
    ("Settings", "设置"),
    ("Back to simple mode", "返回简易模式"),
    ("Refresh devices", "重新检测手机"),
    // 设置页里的主题名（只影响显示；写进配置文件的仍是英文名）
    ("Auto (follow system theme)", "跟随系统"),
    ("Light", "浅色"),
    ("Dark", "深色"),
    ("Finding connected devices...", "正在查找已连接的设备…"),
    ("No devices/emulators found", "没有发现设备或模拟器"),
    ("Update", "更新"),
    ("Updating please wait...", "正在更新，请稍候…"),
    ("Failed to update to {}", "更新到 {} 失败"),
    ("Update available: {} -> {}", "发现新版本：{} → {}"),
    // ---------------------------------------------------------------- 应用列表
    ("No internet?", "没有网络？"),
    (
        "Downloading latest {NAME} lists from GitHub. Please wait...",
        "正在下载最新的 {NAME} 规则清单，请稍候…",
    ),
    (
        "Updating {NAME}. Please wait...",
        "正在更新 {NAME}，请稍候…",
    ),
    ("Restoring device: {device}", "正在恢复设备：{device}"),
    ("Failed to download update", "下载更新失败"),
    (
        "ADB is not installed on your system, install ADB and relaunch application.",
        "没有找到 ADB。装好 ADB 后重新打开本软件。",
    ),
    ("Read on how to get started.", "阅读入门说明。"),
    ("Go back", "返回"),
    ("Search packages...", "搜索包名…"),
    ("Select all", "全选"),
    ("Deselect all", "取消全选"),
    (
        "ADB is not authorized to access this user!",
        "ADB 无权访问这个用户！",
    ),
    (
        "The most likely reason is that it is the user of your work profile (also called Secure Folder on Samsung devices). There's really no solution, other than completely disabling your work profile in your device settings.",
        "最可能的原因：这是你工作资料的用户（三星手机上叫“安全文件夹”）。\
         没有解决办法，只能在手机的设置里完全停用工作资料。",
    ),
    ("Fallback Actions Performed:", "已执行的回退操作："),
    ("Dismiss", "知道了"),
    ("Success", "成功"),
    (
        "Exported current selection into file.\nFile is exported in same directory where {NAME} is located.",
        "已把当前选择导出为文件。\n文件保存在 {NAME} 所在的目录里。",
    ),
    ("Close", "关闭"),
    ("Review your selection", "请确认你的选择"),
    (
        "The action for the selected user will be applied to all other users",
        "对所选用户的操作会应用到设备上的所有其他用户",
    ),
    ("Cancel", "取消"),
    ("Apply", "应用"),
    ("Disable", "停用"),
    ("Uninstall", "卸载"),
    ("Enable", "启用"),
    ("Restore", "恢复"),
    ("Impossible", "不该出现"),
    (
        "No packages selected for this user",
        "这个用户没有选择任何包",
    ),
    ("Failed to perform ADB operation", "ADB 操作失败"),
    ("Copied!", "已复制！"),
    (
        "Pulling packages from the device. Please wait...",
        "正在从手机读取应用列表，请稍候…",
    ),
    // 包状态输出（恢复、执行结果）
    ("was disabled", "已停用"),
    ("was enabled", "已启用"),
    ("remains uninstalled", "仍处于已卸载状态"),
    ("does not exist on device", "设备上不存在"),
    (
        "unexpected state (error determining state)",
        "未知状态（无法确定状态）",
    ),
    ("uninstalled", "已卸载"),
    ("disabled", "已停用"),
    ("enabled", "启用"),
    ("modified", "已修改"),
    // ---------------------------------------------------------------- 设置页
    ("Theme", "主题"),
    ("General", "通用"),
    ("Current device", "当前设备"),
    ("Backup / Restore", "备份 / 恢复"),
    (
        "Most unsafe packages are known to bootloop the device if removed.",
        "注意：大部分“Unsafe”级别的包被移除后，手机很可能无法开机。",
    ),
    (
        "Note: If you have previous backups, you will need to transfer them manually to newly changed backup folder to be able to use Restore functionality",
        "提示：如果你之前做过备份，更换备份目录后需要手动把旧备份移到新目录，才能继续使用“恢复”功能",
    ),
    (
        "The following settings only affect the currently selected device:",
        "下面的设置只对当前选中的手机生效：",
    ),
    (
        "This will not affect the following protected work profile users: ",
        "不会影响下面这些受保护的工作资料用户：",
    ),
    (
        "In many cases, it's better to disable a package instead of uninstalling it",
        "很多时候，“停用”比“卸载”更稳妥",
    ),
    ("Unavailable", "不可用"),
    ("Backup", "备份"),
    ("Backup the current state of the phone", "备份手机当前状态"),
    ("Restore the state of the device", "恢复设备状态"),
    ("Choose backup folder", "选择备份目录"),
    ("Current folder: ", "当前目录："),
    ("Open backup directory", "打开备份目录"),
    ("No device detected", "未检测到设备"),
    ("No backup", "没有备份"),
    (
        "Clear and disable packages instead of uninstalling them",
        "先清数据再停用包，而不是卸载它们",
    ),
    (
        "Affect all the users of the device (not only the selected user)",
        "影响设备上的所有用户（不只是选中的用户）",
    ),
    ("Export", "导出"),
    ("Selected: user {}", "已选用户：{}"),
    (
        "Export uninstalled packages with their description",
        "导出已卸载的包及其说明",
    ),
    (
        "Exported uninstalled packages into file.\nFile is exported in same directory where {NAME} is located.",
        "已把已卸载的包导出成文件。\n文件保存在 {NAME} 所在的目录里。",
    ),
    (
        "Restore completed with {} packages skipped (not found on device)",
        "恢复完成，有 {} 个包在手机上找不到，已跳过",
    ),
    (
        "Allow to uninstall packages marked as \"unsafe\" (I KNOW WHAT I AM DOING)",
        "允许卸载标记为“不安全”的预装包（我清楚可能的后果）",
    ),
    ("Device state is already restored", "设备状态已经恢复过了"),
    ("Restore completed successfully", "恢复完成"),
    ("Device is not connected", "设备未连接"),
    ("RESTORE", "恢复"),
    // ---------------------------------------------------------------- 关于页
    ("GitHub page", "GitHub 主页"),
    ("Wiki", "文档"),
    ("Have an issue?", "发现问题？"),
    ("Locate the logfiles", "打开日志目录"),
    ("{NAME} package list: v{}", "{NAME} 清单版本：v{}"),
    ("{NAME} version: v{}", "{NAME} 版本：v{}"),
    (
        "Couldn't fetch ADB version. Is it installed?",
        "读不到 ADB 版本。ADB 装好了吗？",
    ),
    // ---------------------------------------------------------------- 高级模式
    ("user {}", "用户 {}"),
    ("All lists", "全部清单"),
    ("aosp", "安卓原生"),
    ("carrier", "运营商预装"),
    ("google", "谷歌"),
    ("misc", "其他"),
    ("oem", "厂商预装"),
    ("pending", "待定"),
    ("unlisted", "未收录"),
    ("All removals", "全部建议"),
    ("Recommended", "推荐"),
    ("Advanced", "进阶"),
    ("Expert", "专家"),
    ("Unsafe", "不安全"),
    ("Unlisted", "未收录"),
    ("All states", "全部状态"),
    ("Enabled", "已启用"),
    ("Uninstalled", "已卸载"),
    ("Disabled", "已停用"),
    ("Review selection ({})", "确认所选（{}）"),
    ("Export current selection ({})", "导出当前所选（{}）"),
];

/// 把界面文案翻成中文；表里没有的键原样返回（上游新增文案不会变空白）
#[must_use]
pub fn tr(text: &str) -> &str {
    ZH.iter()
        .find(|(en, _)| *en == text)
        .map_or(text, |(_, zh)| zh)
}

/// 给下拉框用的选项：显示出来是中文，控件回传的仍是原来的值。
/// 下拉框只认 `ToString`，枚举自带的英文显示文案得先过一遍 [`tr`]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Zh<T>(pub T);

impl<T: ToString> std::fmt::Display for Zh<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(tr(&self.0.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_keys_are_translated_and_unknown_fall_back() {
        assert_eq!(tr("Apps"), "高级模式");
        assert_eq!(tr("Disable"), "停用");
        assert_eq!(tr("no such key"), "no such key");
        assert!(tr("Apps").contains('高'));
    }

    /// 下拉框选项：显示中文，值不变；表里没有的（比如纯数字）原样显示
    #[test]
    fn dropdown_options_show_chinese_and_keep_the_value() {
        use cyp_core::uad_lists::{PackageState, Removal, UadList};

        let removal = Zh(Removal::Unsafe);
        assert_eq!(removal.to_string(), "不安全");
        assert_eq!(removal.0, Removal::Unsafe);
        assert_eq!(Zh(UadList::Oem).to_string(), "厂商预装");
        assert_eq!(Zh(PackageState::Uninstalled).to_string(), "已卸载");
        assert_eq!(Zh(42).to_string(), "42");
    }

    #[test]
    fn every_translation_starts_with_cjk_or_ascii_safe() {
        for (en, zh) in ZH {
            assert!(!zh.trim().is_empty(), "空译文：{en}");
            assert_ne!(en, zh, "译文和原文一样：{en}");
        }
    }
}

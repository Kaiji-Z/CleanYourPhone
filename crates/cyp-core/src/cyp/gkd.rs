//! GKD 一键安装与订阅导入。
//!
//! [GKD](https://gkd.li)（GPL-3.0）是装在老人手机上的开源「自定义无障碍」工具，
//! 能按订阅规则自动点掉「去评分」「开启通知」这类打扰弹窗。加固页用它做
//! 「擦机 · 长辈防打扰」（这个名字已经装在用户手机上，GKD 不允许覆盖，所以界面改叫
//! 「简易模式」之后订阅名不动），订阅是我们自己维护的保守规则（`data/gkd/cyp-elder.json5`，
//! 不做开屏广告跳过，见 AGENTS.md 红线 7）。
//!
//! 全流程不需要在手机上点任何东西：
//! 1. **装**：官方 v1.13.2 APK 在编译期校验 SHA-256 后内嵌进软件（红线 8：
//!    运行时不下载任何东西），`adb install` 装到手机。固定版本 = 固定界面，
//!    下面的界面自动化才是可靠的。
//! 2. **授权**：`pm grant WRITE_SECURE_SETTINGS` + `settings put secure
//!    enabled_accessibility_services`，不开系统设置页。
//! 3. **导订阅**：本机起一个只监听 127.0.0.1 的小 HTTP 服务，`adb reverse`
//!    把手机对 `127.0.0.1:端口` 的访问经数据线转发到电脑——手机不用联网。
//!    然后用 `uiautomator dump` + `input tap` 驱动 GKD 自己的「添加订阅」界面。
//!
//! 需要人工的只有一处，绕不过也不该绕过：手机屏幕得是解锁状态（我们不知道
//! 锁屏密码）。GKD 首次启动的说明弹窗由界面自动化自动点「同意」。

use crate::adb::ACommand;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// GKD 的包名（上游 build.gradle 的 applicationId）
pub const GKD_PACKAGE: &str = "li.songe.gkd";
/// 内嵌 APK 对应的 GKD 版本（build.rs 固定）
pub const GKD_VERSION: &str = env!("CYP_GKD_VERSION");
/// 编译期内嵌的官方 APK（build.rs 已校验 SHA-256）
pub const GKD_APK: &[u8] = include_bytes!(env!("CYP_GKD_APK"));

/// GKD 无障碍服务的组件类名。上游刻意用了「Select to Speak」这个名字
/// 反检测（详见 gkd-android/src/main/AndroidManifest.xml）
pub const GKD_A11Y_COMPONENT: &str =
    "com.google.android.accessibility.selecttospeak.SelectToSpeakService";
/// `settings put secure enabled_accessibility_services` 用的「包名/类名」形式
const GKD_A11Y_FLAT: &str =
    "li.songe.gkd/com.google.android.accessibility.selecttospeak.SelectToSpeakService";
const GKD_MAIN_ACTIVITY: &str = "li.gkd.app.MainActivity";
/// 直达「订阅」页的深链（GKD 的 scheme 支持页面导航；tab 1 = 订阅）
const GKD_SUB_PAGE_URI: &str = "gkd://page?tab=1";

/// 这个无障碍组件是不是擦机一键安装的 GKD 本身。体检用它把「自己装的防打扰工具」
/// 和别的应用偷偷开的无障碍服务分开。只认这一个完整的组件名：同一个包里的
/// 其它无障碍服务不算
#[must_use]
pub fn is_gkd_accessibility(component: &str) -> bool {
    component.trim() == GKD_A11Y_FLAT
}

/// 内置的保守订阅（与仓库 `data/gkd/cyp-elder.json5` 同一份文件）
pub const SUBSCRIPTION_JSON5: &str = include_str!("../../../../data/gkd/cyp-elder.json5");
/// 订阅在本地 HTTP 服务上的路径（GKD 只看完整 URL）
const SUB_HTTP_PATH: &str = "/data/gkd/cyp-elder.json5";
/// 订阅名的前缀，导入成功后应出现在 GKD 订阅列表里
pub const SUB_NAME_MARKER: &str = "擦机";
/// 订阅用过的旧名字（产品改名前叫「净手机」）。GKD 按订阅 id 判重、不允许
/// 同 id 覆盖导入，所以装过旧版的手机上列表里仍是旧名——认不出它就会把
/// 「订阅已在」误判成导入失败。改订阅显示名时要往这里加一笔，不要直接删旧名
const SUB_NAME_MARKERS_LEGACY: [&str; 1] = ["净手机"];

/// 这份订阅是否出现在界面上（新名或任一旧名）。
/// 订阅名在 GKD 的订阅列表里是放在 `content-desc` 里的（「订阅名称 xxx」），
/// 不是 `text`——只看 text 会漏掉
fn is_our_subscription(nodes: &[UiNode]) -> bool {
    std::iter::once(SUB_NAME_MARKER)
        .chain(SUB_NAME_MARKERS_LEGACY)
        .any(|m| {
            nodes
                .iter()
                .any(|n| n.text.contains(m) || n.desc.contains(m))
        })
}

// GKD v1.13.2 中文界面的文案（values-zh/strings.xml；升级 GKD 时要跟着核对）
const UI_SUB_TAB: &str = "订阅";
const UI_ADD_FAB_DESC: &str = "打开添加订阅弹窗";
const UI_ADD_BUTTON_TEXT: &str = "添加订阅";
const UI_URL_HINT: &str = "请输入订阅链接";
const UI_CONFIRM: &str = "确定";
const UI_SUCCESS_TOAST: &str = "成功添加订阅";
/// 同 id 订阅重复导入时 GKD 弹的失败提示（上游按 id 判重、拒绝覆盖）。
/// 见到它说明订阅已经在手机上了，关掉对话框、确认列表里有订阅即算成功
const UI_EXISTS_TEXT: &str = "订阅已存在";
/// 首启可能出现的说明类按钮，见到就点掉
const UI_DISMISS_TEXTS: [&str; 6] = ["同意", "知道了", "我知道了", "开始使用", "允许", "好"];
/// 上次运行残留对话框的通用关闭按钮（错误提示的「关闭」、确认框的「取消」）。
/// 刻意不收「确定」——在认不得的对话框上点确定可能真的确认掉什么；
/// 「订阅已存在」的确定按钮在专门分支里处理
const UI_CLOSE_TEXTS: [&str; 2] = ["关闭", "取消"];

/// 一条执行记录（给 CLI / 界面显示的清单）
#[derive(Debug, Clone)]
pub struct GkdStep {
    pub title: String,
    pub detail: String,
    pub ok: bool,
}

/// setup 的结果：清单 + 还原信息
#[derive(Debug, Clone, Default)]
pub struct SetupReport {
    pub steps: Vec<GkdStep>,
    /// 开无障碍之前的 `enabled_accessibility_services` 原值（还原用）
    pub previous_a11y_services: Option<String>,
}

impl SetupReport {
    fn push(&mut self, ok: bool, title: &str, detail: &str) {
        self.steps.push(GkdStep {
            title: title.to_string(),
            detail: detail.to_string(),
            ok,
        });
    }
}

/// uiautomator dump 里的一个节点（够用的字段）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiNode {
    pub text: String,
    pub desc: String,
    pub class: String,
    pub package: String,
    pub clickable: bool,
    pub bounds: (i32, i32, i32, i32),
    /// 最近的「可点击祖先」的下标；自身可点击时是自己的下标。
    /// Compose 界面的文字常在不可点击的子节点上，点它得点祖先
    pub clickable_ancestor: Option<usize>,
}

impl UiNode {
    /// 控件中心点（`input tap` 的坐标）
    #[must_use]
    pub fn center(&self) -> (i32, i32) {
        (
            self.bounds.0.midpoint(self.bounds.2),
            self.bounds.1.midpoint(self.bounds.3),
        )
    }
}

/// 解析 uiautomator dump 的 XML，保留祖先关系。
///
/// 文本里的 `<` 会被转义成 `&lt;`，所以 `<node` / `</node>` 只出现在标签处；
/// 属性值里的引号被转义成 `&quot;`，按引号定界是安全的。
#[must_use]
pub fn parse_ui_dump(xml: &str) -> Vec<UiNode> {
    let mut nodes: Vec<UiNode> = Vec::new();
    // 每个还开着的标签记着它继承下来的「可点击祖先」
    let mut open_stack: Vec<Option<usize>> = Vec::new();
    let bytes = xml.as_bytes();
    let mut i = 0usize;
    // 注意：`</node>` 里并不含 `<node` 子串，必须两种标签都找、取更早的那个，
    // 否则闭合标签被整个跳过、弹栈永远不发生（祖先关系就串了）
    while let Some((start, is_close)) = next_tag(bytes, i) {
        if is_close {
            open_stack.pop();
            i = start + b"</node>".len();
            continue;
        }
        let mut cursor = start + b"<node".len();
        let mut attrs: Vec<(&str, String)> = Vec::new();
        let mut self_closed = false;
        loop {
            skip_spaces(bytes, &mut cursor);
            if cursor >= bytes.len() {
                break;
            }
            match bytes[cursor] {
                b'>' => {
                    cursor += 1;
                    break;
                }
                b'/' => {
                    self_closed = true;
                    cursor += 1;
                }
                _ => {
                    let name_start = cursor;
                    while cursor < bytes.len()
                        && !matches!(bytes[cursor], b'=' | b' ' | b'>' | b'/')
                    {
                        cursor += 1;
                    }
                    if cursor == name_start {
                        // 异常字符，跳过防死循环
                        cursor += 1;
                        continue;
                    }
                    let name = &xml[name_start..cursor];
                    if cursor >= bytes.len() || bytes[cursor] != b'=' {
                        // 无值属性，继续读下一个
                        continue;
                    }
                    cursor += 1;
                    skip_spaces(bytes, &mut cursor);
                    if cursor >= bytes.len() || bytes[cursor] != b'"' {
                        continue;
                    }
                    cursor += 1;
                    let Some(value_end) = find_sub(bytes, b"\"", cursor) else {
                        break;
                    };
                    let value = unescape_entities(&xml[cursor..value_end]);
                    cursor = value_end + 1;
                    attrs.push((name, value));
                }
            }
        }
        let get = |key: &str| {
            attrs
                .iter()
                .find(|(n, _)| *n == key)
                .map_or_else(String::new, |(_, v)| v.clone())
        };
        let clickable = get("clickable") == "true";
        let index = nodes.len();
        let ancestor = if clickable {
            Some(index)
        } else {
            open_stack.last().copied().flatten()
        };
        nodes.push(UiNode {
            text: get("text"),
            desc: get("content-desc"),
            class: get("class"),
            package: get("package"),
            clickable,
            bounds: parse_bounds(&get("bounds")).unwrap_or((0, 0, 0, 0)),
            clickable_ancestor: ancestor,
        });
        if !self_closed {
            open_stack.push(ancestor);
        }
        i = cursor.max(start + b"<node".len());
    }
    nodes
}

/// 在 `bytes[from..]` 里找子串
fn find_sub(bytes: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || from >= bytes.len() || bytes.len() < needle.len() {
        return None;
    }
    (from..=bytes.len() - needle.len()).find(|&i| &bytes[i..i + needle.len()] == needle)
}

/// 下一个 `<node`（开标签）或 `</node>`（闭标签）的位置，取更早出现的那个
fn next_tag(bytes: &[u8], from: usize) -> Option<(usize, bool)> {
    let open = find_sub(bytes, b"<node", from);
    let close = find_sub(bytes, b"</node>", from);
    match (open, close) {
        (Some(o), Some(c)) if c < o => Some((c, true)),
        (Some(o), _) => Some((o, false)),
        (None, Some(c)) => Some((c, true)),
        (None, None) => None,
    }
}

fn skip_spaces(bytes: &[u8], cursor: &mut usize) {
    while *cursor < bytes.len() && (bytes[*cursor] == b' ' || bytes[*cursor] == b'\n') {
        *cursor += 1;
    }
}

/// `[x1,y1][x2,y2]` → `(x1, y1, x2, y2)`
#[must_use]
pub fn parse_bounds(s: &str) -> Option<(i32, i32, i32, i32)> {
    let (a, b) = s.trim().split_once("][")?;
    let a = a.trim_start_matches('[');
    let b = b.trim_end_matches(']');
    let (ax, ay) = a.split_once(',')?;
    let (bx, by) = b.split_once(',')?;
    Some((
        ax.trim().parse().ok()?,
        ay.trim().parse().ok()?,
        bx.trim().parse().ok()?,
        by.trim().parse().ok()?,
    ))
}

/// 还原 XML 实体。uiautomator dump 只会用到这五个
#[must_use]
pub fn unescape_entities(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// 把 GKD 的无障碍组件合进现有的启用列表（`:` 分隔、去重、保持顺序）。
/// 系统里没设置过时值是字符串 "null"，同样按空列表处理
#[must_use]
pub fn merge_a11y_services(current: &str, component: &str) -> String {
    let mut merged: Vec<&str> = current
        .split(':')
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "null")
        .collect();
    if !merged.contains(&component) {
        merged.push(component);
    }
    merged.join(":")
}

/// 在一帧里找目标控件，返回下标。优先可点击的；文字在不可点击子节点上时
/// 返回该节点，点的时候换它的可点击祖先
#[must_use]
pub fn find_node(nodes: &[UiNode], needle: &str) -> Option<usize> {
    // 优先精确相等：「同意」绝不能匹配到「不同意」（GKD 首启声明弹窗上
    // 两个按钮并存，包含匹配会点成拒绝）。包含匹配只给长文本兜底
    // （页签「订阅」会以「订阅顺序：…」等形式出现在描述里）
    let exact = |n: &UiNode| n.text == needle || n.desc == needle;
    let contains = |n: &UiNode| n.text.contains(needle) || n.desc.contains(needle);
    nodes
        .iter()
        .position(|n| n.clickable && exact(n))
        .or_else(|| nodes.iter().position(exact))
        .or_else(|| nodes.iter().position(|n| n.clickable && contains(n)))
        .or_else(|| nodes.iter().position(contains))
}

// ---------------------------------------------------------------- 设备操作

/// 手机上已安装的 GKD 版本；没装返回 None
#[must_use]
pub fn installed_version(device_serial: &str) -> Option<String> {
    let out = ACommand::new()
        .shell(device_serial)
        .raw(&format!("dumpsys package {GKD_PACKAGE}"))
        .ok()?;
    out.lines()
        .find_map(|line| line.trim().strip_prefix("versionName="))
        .map(str::trim)
        .map(str::to_string)
}

/// 内嵌 APK 落到本机临时文件的路径
fn staged_apk_path() -> PathBuf {
    std::env::temp_dir().join(format!("cyp-gkd-v{GKD_VERSION}.apk"))
}

/// `adb install -r`（覆盖安装 / 升级）。签名不一致时 adb 会报
/// `INSTALL_FAILED_UPDATE_INCOMPATIBLE`，调用方据此给出人工指引
pub fn install_apk(device_serial: &str) -> Result<String, String> {
    let path = staged_apk_path();
    std::fs::write(&path, GKD_APK)
        .map_err(|e| format!("写临时文件 {} 失败：{e}", path.display()))?;
    ACommand::new().install(device_serial, &path, true)
}

/// 授予 GKD `WRITE_SECURE_SETTINGS`（特权模式的前提）
fn grant_secure_settings(device_serial: &str) -> Result<(), String> {
    ACommand::new().shell(device_serial).raw(&format!(
        "pm grant {GKD_PACKAGE} android.permission.WRITE_SECURE_SETTINGS"
    ))?;
    Ok(())
}

/// 打开 GKD 主界面
fn launch_gkd(device_serial: &str) -> Result<(), String> {
    ACommand::new()
        .shell(device_serial)
        .raw(&format!("am start -n {GKD_PACKAGE}/{GKD_MAIN_ACTIVITY}"))?;
    Ok(())
}

/// 开无障碍服务。返回开启前的原值（还原用）
///
/// 顺序有讲究：必须**先**把全局开关 `accessibility_enabled` 置 1，**再**写
/// `enabled_accessibility_services`。vivo 实测（Android 11）反过来写时两条
/// 设置都能写进去、读回检查也通过，但系统不会绑定服务——GKD 会一直显示
/// 「无障碍发生故障」。
fn enable_a11y(device_serial: &str) -> Result<String, String> {
    let previous = ACommand::new()
        .shell(device_serial)
        .raw("settings get secure enabled_accessibility_services")?
        .trim()
        .to_string();
    ACommand::new()
        .shell(device_serial)
        .raw("settings put secure accessibility_enabled 1")?;
    let merged = merge_a11y_services(&previous, GKD_A11Y_FLAT);
    // `merged` 里带着从手机读回来的原值（别的无障碍服务写进去的组件名），
    // 属于不可信输入，必须加引号再交给设备上的 shell
    ACommand::new().shell(device_serial).raw(&format!(
        "settings put secure enabled_accessibility_services {}",
        shell_quote(&merged)
    ))?;
    // 立即读回来确认写进去了（个别 ROM 的安全管家会改回去，让失败显形）
    let now = ACommand::new()
        .shell(device_serial)
        .raw("settings get secure enabled_accessibility_services")?;
    if !now.contains(GKD_A11Y_FLAT) {
        return Err(format!(
            "无障碍设置没有写进去（现在的值：{}）。这台手机可能限制了 adb 改系统设置，\
             请在「设置 → 无障碍」里手动开启 GKD。",
            now.trim()
        ));
    }
    Ok(previous)
}

/// 等无障碍服务真正跑起来。
///
/// 判据用 GKD 的常驻通知（`NotificationRecord` 里有包名），不能用
/// `dumpsys accessibility` 里出现包名——vivo 实测：服务被系统绑定但
/// vivo 的安全层不放行真正连接时，dumpsys 照样列出 Bound services，
/// 而 GKD 进程里 `onServiceConnected` 没跑完，常驻通知不会出现。
/// 超时只给提示不算失败（无障碍也可能在别的机型上慢）
fn wait_a11y_running(device_serial: &str, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(out) = ACommand::new()
            .shell(device_serial)
            .raw("dumpsys notification --noredact")
        {
            if out.contains(&format!("pkg={GKD_PACKAGE}")) {
                return true;
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    false
}

/// 屏幕是否锁着。锁着就没法做界面自动化（我们不知道锁屏密码）
fn screen_locked(device_serial: &str) -> bool {
    let _ = ACommand::new()
        .shell(device_serial)
        .raw("input keyevent KEYCODE_WAKEUP");
    std::thread::sleep(Duration::from_millis(500));
    let dump = |cmd: &str| {
        ACommand::new()
            .shell(device_serial)
            .raw(cmd)
            .unwrap_or_default()
    };
    let window = dump("dumpsys window");
    let policy = dump("dumpsys window policy");
    // 各 ROM 的输出格式不一样，两处来源都看：
    // - `dumpsys window`：AOSP / 多数机型写 `isKeyguardShowing=true`
    // - `dumpsys window policy`：vivo（FuntouchOS）在 KeyguardServiceDelegate
    //   下只写一行 `showing=true`，上面那个字符串根本不出现
    is_true(&window, "isKeyguardShowing")
        || is_true(&policy, "showing")
        || is_true(&policy, "KeyguardShowing")
        || is_true(&policy, "mShowingLockscreen")
        || is_true(&policy, "mDreamingLockscreen")
}

/// 在 dumpsys 输出里找 `key=true`。键名必须完整匹配（前后不是字母），
/// 否则短键 `showing` 会命中 `showingAndNotOccluded=` 这类长键而误报
fn is_true(dump: &str, key: &str) -> bool {
    dump.split(|c: char| c.is_whitespace())
        .any(|token| token == format!("{key}=true"))
}

/// 屏幕常亮（插着 USB 时），自动化期间别熄屏
fn keep_screen_on(device_serial: &str, on: bool) {
    let arg = if on { "usb" } else { "false" };
    let _ = ACommand::new()
        .shell(device_serial)
        .raw(&format!("svc power stayon {arg}"));
}

/// 抓一帧界面。uiautomator 偶发拿不到 idle，重试几次
fn ui_dump(device_serial: &str) -> Result<Vec<UiNode>, String> {
    let remote = "/sdcard/cyp_uidump.xml";
    let mut last_err = String::new();
    for _ in 0..3 {
        match ACommand::new()
            .shell(device_serial)
            .raw(&format!("uiautomator dump {remote}"))
        {
            Ok(_) => {
                if let Ok(xml) = ACommand::new()
                    .shell(device_serial)
                    .raw(&format!("cat {remote}"))
                {
                    let nodes = parse_ui_dump(&xml);
                    if !nodes.is_empty() {
                        return Ok(nodes);
                    }
                }
                last_err = "界面内容为空".to_string();
            }
            Err(e) => last_err = e,
        }
        std::thread::sleep(Duration::from_millis(600));
    }
    Err(format!("抓取手机界面失败：{last_err}"))
}

/// 点一个找到的节点：不可点击时点它的可点击祖先（Compose 界面的常态）
fn tap_node(device_serial: &str, nodes: &[UiNode], index: usize) -> Result<(), String> {
    let node = &nodes[index];
    let target = if node.clickable {
        node
    } else {
        node.clickable_ancestor
            .and_then(|i| nodes.get(i))
            .unwrap_or(node)
    };
    let (x, y) = target.center();
    ACommand::new()
        .shell(device_serial)
        .raw(&format!("input tap {x} {y}"))?;
    Ok(())
}

/// 给手机上的 shell 做单引号引用。`adb shell <字符串>` 里的字符串会再被设备上的
/// `sh` 解析一遍，所以 `&`、`;`、`|`、`(` 这些字符不加引用就会被当成语法。
/// 标准做法：整体用单引号包住，内部的单引号用 `'\''` 拼接（关闭引号、转义单引号、
/// 再开引号），POSIX shell 下都成立
#[must_use]
fn shell_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for c in s.chars() {
        if c == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

fn input_text(device_serial: &str, text: &str) -> Result<(), String> {
    ACommand::new()
        .shell(device_serial)
        .raw(&format!("input text {}", shell_quote(text)))?;
    Ok(())
}

/// 点掉首启说明类弹窗和上次运行残留的对话框
/// （找到可点的「同意 / 知道了… / 关闭 / 取消」就点）
fn dismiss_dialog(device_serial: &str, nodes: &[UiNode]) -> bool {
    for text in UI_DISMISS_TEXTS.iter().chain(UI_CLOSE_TEXTS.iter()) {
        if let Some(index) = find_node(nodes, text) {
            if tap_node(device_serial, nodes, index).is_ok() {
                return true;
            }
        }
    }
    false
}

/// 轮询界面直到出现目标文字或超时；期间自动点掉说明弹窗。
/// 匹配规则与 [`find_node`] 一致：先找精确相等，找不到再退到包含——
/// 「订阅」页签不能被「订阅顺序：…」这类长描述抢先命中
fn wait_for_ui(
    device_serial: &str,
    needle: &str,
    timeout: Duration,
) -> Result<Vec<UiNode>, String> {
    let deadline = Instant::now() + timeout;
    loop {
        let nodes = ui_dump(device_serial)?;
        if find_node(&nodes, needle).is_some() {
            return Ok(nodes);
        }
        if dismiss_dialog(device_serial, &nodes) {
            std::thread::sleep(Duration::from_millis(800));
            continue;
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "等「{needle}」超时。屏幕上现在是：{}",
                visible_texts(&nodes)
            ));
        }
        std::thread::sleep(Duration::from_millis(700));
    }
}

/// 出错时给操作者看的「屏幕上有什么」
fn visible_texts(nodes: &[UiNode]) -> String {
    let mut texts: Vec<String> = nodes
        .iter()
        .map(|n| n.text.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    texts.dedup();
    texts.truncate(8);
    if texts.is_empty() {
        "（抓不到文字）".to_string()
    } else {
        texts.join(" / ")
    }
}

// ---------------------------------------------------------------- 订阅服务

/// 只监听 127.0.0.1 的小 HTTP 服务：任何 GET 都回订阅内容。
/// 手机经 `adb reverse` 才够得着它，外部网络摸不到
struct SubscriptionServer {
    port: u16,
    stop: Arc<AtomicBool>,
    /// 监听线程是否已退出。正常停止之外的原因退出（比如监听套接字出错）也要让
    /// 调用方知道——否则它会一直等一个没人应答的地址
    exited: Arc<AtomicBool>,
}

impl SubscriptionServer {
    fn start() -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let exited = Arc::new(AtomicBool::new(false));
        let stop_flag = stop.clone();
        let exited_flag = exited.clone();
        // 监听线程随标志位退出；JoinHandle 直接丢弃（分离线程），停止由标志位驱动
        let _handle = std::thread::spawn(move || {
            listener.set_nonblocking(true).ok();
            while !stop_flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        // 每个连接单独一个线程：GKD 可能并发发好几个请求
                        //（探测 + 下载），串行处理会让后面的排队等前面的读完
                        let _ = std::thread::Builder::new()
                            .name("cyp-gkd-sub-conn".into())
                            .spawn(move || serve_subscription(stream));
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    Err(_) => {
                        // 监听套接字本身出错，没法再收连接了。记下来让调用方看见
                        exited_flag.store(true, Ordering::Relaxed);
                        break;
                    }
                }
            }
            exited_flag.store(true, Ordering::Relaxed);
        });
        Ok(Self { port, stop, exited })
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}{SUB_HTTP_PATH}", self.port)
    }

    /// 监听线程是否还在收连接
    fn is_alive(&self) -> bool {
        !self.exited.load(Ordering::Relaxed)
    }

    fn stop(&self) {
        // 线程在 100ms 轮询间隔内看到标志位自行退出
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// 应答一条连接：读掉请求头，回订阅内容。
/// `accept` 出来的套接字继承了监听套接字的非阻塞模式（Linux 上如此），所以先把
/// 它设回阻塞，否则 `read` 可能在对端发完请求之前就返回 `WouldBlock`
fn serve_subscription(mut stream: std::net::TcpStream) {
    let _ = stream.set_nonblocking(false);
    // 给对端一个上限，免得一个只连不发的连接把线程挂到天荒地老
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    // 读掉请求头（4 KB 足够，防异常连接拖死线程）
    let mut buf = [0u8; 4096];
    let _ = stream.read(&mut buf);
    let body = SUBSCRIPTION_JSON5.as_bytes();
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

impl Drop for SubscriptionServer {
    fn drop(&mut self) {
        self.stop();
    }
}

// ---------------------------------------------------------------- 总流程

/// 一键：装 GKD → 授权 → 开无障碍 → 导订阅。
///
/// `dry_run` 只探查与列出将要做的动作，不改手机（红线 5）。
/// 界面自动化只在真执行时发生。
pub fn setup(
    device_serial: &str,
    dry_run: bool,
    progress: &dyn Fn(u8, &str),
) -> Result<SetupReport, String> {
    let mut report = SetupReport::default();

    progress(2, "确认手机连接…");
    let devices = ACommand::new()
        .devices()
        .map_err(|e| format!("adb 没跑起来：{e}"))?;
    if !devices
        .iter()
        .any(|(serial, state)| serial == device_serial && state == "device")
    {
        return Err("没找到这台手机（或还没授权调试）。重新插一下数据线再试。".to_string());
    }

    progress(8, "检查 GKD 安装状态…");
    let installed = installed_version(device_serial);
    let need_install = installed.as_deref() != Some(GKD_VERSION);
    if !need_install {
        report.push(
            true,
            "GKD 已是内置版本",
            &format!("v{GKD_VERSION}，跳过安装"),
        );
    }

    if dry_run {
        if need_install {
            report.push(
                true,
                "将安装 GKD",
                &format!("v{GKD_VERSION}，官方 APK 已内嵌软件（SHA-256 校验过），约 4.5 MB"),
            );
        }
        report.push(
            true,
            "将授予 GKD 系统设置权限",
            "WRITE_SECURE_SETTINGS（adb 授权，可撤销）",
        );
        report.push(
            true,
            "将把 GKD 加入电池优化白名单",
            "防止后台被冻结（可逆）",
        );
        report.push(
            true,
            "将开启 GKD 无障碍服务",
            "改「无障碍服务」系统设置（可逆；原有设置会先记录下来）",
        );
        report.push(
            true,
            "将导入擦机订阅",
            "电脑起临时本地服务，手机经数据线取订阅；再用界面自动化在 GKD 里点「添加订阅」",
        );
        progress(100, "演练完成，未修改手机");
        return Ok(report);
    }

    // 真执行从这往下。屏幕必须解锁（这一步只能人做）
    if screen_locked(device_serial) {
        return Err("手机屏幕锁着。请解锁后再点一次「一键安装」。".to_string());
    }
    keep_screen_on(device_serial, true);

    if need_install {
        progress(
            15,
            &format!("安装 GKD v{GKD_VERSION}（约 4.5 MB，官方安装包）…"),
        );
        let out = install_apk(device_serial)?;
        report.push(true, "安装 GKD", &format!("v{GKD_VERSION}：{out}"));
    }

    authorize_and_enable_a11y(device_serial, &mut report)?;
    if wait_a11y_running(device_serial, Duration::from_secs(10)) {
        report.push(true, "无障碍服务已运行", "GKD 的自动化现在生效");
    } else {
        report.push(
            false,
            "无障碍服务还没运行起来（可能是正常收敛期）",
            "vivo/部分国产 ROM 会要求登录厂商账号做「安全验证」后才放行侧载应用的\
             无障碍（需账号本人在手机上操作）。验证通过后状态也可能漂移几分钟才稳定：\
             打开 GKD 首页等几分钟，或重开一次 GKD 再看；不要急着判定失败。",
        );
    }

    progress(60, "导入擦机订阅（经数据线本地传输）…");
    import_subscription(device_serial, &mut report, progress)?;
    keep_screen_on(device_serial, false);

    progress(100, "GKD 配置完成");
    Ok(report)
}

/// 授 `WRITE_SECURE_SETTINGS` → 电池白名单 → 开无障碍（见 [`enable_a11y`] 的顺序说明）。
/// 授权失败不拦流程（个别 ROM 不认 `pm grant`，无障碍仍可能开得起来）
fn authorize_and_enable_a11y(device_serial: &str, report: &mut SetupReport) -> Result<(), String> {
    match grant_secure_settings(device_serial) {
        Ok(()) => report.push(
            true,
            "授予 WRITE_SECURE_SETTINGS",
            "GKD 可以自己维护无障碍服务",
        ),
        Err(e) => report.push(false, "授予 WRITE_SECURE_SETTINGS 失败（不影响使用）", &e),
    }

    // 电池优化白名单：vivo/小米这类 ROM 会在后台冻结 GKD（首页那句
    // 「系统可能在后台冻结 GKD」就是它）。实测 `dumpsys deviceidle
    // whitelist +包名` 对 vivo 有效且可逆（-包名 撤销）。
    // 失败不算致命（只是保活优化），但不能报成成功
    match ACommand::new()
        .shell(device_serial)
        .raw(&format!("dumpsys deviceidle whitelist +{GKD_PACKAGE}"))
    {
        Ok(_) => report.push(
            true,
            "加入电池优化白名单",
            "防止系统在后台冻结 GKD 导致规则不触发（可用 dumpsys deviceidle whitelist -li.songe.gkd 撤销）",
        ),
        Err(e) => report.push(
            false,
            "加入电池优化白名单失败（不影响使用）",
            &format!("系统可能在后台冻结 GKD：{e}"),
        ),
    }

    let previous = enable_a11y(device_serial)?;
    report.previous_a11y_services = if previous == "null" {
        None
    } else {
        Some(previous)
    };
    report.push(
        true,
        "开启无障碍服务",
        &format!(
            "组件 {GKD_A11Y_FLAT}；开启前的服务列表：{}",
            report
                .previous_a11y_services
                .as_deref()
                .unwrap_or("（原本没开任何服务）")
        ),
    );
    Ok(())
}

/// 启本地服务 → adb reverse → 打开 GKD → 界面自动化添加订阅 → 校验
fn import_subscription(
    device_serial: &str,
    report: &mut SetupReport,
    progress: &dyn Fn(u8, &str),
) -> Result<(), String> {
    let server = SubscriptionServer::start().map_err(|e| format!("本地订阅服务起不来：{e}"))?;
    let sub_url = server.url();
    let reverse_target = format!("tcp:{}", server.port);
    // 端口转发建不起来就别往下走了：手机够不着电脑，界面自动化填完链接
    // 也只会下载失败，报出来的错还看不出原因
    ACommand::new()
        .reverse(device_serial, &reverse_target, &reverse_target)
        .map_err(|e| format!("建立数据线端口转发失败（adb reverse）：{e}"))?;

    let result = add_subscription_via_ui(device_serial, &sub_url, progress);
    let _ = ACommand::new().reverse_remove(device_serial, &reverse_target);
    let server_died = !server.is_alive();
    server.stop();
    match result {
        Ok(already_present) => {
            let note = if already_present {
                "订阅已在手机上（GKD 不允许同 id 覆盖导入；要更新规则，在 GKD 的订阅页下拉刷新）"
            } else {
                "数据线本地传输，手机不用联网"
            };
            report.push(true, "导入擦机订阅", &format!("{sub_url}（{note}）"));
            Ok(())
        }
        Err(e) => {
            // 本地服务中途挂了，比界面上的任何现象都更接近根因，先说它
            let reason = if server_died {
                format!("{e}\n（本地订阅服务在导入途中退出了，手机因此拿不到订阅）")
            } else {
                e
            };
            Err(format!(
                "{reason}\n订阅可以手动导入：加固页「导出订阅文件」→ 传到手机 → GKD「订阅 → 添加订阅」。"
            ))
        }
    }
}

/// 关掉上次运行可能残留的对话框，再把 GKD 打开到「订阅」页。
/// 只在 GKD 确实在前台时才点关闭按钮，免得在别的应用界面上盲点「取消」
fn open_gkd_subscription_page(device_serial: &str) -> Result<(), String> {
    // 残留对话框（错误提示 / 确认框）会挡住这一轮的流程
    let cleanup_deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < cleanup_deadline {
        let screen = ui_dump(device_serial)?;
        let on_gkd = screen.iter().any(|n| n.package == GKD_PACKAGE);
        if !on_gkd || !dismiss_dialog(device_serial, &screen) {
            break;
        }
        std::thread::sleep(Duration::from_millis(700));
    }
    // 优先深链直达订阅页（GKD 的 scheme 支持页面导航）；普通启动可能停在
    // 上次离开时的内页（比如「触发记录」），那里没有「订阅」页签可点
    for attempt in 0..2 {
        if attempt == 0 {
            ACommand::new()
                .shell(device_serial)
                .raw(&format!(
                    "am start -a android.intent.action.VIEW -d {GKD_SUB_PAGE_URI}"
                ))
                .map_err(|e| format!("深链打开 GKD 失败：{e}"))?;
        } else {
            launch_gkd(device_serial)?;
        }
        // 等 GKD 到订阅页；首启说明弹窗见一个点一个
        let launch_deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let screen = ui_dump(device_serial)?;
            let on_gkd = screen.iter().any(|n| n.package == GKD_PACKAGE);
            if on_gkd && screen.iter().any(|n| n.text == UI_SUB_TAB) {
                return Ok(());
            }
            dismiss_dialog(device_serial, &screen);
            if Instant::now() >= launch_deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(800));
        }
    }
    let screen = ui_dump(device_serial)?;
    Err(format!(
        "GKD 没打开到预期界面。屏幕上现在是：{}",
        visible_texts(&screen)
    ))
}

/// 驱动 GKD 的「添加订阅」界面。每一步都用 uiautomator dump 确认，
/// 认不得的界面立刻报错并把屏幕上看到的文字带回来。
/// 成功时返回「订阅是否本来就在手机上」（重跑幂等：已在 = 关掉提示确认即可）
fn add_subscription_via_ui(
    device_serial: &str,
    sub_url: &str,
    progress: &dyn Fn(u8, &str),
) -> Result<bool, String> {
    progress(62, "打开 GKD…");
    open_gkd_subscription_page(device_serial)?;

    progress(68, "进入「订阅」页…");
    let tab_screen = wait_for_ui(device_serial, UI_SUB_TAB, Duration::from_secs(10))?;
    if let Some(index) = find_node(&tab_screen, UI_SUB_TAB) {
        tap_node(device_serial, &tab_screen, index)?;
    }
    std::thread::sleep(Duration::from_millis(800));

    progress(74, "打开「添加订阅」…");
    let add_screen = wait_for_ui(device_serial, UI_ADD_FAB_DESC, Duration::from_secs(10))
        .or_else(|_| wait_for_ui(device_serial, UI_ADD_BUTTON_TEXT, Duration::from_secs(6)))?;
    let add_index = find_node(&add_screen, UI_ADD_FAB_DESC)
        .or_else(|| find_node(&add_screen, UI_ADD_BUTTON_TEXT))
        .ok_or_else(|| "没找到「添加订阅」按钮".to_string())?;
    tap_node(device_serial, &add_screen, add_index)?;

    progress(80, "填入订阅链接…");
    let input_screen = wait_for_ui(device_serial, UI_URL_HINT, Duration::from_secs(10))?;
    let input_index =
        find_node(&input_screen, UI_URL_HINT).ok_or_else(|| "没找到订阅链接输入框".to_string())?;
    tap_node(device_serial, &input_screen, input_index)?;
    std::thread::sleep(Duration::from_millis(400));
    input_text(device_serial, sub_url)?;
    std::thread::sleep(Duration::from_millis(400));

    progress(88, "确认添加，等订阅下载…");
    let dialog = ui_dump(device_serial)?;
    let confirm_index = find_node(&dialog, UI_CONFIRM).ok_or_else(|| {
        format!(
            "没找到「确定」按钮。屏幕上现在是：{}",
            visible_texts(&dialog)
        )
    })?;
    tap_node(device_serial, &dialog, confirm_index)?;

    // 成功的标志：订阅列表出现「擦机」，或弹出「成功添加订阅」；
    // 「订阅已存在」说明是重跑——关掉提示，列表里确认到订阅即算成功
    let mut already_present = false;
    let confirm_deadline = Instant::now() + Duration::from_secs(25);
    loop {
        let screen = ui_dump(device_serial)?;
        if !already_present && screen.iter().any(|n| n.text.contains(UI_EXISTS_TEXT)) {
            already_present = true;
            if let Some(index) = find_node(&screen, UI_CONFIRM) {
                tap_node(device_serial, &screen, index)?;
                std::thread::sleep(Duration::from_millis(600));
            }
            continue;
        }
        // 成功的标志：订阅列表出现我们的订阅（新名或旧名），或弹出「成功添加订阅」
        let done = is_our_subscription(&screen)
            || screen.iter().any(|n| n.text.contains(UI_SUCCESS_TOAST));
        if done {
            return Ok(already_present);
        }
        // GKD 可能弹「耗电警告」之类的确认框，顺手点掉再等
        dismiss_dialog(device_serial, &screen);
        if Instant::now() >= confirm_deadline {
            return Err(format!(
                "订阅添加后没等到确认（{}）。请检查 GKD 的订阅页。",
                visible_texts(&screen)
            ));
        }
        std::thread::sleep(Duration::from_millis(900));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 按 uiautomator dump 的真实格式手写的样本（自闭合、嵌套、转义都照实）。
    /// node1 可点击；node2 是可点击节点（button）里包着的文字子节点
    const SAMPLE_DUMP: &str = r#"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?><hierarchy rotation="0"><node index="0" text="" resource-id="" class="android.widget.FrameLayout" package="li.songe.gkd" content-desc="" checkable="false" clickable="false" enabled="true" bounds="[0,0][1080,2400]" /><node index="1" text="" resource-id="" class="android.widget.Button" package="li.songe.gkd" content-desc="打开添加订阅弹窗" clickable="true" bounds="[900,2200][1040,2340]" /><node index="2" text="" resource-id="" class="android.widget.FrameLayout" package="li.songe.gkd" content-desc="" clickable="true" bounds="[100,1000][980,1100]"><node index="0" text="请输入订阅链接" resource-id="" class="android.widget.EditText" package="li.songe.gkd" content-desc="" clickable="false" bounds="[120,1020][960,1080]" /></node><node index="3" text="评分点这里&quot;赞&quot;&amp;好评" package="li.songe.gkd" content-desc="" clickable="false" bounds="[0,500][1080,600]" /></hierarchy>"#;

    #[test]
    fn dump_parses_attributes_bounds_and_nesting() {
        let nodes = parse_ui_dump(SAMPLE_DUMP);
        assert_eq!(nodes.len(), 5);
        let fab = &nodes[1];
        assert_eq!(fab.desc, "打开添加订阅弹窗");
        assert!(fab.clickable);
        assert_eq!(fab.bounds, (900, 2200, 1040, 2340));
        assert_eq!(fab.center(), (970, 2270));
        // 嵌套子节点：文字在不可点击的 EditText 上，祖先指向可点击的父节点
        let edit = &nodes[3];
        assert_eq!(edit.text, "请输入订阅链接");
        assert!(!edit.clickable);
        assert_eq!(edit.clickable_ancestor, Some(2));
        // `</node>` 之后的节点不属于刚才那个容器：祖先不再指向它；转义已还原
        assert_eq!(nodes[4].text, "评分点这里\"赞\"&好评");
        assert_eq!(nodes[4].clickable_ancestor, None);
    }

    #[test]
    fn find_and_tap_resolve_the_clickable_ancestor() {
        let nodes = parse_ui_dump(SAMPLE_DUMP);
        let edit_index = find_node(&nodes, "请输入订阅链接").expect("输入框应能找到");
        // 点的时候换到可点击祖先（下标 2），坐标取它的中心
        let target = nodes[edit_index]
            .clickable_ancestor
            .and_then(|i| nodes.get(i))
            .expect("应有可点击祖先");
        assert_eq!(target.center(), (540, 1050));
        assert_eq!(find_node(&nodes, "不存在的按钮"), None);
    }

    /// 首启「使用声明」弹窗的真实形态：「同意」和「不同意」两个按钮并存。
    /// 包含匹配会让找「同意」命中「不同意」（点成拒绝），必须精确优先
    const TERMS_DUMP: &str = r#"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?><hierarchy rotation="0"><node index="0" text="使用声明" package="li.songe.gkd" class="android.widget.TextView" clickable="false" bounds="[100,600][980,700]" /><node index="1" text="不同意" package="li.songe.gkd" class="android.widget.Button" clickable="true" bounds="[120,900][520,1000]" /><node index="2" text="同意" package="li.songe.gkd" class="android.widget.Button" clickable="true" bounds="[560,900][960,1000]" /></hierarchy>"#;

    #[test]
    fn find_prefers_exact_over_contains() {
        let nodes = parse_ui_dump(TERMS_DUMP);
        let agree = find_node(&nodes, "同意").expect("应找到「同意」");
        assert_eq!(nodes[agree].text, "同意", "不能匹配到「不同意」");
        assert_eq!(nodes[agree].bounds, (560, 900, 960, 1000));
        // 反向：找「不同意」也不能被「同意」的精确匹配抢先（两个都精确，按文档顺序）
        let decline = find_node(&nodes, "不同意").expect("应找到「不同意」");
        assert_eq!(nodes[decline].text, "不同意");
        // 无精确匹配时退回包含匹配（页签「订阅」出现在「订阅顺序：…」描述里的形态）
        assert_eq!(find_node(&nodes, "声明"), Some(0));
    }

    #[test]
    fn a11y_merge_keeps_order_and_dedupes() {
        assert_eq!(merge_a11y_services("null", GKD_A11Y_FLAT), GKD_A11Y_FLAT);
        assert_eq!(
            merge_a11y_services("a.b/C1", GKD_A11Y_FLAT),
            "a.b/C1:li.songe.gkd/com.google.android.accessibility.selecttospeak.SelectToSpeakService"
        );
        // 已在里面：原样返回，不追加
        assert_eq!(
            merge_a11y_services(GKD_A11Y_FLAT, GKD_A11Y_FLAT),
            GKD_A11Y_FLAT
        );
        assert_eq!(merge_a11y_services("", GKD_A11Y_FLAT), GKD_A11Y_FLAT);
    }

    #[test]
    fn bounds_parser_handles_real_and_bad_input() {
        assert_eq!(parse_bounds("[0,0][10,20]"), Some((0, 0, 10, 20)));
        assert_eq!(parse_bounds("[-5,100][200,-1]"), Some((-5, 100, 200, -1)));
        assert_eq!(parse_bounds("nope"), None);
    }

    #[test]
    fn embedded_subscription_matches_the_elder_rules_file() {
        // 内嵌订阅必须还是那份保守规则：不做开屏跳过（红线 7）
        assert!(SUBSCRIPTION_JSON5.contains("擦机 · 长辈防打扰"));
        assert!(!SUBSCRIPTION_JSON5.contains("跳过广告"));
        assert!(GKD_APK.len() > 1_000_000, "内嵌 APK 不该是空的");
    }

    /// GKD 订阅列表的真实形态：订阅名在描述里（「订阅名称 xxx」）。
    /// 装过改名前旧版的手机上，列表里是旧名「净手机」
    const SUBS_LIST_NEW: &str = r#"<hierarchy><node text="" content-desc="订阅名称 擦机 · 长辈防打扰" package="li.songe.gkd" clickable="true" bounds="[0,100][720,400]" /></hierarchy>"#;
    const SUBS_LIST_OLD: &str = r#"<hierarchy><node text="" content-desc="订阅名称 净手机 · 长辈防打扰" package="li.songe.gkd" clickable="true" bounds="[0,100][720,400]" /></hierarchy>"#;
    const SUBS_LIST_OTHER: &str = r#"<hierarchy><node text="" content-desc="订阅名称 本地订阅" package="li.songe.gkd" clickable="true" bounds="[0,100][720,400]" /></hierarchy>"#;

    #[test]
    fn our_subscription_is_recognized_under_current_and_legacy_names() {
        assert!(is_our_subscription(&parse_ui_dump(SUBS_LIST_NEW)));
        // 改名前导入的订阅：GKD 不允许同 id 覆盖，手机上会一直留着旧名
        assert!(is_our_subscription(&parse_ui_dump(SUBS_LIST_OLD)));
        assert!(!is_our_subscription(&parse_ui_dump(SUBS_LIST_OTHER)));
    }

    /// vivo（FuntouchOS 12）锁屏时 `dumpsys window policy` 的真实片段：
    /// 锁屏状态只在 `KeyguardServiceDelegate` 下写一行 `showing=true`，
    /// AOSP 常见的 `KeyguardShowing=true` / `isKeyguardShowing=` 根本不出现
    const VIVO_POLICY_LOCKED: &str = "    mKeyguardOccluded=false mKeyguardOccludedChanged=false mPendingKeyguardOccluded=false\n    mAllowLockscreenWhenOnDisplays=false mLockScreenTimeout=1800000 mLockScreenTimerActive=false\n    KeyguardServiceDelegate\n      showing=true\n      showingAndNotOccluded=true\n      inputRestricted=true\n";

    #[test]
    fn lock_detection_reads_vivo_policy_format() {
        // 旧实现查的三个字符串在这段输出里一个都没有——这就是 vivo 上漏判的原因
        assert!(!VIVO_POLICY_LOCKED.contains("KeyguardShowing=true"));
        assert!(!VIVO_POLICY_LOCKED.contains("isKeyguardShowing=true"));
        assert!(is_true(VIVO_POLICY_LOCKED, "showing"));
        // `showingAndNotOccluded=true` 不能让短键 `showing` 误命中（反过来才要防）
        assert!(
            !VIVO_POLICY_LOCKED
                .replace("      showing=true\n", "")
                .split(|c: char| c.is_whitespace())
                .any(|t| t == "showing=true")
        );
        // AOSP 风格
        assert!(is_true(
            "  isKeyguardShowing=true mShowingLockscreen=true",
            "isKeyguardShowing"
        ));
        // 没锁
        assert!(!is_true(
            "      showing=false\n      showingAndNotOccluded=false",
            "showing"
        ));
        assert!(!is_true(
            "      mDreamingLockscreen=false",
            "mDreamingLockscreen"
        ));
    }

    #[test]
    fn shell_quote_wraps_and_escapes_single_quotes() {
        // 普通文本整体包进单引号
        assert_eq!(shell_quote("abc"), "'abc'");
        // 含 shell 元字符：引用后它们都只是字面量
        assert_eq!(shell_quote("a&b;c|d"), "'a&b;c|d'");
        assert_eq!(
            shell_quote("http://127.0.0.1:8080/a?x=1&y=2"),
            "'http://127.0.0.1:8080/a?x=1&y=2'"
        );
        // 内部单引号：'\'' 拼接（关引号 → 转义单引号 → 开引号）
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
        // 中文不是问题
        assert_eq!(shell_quote("擦机"), "'擦机'");
        // 空串也要有引号，否则 `input text ` 会因缺参数报错
        assert_eq!(shell_quote(""), "''");
    }

    /// 本地订阅服务要能真的应答一条 HTTP 请求，且回的就是内嵌订阅。
    /// 这是纯本机回环，不碰手机
    #[test]
    fn subscription_server_serves_embedded_subscription() {
        let server = SubscriptionServer::start().expect("回环端口应该能监听");
        assert!(server.is_alive());
        let url = server.url();
        assert!(url.starts_with("http://127.0.0.1:") && url.ends_with(SUB_HTTP_PATH));

        let mut stream =
            std::net::TcpStream::connect(("127.0.0.1", server.port)).expect("应该能连上本地服务");
        stream
            .write_all(
                format!("GET {SUB_HTTP_PATH} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes(),
            )
            .expect("写请求");
        let mut response = Vec::new();
        std::io::Read::read_to_end(&mut stream, &mut response).expect("读响应");

        let text = String::from_utf8(response).expect("响应应是 UTF-8");
        assert!(text.starts_with("HTTP/1.1 200 OK"), "{}", text);
        assert!(text.contains("Content-Length:"));
        // 正文 = 头之后的那个空行之后的部分
        let body = text.split("\r\n\r\n").nth(1).expect("应有正文");
        assert_eq!(body, SUBSCRIPTION_JSON5);
        assert!(server.is_alive());

        server.stop();
    }
}

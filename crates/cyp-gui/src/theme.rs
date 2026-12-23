//! 主题与设计令牌。
//!
//! 设计方向是「擦干净之后」：白底为主，靠留白和发丝线分组；主色只用在三件事上——
//! 你在哪一步、下一步点哪、进度到哪。界面只引用令牌名，不直接写色值、字号和间距。
//! 令牌的含义、选用规则见仓库根目录的 `DESIGN.md`。
//!
//! 浅色是唯一精修的一套。深色用同一套语义令牌、对比度同样达标，只保证可用，不单独调观感。
//!
//! [`ColorPalette`] 是上游（UAD-ng）的九色结构，高级模式和设置页还在用；它由令牌推导，
//! 所以换了令牌，上游页面自动跟着变。

#![allow(
    clippy::unreadable_literal,
    reason = "颜色值按 RRGGBB 连写，才好和设计稿上的色号对照"
)]

use iced::theme::{self, Mode, Palette, Style};
use iced::{Color, Shadow, Vector, color};
use std::sync::LazyLock;

/*
In-memory caching.
This fixes the perf bug
caused by Iced repeatedly calling `palette`.

Coincidentally, this also ensures consistent colors across the GUI,
at the cost of requiring a restart to update the palette.
(this is just a patch, not a fix)
*/
pub static OS_COLOR_SCHEME: LazyLock<dark_light::Mode> =
    LazyLock::new(|| dark_light::detect().unwrap_or(dark_light::Mode::Unspecified));

#[derive(Default, Debug, PartialEq, Eq, Copy, Clone)]
/// 配色主题
pub enum Theme {
    /// `Dark` or `Light`, according to `dark_light`
    #[default]
    Auto,
    /// 深色底 + 天蓝强调色（只保证可用）
    Dark,
    /// 浅色底 + 晴空蓝强调色：精修的这一套
    Light,
}

/// 语义色调：一个前景色配一个浅底色，用在标签、提示条、状态卡上
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// 中性：次要信息
    Neutral,
    /// 强调色：当前选中、需要你确认
    Accent,
    /// 成功、已完成、已连接
    Success,
    /// 提醒、需要注意
    Warning,
    /// 危险、失败、不可逆的操作
    Danger,
}

/// 设计令牌：界面用到的全部颜色，只通过 [`Theme::tokens()`] 取得
#[derive(Debug, Clone, Copy)]
pub struct Tokens {
    /// 内容区的底色
    pub canvas: Color,
    /// 侧栏的底色：比内容区浅一档，靠一根发丝线分开
    pub sidebar: Color,
    /// 卡片、页脚的底色
    pub surface: Color,
    /// 次一级底色：悬停、次要按钮、标签
    pub surface_alt: Color,
    /// 次一级底色再深一档：次要按钮的悬停
    pub surface_hover: Color,
    /// 发丝线：侧栏和内容的分界、页脚上缘、列表分组之间
    pub border: Color,
    /// 可交互控件的边框（未勾选的复选框、输入框）。它是「这里能点」的线索之一，
    /// 所以在画布和卡片上都不低于 3:1（WCAG 非文字对比度）
    pub border_strong: Color,
    /// 正文
    pub text: Color,
    /// 说明文字
    pub text_secondary: Color,
    /// 禁用态的文字
    pub text_disabled: Color,
    /// 主按钮、当前步骤、进度的填充色
    pub accent: Color,
    /// 主按钮悬停
    pub accent_hover: Color,
    /// 主按钮按下
    pub accent_active: Color,
    /// 写在浅底色上的强调色文字（链接、当前选中项）
    pub accent_text: Color,
    /// 强调色的浅底（选中的行、信息条）
    pub accent_soft: Color,
    /// 压在 `accent` 上的文字
    pub on_accent: Color,
    /// 品牌亮色：图标里「擦干净的屏幕」的那一块。只做点缀（进度条前端的亮点、完成页），
    /// 不承载文字
    pub accent_bright: Color,
    /// 成功色文字与图标
    pub success: Color,
    /// 成功色的浅底
    pub success_soft: Color,
    /// 提醒色文字与图标
    pub warning: Color,
    /// 提醒色的浅底
    pub warning_soft: Color,
    /// 危险色文字与图标
    pub danger: Color,
    /// 危险色的浅底
    pub danger_soft: Color,
    /// 危险按钮悬停
    pub danger_hover: Color,
    /// 压在 `danger` 实心按钮上的文字（不一定和 `on_accent` 同色：亮青主色配深色字时，红底仍要白字）
    pub on_danger: Color,
}

/// 字号（逻辑像素）。所有文字都从这里取，规则见 `DESIGN.md`
pub mod font_size {
    /// 需要一眼看到的数字（进度百分比、完成页的统计）
    pub const DISPLAY: f32 = 40.0;
    /// 每屏的标题
    pub const TITLE: f32 = 24.0;
    /// 一屏里最重要的一句话（「已连接：…」）、统计数字
    pub const LEAD: f32 = 18.0;
    /// 小标题
    pub const HEADING: f32 = 15.0;
    /// 按钮
    pub const BUTTON: f32 = 14.0;
    /// 正文
    pub const BODY: f32 = 14.0;
    /// 补充说明
    pub const SMALL: f32 = 13.0;
    /// 标签、技术信息（界面里最小的字）
    pub const CAPTION: f32 = 12.0;
}

/// 圆角半径（逻辑像素）
pub mod radius {
    /// 按钮、输入框
    pub const CONTROL: f32 = 8.0;
    /// 卡片、列表行
    pub const CARD: f32 = 10.0;
    /// 弹窗
    pub const DIALOG: f32 = 14.0;
    /// 胶囊、圆点、复选框：够大就成全圆
    pub const PILL: f32 = 999.0;
}

/// 间距（逻辑像素），4 的倍数。名字里的数字是「几个 4」
pub mod spacing {
    /// 4
    pub const X1: f32 = 4.0;
    /// 8
    pub const X2: f32 = 8.0;
    /// 12
    pub const X3: f32 = 12.0;
    /// 16
    pub const X4: f32 = 16.0;
    /// 24
    pub const X6: f32 = 24.0;
    /// 32
    pub const X8: f32 = 32.0;
    /// 48
    pub const X12: f32 = 48.0;
}

/// 版式：外壳和页面的固定尺寸（逻辑像素）
pub mod layout {
    /// 简易模式左侧栏的宽度
    pub const SIDEBAR_WIDTH: f32 = 216.0;
    /// 正文的最大宽度。再宽读起来要转头，所以大窗口下正文居中、两侧留白
    pub const PAGE_WIDTH: f32 = 720.0;
    /// 正文的左右页边距
    pub const PAGE_PAD_X: f32 = 40.0;
    /// 正文的上下页边距
    pub const PAGE_PAD_Y: f32 = 32.0;
    /// 侧栏里一行步骤的高度（当前步骤的高亮块按它滑动）
    pub const STEP_ROW: f32 = 40.0;
    /// 发丝线的粗细
    pub const HAIRLINE: f32 = 1.0;
    /// 主区顶部「擦痕」进度线的粗细
    pub const WIPE_LINE: f32 = 2.0;
}

/// 阴影只给弹窗用：其余元素靠留白和发丝线分层
pub mod shadow {
    use super::{Color, Shadow, Vector};

    /// 弹窗：带向下的偏移和柔和的模糊，从遮罩上抬起来
    #[must_use]
    pub fn dialog() -> Shadow {
        Shadow {
            color: Color {
                a: 0.18,
                ..Color::BLACK
            },
            offset: Vector::new(0.0, 12.0),
            blur_radius: 32.0,
        }
    }
}

/// 把一个颜色变淡（保留色相，只改透明度），用来生成浅底色
const fn tint(color: Color, alpha: f32) -> Color {
    Color {
        r: color.r,
        g: color.g,
        b: color.b,
        a: alpha,
    }
}

/// 深色主题的底与文字；强调色由调用处给
const fn dark(
    accent: Color,
    accent_hover: Color,
    accent_active: Color,
    accent_text: Color,
    on_accent: Color,
) -> Tokens {
    let soft = tint(accent, 0.14);
    let green = color!(0x4ADE80);
    let amber = color!(0xFBBF24);
    let red = color!(0xFB8B8B);
    Tokens {
        canvas: color!(0x0F172A),
        sidebar: color!(0x0B1220),
        surface: color!(0x1E293B),
        surface_alt: color!(0x293548),
        surface_hover: color!(0x334155),
        border: color!(0x334155),
        border_strong: color!(0x7C8DA3),
        text: color!(0xF1F5F9),
        text_secondary: color!(0xAEBBD0),
        text_disabled: color!(0x64748B),
        accent,
        accent_hover,
        accent_active,
        accent_text,
        accent_soft: soft,
        on_accent,
        accent_bright: color!(0xBAE6FD),
        success: green,
        success_soft: tint(green, 0.14),
        warning: amber,
        warning_soft: tint(amber, 0.14),
        danger: red,
        danger_soft: tint(red, 0.14),
        danger_hover: color!(0xFCA5A5),
        on_danger: color!(0x0B1220),
    }
}

#[allow(
    clippy::unreadable_literal,
    reason = "色值按十六进制原样书写，方便和设计稿对照"
)]
const LIGHT: Tokens = Tokens {
    canvas: color!(0xFFFFFF),
    sidebar: color!(0xF8FAFC),
    surface: color!(0xFFFFFF),
    surface_alt: color!(0xF1F5F9),
    surface_hover: color!(0xE6ECF3),
    border: color!(0xE7EDF3),
    border_strong: color!(0x7C8DA3),
    text: color!(0x0F172A),
    text_secondary: color!(0x566379),
    text_disabled: color!(0x99A3B3),
    // 亮青（晴空蓝的亮档）：和深色主题同一族；亮底压不住白字，主按钮用深色字
    accent: color!(0x0EA5E9),
    accent_hover: color!(0x38BDF8),
    accent_active: color!(0x0A9BD8),
    accent_text: color!(0x0369A1),
    accent_soft: color!(0xE6F4FD),
    on_accent: color!(0x0F172A),
    accent_bright: color!(0x7DD3FC),
    success: color!(0x15803D),
    success_soft: color!(0xECFDF3),
    warning: color!(0xB45309),
    warning_soft: color!(0xFFFBEB),
    danger: color!(0xC22A1E),
    danger_soft: color!(0xFCEBE9),
    danger_hover: color!(0xA12318),
    on_danger: color!(0xFFFFFF),
};

/// 深色 + 天蓝：深色下主按钮用亮天蓝底、深色字（白字压在亮色上对比度不够）
const DARK: Tokens = dark(
    color!(0x38BDF8),
    color!(0x7DD3FC),
    color!(0x0EA5E9),
    color!(0x7DD3FC),
    color!(0x082F49),
);

impl Tone {
    /// 这个色调的前景色（文字、图标）
    #[must_use]
    pub const fn fg(self, tokens: &Tokens) -> Color {
        match self {
            Self::Neutral => tokens.text_secondary,
            Self::Accent => tokens.accent_text,
            Self::Success => tokens.success,
            Self::Warning => tokens.warning,
            Self::Danger => tokens.danger,
        }
    }

    /// 这个色调的浅底色
    #[must_use]
    pub const fn bg(self, tokens: &Tokens) -> Color {
        match self {
            Self::Neutral => tokens.surface_alt,
            Self::Accent => tokens.accent_soft,
            Self::Success => tokens.success_soft,
            Self::Warning => tokens.warning_soft,
            Self::Danger => tokens.danger_soft,
        }
    }
}

// ---------------------------------------------------------------- 上游的九色结构

#[derive(Debug, Clone, Copy)]
pub struct BaseColors {
    pub background: Color,
    pub foreground: Color,
}

#[derive(Debug, Clone, Copy)]
pub struct NormalColors {
    pub primary: Color,
    #[allow(dead_code, reason = "Reserved for future palette updates")]
    pub secondary: Color,
    pub surface: Color,
    pub error: Color,
}

#[derive(Debug, Clone, Copy)]
pub struct BrightColors {
    pub primary: Color,
    pub secondary: Color,
    pub surface: Color,
    pub error: Color,
}

#[derive(Debug, Clone, Copy)]
pub struct ColorPalette {
    pub base: BaseColors,
    pub normal: NormalColors,
    pub bright: BrightColors,
}

impl Tokens {
    /// 上游九色结构里的名字对应关系：`surface` 在 `normal` 里是说明文字，在 `bright` 里是正文
    const fn legacy(self) -> ColorPalette {
        ColorPalette {
            base: BaseColors {
                background: self.canvas,
                foreground: self.surface,
            },
            normal: NormalColors {
                primary: self.accent,
                secondary: self.success,
                surface: self.text_secondary,
                error: self.danger,
            },
            bright: BrightColors {
                primary: self.accent,
                secondary: self.success,
                surface: self.text,
                error: self.danger,
            },
        }
    }
}

// 测试里临时换掉全部令牌（比如把同一屏渲染成几种主色给人挑）。
// 只在测试构建里存在，正式程序永远用 [`Theme::tokens`] 解析出来的那一套
#[cfg(test)]
thread_local! {
    static TOKENS_OVERRIDE: std::cell::RefCell<Option<Tokens>> = const { std::cell::RefCell::new(None) };
}

/// 测试里临时换掉全部令牌（比如把同一屏渲染成几种主色给人挑）
#[cfg(test)]
pub fn with_tokens<R>(tokens: Tokens, run: impl FnOnce() -> R) -> R {
    struct Restore(Option<Tokens>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TOKENS_OVERRIDE.with(|slot| *slot.borrow_mut() = self.0);
        }
    }
    let previous = TOKENS_OVERRIDE.with(|slot| slot.replace(Some(tokens)));
    let _restore = Restore(previous);
    run()
}

impl Theme {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Dark, Self::Light];

    /// This `fn` _could_ be `const`,
    /// but `deref`ing a lazy-`static` is non-`const`.
    #[must_use]
    pub fn palette(self) -> ColorPalette {
        self.tokens().legacy()
    }

    /// 这套主题的设计令牌（`Auto` 按系统外观解析）
    #[must_use]
    pub fn tokens(self) -> Tokens {
        #[cfg(test)]
        if let Some(overridden) = TOKENS_OVERRIDE.with(|slot| *slot.borrow()) {
            return overridden;
        }

        match self.resolved() {
            Self::Light => LIGHT,
            Self::Dark | Self::Auto => DARK,
        }
    }

    /// `Auto` 按系统外观解析成具体主题
    fn resolved(self) -> Self {
        match self {
            Self::Auto => match *OS_COLOR_SCHEME {
                dark_light::Mode::Light => Self::Light,
                dark_light::Mode::Dark | dark_light::Mode::Unspecified => Self::Dark,
            },
            other => other,
        }
    }
}

impl std::fmt::Display for Theme {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // 这里的名字会写进配置文件，再由 `string_to_theme` 读回；给用户看的中文在设置页
        write!(
            f,
            "{}",
            match self {
                Self::Dark => "Dark",
                Self::Light => "Light",
                Self::Auto => "Auto (follow system theme)",
            }
        )
    }
}

/// Converts a string to the GUI's Theme type
#[must_use]
pub fn string_to_theme(theme: &str) -> Theme {
    match theme {
        // 旧配置里的紫罗兰主题已经去掉，按深色读回
        "Lupin" | "Dark" => Theme::Dark,
        "Light" => Theme::Light,
        _ => Theme::Auto,
    }
}

impl theme::Base for Theme {
    fn default(preference: Mode) -> Self {
        match preference {
            Mode::Light => Self::Light,
            Mode::Dark => Self::Dark,
            Mode::None => match *OS_COLOR_SCHEME {
                dark_light::Mode::Light => Self::Light,
                dark_light::Mode::Dark | dark_light::Mode::Unspecified => Self::Dark,
            },
        }
    }

    fn mode(&self) -> Mode {
        match self.resolved() {
            Self::Light => Mode::Light,
            Self::Dark | Self::Auto => Mode::Dark,
        }
    }

    fn base(&self) -> Style {
        let t = self.tokens();
        Style {
            background_color: t.canvas,
            text_color: t.text,
        }
    }

    fn palette(&self) -> Option<Palette> {
        let t = self.tokens();
        Some(Palette {
            background: t.canvas,
            text: t.text,
            primary: t.accent,
            success: t.success,
            warning: t.warning,
            danger: t.danger,
        })
    }

    fn name(&self) -> &str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::Auto => "Auto",
        }
    }
}

/// 主色的三个候选（只给测试和截图用）：同一屏各渲染一张，给人挑。
/// 每档写全自己的 `on_accent` / `accent_bright`：A、B 是深色底配白字，C 是亮青底配深色字
#[cfg(test)]
#[must_use]
pub fn accent_variants() -> [(&'static str, Tokens); 3] {
    let base = LIGHT;
    [
        (
            "accent-a-deep-sky",
            Tokens {
                accent: color!(0x0369A1),
                accent_hover: color!(0x075985),
                accent_active: color!(0x0C4A6E),
                accent_text: color!(0x0369A1),
                on_accent: color!(0xFFFFFF),
                accent_bright: color!(0x60A5FA),
                ..base
            },
        ),
        (
            "accent-b-mid-sky",
            Tokens {
                accent: color!(0x0770C0),
                accent_hover: color!(0x0660A8),
                accent_active: color!(0x05508C),
                accent_text: color!(0x0660A8),
                on_accent: color!(0xFFFFFF),
                accent_bright: color!(0x60A5FA),
                ..base
            },
        ),
        (
            "accent-c-bright-aqua",
            Tokens {
                accent: color!(0x0EA5E9),
                accent_hover: color!(0x38BDF8),
                accent_active: color!(0x0A9BD8),
                accent_text: color!(0x0369A1),
                accent_bright: color!(0x7DD3FC),
                on_accent: color!(0x0F172A),
                ..base
            },
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG 对比度。`Color` 的分量是 sRGB，iced 自己会先转成线性再算亮度
    fn contrast(a: Color, b: Color) -> f32 {
        a.relative_contrast(b)
    }

    /// 半透明颜色叠在不透明底色上的结果
    fn over(top: Color, under: Color) -> Color {
        Color {
            r: top.r * top.a + under.r * (1.0 - top.a),
            g: top.g * top.a + under.g * (1.0 - top.a),
            b: top.b * top.a + under.b * (1.0 - top.a),
            a: 1.0,
        }
    }

    /// 正文和说明文字的最低对比度（WCAG AA）
    const AA: f32 = 4.5;

    /// 要逐项检查对比度的主题
    const EVERY_THEME: [Theme; 3] = [Theme::Light, Theme::Dark, Theme::Auto];

    /// 文字在每种底色上都读得清；发丝线看得见；控件边框认得出来
    fn assert_text_readable(t: &Tokens, label: &str) {
        // 不透明的底：内容区、侧栏、卡片、次一级底色
        for (ground_name, ground) in [
            ("canvas", t.canvas),
            ("sidebar", t.sidebar),
            ("surface", t.surface),
            ("surface_alt", t.surface_alt),
            ("surface_hover", t.surface_hover),
        ] {
            for (ink_name, ink) in [
                ("text", t.text),
                ("text_secondary", t.text_secondary),
                ("accent_text", t.accent_text),
            ] {
                assert!(
                    contrast(ink, ground) >= AA,
                    "{label}: {ink_name} on {ground_name} = {:.2}",
                    contrast(ink, ground)
                );
            }
        }
        // 语义浅底（提示条、选中的行）是半透明的，会直接摆在内容区上，也会出现在弹窗的卡片上：
        // 两种底色叠出来都要读得清
        for (name, soft) in [
            ("accent_soft", t.accent_soft),
            ("success_soft", t.success_soft),
            ("warning_soft", t.warning_soft),
            ("danger_soft", t.danger_soft),
        ] {
            for (base_name, base) in [("canvas", t.canvas), ("surface", t.surface)] {
                let ground = over(soft, base);
                for (ink_name, ink) in [
                    ("text", t.text),
                    ("text_secondary", t.text_secondary),
                    ("accent_text", t.accent_text),
                ] {
                    assert!(
                        contrast(ink, ground) >= AA,
                        "{label}: {ink_name} on {name} over {base_name} = {:.2}",
                        contrast(ink, ground)
                    );
                }
            }
        }
        // 控件边框：不强制的线条只要看得见就行（3:1）
        for (ground_name, ground) in [
            ("canvas", t.canvas),
            ("sidebar", t.sidebar),
            ("surface", t.surface),
        ] {
            assert!(
                contrast(t.border_strong, ground) >= 3.0,
                "{label}: border_strong on {ground_name} = {:.2}",
                contrast(t.border_strong, ground)
            );
        }
        // 发丝线只负责分组：要看得见，又不能和控件边框抢戏。太重就成了框
        for (ground_name, ground) in [
            ("canvas", t.canvas),
            ("sidebar", t.sidebar),
            ("surface", t.surface),
        ] {
            let ratio = contrast(t.border, ground);
            assert!(
                (1.1..=2.0).contains(&ratio),
                "{label}: border on {ground_name} = {ratio:.2}"
            );
        }
    }

    /// 语义色在自己的浅底上读得清；实心按钮上的字压得住
    fn assert_controls_readable(t: &Tokens, label: &str) {
        for tone in [
            Tone::Neutral,
            Tone::Accent,
            Tone::Success,
            Tone::Warning,
            Tone::Danger,
        ] {
            // 浅底一样会摆在内容区或卡片上
            for base in [t.canvas, t.surface] {
                let ground = over(tone.bg(t), base);
                assert!(
                    contrast(tone.fg(t), ground) >= AA,
                    "{label}: {tone:?} fg on its bg = {:.2}",
                    contrast(tone.fg(t), ground)
                );
            }
        }
        // 主按钮上的字：浅色是白字压深色，深色是深色字压亮色，都按 on_accent 走
        for (name, fill) in [
            ("accent", t.accent),
            ("accent_hover", t.accent_hover),
            ("accent_active", t.accent_active),
        ] {
            assert!(
                contrast(t.on_accent, fill) >= AA,
                "{label}: on_accent on {name} = {:.2}",
                contrast(t.on_accent, fill)
            );
        }
        // 危险按钮有自己的字色：主色是亮青配深色字时，红底仍然要白字
        for (name, fill) in [("danger", t.danger), ("danger_hover", t.danger_hover)] {
            assert!(
                contrast(t.on_danger, fill) >= AA,
                "{label}: on_danger on {name} = {:.2}",
                contrast(t.on_danger, fill)
            );
        }
    }

    #[test]
    fn text_is_readable_on_every_surface_in_every_theme() {
        for theme in EVERY_THEME {
            assert_text_readable(&theme.tokens(), &format!("{theme:?}"));
        }
    }

    #[test]
    fn status_colors_are_readable_on_their_own_tint() {
        for theme in EVERY_THEME {
            assert_controls_readable(&theme.tokens(), &format!("{theme:?}"));
        }
    }

    /// 主色的三个候选都要过同一套对比度检查：挑颜色不能以读不清为代价
    #[test]
    fn every_accent_variant_stays_readable() {
        for (name, tokens) in accent_variants() {
            assert_text_readable(&tokens, name);
            assert_controls_readable(&tokens, name);
        }
    }

    #[test]
    fn brand_highlight_stands_out_from_the_canvas() {
        for theme in EVERY_THEME {
            let t = theme.tokens();
            // 品牌亮色只做点缀：至少要和底色分得开
            assert!(
                contrast(t.accent_bright, t.canvas) >= 1.5,
                "{theme:?}: accent_bright on canvas = {:.2}",
                contrast(t.accent_bright, t.canvas)
            );
            assert_ne!(t.accent, t.accent_bright);
        }
    }

    #[test]
    fn auto_theme_resolves_to_a_concrete_palette() {
        // `Auto` 必须落到浅色或深色其中之一，不能有自己的第三套颜色
        let auto = Theme::Auto.tokens();
        assert!(
            auto.accent == Theme::Dark.tokens().accent
                || auto.accent == Theme::Light.tokens().accent
        );
        assert_eq!(auto.canvas, Theme::Auto.palette().base.background);
    }

    #[test]
    fn legacy_palette_follows_tokens() {
        for theme in Theme::ALL {
            let t = theme.tokens();
            let p = theme.palette();
            assert_eq!(p.base.background, t.canvas);
            assert_eq!(p.base.foreground, t.surface);
            assert_eq!(p.bright.surface, t.text);
            assert_eq!(p.normal.surface, t.text_secondary);
            assert_eq!(p.bright.primary, t.accent);
            assert_eq!(p.bright.error, t.danger);
        }
    }

    #[test]
    fn display_round_trips_through_config_string() {
        for theme in Theme::ALL {
            assert_eq!(string_to_theme(&theme.to_string()), theme);
        }
        // 去掉的紫罗兰主题：旧配置按深色读回，不能掉进「跟随系统」
        assert_eq!(string_to_theme("Lupin"), Theme::Dark);
    }

    #[test]
    fn token_override_applies_only_inside_its_scope() {
        let base = Theme::Light.tokens();
        let mut sky = base;
        sky.accent = color!(0x0EA5E9);
        assert_eq!(Theme::Light.tokens().accent, base.accent);
        with_tokens(sky, || {
            // 覆盖对每个主题都生效：截图时按主题名各画一张，画的都是被覆盖的那套
            assert_eq!(Theme::Light.tokens().accent, sky.accent);
            assert_eq!(Theme::Dark.tokens().accent, sky.accent);
        });
        assert_eq!(Theme::Light.tokens().accent, base.accent);
    }
}

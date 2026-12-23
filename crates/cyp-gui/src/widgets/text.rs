#![allow(
    clippy::disallowed_types,
    reason = "this is the replacement that enforces advanced shaping for disallowed [`iced::widget::Text`]"
)]

use crate::theme::Theme;
use crate::theme::font_size as fs;
use iced::advanced::text::IntoFragment;
use iced::widget;

/// 创建文本控件并启用 advanced shaping（中文、emoji 排版正确）
pub fn text<'a>(content: impl IntoFragment<'a>) -> widget::Text<'a, Theme> {
    widget::Text::new(content).shaping(iced::widget::text::Shaping::Advanced)
}

// 下面是界面里全部的文字规格：字号取自 `theme::font_size`，行高和字重固定在这里，
// 界面代码不要再自己拼 `.size().font().line_height()`。规则见 DESIGN.md
//
// 字重只有三档，而且有分工：正文和说明是 Regular；标题、小标题、按钮是 Medium；
// Bold 只给 [`strong`]，一屏最多用一次

/// 每屏标题（一屏只有一个）
pub fn title<'a>(content: impl IntoFragment<'a>) -> widget::Text<'a, Theme> {
    text(content)
        .size(fs::TITLE)
        .font(crate::i18n::medium_font())
        .line_height(1.3)
}

/// 一屏里最重要的一句话（「已连接：…」）、统计数字
pub fn lead<'a>(content: impl IntoFragment<'a>) -> widget::Text<'a, Theme> {
    text(content)
        .size(fs::LEAD)
        .font(crate::i18n::medium_font())
        .line_height(1.35)
}

/// 小标题
pub fn heading<'a>(content: impl IntoFragment<'a>) -> widget::Text<'a, Theme> {
    text(content)
        .size(fs::HEADING)
        .font(crate::i18n::medium_font())
        .line_height(1.4)
}

/// 按钮、列表行里的名字
pub fn label<'a>(content: impl IntoFragment<'a>) -> widget::Text<'a, Theme> {
    text(content)
        .size(fs::BUTTON)
        .font(crate::i18n::medium_font())
        .line_height(1.4)
}

/// 正文
pub fn body<'a>(content: impl IntoFragment<'a>) -> widget::Text<'a, Theme> {
    text(content).size(fs::BODY).line_height(1.6)
}

/// 全屏只出现一次的强调：正文大小、粗体。给「最要紧的那个数字或短语」用
pub fn strong<'a>(content: impl IntoFragment<'a>) -> widget::Text<'a, Theme> {
    text(content)
        .size(fs::BODY)
        .font(crate::i18n::bold_font())
        .line_height(1.6)
}

/// 补充说明
pub fn small<'a>(content: impl IntoFragment<'a>) -> widget::Text<'a, Theme> {
    text(content).size(fs::SMALL).line_height(1.5)
}

/// 标签、技术信息（界面里最小的字）
pub fn caption<'a>(content: impl IntoFragment<'a>) -> widget::Text<'a, Theme> {
    text(content).size(fs::CAPTION).line_height(1.45)
}

/// 需要一眼看到的数字（进度百分比）
pub fn display<'a>(content: impl IntoFragment<'a>) -> widget::Text<'a, Theme> {
    text(content)
        .size(fs::DISPLAY)
        .font(crate::i18n::medium_font())
        .line_height(1.2)
}

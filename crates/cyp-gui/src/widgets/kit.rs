//! 新界面的基础组件：主按钮、次要按钮、列表行、标签、提示条、分隔线。
//!
//! 这些组件只管外观，不含业务。几条硬规则（理由见 `DESIGN.md`）：
//! - **主按钮一屏只有一个**，其余动作用次要按钮或安静按钮
//! - **靠留白和发丝线分组**，不靠卡片：`card` 一屏最多一张
//! - 文字规格一律取自 [`crate::widgets::text`]（title / lead / heading / label / body / small / caption）
//! - 颜色一律取自主题令牌，间距一律取自 `theme::spacing`，组件里不出现色值

use crate::style;
use crate::theme::{Theme, Tokens, Tone, spacing as sp};
use crate::widgets::icon::{self, Icon};
use crate::widgets::text;
use iced::widget::{Space, button, checkbox, column, container, row, rule};
use iced::{Alignment, Color, Element, Length, Renderer};

/// 新界面里所有元素的类型
pub type Kit<'a, Message> = Element<'a, Message, Theme, Renderer>;

/// 图标按钮的可点区域（正方形的边）
pub const TOUCH_TARGET: f32 = 44.0;

/// 列表行里复选框的边长
pub const CHECK_SIZE: f32 = 20.0;

/// 语义色调的前景色，给需要函数指针的地方用（图标）
#[must_use]
pub fn tone_paint(tone: Tone) -> icon::Paint {
    match tone {
        Tone::Neutral => |t| t.text_secondary,
        Tone::Accent => |t| t.accent_text,
        Tone::Success => |t| t.success,
        Tone::Warning => |t| t.warning,
        Tone::Danger => |t| t.danger,
    }
}

fn tone_icon(tone: Tone) -> Icon {
    match tone {
        Tone::Neutral | Tone::Accent => Icon::Info,
        Tone::Success => Icon::CircleCheck,
        Tone::Warning | Tone::Danger => Icon::TriangleAlert,
    }
}

/// 按钮里的文字和图标。按钮自带的 `text_color` 管不到文字控件，所以禁用时要在这里变淡
fn button_face<'a, Message: 'a>(
    label: &str,
    glyph: Option<Icon>,
    enabled: bool,
    ink: fn(&Tokens) -> Color,
) -> Kit<'a, Message> {
    let paint: icon::Paint = if enabled { ink } else { |t| t.text_disabled };
    let caption = text::label(label.to_string()).style(style::Text::Pick(paint));
    match glyph {
        Some(glyph) => row![icon::themed(glyph, paint, 16.0), caption]
            .spacing(sp::X2)
            .align_y(Alignment::Center)
            .into(),
        None => caption.into(),
    }
}

/// 实心主按钮。`on_press` 为 `None` 时是禁用态
pub fn cta<'a, Message: Clone + 'a>(label: &str, on_press: Option<Message>) -> Kit<'a, Message> {
    let enabled = on_press.is_some();
    button(button_face(label, None, enabled, |t| t.on_accent))
        .padding([sp::X2 + 1.0, sp::X4])
        .style(style::Button::Cta)
        .on_press_maybe(on_press)
        .into()
}

/// 带图标的实心主按钮
pub fn cta_with_icon<'a, Message: Clone + 'a>(
    label: &str,
    glyph: Icon,
    on_press: Option<Message>,
) -> Kit<'a, Message> {
    let enabled = on_press.is_some();
    button(button_face(label, Some(glyph), enabled, |t| t.on_accent))
        .padding([sp::X2 + 1.0, sp::X4 - sp::X1])
        .style(style::Button::Cta)
        .on_press_maybe(on_press)
        .into()
}

/// 危险的实心按钮（确认卸载）。红底配白字，和主色无关
pub fn cta_danger<'a, Message: Clone + 'a>(label: &str, on_press: Message) -> Kit<'a, Message> {
    button(button_face(label, None, true, |t| t.on_danger))
        .padding([sp::X2 + 1.0, sp::X4])
        .style(style::Button::CtaDanger)
        .on_press(on_press)
        .into()
}

/// 次要按钮：浅灰底、没有边框，和主按钮放在一起时明显更轻
pub fn secondary<'a, Message: Clone + 'a>(
    label: &str,
    on_press: Option<Message>,
) -> Kit<'a, Message> {
    let enabled = on_press.is_some();
    button(button_face(label, None, enabled, |t| t.text))
        .padding([sp::X2 + 1.0, sp::X4 - sp::X1])
        .style(style::Button::Secondary)
        .on_press_maybe(on_press)
        .into()
}

/// 带图标的次要按钮
pub fn secondary_with_icon<'a, Message: Clone + 'a>(
    label: &str,
    glyph: Icon,
    on_press: Option<Message>,
) -> Kit<'a, Message> {
    let enabled = on_press.is_some();
    button(button_face(label, Some(glyph), enabled, |t| t.text))
        .padding([sp::X2 + 1.0, sp::X3])
        .style(style::Button::Secondary)
        .on_press_maybe(on_press)
        .into()
}

/// 安静的文字按钮（顶栏、折叠标题）：平时没有底，悬停才出现
pub fn quiet<'a, Message: Clone + 'a>(label: &str, on_press: Message) -> Kit<'a, Message> {
    button(button_face(label, None, true, |t| t.text_secondary))
        .padding([sp::X2, sp::X2 + 2.0])
        .style(style::Button::Quiet)
        .on_press(on_press)
        .into()
}

/// 带图标的安静按钮
pub fn quiet_with_icon<'a, Message: Clone + 'a>(
    label: &str,
    glyph: Icon,
    on_press: Message,
) -> Kit<'a, Message> {
    button(button_face(label, Some(glyph), true, |t| t.text_secondary))
        .padding([sp::X2, sp::X2 + 2.0])
        .style(style::Button::Quiet)
        .on_press(on_press)
        .into()
}

/// 行里的弹性占位：把后面的内容推到最右边，自己不占高度
#[must_use]
pub fn spacer() -> Space {
    Space::new().width(Length::Fill)
}

/// 同一行里既放说明又放按钮时，说明要包一层：弹性宽度的元素最后才分配空间，
/// 按钮因此总能保持完整；不包的话说明先占宽，按钮会被挤成一条
pub fn flexible<'a, Message: 'a>(content: impl Into<Kit<'a, Message>>) -> Kit<'a, Message> {
    container(content).width(Length::FillPortion(1)).into()
}

/// 图标放进固定大小的盒子（居中）。图标本身不带消息，所以显式标注类型，
/// 否则 `Message` 推断不出来，会被当成 `'static`
pub fn icon_box<'a, Message: 'a>(
    glyph: Icon,
    paint: icon::Paint,
    icon_size: f32,
    box_size: f32,
) -> container::Container<'a, Message, Theme, Renderer> {
    let glyph: Kit<'a, Message> = icon::themed(glyph, paint, icon_size).into();
    container(glyph)
        .width(Length::Fixed(box_size))
        .height(Length::Fixed(box_size))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
}

/// 只有图标的安静按钮
pub fn icon_button<'a, Message: Clone + 'a>(glyph: Icon, on_press: Message) -> Kit<'a, Message> {
    button(icon_box::<Message>(
        glyph,
        |t| t.text_secondary,
        18.0,
        TOUCH_TARGET,
    ))
    .width(Length::Fixed(TOUCH_TARGET))
    .height(Length::Fixed(TOUCH_TARGET))
    .style(style::Button::Quiet)
    .on_press(on_press)
    .into()
}

/// 圆点：状态、等级都用「一个点 + 一个词」表示，不用实心的色块
#[must_use]
pub fn dot<'a, Message: 'a>(
    paint: icon::Paint,
    size: f32,
) -> container::Container<'a, Message, Theme, Renderer> {
    container(
        Space::new()
            .width(Length::Fixed(size))
            .height(Length::Fixed(size)),
    )
    .style(style::Container::ThemedDot(paint))
}

/// 标签：一个语义色的圆点 + 一个词。没有底色
#[must_use]
pub fn tag<'a, Message: 'a>(label: &str, tone: Tone) -> Kit<'a, Message> {
    row![
        dot::<Message>(tone_paint(tone), 6.0),
        text::caption(label.to_string()).style(style::Text::Pick(tone_paint(tone))),
    ]
    .spacing(sp::X1 + 2.0)
    .align_y(Alignment::Center)
    .into()
}

/// 卡片：卡片底色 + 发丝线。一屏最多一张，留给要突出的那一块
pub fn card<'a, Message: 'a>(
    content: impl Into<Kit<'a, Message>>,
) -> container::Container<'a, Message, Theme, Renderer> {
    container(content)
        .width(Length::Fill)
        .padding([sp::X4, sp::X4 + sp::X1])
        .style(style::Container::Card)
}

/// 语义色调的浅底（状态块、提示条）
pub fn tinted<'a, Message: 'a>(
    content: impl Into<Kit<'a, Message>>,
    tone: Tone,
) -> container::Container<'a, Message, Theme, Renderer> {
    container(content)
        .width(Length::Fill)
        .padding([sp::X3, sp::X4])
        .style(move |t| style::Container::Tinted(t, tone))
}

/// 提示条：一句话标题 + 可选的说明 + 可选的关闭按钮。
/// 文案在内部各留一份，所以可以传当场拼出来的字符串
pub fn banner<Message: Clone + 'static>(
    tone: Tone,
    title: &str,
    body: Option<String>,
    dismiss: Option<Message>,
) -> Kit<'static, Message> {
    let mut lines = column![
        text::body(title.to_string())
            .font(crate::i18n::medium_font())
            .style(style::Text::Pick(tone_paint(tone))),
    ]
    .spacing(sp::X1);
    if let Some(body) = body {
        lines = lines.push(text::small(body));
    }
    let glyph = container(icon_box::<Message>(
        tone_icon(tone),
        tone_paint(tone),
        18.0,
        22.0,
    ))
    .padding([1.0, 0.0]);
    let mut content = row![glyph, lines].spacing(sp::X3).align_y(Alignment::Start);
    if let Some(on_dismiss) = dismiss {
        content = content.push(spacer()).push(
            button(icon_box::<Message>(
                Icon::Close,
                |t| t.text_secondary,
                14.0,
                20.0,
            ))
            .padding(sp::X1)
            .style(style::Button::Quiet)
            .on_press(on_dismiss),
        );
    }
    container(content)
        .width(Length::Fill)
        .padding([sp::X3, sp::X4])
        .style(move |t| style::Container::Tinted(t, tone))
        .into()
}

/// 发丝线：页脚上缘、列表分组之间
pub fn divider<'a, Message: 'a>() -> Kit<'a, Message> {
    rule::horizontal(1).style(style::Rule::Divider).into()
}

/// 竖向发丝线：统计数字之间
pub fn vdivider<'a, Message: 'a>() -> Kit<'a, Message> {
    rule::vertical(1).style(style::Rule::Divider).into()
}

/// 分组的小标题，右侧带数量：小字、不加框
#[must_use]
pub fn section_heading<'a, Message: 'a>(label: &str, count: Option<usize>) -> Kit<'a, Message> {
    let mut head = row![text::heading(label.to_string())]
        .spacing(sp::X2)
        .align_y(Alignment::Center);
    if let Some(count) = count {
        head = head.push(text::caption(count.to_string()).style(style::Text::Secondary));
    }
    head.into()
}

/// 序号圆点（操作步骤）
#[must_use]
pub fn number_badge<'a, Message: 'a>(number: usize) -> Kit<'a, Message> {
    container(
        text::caption(number.to_string())
            .font(crate::i18n::medium_font())
            .style(style::Text::Pick(|t| t.on_accent)),
    )
    .width(Length::Fixed(22.0))
    .height(Length::Fixed(22.0))
    .align_x(Alignment::Center)
    .align_y(Alignment::Center)
    .style(style::Container::ThemedDot(|t| t.accent))
    .into()
}

/// 可整行点选的列表行：左边一个复选框，右边是调用处给的内容。
/// 选中只换浅底、不画边框。`size` 是复选框的边长（勾选时的弹跳会临时改它），
/// `blend` 是底色从「上一次的状态」变到「现在的状态」走了多少（1 = 变完了）
pub fn check_row<'a, Message: Clone + 'a>(
    content: impl Into<Kit<'a, Message>>,
    checked: bool,
    size: f32,
    blend: f32,
    on_press: Message,
) -> Kit<'a, Message> {
    button(
        row![
            checkbox(checked).size(size).style(style::CheckBox::Round),
            content.into(),
        ]
        .spacing(sp::X3)
        .align_y(Alignment::Start),
    )
    .padding([sp::X3, sp::X4])
    .width(Length::Fill)
    .style(move |theme, status| style::Button::Row(theme, status, checked, blend))
    .on_press(on_press)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 每个组件都要能 build 出元素树（不 panic），消息类型用 ()
    #[test]
    fn every_component_builds() {
        let _: Kit<'_, ()> = cta("开始", Some(()));
        let _: Kit<'_, ()> = cta("禁用", None);
        let _: Kit<'_, ()> = cta_with_icon("开始", Icon::Check, Some(()));
        let _: Kit<'_, ()> = cta_danger("卸载", ());
        let _: Kit<'_, ()> = secondary("次要", Some(()));
        let _: Kit<'_, ()> = secondary_with_icon("次要", Icon::Refresh, Some(()));
        let _: Kit<'_, ()> = quiet("安静", ());
        let _: Kit<'_, ()> = quiet_with_icon("安静", Icon::Refresh, ());
        let _: Kit<'_, ()> = icon_button(Icon::Settings, ());
        let _: Kit<'_, ()> = tag("严重", Tone::Danger);
        let _: Kit<'_, ()> = card("卡片").into();
        let _: Kit<'_, ()> = tinted("状态", Tone::Success).into();
        let _: Kit<'_, ()> = banner(Tone::Warning, "标题", None, Some(()));
        let _: Kit<'_, ()> = divider();
        let _: Kit<'_, ()> = vdivider();
        let _: Kit<'_, ()> = section_heading("建议处理", Some(3));
        let _: Kit<'_, ()> = number_badge(2);
        let _: Kit<'_, ()> = check_row("一行", true, CHECK_SIZE, 1.0, ());
    }

    #[test]
    fn every_tone_has_an_icon_and_a_paint() {
        for tone in [
            Tone::Neutral,
            Tone::Accent,
            Tone::Success,
            Tone::Warning,
            Tone::Danger,
        ] {
            let tokens = Theme::Light.tokens();
            assert_eq!(tone_paint(tone)(&tokens), tone.fg(&tokens));
            let _ = tone_icon(tone);
        }
    }
}

//! 外壳的一部分：高级模式、设置、关于这三个页面共用的细顶栏，随时回答两个问题：
//! **手机连上没有**、**怎么回到简易模式**。
//!
//! 简易模式自己有左侧栏（[`crate::widgets::sidebar`]）。这里的品牌标和手机状态
//! 两边共用，所以放在这个文件里。
//!
//! 「重启手机」这类容易误点的动作只在高级模式的顶栏出现，简易模式的侧栏里没有。

use crate::i18n::tr;
use crate::theme::{Theme, Tone, spacing as sp};
use crate::widgets::icon::{self, Icon};
use crate::widgets::kit::{self, Kit};
use crate::widgets::text;
use crate::{gui::Message, style};
use cyp_core::sync::Phone;
use iced::widget::{Space, container, pick_list, row, tooltip};
use iced::{Alignment, Element, Font, Length, Renderer, font};

/// `resources/assets/icons.ttf`（icomoon）里的图标字体。顶栏已经改用 [`crate::widgets::icon`]
/// 的 SVG 图标；这个字体只剩高级模式和设置页的个别按钮在用
pub const ICONS: Font = Font {
    family: font::Family::Name("icomoon"),
    ..Font::DEFAULT
};

/// 顶栏需要知道的状态
#[derive(Debug, Clone, Default)]
pub struct Header<'a> {
    /// 已检测到的手机
    pub devices: &'a [Phone],
    /// 当前选中的手机
    pub selected: Option<Phone>,
    /// 正在检测手机（显示「正在查找…」）
    pub finding: bool,
    /// 有新版本可更新
    pub update_available: bool,
}

/// 画细顶栏
#[must_use]
pub fn nav_menu(header: Header<'_>) -> Element<'_, Message, Theme, Renderer> {
    let Header {
        devices,
        selected,
        finding,
        update_available,
    } = header;
    let has_device = selected.is_some();
    let left = row![
        brand_mark(BRAND_TILE),
        device_status(devices, selected, finding),
        tipped(
            kit::icon_button(Icon::Refresh, Message::RefreshDevices),
            tr("Refresh devices"),
        ),
    ]
    .spacing(sp::X3)
    .align_y(Alignment::Center);

    let mut right = row![].spacing(sp::X1).align_y(Alignment::Center);
    if update_available {
        right = right.push(kit::secondary("有新版本", Some(Message::AboutPressed)));
    }
    right = right.push(kit::secondary(
        tr("Back to simple mode"),
        Some(Message::ElderPressed),
    ));
    if has_device {
        right = right.push(tipped(
            kit::quiet_with_icon(tr("Reboot"), Icon::Power, Message::RebootButtonPressed),
            tr("Reboot device (Ctrl+Shift+R)"),
        ));
    }
    right = right
        .push(kit::quiet(tr("About"), Message::AboutPressed))
        .push(tipped(
            kit::icon_button(Icon::Settings, Message::SettingsPressed),
            tr("Settings"),
        ));

    let bar = row![left, Space::new().width(Length::Fill), right]
        .spacing(sp::X3)
        .align_y(Alignment::Center);

    container(bar)
        .width(Length::Fill)
        .padding([sp::X2, sp::X4 + sp::X1])
        .into()
}

/// 品牌标的边长：主色圆角方块里放一个手机图标，旁边写「擦机」
const BRAND_TILE: f32 = 26.0;

/// 品牌标识（顶栏和侧栏共用）
pub(crate) fn brand_mark(tile: f32) -> Kit<'static, Message> {
    let glyph: Kit<'static, Message> =
        icon::themed(Icon::Smartphone, |t| t.on_accent, tile * 0.58).into();
    let mark = container(glyph)
        .width(Length::Fixed(tile))
        .height(Length::Fixed(tile))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(style::Container::Rounded(|t| t.accent));
    row![mark, text::label("擦机")]
        .spacing(sp::X2 + 2.0)
        .align_y(Alignment::Center)
        .into()
}

/// 手机状态（顶栏）：已连接 = 绿点 + 可切换的手机；没连上 = 一行提示
pub(crate) fn device_status(
    devices: &[Phone],
    selected: Option<Phone>,
    finding: bool,
) -> Kit<'_, Message> {
    match selected {
        Some(phone) => device_picker(devices, phone),
        None if finding => status_line(Icon::Loader, "正在查找手机…", Tone::Neutral),
        None => status_line(Icon::Usb, "还没检测到手机", Tone::Warning),
    }
}

/// 已连接：绿点 + 切换手机的控件（多台手机时才有意义）
pub(crate) fn device_picker(devices: &[Phone], phone: Phone) -> Kit<'_, Message> {
    row![
        kit::dot::<Message>(|t| t.success, 7.0),
        pick_list(devices, Some(phone), Message::DeviceSelected)
            .padding([sp::X2 - 1.0, sp::X3])
            .text_size(crate::theme::font_size::SMALL)
            .style(style::PickList::Pill)
            .menu_style(style::Menu::Surface),
    ]
    .spacing(sp::X2)
    .align_y(Alignment::Center)
    .into()
}

/// 没连上：图标 + 一句话
pub(crate) fn status_line(glyph: Icon, label: &'static str, tone: Tone) -> Kit<'static, Message> {
    let paint = kit::tone_paint(tone);
    row![
        kit::icon_box::<Message>(glyph, paint, 15.0, 18.0),
        text::small(label).style(style::Text::Pick(paint)),
    ]
    .spacing(sp::X2)
    .align_y(Alignment::Center)
    .into()
}

/// 只有图标的按钮必须带悬停说明
fn tipped<'a>(content: impl Into<Kit<'a, Message>>, tip: &'a str) -> Kit<'a, Message> {
    tooltip(content, text::small(tip), tooltip::Position::Bottom)
        .style(style::Container::Tooltip)
        .gap(sp::X1 + 2.0)
        .into()
}

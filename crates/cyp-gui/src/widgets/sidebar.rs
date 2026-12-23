//! 简易模式的左侧栏：品牌、这台手机、五个步骤，底部通往高级模式 / 设置 / 关于。
//!
//! 步骤是纯指示、不可点（和以前的横向步骤条一致）：流程只能往前走，
//! 「再给一台手机体检」是唯一的回头路。这样侧栏上没有任何能点错的地方。

use crate::gui::Message;
use crate::style;
use crate::theme::{Theme, Tone, layout, spacing as sp};
use crate::views::elder::{STEPS, Step};
use crate::widgets::icon::{self, Icon};
use crate::widgets::kit::{self, Kit};
use crate::widgets::navigation_menu::{brand_mark, device_picker, status_line};
use crate::widgets::text;
use cyp_core::sync::Phone;
use iced::widget::{Space, button, column, container, row, stack};
use iced::{Alignment, Element, Length, Renderer};
use std::cmp::Ordering;

/// 侧栏需要知道的状态
#[derive(Debug, Clone, Default)]
pub struct Sidebar<'a> {
    /// 现在停在流程的哪一步
    pub step: Step,
    /// 已检测到的手机
    pub devices: &'a [Phone],
    /// 当前选中的手机
    pub selected: Option<Phone>,
    /// 正在检测手机（显示「正在查找…」）
    pub finding: bool,
    /// 有新版本可更新（「关于」旁边亮一个点）
    pub update_available: bool,
    /// 当前步骤的高亮块停在第几行（0 是第一行）。动画时是小数
    pub indicator: f32,
    /// 五个步骤各自「刚做完，弹一下」的进度（1 = 没在弹）
    pub pops: [f32; 5],
}

/// 品牌标的边长
const BRAND_TILE: f32 = 28.0;
/// 底部通往其它页面的一行的高度
const NAV_ROW: f32 = 36.0;
/// 步骤圆点的边长
const BADGE: f32 = 20.0;

/// 画侧栏
#[must_use]
pub fn sidebar(state: Sidebar<'_>) -> Element<'_, Message, Theme, Renderer> {
    let Sidebar {
        step,
        devices,
        selected,
        finding,
        update_available,
        indicator,
        pops,
    } = state;

    let top = column![
        brand_mark(BRAND_TILE),
        section("手机", phone_block(devices, selected, finding)),
        section("步骤", steps(step, indicator, pops)),
    ]
    .width(Length::Fill)
    .spacing(sp::X6);

    let bottom = column![
        kit::divider(),
        nav_row("高级模式", Icon::List, Message::AppsPress, false),
        nav_row("设置", Icon::Settings, Message::SettingsPressed, false),
        nav_row("关于", Icon::Info, Message::AboutPressed, update_available),
    ]
    .width(Length::Fill)
    .spacing(sp::X1);

    let panel = column![top, Space::new().height(Length::Fill), bottom]
        .width(Length::Fill)
        .spacing(sp::X6);

    container(panel)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding([sp::X6 - sp::X1, sp::X4])
        .into()
}

/// 一小块内容上面的小标题（「手机」「步骤」）
fn section<'a>(label: &'static str, content: impl Into<Kit<'a, Message>>) -> Kit<'a, Message> {
    column![
        text::caption(label)
            .font(crate::i18n::medium_font())
            .style(style::Text::Secondary),
        content.into(),
    ]
    .spacing(sp::X2)
    .width(Length::Fill)
    .into()
}

/// 这台手机：已连接显示型号（多台时可切换），没连上给出提示和「重新检测」
fn phone_block(devices: &[Phone], selected: Option<Phone>, finding: bool) -> Kit<'_, Message> {
    match selected {
        Some(phone) if devices.len() > 1 => device_picker(devices, phone),
        Some(phone) => row![
            kit::dot::<Message>(|t| t.success, 7.0),
            text::small(phone.model),
        ]
        .spacing(sp::X2)
        .align_y(Alignment::Center)
        .into(),
        None if finding => status_line(Icon::Loader, "正在查找手机…", Tone::Neutral),
        None => column![
            status_line(Icon::Usb, "还没检测到手机", Tone::Warning),
            kit::quiet_with_icon("重新检测", Icon::Refresh, Message::RefreshDevices),
        ]
        .spacing(sp::X1)
        .into(),
    }
}

/// 五个步骤。当前那一步的浅色高亮块画在文字下面一层，位置由 `indicator` 给
fn steps(current: Step, indicator: f32, pops: [f32; 5]) -> Kit<'static, Message> {
    let mut rows = column![].width(Length::Fill);
    for (index, (label, step)) in STEPS.iter().enumerate() {
        let state = match step.cmp(&current) {
            Ordering::Less => StepState::Done,
            Ordering::Equal => StepState::Current,
            Ordering::Greater => StepState::Todo,
        };
        rows = rows.push(step_row(index + 1, label, state, pops[index]));
    }

    let pill = container(
        Space::new()
            .width(Length::Fill)
            .height(Length::Fixed(layout::STEP_ROW)),
    )
    .style(style::Container::Rounded(|t| t.accent_soft));
    let highlight = column![
        Space::new().height(Length::Fixed(indicator * layout::STEP_ROW)),
        pill,
    ]
    .width(Length::Fill);

    // 文字在上层决定高度，高亮块垫在下面
    stack![rows].push_under(highlight).into()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StepState {
    Done,
    Current,
    Todo,
}

/// 侧栏里的一行步骤：圆点（对勾 / 数字 / 空心）+ 名字。
/// `pop` 是这一步「刚做完」时对勾弹一下的进度（1 = 没在弹）
fn step_row(
    number: usize,
    label: &'static str,
    state: StepState,
    pop: f32,
) -> Kit<'static, Message> {
    let side = BADGE + 4.0 * crate::motion::bump(pop);
    let inner: Kit<'static, Message> = match state {
        StepState::Done => icon::themed(Icon::Check, |t| t.on_accent, side - 8.0).into(),
        StepState::Current => text::caption(number.to_string())
            .font(crate::i18n::medium_font())
            .style(style::Text::Pick(|t| t.on_accent))
            .into(),
        StepState::Todo => text::caption(number.to_string())
            .font(crate::i18n::medium_font())
            .style(style::Text::Pick(|t| t.text_secondary))
            .into(),
    };
    let shape: container::StyleFn<'static, Theme> = if state == StepState::Todo {
        Box::new(style::Container::Outline)
    } else {
        style::Container::ThemedDot(|t| t.accent)
    };
    let badge = container(inner)
        .width(Length::Fixed(side))
        .height(Length::Fixed(side))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(shape);

    let ink = if state == StepState::Todo {
        style::Text::Secondary
    } else {
        style::Text::Default
    };
    let name = if state == StepState::Current {
        text::small(label).font(crate::i18n::medium_font())
    } else {
        text::small(label)
    };
    container(
        row![badge, name.style(ink)]
            .spacing(sp::X2 + 2.0)
            .align_y(Alignment::Center),
    )
    .padding([0.0, sp::X2 + 2.0])
    .width(Length::Fill)
    .height(Length::Fixed(layout::STEP_ROW))
    .align_y(Alignment::Center)
    .into()
}

/// 底部通往其它页面的一行：图标 + 名字，可选一个小点表示「有新内容」
fn nav_row(
    label: &'static str,
    glyph: Icon,
    on_press: Message,
    unread: bool,
) -> Kit<'static, Message> {
    let mut content = row![
        icon::themed(glyph, |t| t.text_secondary, 16.0),
        text::small(label),
    ]
    .spacing(sp::X2 + 2.0)
    .align_y(Alignment::Center)
    .width(Length::Fill);
    if unread {
        content = content.push(kit::dot::<Message>(|t| t.accent, 6.0));
    }
    button(content)
        .padding([0.0, sp::X2 + 2.0])
        .width(Length::Fill)
        .height(Length::Fixed(NAV_ROW))
        .style(style::Button::Quiet)
        .on_press(on_press)
        .into()
}

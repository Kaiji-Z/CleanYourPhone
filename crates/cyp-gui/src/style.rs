#![allow(
    non_snake_case,
    clippy::trivially_copy_pass_by_ref,
    clippy::wildcard_imports,
    reason = "Iced style modules use PascalCase and &Theme; wildcard for local convenience"
)]
use crate::theme::{ColorPalette, Theme, Tokens, Tone, radius};
use iced::widget::{
    button, checkbox, container, overlay, pick_list, progress_bar, radio, rule, scrollable, svg,
    text, text_editor, text_input,
};
use iced::{Background, Border, Color, Shadow, Vector};

// Implement theming catalogs for our custom `Theme` so generic widgets
// like `Button<'_, Message, Theme, Renderer>` compile under iced 0.13.

impl button::Catalog for Theme {
    type Class<'a> = button::StyleFn<'a, Theme>;

    fn default<'a>() -> <Self as button::Catalog>::Class<'a> {
        Box::new(|t: &Theme, s: button::Status| Button::Primary(t, s))
    }

    fn style(
        &self,
        class: &<Self as button::Catalog>::Class<'_>,
        status: button::Status,
    ) -> button::Style {
        (class)(self, status)
    }
}

impl checkbox::Catalog for Theme {
    type Class<'a> = checkbox::StyleFn<'a, Theme>;

    fn default<'a>() -> <Self as checkbox::Catalog>::Class<'a> {
        Box::new(|t: &Theme, s: checkbox::Status| CheckBox::SettingsEnabled(t, s))
    }

    fn style(
        &self,
        class: &<Self as checkbox::Catalog>::Class<'_>,
        status: checkbox::Status,
    ) -> checkbox::Style {
        (class)(self, status)
    }
}

impl container::Catalog for Theme {
    type Class<'a> = container::StyleFn<'a, Theme>;

    /// 没写样式的容器什么都不画（和 iced 的默认一致）。
    /// 以前会铺一层画布色：放在浅底卡片或顶栏按钮里，图标后面就多出一块方块
    fn default<'a>() -> <Self as container::Catalog>::Class<'a> {
        Box::new(|_t: &Theme| container::Style::default())
    }

    fn style(&self, class: &<Self as container::Catalog>::Class<'_>) -> container::Style {
        (class)(self)
    }
}

impl scrollable::Catalog for Theme {
    type Class<'a> = scrollable::StyleFn<'a, Theme>;

    fn default<'a>() -> <Self as scrollable::Catalog>::Class<'a> {
        Box::new(|t: &Theme, s: scrollable::Status| Scrollable::Description(t, s))
    }

    fn style(
        &self,
        class: &<Self as scrollable::Catalog>::Class<'_>,
        status: scrollable::Status,
    ) -> scrollable::Style {
        (class)(self, status)
    }
}

impl text::Catalog for Theme {
    type Class<'a> = text::StyleFn<'a, Theme>;

    fn default<'a>() -> <Self as text::Catalog>::Class<'a> {
        Box::new(|t: &Theme| Text::Default(t))
    }

    fn style(&self, class: &<Self as text::Catalog>::Class<'_>) -> text::Style {
        (class)(self)
    }
}

// Additional catalogs required by Iced 0.13 generic theming

impl text_input::Catalog for Theme {
    type Class<'a> = text_input::StyleFn<'a, Theme>;

    fn default<'a>() -> <Self as text_input::Catalog>::Class<'a> {
        Box::new(|t: &Theme, s: text_input::Status| {
            let p = t.palette();

            let active = text_input::Style {
                background: Background::Color(p.base.foreground),
                border: Border {
                    color: p.base.foreground,
                    width: 0.0,
                    radius: 5.0.into(),
                },
                icon: p.normal.primary.scale_alpha(0.5),
                placeholder: p.normal.surface,
                value: p.bright.primary,
                selection: p.normal.primary,
            };

            let focused = text_input::Style {
                background: Background::Color(p.base.foreground),
                border: Border {
                    color: p.normal.primary.scale_alpha(0.5),
                    width: 1.0,
                    radius: radius::CONTROL.into(),
                },
                icon: p.normal.primary.scale_alpha(0.5),
                placeholder: p.normal.surface,
                value: p.bright.primary,
                selection: p.normal.primary,
            };

            let disabled = text_input::Style {
                background: Background::Color(p.base.background),
                border: Border {
                    color: p.base.foreground.scale_alpha(0.5),
                    width: 1.0,
                    radius: radius::CONTROL.into(),
                },
                icon: p.base.foreground.scale_alpha(0.5),
                placeholder: p.normal.surface,
                value: p.bright.primary,
                selection: p.normal.primary,
            };

            match s {
                text_input::Status::Active => active,
                text_input::Status::Focused { .. } | text_input::Status::Hovered => focused,
                text_input::Status::Disabled => disabled,
            }
        })
    }

    fn style(
        &self,
        class: &<Self as text_input::Catalog>::Class<'_>,
        status: text_input::Status,
    ) -> text_input::Style {
        (class)(self, status)
    }
}

impl pick_list::Catalog for Theme {
    type Class<'a> = pick_list::StyleFn<'a, Theme>;

    fn default<'a>() -> <Self as pick_list::Catalog>::Class<'a> {
        Box::new(|t: &Theme, s: pick_list::Status| {
            let p = t.palette();
            let border_color = match s {
                pick_list::Status::Hovered => p.normal.primary,
                _ => p.normal.primary.scale_alpha(0.5),
            };
            pick_list::Style {
                text_color: p.bright.surface,
                placeholder_color: p.bright.surface,
                handle_color: p.bright.surface,
                background: Background::Color(p.base.background),
                border: Border {
                    color: border_color,
                    width: 1.0,
                    radius: radius::CONTROL.into(),
                },
            }
        })
    }

    fn style(
        &self,
        class: &<Self as pick_list::Catalog>::Class<'_>,
        status: pick_list::Status,
    ) -> pick_list::Style {
        (class)(self, status)
    }
}

impl overlay::menu::Catalog for Theme {
    type Class<'a> = overlay::menu::StyleFn<'a, Theme>;

    fn default<'a>() -> <Self as overlay::menu::Catalog>::Class<'a> {
        Box::new(|t: &Theme| {
            let p = t.palette();
            overlay::menu::Style {
                text_color: p.bright.surface,
                background: p.base.background.into(),
                border: Border {
                    color: p.base.background,
                    width: 1.0,
                    radius: radius::CONTROL.into(),
                },
                selected_text_color: p.bright.surface,
                selected_background: p.normal.primary.into(),
                shadow: Shadow::default(),
            }
        })
    }

    fn style(&self, class: &<Self as overlay::menu::Catalog>::Class<'_>) -> overlay::menu::Style {
        (class)(self)
    }
}

impl radio::Catalog for Theme {
    type Class<'a> = radio::StyleFn<'a, Theme>;

    fn default<'a>() -> <Self as radio::Catalog>::Class<'a> {
        Box::new(|t: &Theme, s: radio::Status| {
            let p = t.palette();
            let active = radio::Style {
                background: Color::TRANSPARENT.into(),
                dot_color: p.bright.primary,
                border_width: 1.0,
                border_color: p.bright.primary,
                text_color: None,
            };

            match s {
                radio::Status::Active { .. } => active,
                radio::Status::Hovered { .. } => radio::Style {
                    border_width: 2.0,
                    ..active
                },
            }
        })
    }

    fn style(
        &self,
        class: &<Self as radio::Catalog>::Class<'_>,
        status: radio::Status,
    ) -> radio::Style {
        (class)(self, status)
    }
}

impl text_editor::Catalog for Theme {
    type Class<'a> = text_editor::StyleFn<'a, Theme>;

    fn default<'a>() -> <Self as text_editor::Catalog>::Class<'a> {
        Box::new(|t: &Theme, _s: text_editor::Status| {
            let p = t.palette();
            text_editor::Style {
                background: Background::Color(p.base.foreground),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 0.0.into(),
                },
                placeholder: p.normal.surface,
                value: p.bright.surface,
                selection: Color {
                    a: 0.3,
                    ..p.normal.primary
                },
            }
        })
    }

    fn style(
        &self,
        class: &<Self as text_editor::Catalog>::Class<'_>,
        status: text_editor::Status,
    ) -> text_editor::Style {
        (class)(self, status)
    }
}

// Rule styling for custom Theme (needed by vertical_rule)
impl rule::Catalog for Theme {
    type Class<'a> = rule::StyleFn<'a, Theme>;

    fn default<'a>() -> <Self as rule::Catalog>::Class<'a> {
        Box::new(Rule::Divider)
    }

    fn style(&self, class: &<Self as rule::Catalog>::Class<'_>) -> rule::Style {
        (class)(self)
    }
}

impl svg::Catalog for Theme {
    type Class<'a> = svg::StyleFn<'a, Theme>;

    fn default<'a>() -> <Self as svg::Catalog>::Class<'a> {
        Box::new(|_t: &Theme, _s: svg::Status| svg::Style { color: None })
    }

    fn style(&self, class: &<Self as svg::Catalog>::Class<'_>, status: svg::Status) -> svg::Style {
        (class)(self, status)
    }
}

impl progress_bar::Catalog for Theme {
    type Class<'a> = progress_bar::StyleFn<'a, Theme>;

    fn default<'a>() -> <Self as progress_bar::Catalog>::Class<'a> {
        Box::new(ProgressBar::Track)
    }

    fn style(&self, class: &<Self as progress_bar::Catalog>::Class<'_>) -> progress_bar::Style {
        (class)(self)
    }
}

pub mod Rule {
    use super::*;

    /// 分隔线：和卡片边框同一个颜色
    #[must_use]
    pub fn Divider(theme: &Theme) -> rule::Style {
        rule::Style {
            color: theme.tokens().border,
            radius: 0.0.into(),
            fill_mode: rule::FillMode::Full,
            snap: true,
        }
    }
}

pub mod ProgressBar {
    use super::*;

    /// 进度条：浅槽 + 主色填充，两端是圆的
    #[must_use]
    pub fn Track(theme: &Theme) -> progress_bar::Style {
        let t = theme.tokens();
        progress_bar::Style {
            background: t.surface_alt.into(),
            bar: t.accent.into(),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: radius::PILL.into(),
            },
        }
    }
}

pub mod Container {
    use super::*;

    #[allow(dead_code, reason = "Used by other themes or future styles")]
    #[must_use]
    pub fn Invisible(_: &Theme) -> container::Style {
        container::Style::default()
    }

    #[must_use]
    pub fn Frame(theme: &Theme) -> container::Style {
        let p = theme.palette();
        container::Style {
            background: Some(Background::Color(p.base.foreground)),
            text_color: Some(p.bright.surface),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: radius::CARD.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }

    #[must_use]
    pub fn BorderedFrame(theme: &Theme) -> container::Style {
        let p = theme.palette();
        container::Style {
            background: Some(Background::Color(p.base.foreground)),
            text_color: Some(p.bright.surface),
            border: Border {
                color: p.normal.error,
                width: 1.0,
                radius: radius::CARD.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }

    #[allow(dead_code, reason = "Currently unused in some views")]
    #[must_use]
    pub fn Tooltip(theme: &Theme) -> container::Style {
        let t = theme.tokens();
        container::Style {
            background: Some(Background::Color(t.surface)),
            text_color: Some(t.text),
            border: Border {
                color: t.border_strong,
                width: 1.0,
                radius: radius::CONTROL.into(),
            },
            shadow: Shadow {
                color: Color {
                    a: 0.18,
                    ..Color::BLACK
                },
                offset: Vector::new(0.0, 4.0),
                blur_radius: 12.0,
            },
            snap: true,
        }
    }

    #[must_use]
    pub fn Background(theme: &Theme) -> container::Style {
        let p = theme.palette();
        container::Style {
            background: Some(Background::Color(p.base.background)),
            text_color: Some(p.bright.surface),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 5.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }

    /// 卡片：卡片底色 + 一根发丝线。一屏最多一张
    #[must_use]
    pub fn Card(theme: &Theme) -> container::Style {
        let t = theme.tokens();
        container::Style {
            background: Some(Background::Color(t.surface)),
            text_color: Some(t.text),
            border: Border {
                color: t.border,
                width: 1.0,
                radius: radius::CARD.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }

    /// 语义色调的浅底（状态块、提示条）：只有底色，没有边框
    #[must_use]
    pub fn Tinted(theme: &Theme, tone: Tone) -> container::Style {
        let t = theme.tokens();
        container::Style {
            background: Some(Background::Color(tone.bg(&t))),
            text_color: Some(t.text),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: radius::CARD.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }

    /// 空心圆圈（还没轮到的阶段）
    #[must_use]
    pub fn Outline(theme: &Theme) -> container::Style {
        let t = theme.tokens();
        container::Style {
            background: Some(Background::Color(Color::TRANSPARENT)),
            text_color: None,
            border: Border {
                color: t.border_strong,
                width: 1.5,
                radius: radius::PILL.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }

    /// 弹窗：不用边框，靠阴影从遮罩上抬起来。全界面只有弹窗有阴影
    #[must_use]
    pub fn Dialog(theme: &Theme) -> container::Style {
        let t = theme.tokens();
        container::Style {
            background: Some(Background::Color(t.surface)),
            text_color: Some(t.text),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: radius::DIALOG.into(),
            },
            shadow: crate::theme::shadow::dialog(),
            snap: true,
        }
    }

    /// 纯色填充（步骤圆点、图标底座、连接线）
    // must_use 必须带理由：旧版 clippy 要求有这个属性，新版要求它写明原因
    #[must_use = "只生成样式，不用在容器上就没有任何效果"]
    pub fn Fill(color: Color) -> container::StyleFn<'static, Theme> {
        Box::new(move |_t: &Theme| container::Style {
            background: Some(Background::Color(color)),
            text_color: None,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 0.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        })
    }

    /// 圆形填充（步骤圆点、序号）
    #[must_use = "只生成样式，不用在容器上就没有任何效果"]
    pub fn Dot(color: Color) -> container::StyleFn<'static, Theme> {
        Box::new(move |_t: &Theme| container::Style {
            background: Some(Background::Color(color)),
            text_color: None,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 999.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        })
    }

    /// 跟着主题走的填充（浅底、次一级底色、连接线）
    pub fn Themed(pick: fn(&Tokens) -> Color) -> container::StyleFn<'static, Theme> {
        themed_fill(pick, 0.0)
    }

    /// 跟着主题走的圆形填充（步骤圆点、序号底座）
    pub fn ThemedDot(pick: fn(&Tokens) -> Color) -> container::StyleFn<'static, Theme> {
        themed_fill(pick, 999.0)
    }

    /// 跟着主题走的圆角方块填充（顶栏的品牌图标底座）
    pub fn Rounded(pick: fn(&Tokens) -> Color) -> container::StyleFn<'static, Theme> {
        themed_fill(pick, radius::CONTROL)
    }

    /// 跟着主题走的圆角填充，圆角大小由调用处给
    pub fn RoundedWith(
        pick: fn(&Tokens) -> Color,
        corner: f32,
    ) -> container::StyleFn<'static, Theme> {
        themed_fill(pick, corner)
    }

    /// 空心的圆环（完成页的光环）：没有底色，只有一圈线。颜色和透明度由调用处给
    pub fn Ring(
        pick: impl Fn(&Tokens) -> Color + 'static,
        alpha: f32,
        width: f32,
    ) -> container::StyleFn<'static, Theme> {
        Box::new(move |t: &Theme| container::Style {
            background: None,
            text_color: None,
            border: Border {
                color: Color {
                    a: alpha,
                    ..pick(&t.tokens())
                },
                width,
                radius: 999.0.into(),
            },
            shadow: Shadow::default(),
            snap: false,
        })
    }

    /// 和 [`Themed`](Self::Themed) 一样，但颜色可以带状态（比如呼吸的占位条改透明度）
    pub fn ThemedPick(
        pick: impl Fn(&Tokens) -> Color + 'static,
        corner: f32,
    ) -> container::StyleFn<'static, Theme> {
        Box::new(move |t: &Theme| container::Style {
            background: Some(Background::Color(pick(&t.tokens()))),
            text_color: None,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: corner.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        })
    }

    fn themed_fill(pick: fn(&Tokens) -> Color, corner: f32) -> container::StyleFn<'static, Theme> {
        Box::new(move |t: &Theme| container::Style {
            background: Some(Background::Color(pick(&t.tokens()))),
            text_color: None,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: corner.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        })
    }
}

pub mod Menu {
    use super::*;

    /// 下拉菜单（顶栏选手机）：卡片底色 + 细边框，选中项用主色浅底
    #[must_use]
    pub fn Surface(theme: &Theme) -> overlay::menu::Style {
        let t = theme.tokens();
        overlay::menu::Style {
            text_color: t.text,
            background: t.surface.into(),
            border: Border {
                color: t.border_strong,
                width: 1.0,
                radius: radius::CONTROL.into(),
            },
            selected_text_color: t.accent_text,
            selected_background: t.accent_soft.into(),
            shadow: Shadow {
                color: Color {
                    a: 0.18,
                    ..Color::BLACK
                },
                offset: Vector::new(0.0, 4.0),
                blur_radius: 12.0,
            },
        }
    }
}

pub mod PickList {
    use super::*;

    /// 外壳里选手机的控件：卡片底色 + 发丝线
    #[must_use]
    pub fn Pill(theme: &Theme, status: pick_list::Status) -> pick_list::Style {
        let t = theme.tokens();
        let hovered = matches!(status, pick_list::Status::Hovered);
        pick_list::Style {
            text_color: t.text,
            placeholder_color: t.text_secondary,
            handle_color: t.text_secondary,
            background: Background::Color(t.surface),
            border: Border {
                color: if hovered { t.border_strong } else { t.border },
                width: 1.0,
                radius: radius::CONTROL.into(),
            },
        }
    }
}

pub mod Button {
    use super::*;

    #[allow(
        dead_code,
        reason = "Helper used by multiple styles; may be inlined by compiler"
    )]
    fn base(border_color: Color) -> button::Style {
        button::Style {
            background: None,
            text_color: Color::WHITE,
            border: Border {
                color: border_color,
                width: 1.0,
                radius: radius::CONTROL.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }

    /// 上游各页面的主按钮：强调色文字 + 强调色边框，悬停和按下时变成实心。
    /// 新界面里的主按钮用 [`Cta`]（实心），一屏只放一个
    #[must_use]
    pub fn Primary(theme: &Theme, status: button::Status) -> button::Style {
        let t = theme.tokens();
        match status {
            button::Status::Hovered | button::Status::Pressed => solid(
                &t,
                status,
                t.accent,
                t.accent_hover,
                t.accent_active,
                t.on_accent,
            ),
            button::Status::Disabled => button::Style {
                background: Some(Background::Color(Color::TRANSPARENT)),
                text_color: t.text_disabled,
                border: Border {
                    color: t.border_strong,
                    width: 1.0,
                    radius: radius::CONTROL.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            },
            button::Status::Active => button::Style {
                background: Some(Background::Color(t.surface)),
                text_color: t.accent_text,
                border: Border {
                    color: t.accent,
                    width: 1.0,
                    radius: radius::CONTROL.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            },
        }
    }

    /// 实心主按钮：一屏最多一个
    #[must_use]
    pub fn Cta(theme: &Theme, status: button::Status) -> button::Style {
        let t = theme.tokens();
        solid(
            &t,
            status,
            t.accent,
            t.accent_hover,
            t.accent_active,
            t.on_accent,
        )
    }

    /// 危险的实心按钮（确认卸载）。红底配自己的字色，和主色无关
    #[must_use]
    pub fn CtaDanger(theme: &Theme, status: button::Status) -> button::Style {
        let t = theme.tokens();
        solid(
            &t,
            status,
            t.danger,
            t.danger_hover,
            t.danger_hover,
            t.on_danger,
        )
    }

    /// 次要按钮：浅灰底、没有边框，和主按钮放在一起时明显更轻
    #[must_use]
    pub fn Secondary(theme: &Theme, status: button::Status) -> button::Style {
        let t = theme.tokens();
        let (background, text_color) = match status {
            button::Status::Active => (t.surface_alt, t.text),
            button::Status::Hovered => (t.surface_hover, t.text),
            button::Status::Pressed => (t.accent_soft, t.accent_text),
            button::Status::Disabled => (t.surface_alt, t.text_disabled),
        };
        button::Style {
            background: Some(Background::Color(background)),
            text_color,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: radius::CONTROL.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }

    /// 安静的文字按钮（顶栏、折叠标题）：平时没有底，悬停才出现
    #[must_use]
    pub fn Quiet(theme: &Theme, status: button::Status) -> button::Style {
        let t = theme.tokens();
        button::Style {
            background: Some(Background::Color(match status {
                button::Status::Hovered => t.surface_alt,
                button::Status::Pressed => t.surface_hover,
                button::Status::Active | button::Status::Disabled => Color::TRANSPARENT,
            })),
            text_color: t.text,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: radius::CONTROL.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }

    /// 可整行点选的列表行（[`crate::widgets::kit::check_row`]）。`selected` = 已勾选，
    /// `blend` = 底色从「没勾」变到「勾上」走了多少（1 = 变完了）。
    /// 选中只换一层浅底，不画边框；行与行之间靠间距分开，不画分隔线
    #[must_use]
    pub fn Row(theme: &Theme, status: button::Status, selected: bool, blend: f32) -> button::Style {
        let t = theme.tokens();
        // 按下时不管勾没勾都是主色浅底；没按下时只看勾没勾
        let tint = |on: bool| match (status, on) {
            (button::Status::Pressed, _) | (_, true) => t.accent_soft,
            (button::Status::Hovered, false) => t.surface_alt,
            (_, false) => Color::TRANSPARENT,
        };
        let background = if selected {
            crate::motion::mix(tint(false), tint(true), blend)
        } else {
            crate::motion::mix(tint(true), tint(false), blend)
        };
        button::Style {
            background: Some(Background::Color(background)),
            text_color: t.text,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: radius::CARD.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }

    /// 分段选择里的一格（选手机品牌）：选中是白底，没选是透明
    #[must_use]
    pub fn Pill(theme: &Theme, status: button::Status, selected: bool) -> button::Style {
        let t = theme.tokens();
        let background = match (status, selected) {
            // 按下时不管选没选都再深一点；没按下时选中的是卡片底、悬停的是浅灰
            (button::Status::Pressed, _) | (button::Status::Hovered, false) => t.surface_hover,
            (_, true) => t.surface,
            (_, false) => Color::TRANSPARENT,
        };
        button::Style {
            background: Some(Background::Color(background)),
            text_color: if selected { t.text } else { t.text_secondary },
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 7.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }

    /// 实心按钮的几态；禁用时退成浅灰底。`ink` 是压在实色上的字色
    fn solid(
        tokens: &Tokens,
        status: button::Status,
        fill: Color,
        hover: Color,
        pressed: Color,
        ink: Color,
    ) -> button::Style {
        let (background, text_color) = match status {
            button::Status::Active => (fill, ink),
            button::Status::Hovered => (hover, ink),
            button::Status::Pressed => (pressed, ink),
            button::Status::Disabled => (tokens.surface_alt, tokens.text_disabled),
        };
        button::Style {
            background: Some(Background::Color(background)),
            text_color,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: radius::CONTROL.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }

    #[allow(
        dead_code,
        reason = "Alias kept for semantic clarity in some call-sites"
    )]
    #[must_use]
    pub fn SelfUpdate(theme: &Theme, status: button::Status) -> button::Style {
        Primary(theme, status)
    }

    #[must_use]
    pub fn RestorePackage(theme: &Theme, status: button::Status) -> button::Style {
        let p = theme.palette();
        let mut style = style_active_hover_disabled(p.bright.secondary, p.bright.secondary, status);
        if matches!(status, button::Status::Active | button::Status::Pressed) {
            style.background = Some(Background::Color(p.base.foreground));
        }
        if matches!(status, button::Status::Disabled) {
            style.background = Some(Background::Color(p.normal.primary.scale_alpha(0.05)));
            style.text_color = p.bright.primary;
        }
        style
    }

    #[must_use]
    pub fn UninstallPackage(theme: &Theme, status: button::Status) -> button::Style {
        let p = theme.palette();
        let mut style = style_active_hover_disabled(p.bright.error, p.bright.error, status);
        if matches!(status, button::Status::Active | button::Status::Pressed) {
            style.background = Some(Background::Color(p.base.foreground));
        }
        style
    }

    #[allow(
        dead_code,
        reason = "Style exposed for disabled state buttons in some contexts"
    )]
    #[must_use]
    pub fn Unavailable(theme: &Theme, status: button::Status) -> button::Style {
        UninstallPackage(theme, status)
    }

    #[must_use]
    pub fn NormalPackage(theme: &Theme, status: button::Status) -> button::Style {
        let p = theme.palette();
        match status {
            button::Status::Hovered => button::Style {
                background: Some(Background::Color(p.normal.primary.scale_alpha(0.25))),
                text_color: p.bright.surface,
                border: Border {
                    color: p.base.background,
                    width: 0.0,
                    radius: 5.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            },
            _ => button::Style {
                background: Some(Background::Color(p.base.foreground)),
                text_color: p.bright.surface,
                border: Border {
                    color: p.base.background,
                    width: 0.0,
                    radius: 5.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            },
        }
    }

    #[must_use]
    pub fn SelectedPackage(theme: &Theme, _status: button::Status) -> button::Style {
        let p = theme.palette();
        button::Style {
            background: Some(Background::Color(p.normal.primary.scale_alpha(0.25))),
            text_color: p.bright.primary,
            border: Border {
                color: p.normal.primary,
                width: 0.0,
                radius: 5.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }

    #[allow(dead_code, reason = "Used in views where buttons must be invisible")]
    #[must_use]
    pub fn Hidden(_: &Theme, _: button::Status) -> button::Style {
        button::Style {
            background: Some(Background::Color(Color::TRANSPARENT)),
            text_color: Color::TRANSPARENT,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 5.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }

    fn style_active_hover_disabled(
        main: Color,
        text: Color,
        status: button::Status,
    ) -> button::Style {
        match status {
            button::Status::Active | button::Status::Pressed => button::Style {
                background: Some(Background::Color(main)),
                text_color: text,
                border: Border {
                    color: Color { a: 0.5, ..main },
                    width: 1.0,
                    radius: radius::CONTROL.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            },
            button::Status::Hovered => button::Style {
                background: Some(Background::Color(Color { a: 0.25, ..main })),
                text_color: text,
                border: Border {
                    color: Color { a: 0.5, ..main },
                    width: 1.0,
                    radius: radius::CONTROL.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            },
            button::Status::Disabled => button::Style {
                background: Some(Background::Color(Color { a: 0.05, ..main })),
                text_color: Color { a: 0.5, ..text },
                border: Border {
                    color: Color { a: 0.5, ..main },
                    width: 1.0,
                    radius: radius::CONTROL.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            },
        }
    }
}

pub mod Scrollable {
    use super::*;

    #[allow(dead_code, reason = "Kept for future custom rails variations")]
    fn rails(scroller_color: Color) -> (scrollable::Rail, scrollable::Rail) {
        let rail = scrollable::Rail {
            background: Some(Background::Color(Color::TRANSPARENT)),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 5.0.into(),
            },
            scroller: scrollable::Scroller {
                background: Background::Color(scroller_color),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 1.0,
                    radius: 5.0.into(),
                },
            },
        };
        (rail, rail)
    }

    fn autoscroll(p: ColorPalette) -> scrollable::AutoScroll {
        scrollable::AutoScroll {
            background: Background::Color(p.base.background.scale_alpha(0.05)),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 5.0.into(),
            },
            shadow: Shadow::default(),
            icon: p.bright.surface,
        }
    }

    /// 正文区的滚动条：细而淡的滑块，不抢视线
    #[must_use]
    pub fn Description(theme: &Theme, _status: scrollable::Status) -> scrollable::Style {
        let p = theme.palette();
        let thumb = theme.tokens().border_strong.scale_alpha(0.35);
        let (v, h) = rails(thumb);
        scrollable::Style {
            container: container::Style::default(),
            vertical_rail: v,
            horizontal_rail: h,
            gap: Some(Background::Color(Color::TRANSPARENT)),
            auto_scroll: autoscroll(p),
        }
    }

    #[must_use]
    pub fn Packages(theme: &Theme, _status: scrollable::Status) -> scrollable::Style {
        let p = theme.palette();
        let (v, h) = rails(p.base.foreground);
        scrollable::Style {
            container: container::Style::default(),
            vertical_rail: v,
            horizontal_rail: h,
            gap: Some(Background::Color(Color::TRANSPARENT)),
            auto_scroll: autoscroll(p),
        }
    }
}

pub mod CheckBox {
    use super::*;

    #[must_use]
    pub fn PackageEnabled(theme: &Theme, _status: checkbox::Status) -> checkbox::Style {
        let p = theme.palette();
        checkbox::Style {
            background: Background::Color(p.base.background),
            icon_color: p.bright.primary,
            border: Border {
                color: p.base.background,
                width: 1.0,
                radius: 5.0.into(),
            },
            text_color: Some(p.bright.surface),
        }
    }

    #[must_use]
    pub fn PackageDisabled(theme: &Theme, _status: checkbox::Status) -> checkbox::Style {
        let p = theme.palette();
        checkbox::Style {
            background: Background::Color(p.base.background.scale_alpha(0.55)),
            icon_color: p.bright.primary,
            border: Border {
                color: p.normal.primary,
                width: 1.0,
                radius: 5.0.into(),
            },
            text_color: Some(p.normal.primary),
        }
    }

    #[must_use]
    pub fn SettingsEnabled(theme: &Theme, _status: checkbox::Status) -> checkbox::Style {
        let p = theme.palette();
        checkbox::Style {
            background: Background::Color(p.base.background),
            icon_color: p.bright.primary,
            border: Border {
                color: p.bright.primary,
                width: 1.0,
                radius: 5.0.into(),
            },
            text_color: Some(p.bright.surface),
        }
    }

    #[must_use]
    pub fn SettingsDisabled(theme: &Theme, _status: checkbox::Status) -> checkbox::Style {
        let p = theme.palette();
        checkbox::Style {
            background: Background::Color(p.base.foreground),
            icon_color: p.bright.primary,
            border: Border {
                color: p.normal.primary,
                width: 1.0,
                radius: 5.0.into(),
            },
            text_color: Some(p.bright.surface),
        }
    }

    /// 列表行里的复选框：圆形。勾上后是实心主色 + 白勾；没勾是控件边框的空心圆，
    /// 悬停时边框变主色提示可以点
    #[must_use]
    pub fn Round(theme: &Theme, status: checkbox::Status) -> checkbox::Style {
        let t = theme.tokens();
        let is_checked = match status {
            checkbox::Status::Active { is_checked }
            | checkbox::Status::Hovered { is_checked }
            | checkbox::Status::Disabled { is_checked } => is_checked,
        };
        let hovered = matches!(status, checkbox::Status::Hovered { .. });
        checkbox::Style {
            background: Background::Color(if is_checked { t.accent } else { t.surface }),
            icon_color: t.on_accent,
            border: Border {
                color: if is_checked || hovered {
                    t.accent
                } else {
                    t.border_strong
                },
                width: 1.5,
                radius: radius::PILL.into(),
            },
            text_color: Some(t.text),
        }
    }
}

pub mod Text {
    use super::*;

    #[must_use]
    pub fn Default(theme: &Theme) -> text::Style {
        let _ = theme;
        text::Style::default()
    }

    #[must_use]
    pub fn Ok(theme: &Theme) -> text::Style {
        let p = theme.palette();
        text::Style {
            color: Some(p.bright.secondary),
        }
    }

    #[must_use]
    pub fn Danger(theme: &Theme) -> text::Style {
        let p = theme.palette();
        text::Style {
            color: Some(p.bright.error),
        }
    }

    #[must_use]
    pub fn Commentary(theme: &Theme) -> text::Style {
        let p = theme.palette();
        text::Style {
            color: Some(p.normal.surface),
        }
    }

    /// 补充说明、次要信息：比正文淡一档，但仍然读得清（对比度 ≥ 4.5）
    #[must_use]
    pub fn Secondary(theme: &Theme) -> text::Style {
        text::Style {
            color: Some(theme.tokens().text_secondary),
        }
    }

    /// 禁用态的文字。只给禁用的控件用，不要拿来写说明文字
    #[must_use]
    pub fn Muted(theme: &Theme) -> text::Style {
        text::Style {
            color: Some(theme.tokens().text_disabled),
        }
    }

    /// 成功、已完成
    #[must_use]
    pub fn Success(theme: &Theme) -> text::Style {
        text::Style {
            color: Some(theme.tokens().success),
        }
    }

    /// 提醒、需要注意
    #[must_use]
    pub fn Warning(theme: &Theme) -> text::Style {
        text::Style {
            color: Some(theme.tokens().warning),
        }
    }

    /// 链接、当前选中项
    #[must_use]
    pub fn Accent(theme: &Theme) -> text::Style {
        text::Style {
            color: Some(theme.tokens().accent_text),
        }
    }

    /// 跟着主题令牌走的文字颜色
    pub fn Pick(pick: impl Fn(&Tokens) -> Color + 'static) -> text::StyleFn<'static, Theme> {
        Box::new(move |t: &Theme| text::Style {
            color: Some(pick(&t.tokens())),
        })
    }

    #[allow(
        dead_code,
        reason = "Convenience factory used by dynamic text coloring"
    )]
    pub fn Color(c: Color) -> impl Fn(&Theme) -> text::Style {
        move |_t: &Theme| text::Style { color: Some(c) }
    }
}

// Unit tests
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_palette() {
        let palette = Theme::Dark.palette();

        assert_ne!(palette.base.background, palette.base.foreground);
        assert_ne!(palette.normal.primary, Color::BLACK);
        assert_ne!(palette.normal.surface, Color::BLACK);
        assert_ne!(palette.bright.primary, Color::BLACK);
        // if `LIGHT` then this can be `BLACK`
        // https://github.com/Universal-Debloater-Alliance/universal-android-debloater-next-generation/pull/730#issuecomment-2525405134
        //assert_ne!(palette.bright.surface, Color::BLACK);
        assert_ne!(palette.normal.error, Color::BLACK);
        assert_ne!(palette.bright.error, Color::BLACK);
    }
}

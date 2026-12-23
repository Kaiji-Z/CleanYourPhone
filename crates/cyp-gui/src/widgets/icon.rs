//! 图标。
//!
//! 全部取自 [Lucide](https://lucide.dev)（ISC 许可，全文见 `resources/icons/LICENSE`）：
//! 24×24、2px 描边的线性图标，一套粗细。图标本体是黑色线条，颜色一律由调用处给——
//! 要么是固定颜色（[`fixed`]），要么跟着主题令牌走（[`themed`]）。

use crate::theme::{Theme, Tokens};
use iced::widget::svg;
use iced::{Color, Length};
use std::sync::LazyLock;

macro_rules! icons {
    ($($variant:ident => $file:literal),* $(,)?) => {
        /// 界面用到的图标
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Icon {
            $(#[doc = concat!("`resources/icons/", $file, ".svg`")] $variant,)*
        }

        impl Icon {
            /// 每个图标只解析一次，之后复用同一个句柄
            fn handle(self) -> &'static svg::Handle {
                match self {
                    $(Icon::$variant => {
                        static HANDLE: LazyLock<svg::Handle> = LazyLock::new(|| {
                            svg::Handle::from_memory(
                                include_bytes!(concat!(
                                    "../../../../resources/icons/",
                                    $file,
                                    ".svg"
                                ))
                                .as_slice(),
                            )
                        });
                        &HANDLE
                    },)*
                }
            }
        }
    };
}

icons! {
    Smartphone => "smartphone",
    Usb => "usb",
    Stethoscope => "stethoscope",
    ShieldCheck => "shield-check",
    FileText => "file-text",
    Check => "check",
    Close => "x",
    CircleCheck => "circle-check",
    TriangleAlert => "triangle-alert",
    Info => "info",
    Refresh => "refresh-cw",
    ChevronDown => "chevron-down",
    ChevronRight => "chevron-right",
    ExternalLink => "external-link",
    FileDown => "file-down",
    FolderOpen => "folder-open",
    Settings => "settings",
    List => "list",
    BellOff => "bell-off",
    Wrench => "wrench",
    Power => "power",
    Loader => "loader-circle",
    Sparkles => "sparkles",
}

/// 跟着主题令牌走的颜色
pub type Paint = fn(&Tokens) -> Color;

/// 图标，颜色跟着主题走。`paint` 一般是 [`Paint`]（一个函数指针），
/// 需要带状态（比如动效里的透明度）时也可以传闭包
pub fn themed(
    icon: Icon,
    paint: impl Fn(&Tokens) -> Color + 'static,
    size: f32,
) -> svg::Svg<'static, Theme> {
    svg::Svg::new(icon.handle().clone())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |t: &Theme, _s: svg::Status| svg::Style {
            color: Some(paint(&t.tokens())),
        })
}

/// 图标，固定颜色
#[must_use]
pub fn fixed(icon: Icon, color: Color, size: f32) -> svg::Svg<'static, Theme> {
    svg::Svg::new(icon.handle().clone())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_t: &Theme, _s: svg::Status| svg::Style { color: Some(color) })
}

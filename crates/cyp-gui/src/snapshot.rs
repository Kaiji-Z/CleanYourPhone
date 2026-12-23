//! 测试用的无头截图：不开窗口，把界面树画成 PNG。
//!
//! 正式运行时界面由 wgpu 画到窗口上；这里换成同一套渲染接口的 tiny-skia 实现（纯 CPU），
//! 布局、字体、图标和正式运行完全一样，只是不上 GPU，也不碰用户的桌面。
//!
//! 设置 `CYP_UI_SNAPSHOTS=1` 跑测试时，截图写到 `target/ui-snapshots/`，方便人眼检查：
//!
//! ```bash
//! CYP_UI_SNAPSHOTS=1 cargo test -p cyp-gui --lib -- snapshots
//! ```

use crate::theme::Theme;
use iced::advanced::graphics::text::font_system;
use iced::advanced::renderer::Headless as _;
use iced::theme::Base as _;
use iced::{Pixels, Size};
use iced_test::core::renderer;
use iced_test::core::{Event, clipboard, mouse, time, window};
use iced_test::runtime::user_interface::{Cache, UserInterface};
use iced_tiny_skia::Renderer as CpuRenderer;
use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::OnceLock;

/// 正式窗口的初始尺寸（和 `gui.rs` 保持一致）
pub(crate) const WINDOW: Size = Size {
    width: 1040.0,
    height: 720.0,
};

/// 一张截图：不带预乘的 RGBA，每像素 4 字节
pub(crate) struct Snapshot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Snapshot {
    /// 画出了多少种颜色。只有一两种说明界面树没渲染出来
    #[must_use]
    pub fn distinct_colors(&self) -> usize {
        // 隔着取样就够了：只想知道是不是空白，不需要数得准
        let mut colors: Vec<u32> = self
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .step_by(13)
            .map(|px| u32::from_be_bytes(*px))
            .collect();
        colors.sort_unstable();
        colors.dedup();
        colors.len()
    }

    /// 某个物理坐标处的颜色（写断言、调版式用）
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let index = ((y * self.width + x) * 4) as usize;
        self.rgba[index..index + 4]
            .try_into()
            .expect("四个字节正好是一个像素")
    }

    /// 存成 `target/ui-snapshots/<name>.png`。没设 `CYP_UI_SNAPSHOTS` 时什么都不做
    pub fn save(&self, name: &str) {
        if !snapshots_enabled() {
            return;
        }
        let dir = snapshot_dir();
        std::fs::create_dir_all(&dir).expect("创建截图目录");
        let file = std::fs::File::create(dir.join(format!("{name}.png"))).expect("创建截图文件");
        let mut output = &file;
        let mut encoder = png::Encoder::new(&mut output, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("写 PNG 头");
        writer.write_image_data(&self.rgba).expect("写 PNG 像素");
    }
}

/// 要不要把截图落盘（`CYP_UI_SNAPSHOTS=1`）。平时跑测试只渲染不存文件，分辨率也减半
fn snapshots_enabled() -> bool {
    std::env::var_os("CYP_UI_SNAPSHOTS").is_some()
}

/// 落盘时每个逻辑像素画成 2×2，看细节清楚；平时 1×1，快
pub(crate) fn snapshot_scale() -> f32 {
    if snapshots_enabled() { 2.0 } else { 1.0 }
}

fn snapshot_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-snapshots")
}

/// 把字体装进全局字体系统（和正式启动时 `font::load` 做的是同一件事）
fn load_fonts() {
    static LOADED: OnceLock<()> = OnceLock::new();
    LOADED.get_or_init(|| {
        let mut system = font_system()
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for bytes in [
            include_bytes!("../../../resources/assets/NotoSansSC-Regular.ttf").as_slice(),
            include_bytes!("../../../resources/assets/NotoSansSC-Medium.ttf").as_slice(),
            include_bytes!("../../../resources/assets/NotoSansSC-Bold.ttf").as_slice(),
            include_bytes!("../../../resources/assets/icons.ttf").as_slice(),
        ] {
            system.load_font(Cow::Borrowed(bytes));
        }
    });
}

/// 画一张截图。`scale` 是放大倍数：2 表示每个逻辑像素画成 2×2，看细节更清楚
pub(crate) fn shot<Message>(
    element: iced::Element<'_, Message, Theme, iced::Renderer>,
    theme: Theme,
    size: Size,
    scale: f32,
) -> Snapshot {
    load_fonts();
    let mut renderer = iced::Renderer::Secondary(CpuRenderer::new(
        crate::i18n::zh_font(),
        Pixels(crate::theme::font_size::BODY),
    ));
    let mut ui = UserInterface::build(element, size, Cache::default(), &mut renderer);
    // SVG 图标在重绘事件里才会解码，先喂一帧
    let redraw = Event::Window(window::Event::RedrawRequested(time::Instant::now()));
    let _ = ui.update(
        &[redraw],
        mouse::Cursor::Unavailable,
        &mut renderer,
        &mut clipboard::Null,
        &mut Vec::new(),
    );
    let base = theme.base();
    ui.draw(
        &mut renderer,
        &theme,
        &renderer::Style {
            text_color: base.text_color,
        },
        mouse::Cursor::Unavailable,
    );

    let iced::Renderer::Secondary(mut backend) = renderer else {
        unreachable!("上面放进去的就是 tiny-skia 后端")
    };
    let width = to_px(size.width * scale);
    let height = to_px(size.height * scale);
    let rgba = backend.screenshot(Size::new(width, height), scale, base.background_color);
    Snapshot {
        width,
        height,
        rgba,
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "窗口尺寸和放大倍数都是正常范围内的正数"
)]
fn to_px(value: f32) -> u32 {
    value.round().max(0.0) as u32
}

/// 文件名里用的主题后缀
fn slug(theme: Theme) -> &'static str {
    match theme {
        Theme::Light => "light",
        Theme::Dark => "dark",
        Theme::Auto => "auto",
    }
}

/// 一屏在深浅两套主题下各画一张，检查确实画出了东西，并按需存盘。
/// `make` 每次现搭界面树：元素树只能用一次
pub(crate) fn both_themes<'a, Message>(
    name: &str,
    make: impl Fn() -> iced::Element<'a, Message, Theme, iced::Renderer>,
) {
    for theme in [Theme::Light, Theme::Dark] {
        let image = shot(make(), theme, WINDOW, snapshot_scale());
        let colors = image.distinct_colors();
        assert!(
            colors > 64,
            "{name}（{theme:?}）：几乎是空白的，只画出了 {colors} 种颜色"
        );
        image.save(&format!("{name}-{}", slug(theme)));
    }
}

/// 窗口允许缩到的最小尺寸（和 `gui.rs` 保持一致）：缩到最小时也不能挤坏
pub(crate) const MIN_WINDOW: Size = Size {
    width: 880.0,
    height: 620.0,
};

/// 在最小窗口尺寸下再画一张（浅色），同样检查并按需存盘
pub(crate) fn at_min_size<'a, Message>(
    name: &str,
    make: impl Fn() -> iced::Element<'a, Message, Theme, iced::Renderer>,
) {
    let image = shot(make(), Theme::Light, MIN_WINDOW, snapshot_scale());
    let colors = image.distinct_colors();
    assert!(
        colors > 64,
        "{name}（最小窗口）：几乎是空白的，只画出了 {colors} 种颜色"
    );
    image.save(&format!("{name}-min"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Tone;
    use crate::widgets::kit;
    use crate::widgets::text;

    #[test]
    fn renders_text_and_controls_on_the_canvas() {
        for theme in [Theme::Light, Theme::Dark, Theme::Auto] {
            let page: iced::Element<'_, (), Theme, iced::Renderer> = kit::card(
                iced::widget::column![
                    text::title("擦机 CleanYourPhone 100%"),
                    kit::cta("开始体检", Some(())),
                    kit::tag("严重", Tone::Danger),
                ]
                .spacing(12),
            )
            .into();
            let image = shot(page, theme, WINDOW, 1.0);
            assert_eq!(image.width, to_px(WINDOW.width));
            assert_eq!(image.rgba.len(), (image.width * image.height * 4) as usize);
            let colors = image.distinct_colors();
            assert!(
                colors > 64,
                "{theme:?}: 界面几乎是空白的，只画出了 {colors} 种颜色"
            );
            // 画布底色铺满：右下角没有被卡片盖住，应该是画布的颜色
            let [r, g, b, a] = image.pixel(image.width - 2, image.height - 2);
            let canvas = theme.tokens().canvas;
            assert_eq!(a, 255);
            for (got, want) in [r, g, b]
                .iter()
                .zip([canvas.r, canvas.g, canvas.b].map(channel))
            {
                assert!(
                    (i16::from(*got) - want).abs() <= 1,
                    "{theme:?}: 右下角是 {:?}，画布应该是 {}",
                    image.pixel(image.width - 2, image.height - 2),
                    theme.tokens().canvas
                );
            }
        }
    }

    /// 颜色通道换算成 0–255
    #[allow(clippy::cast_possible_truncation, reason = "已经限制在 0–255 的范围内")]
    fn channel(value: f32) -> i16 {
        (value.clamp(0.0, 1.0) * 255.0).round() as i16
    }
}

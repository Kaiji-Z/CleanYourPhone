//! 关于页：这是什么软件、版本信息、更新入口和相关链接。
//!
//! 简易模式和高级模式都能从顶栏进来，所以沿用同一套卡片和按钮。

use crate::gui::UpdateState;
use crate::style;
use crate::theme::{Theme, Tone};
use crate::widgets::icon::Icon;
use crate::widgets::kit;
use crate::widgets::text;
use cyp_core::cyp::sources::REPO_URL;
use cyp_core::uad_lists::{LIST_FNAME, UadListState};
use cyp_core::utils::{FULL_NAME, last_modified_date, open_url};
use cyp_core::{CACHE_DIR, adb};
use iced::widget::{column, container, row};
use iced::{Alignment, Element, Length, Renderer, Task};
use log::error;
use std::path::PathBuf;

#[cfg(feature = "self-update")]
use cyp_core::update::SelfUpdateStatus;

/// 上游项目（GPL-3.0），高级模式的应用清单和卸载逻辑来自它
const UPSTREAM_URL: &str =
    "https://github.com/Universal-Debloater-Alliance/universal-android-debloater-next-generation";

#[derive(Default, Debug, Clone)]
pub struct About {
    /// 内置 ADB 的版本号，进页面后在后台读一次。`adb version` 要起一个进程，
    /// 不能放在 `view` 里——`view` 每次重绘都会跑，鼠标滑过就会卡一下
    adb_version: Option<Result<String, String>>,
}

#[derive(Debug, Clone)]
pub enum Message {
    UrlPressed(PathBuf),
    UpdateUadLists,
    DoSelfUpdate,
    /// 重新查一次有没有新版本
    CheckUpdate,
    /// 后台读 `adb version` 的结果
    AdbVersion(Result<String, String>),
}

impl About {
    pub fn update(&mut self, msg: Message) {
        match msg {
            Message::UrlPressed(url) => open_url(url),
            Message::AdbVersion(version) => {
                if let Err(e) = &version {
                    error!("{e}");
                }
                self.adb_version = Some(version);
            }
            // other events are handled by CypGui update()
            _ => {}
        }
    }

    /// 还不知道内置 ADB 的版本时，在后台读一次；读过了就不再读
    pub fn load_adb_version(&mut self) -> Task<Message> {
        if self.adb_version.is_some() {
            return Task::none();
        }
        Task::perform(
            smol::unblock(|| adb::ACommand::new().version()),
            Message::AdbVersion,
        )
    }

    pub fn view<'a>(&self, update_state: &'a UpdateState) -> Element<'a, Message, Theme, Renderer> {
        let mut body = column![].width(Length::Fill).spacing(16);

        // ---------------------------------------------------------------- 是什么软件
        body = body.push(kit::card(
            column![
                row![
                    kit::icon_box::<Message>(Icon::Smartphone, |t| t.accent_text, 30.0, 36.0),
                    text::title(FULL_NAME),
                ]
                .spacing(14)
                .align_y(Alignment::Center),
                text::body(
                    "给爸妈一部干净的手机。用数据线连上老人的安卓手机，\
                     在电脑上完成「体检 → 一键清理 → 加固 → 出报告」，老人不用做任何操作。",
                ),
                text::small(
                    "公益、免费、开源（GPL-3.0），基于 UAD-ng。不收集任何数据；\
                     联网只为了更新规则库和检查新版本。",
                )
                .style(style::Text::Secondary),
            ]
            .spacing(10),
        ));

        // ---------------------------------------------------------------- 版本与更新
        let date = last_modified_date(CACHE_DIR.join(LIST_FNAME));
        let updated = date.format("%Y-%m-%d").to_string();
        let rules_row = version_row(
            "规则清单",
            format!("v{}", date.format("%Y%m%d")),
            Some(kit::secondary("更新", Some(Message::UpdateUadLists))),
            Some(list_status(update_state.uad_list, &updated)),
        );

        let adb_version = match &self.adb_version {
            Some(Ok(output)) => adb_version_number(output),
            Some(Err(_)) => "读不到版本".to_string(),
            None => "正在读取…".to_string(),
        };
        let adb_row = version_row("内置 ADB", adb_version, None, None);

        #[cfg(feature = "self-update")]
        let app_row = self_update_row(update_state);
        #[cfg(not(feature = "self-update"))]
        let app_row = version_row(
            "擦机版本",
            format!("v{}", env!("CARGO_PKG_VERSION")),
            None,
            None,
        );

        let versions = column![app_row, rules_row, adb_row]
            .spacing(14)
            .width(Length::Fill);
        body = body.push(kit::card(
            column![text::heading("版本与更新"), versions].spacing(16),
        ));

        // ---------------------------------------------------------------- 相关链接
        body = body.push(
            row![
                kit::secondary_with_icon(
                    "项目主页",
                    Icon::ExternalLink,
                    Some(Message::UrlPressed(PathBuf::from(REPO_URL))),
                ),
                kit::secondary_with_icon(
                    "反馈问题",
                    Icon::ExternalLink,
                    Some(Message::UrlPressed(PathBuf::from(format!(
                        "{REPO_URL}/issues"
                    )))),
                ),
                kit::secondary_with_icon(
                    "上游项目 UAD-ng",
                    Icon::ExternalLink,
                    Some(Message::UrlPressed(PathBuf::from(UPSTREAM_URL))),
                ),
                kit::secondary_with_icon(
                    "打开日志目录",
                    Icon::FolderOpen,
                    Some(Message::UrlPressed(CACHE_DIR.to_path_buf())),
                ),
            ]
            .spacing(10)
            .wrap(),
        );

        container(body.max_width(760.0)).width(Length::Fill).into()
    }
}

/// 「版本与更新」里的一行：名称、版本号、可选的操作、右侧的状态说明。
/// 名称和版本号各占固定宽度，上下几行才能对齐
fn version_row<'a>(
    name: &str,
    version: String,
    action: Option<Element<'a, Message, Theme, Renderer>>,
    status: Option<Element<'a, Message, Theme, Renderer>>,
) -> Element<'a, Message, Theme, Renderer> {
    let mut line = row![].spacing(12).align_y(Alignment::Center);
    line = line.push(container(text::label(name.to_string())).width(Length::Fixed(104.0)));
    line = line.push(
        container(text::body(version))
            .width(Length::Fixed(112.0))
            .padding([4, 10])
            .style(style::Container::Themed(|t| t.surface_alt)),
    );
    if let Some(action) = action {
        line = line.push(action);
    }
    if let Some(status) = status {
        line = line.push(kit::spacer()).push(status);
    }
    line.into()
}

/// 规则清单的更新状态（`UadListState` 自带的显示文案是英文，这里换成中文）
fn list_status<'a>(state: UadListState, updated: &str) -> Element<'a, Message, Theme, Renderer> {
    match state {
        UadListState::Downloading => muted("正在检查…"),
        UadListState::Done => muted(&format!("上次更新：{updated}")),
        UadListState::Failed => failed_note("检查失败，点「更新」再试一次"),
    }
}

/// 「擦机版本」一行：有新版本时它是这一页唯一的主按钮（仅 self-update feature 下编译）
#[cfg(feature = "self-update")]
fn self_update_row(update_state: &UpdateState) -> Element<'_, Message, Theme, Renderer> {
    let self_update = &update_state.self_update;
    let busy = self_update.status == SelfUpdateStatus::Updating;
    let action: kit::Kit<'_, Message> = match &self_update.latest_release {
        Some(release) => kit::cta_with_icon(
            &format!("更新到 {}", release.tag_name),
            Icon::Refresh,
            (!busy).then_some(Message::DoSelfUpdate),
        ),
        None => kit::secondary("检查新版本", (!busy).then_some(Message::CheckUpdate)),
    };
    let note: kit::Kit<'_, Message> = match (&self_update.status, &self_update.latest_release) {
        (SelfUpdateStatus::Checking, _) => muted("正在检查新版本…"),
        (SelfUpdateStatus::Updating, _) => muted("正在更新，请稍候…"),
        (SelfUpdateStatus::Failed, _) => failed_note("检查新版本失败，看看网络后重试"),
        (SelfUpdateStatus::Done, Some(release)) => {
            good_note(&format!("发现新版本 {}", release.tag_name))
        }
        (SelfUpdateStatus::Done, None) => good_note("已是最新版本"),
    };
    version_row(
        "擦机版本",
        format!("v{}", env!("CARGO_PKG_VERSION")),
        Some(action),
        Some(note),
    )
}

fn muted<'a>(line: &str) -> Element<'a, Message, Theme, Renderer> {
    text::small(line.to_string())
        .style(style::Text::Secondary)
        .into()
}

fn failed_note<'a>(line: &str) -> Element<'a, Message, Theme, Renderer> {
    text::small(line.to_string())
        .style(style::Text::Pick(kit::tone_paint(Tone::Danger)))
        .into()
}

fn good_note<'a>(line: &str) -> Element<'a, Message, Theme, Renderer> {
    text::small(line.to_string())
        .style(style::Text::Pick(kit::tone_paint(Tone::Success)))
        .into()
}

/// `adb version` 的第一行是「Android Debug Bridge version 1.0.41」，界面上只要末尾的版本号。
/// 格式对不上就原样给第一行：宁可多显示，也不显示空白
fn adb_version_number(output: &str) -> String {
    const PREFIX: &str = "Android Debug Bridge version ";
    output.lines().next().map_or_else(String::new, |line| {
        line.trim()
            .strip_prefix(PREFIX)
            .unwrap_or(line)
            .trim()
            .to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot;

    /// 真实输出，抄自 `cyp_core::adb::ACommand::version` 的文档样例
    const ADB_OUTPUT: &str = "Android Debug Bridge version 1.0.41\nVersion 34.0.5-debian\nInstalled as /usr/lib/android-sdk/platform-tools/adb\nRunning on Linux 6.12.12-amd64 (x86_64)";

    #[test]
    fn adb_version_shows_only_the_number() {
        assert_eq!(adb_version_number(ADB_OUTPUT), "1.0.41");
        assert_eq!(adb_version_number("something else\n1.0"), "something else");
        assert_eq!(adb_version_number(""), "");
    }

    /// 版本号在后台读：没读到之前显示「正在读取」，读到后只显示版本号，
    /// 读失败也不每次重绘都再去起一个 `adb` 进程
    #[test]
    fn adb_version_is_loaded_once_in_the_background() {
        let mut about = About::default();
        assert!(about.adb_version.is_none());

        // 存的是 `adb version` 的原始输出，版本号在画界面时再取
        about.update(Message::AdbVersion(Ok(ADB_OUTPUT.to_string())));
        assert!(
            matches!(about.adb_version, Some(Ok(ref output)) if output == ADB_OUTPUT),
            "存的是原始输出"
        );

        let mut failed = About::default();
        failed.update(Message::AdbVersion(Err("adb 不在".to_string())));
        assert!(
            matches!(failed.adb_version, Some(Err(ref e)) if e == "adb 不在"),
            "读失败也要记住，不能每次重绘都再起一个进程"
        );
    }

    /// 版本行在深浅两套主题下都画得出来，名称和版本号上下对齐（截图给人眼看）
    #[test]
    fn version_rows_render_in_both_themes() {
        snapshot::both_themes("shell-about-versions", || {
            iced::widget::column![
                version_row(
                    "擦机版本",
                    format!("v{}", env!("CARGO_PKG_VERSION")),
                    Some(kit::secondary("检查新版本", Some(Message::CheckUpdate))),
                    Some(good_note("已是最新版本")),
                ),
                version_row(
                    "规则清单",
                    "v20261220".to_string(),
                    Some(kit::secondary("更新", Some(Message::UpdateUadLists))),
                    Some(muted("上次更新：2026-12-20")),
                ),
                version_row("内置 ADB", "1.0.41".to_string(), None, None),
                version_row(
                    "擦机版本",
                    format!("v{}", env!("CARGO_PKG_VERSION")),
                    Some(kit::cta_with_icon(
                        "更新到 v1.4.0",
                        Icon::Refresh,
                        Some(Message::DoSelfUpdate)
                    )),
                    Some(failed_note("检查新版本失败，看看网络后重试")),
                ),
            ]
            .spacing(14)
            .padding(40)
            .width(Length::Fill)
            .into()
        });
    }
}

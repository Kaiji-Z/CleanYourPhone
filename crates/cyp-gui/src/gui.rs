use crate::motion;
use crate::style;
use crate::theme::string_to_theme;
use crate::theme::{Theme, layout, spacing as sp};
use crate::views::about::{About as AboutView, Message as AboutMessage};
use crate::views::elder::{Elder as ElderView, Message as ElderMessage};
use crate::views::list::{
    List as AppsView, LoadingState as ListLoadingState, Message as AppsMessage,
};
use crate::views::settings::{Message as SettingsMessage, Settings as SettingsView};
use crate::widgets::modal::Modal;
use crate::widgets::navigation_menu::{Header, nav_menu};
use crate::widgets::sidebar::{self, Sidebar};
use cyp_core::adb;
use cyp_core::sync::{Phone, get_devices_list, initial_load};
use cyp_core::uad_lists::UadListState;
use cyp_core::update::{Release, SelfUpdateState, SelfUpdateStatus, get_latest_release};
use cyp_core::utils::{FULL_NAME, NAME};
use iced::font;
use iced::widget::{column, container, row, rule};
#[cfg(feature = "img")]
use iced::window::icon;
use iced::{Element, Length, Settings, Task, window::Settings as Window};
use iced::{Subscription, event, keyboard};
#[cfg(feature = "img")]
use image::ImageFormat;
#[cfg(feature = "self-update")]
use log::debug;
use log::{error, info};
#[cfg(feature = "self-update")]
use std::path::PathBuf;

#[cfg(feature = "self-update")]
use cyp_core::update::{BIN_NAME, download_update_to_temp_file, remove_file};

#[derive(Default, Debug, Clone, PartialEq, Eq)]
enum View {
    /// 简易模式：体检 → 确认 → 清理 → 加固 → 报告
    #[default]
    Elder,
    /// 上游的应用列表
    List,
    About,
    Settings,
}

#[derive(Default, Clone)]
pub struct UpdateState {
    pub self_update: SelfUpdateState,
    pub uad_list: UadListState,
}

#[derive(Default)]
pub struct CypGui {
    view: View,
    elder_view: ElderView,
    apps_view: AppsView,
    about_view: AboutView,
    settings_view: SettingsView,
    devices_list: Vec<Phone>,
    /// index of `devices_list`
    selected_device: Option<Phone>,
    update_state: UpdateState,
    nb_running_async_adb_commands: u32,
    adb_satisfied: bool,
    /// 正在找手机（顶栏显示「正在查找…」）
    finding_devices: bool,
}

#[derive(Debug, Clone)]
pub enum Message {
    /// Navigation Panel
    AboutPressed,
    SettingsPressed,
    AppsPress,
    ElderPressed,
    ElderAction(ElderMessage),
    DeviceSelected(Phone),
    AboutAction(AboutMessage),
    AppsAction(AppsMessage),
    SettingsAction(SettingsMessage),
    RefreshButtonPressed,
    RebootButtonPressed,
    LoadDevices(Vec<Phone>),
    /// 后台悄悄找一次手机（不改高级模式的应用列表，也不联网，顶栏状态不变）
    PollDevices,
    /// 用户点了「重新检测」：顶栏显示「正在查找手机…」
    RefreshDevices,
    DevicesPolled(Vec<Phone>),
    #[cfg(feature = "self-update")]
    NewReleaseDownloaded(Result<(PathBuf, PathBuf), ()>),
    GetLatestRelease(Result<Option<Release>, ()>),
    FontLoaded(Result<(), iced::font::Error>),
    Nothing,
    ADBSatisfied(bool),
}

impl CypGui {
    #[allow(
        clippy::unused_self,
        reason = "required by iced's Application trait interface"
    )]
    fn title(&self) -> String {
        self.selected_device.as_ref().map_or_else(
            || FULL_NAME.to_string(),
            |device| format!("{FULL_NAME} - {}", device.model),
        )
    }

    #[allow(
        clippy::large_include_file,
        reason = "内置中文字体（三个字重各约 2.2 MiB）在启动时注册"
    )]
    fn new() -> (Self, Task<Message>) {
        (
            // 启动后第一件事就是找手机，顶栏先显示「正在查找手机…」
            Self {
                finding_devices: true,
                ..Self::default()
            },
            Task::batch([
                // 高级模式和设置页个别按钮还在用的图标字体（`navigation_menu::ICONS`）
                font::load(include_bytes!("../../../resources/assets/icons.ttf").as_slice())
                    .map(Message::FontLoaded),
                // 中文字体（思源黑体子集）。三个字面同一家族名，界面按字重取用；
                // 由 `resources/fonts/build_weights.py` 生成
                font::load(
                    include_bytes!("../../../resources/assets/NotoSansSC-Regular.ttf").as_slice(),
                )
                .map(Message::FontLoaded),
                font::load(
                    include_bytes!("../../../resources/assets/NotoSansSC-Medium.ttf").as_slice(),
                )
                .map(Message::FontLoaded),
                font::load(
                    include_bytes!("../../../resources/assets/NotoSansSC-Bold.ttf").as_slice(),
                )
                .map(Message::FontLoaded),
                Task::perform(async { initial_load() }, Message::ADBSatisfied),
                Task::perform(async { get_devices_list() }, Message::LoadDevices),
                Task::perform(
                    async move { get_latest_release() },
                    Message::GetLatestRelease,
                ),
            ]),
        )
    }

    #[allow(
        clippy::unused_self,
        reason = "required by iced's Application trait interface"
    )]
    fn subscription(&self) -> Subscription<Message> {
        let keyboard = if self.selected_device.is_some() {
            event::listen_with(Self::keyboard_shortcuts_with_device)
        } else {
            event::listen_with(Self::keyboard_shortcuts_without_device)
        };
        let mut subscriptions = vec![keyboard];
        // 简易模式有后台任务时，定时轮询进度
        if self.elder_view.is_busy() {
            subscriptions.push(
                iced::time::every(std::time::Duration::from_millis(400))
                    .map(|_| Message::ElderAction(ElderMessage::Tick)),
            );
        }
        // 简易模式有动效在走（换页、勾选、进度追上来、忙碌时的呼吸和擦痕滑动）时每帧重绘；
        // 停下来就撤掉这个定时器，空闲时不占 CPU
        if matches!(self.view, View::Elder) && self.elder_view.is_animating(crate::motion::now()) {
            subscriptions.push(
                iced::time::every(std::time::Duration::from_millis(16))
                    .map(|_| Message::ElderAction(ElderMessage::Frame)),
            );
        }
        // 简易模式首页还没检测到手机时，隔几秒自动再找一次：
        // 用户插上手机后界面自己变成「已连接」，不需要知道要去点刷新
        if matches!(self.view, View::Elder)
            && self.selected_device.is_none()
            && !self.elder_view.is_busy()
        {
            subscriptions.push(
                iced::time::every(std::time::Duration::from_millis(2500))
                    .map(|_| Message::PollDevices),
            );
        }
        Subscription::batch(subscriptions)
    }

    fn keyboard_shortcuts_with_device(
        event: iced::Event,
        _status: iced::event::Status,
        _window: iced::window::Id,
    ) -> Option<Message> {
        Self::keyboard_shortcuts(event, true)
    }

    fn keyboard_shortcuts_without_device(
        event: iced::Event,
        _status: iced::event::Status,
        _window: iced::window::Id,
    ) -> Option<Message> {
        Self::keyboard_shortcuts(event, false)
    }

    fn keyboard_shortcuts(event: iced::Event, can_control_device: bool) -> Option<Message> {
        match event {
            iced::Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Character(c),
                modifiers,
                ..
            }) if modifiers.control() && modifiers.shift() => match c.as_str() {
                "r" if can_control_device => Some(Message::RebootButtonPressed),
                "5" if can_control_device => Some(Message::RefreshButtonPressed),
                "a" => Some(Message::AppsPress),
                "i" => Some(Message::AboutPressed),
                "s" => Some(Message::SettingsPressed),
                _ => None,
            },
            _ => None,
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "Root GUI update orchestrates many flows"
    )]
    fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::LoadDevices(devices_list) => {
                self.finding_devices = false;
                self.selected_device = match &self.selected_device {
                    Some(s_device) => {
                        // Try to reload last selected phone
                        devices_list
                            .iter()
                            .find(|phone| phone.adb_id == s_device.adb_id)
                            .cloned()
                    }
                    None => devices_list.first().cloned(),
                };
                self.devices_list = devices_list;

                #[expect(unused_must_use, reason = "side-effect")]
                {
                    self.update(Message::SettingsAction(SettingsMessage::LoadDeviceSettings));
                }

                self.update(Message::AppsAction(AppsMessage::LoadUadList(true)))
            }
            Message::AppsPress => {
                self.view = View::List;
                // 简易模式下自动检测到的手机没走过高级模式的加载流程，第一次进来时补上
                if self.selected_device.is_some()
                    && (matches!(
                        self.apps_view.loading_state,
                        ListLoadingState::FindingPhones
                    ) || self.apps_view.phone_packages.is_empty())
                {
                    let load = if self.apps_view.uad_lists.is_empty() {
                        AppsMessage::LoadUadList(true)
                    } else {
                        AppsMessage::LoadPhonePackages((
                            self.apps_view.uad_lists.clone(),
                            UadListState::Done,
                        ))
                    };
                    return self.update(Message::AppsAction(load));
                }
                Task::none()
            }
            Message::ElderPressed => {
                self.view = View::Elder;
                Task::none()
            }
            // 简易模式的「重新检测」走轻量路径：不重置高级模式的应用列表，也不联网
            Message::ElderAction(ElderMessage::Refresh) => self.update(Message::RefreshDevices),
            Message::ElderAction(msg) => {
                let serial = self
                    .selected_device
                    .as_ref()
                    .map_or_else(String::new, |phone| phone.adb_id.clone());
                self.elder_view
                    .update(&serial, None, msg)
                    .map(Message::ElderAction)
            }
            Message::AboutPressed => {
                self.view = View::About;
                self.update_state.self_update = SelfUpdateState::default();
                // 内置 ADB 的版本号也在进页面时后台读，不在 `view` 里起进程
                let adb_version = self.about_view.load_adb_version();
                Task::batch([
                    Task::perform(
                        async move { get_latest_release() },
                        Message::GetLatestRelease,
                    ),
                    adb_version.map(Message::AboutAction),
                ])
            }
            Message::SettingsPressed => {
                self.view = View::Settings;
                Task::none()
            }
            Message::RefreshButtonPressed => {
                self.apps_view = AppsView::default();
                #[expect(unused_must_use, reason = "side-effect")]
                {
                    self.update(Message::AppsAction(AppsMessage::ADBSatisfied(
                        self.adb_satisfied,
                    )));
                }
                Task::perform(async { get_devices_list() }, Message::LoadDevices)
            }
            Message::RebootButtonPressed => {
                self.apps_view = AppsView::default();
                let serial = match &self.selected_device {
                    Some(d) => d.adb_id.clone(),
                    _ => String::default(),
                };
                self.selected_device = None;
                self.devices_list = vec![];
                Task::perform(
                    async { adb::ACommand::new().shell(serial).reboot() },
                    |_| Message::Nothing,
                )
            }
            Message::AppsAction(msg) => self
                .apps_view
                .update(
                    &mut self.settings_view,
                    &mut self.selected_device.clone().unwrap_or_default(),
                    &mut self.update_state.uad_list,
                    msg,
                )
                .map(Message::AppsAction),
            Message::SettingsAction(msg) => {
                match msg {
                    SettingsMessage::RestoringDevice(ref output) => {
                        // 切换设备时这个计数会被清零，但已派出的任务还会回来报完成；
                        // debug 构建里 `0 - 1` 会直接 panic，所以这里只能减到 0 为止
                        self.nb_running_async_adb_commands =
                            self.nb_running_async_adb_commands.saturating_sub(1);
                        self.view = View::List;

                        #[expect(unused_must_use, reason = "side-effect")]
                        {
                            self.apps_view.update(
                                &mut self.settings_view,
                                &mut self.selected_device.clone().unwrap_or_default(),
                                &mut self.update_state.uad_list,
                                AppsMessage::RestoringDevice(output.clone()),
                            );
                        }
                        if self.nb_running_async_adb_commands == 0 {
                            return self.update(Message::RefreshButtonPressed);
                        }
                    }
                    SettingsMessage::MultiUserMode(toggled) if toggled => {
                        for user in self.apps_view.phone_packages.clone() {
                            for (i, _) in user.iter().filter(|&pkg| pkg.selected).enumerate() {
                                for u in self
                                    .selected_device
                                    .as_ref()
                                    .expect("Device should be selected")
                                    .user_list
                                    .iter()
                                    .filter(|&u| !u.protected)
                                {
                                    self.apps_view.phone_packages[u.index][i].selected = true;
                                }
                            }
                        }
                    }
                    _ => (),
                }
                self.settings_view
                    .update(
                        &self.selected_device.clone().unwrap_or_default(),
                        &self.apps_view.phone_packages,
                        &mut self.nb_running_async_adb_commands,
                        msg,
                        self.apps_view.selected_user,
                    )
                    .map(Message::SettingsAction)
            }
            Message::AboutAction(msg) => {
                self.about_view.update(msg.clone());

                match msg {
                    AboutMessage::UpdateUadLists => {
                        self.update_state.uad_list = UadListState::Downloading;
                        self.apps_view.loading_state = ListLoadingState::DownloadingList;
                        self.update(Message::AppsAction(AppsMessage::LoadUadList(true)))
                    }
                    AboutMessage::DoSelfUpdate => {
                        #[cfg(feature = "self-update")]
                        if let Some(release) = self.update_state.self_update.latest_release.as_ref()
                        {
                            self.update_state.self_update.status = SelfUpdateStatus::Updating;
                            self.apps_view.loading_state = ListLoadingState::UpdatingUad;
                            Task::perform(
                                download_update_to_temp_file(BIN_NAME, release.clone()),
                                Message::NewReleaseDownloaded,
                            )
                        } else {
                            Task::none()
                        }
                        #[cfg(not(feature = "self-update"))]
                        Task::none()
                    }
                    AboutMessage::CheckUpdate => {
                        // 关于页上的「检查新版本」：和启动时走同一个查询
                        #[cfg(feature = "self-update")]
                        {
                            self.update_state.self_update.status = SelfUpdateStatus::Checking;
                            Task::perform(
                                async move { get_latest_release() },
                                Message::GetLatestRelease,
                            )
                        }
                        #[cfg(not(feature = "self-update"))]
                        Task::none()
                    }
                    AboutMessage::UrlPressed(_) | AboutMessage::AdbVersion(_) => Task::none(),
                }
            }
            Message::DeviceSelected(s_device) => {
                // 只换手机，不换页面：在简易模式里选手机不应该被带到高级模式
                self.selected_device = Some(s_device.clone());
                info!("{:-^65}", "-");
                info!(
                    "ANDROID_SDK: {} | DEVICE: {}",
                    s_device.android_sdk, s_device.model
                );
                info!("{:-^65}", "-");
                self.apps_view.loading_state = ListLoadingState::FindingPhones;

                #[expect(unused_must_use, reason = "side-effects")]
                {
                    self.update(Message::SettingsAction(SettingsMessage::LoadDeviceSettings));
                    self.update(Message::AppsAction(AppsMessage::ToggleAllSelected(false)));
                    self.update(Message::AppsAction(AppsMessage::ClearSelectedPackages));
                }
                self.update(Message::AppsAction(AppsMessage::LoadPhonePackages((
                    self.apps_view.uad_lists.clone(),
                    UadListState::Done,
                ))))
            }
            // 两个入口都不重置高级模式的应用列表，也不联网
            Message::PollDevices => {
                Task::perform(async { get_devices_list() }, Message::DevicesPolled)
            }
            // 手动点「重新检测」才亮「正在查找手机…」。后台轮询如果也亮，顶栏会每隔两秒闪一下
            Message::RefreshDevices => {
                self.finding_devices = true;
                Task::perform(async { get_devices_list() }, Message::DevicesPolled)
            }
            Message::DevicesPolled(list) => {
                self.finding_devices = false;
                let still_there = self
                    .selected_device
                    .as_ref()
                    .is_some_and(|current| list.iter().any(|phone| phone.adb_id == current.adb_id));
                let newly_found = self.selected_device.is_none() && !list.is_empty();
                self.devices_list = list;
                if newly_found {
                    // 和手动选一台手机走同一条路：加载它的设置和（高级模式要用的）应用列表
                    let phone = self.devices_list[0].clone();
                    return self.update(Message::DeviceSelected(phone));
                }
                if !still_there {
                    // 选中的手机被拔掉了
                    self.selected_device = None;
                }
                Task::none()
            }
            #[cfg(feature = "self-update")]
            Message::NewReleaseDownloaded(res) => {
                debug!("{NAME} update has been downloaded!");

                if let Ok((relaunch_path, cleanup_path)) = res {
                    let mut args: Vec<_> = std::env::args().skip(1).collect();

                    // Remove the `--self-update-temp` arg from args if it exists,
                    // since we need to pass it cleanly. Otherwise new process will
                    // fail during arg parsing.
                    if let Some(idx) = args.iter().position(|a| a == "--self-update-temp") {
                        args.remove(idx);
                        // Remove path passed after this arg
                        args.remove(idx);
                    }

                    match std::process::Command::new(relaunch_path)
                        .args(args)
                        .arg("--self-update-temp")
                        .arg(&cleanup_path)
                        .spawn()
                    {
                        Ok(_) => {
                            if let Err(e) = remove_file(cleanup_path) {
                                error!("Could not remove temp update file: {e}");
                            }
                            std::process::exit(0)
                        }
                        Err(error) => {
                            if let Err(e) = remove_file(cleanup_path) {
                                error!("Could not remove temp update file: {e}");
                            }
                            error!("Failed to update {NAME}: {error}");
                        }
                    }
                } else {
                    error!("Failed to update {NAME}!");
                    #[expect(unused_must_use, reason = "side-effect")]
                    {
                        self.update(Message::AppsAction(AppsMessage::UpdateFailed));
                        self.update_state.self_update.status = SelfUpdateStatus::Failed;
                    }
                }
                Task::none()
            }
            Message::GetLatestRelease(release) => {
                match release {
                    Ok(r) => {
                        self.update_state.self_update.status = SelfUpdateStatus::Done;
                        self.update_state.self_update.latest_release = r;
                    }
                    Err(()) => self.update_state.self_update.status = SelfUpdateStatus::Failed,
                }
                Task::none()
            }
            Message::FontLoaded(result) => {
                if let Err(error) = result {
                    error!("Couldn't load font: {error:?}");
                }

                Task::none()
            }
            Message::ADBSatisfied(result) => {
                self.adb_satisfied = result;
                self.update(Message::AppsAction(AppsMessage::ADBSatisfied(
                    self.adb_satisfied,
                )))
            }
            Message::Nothing => Task::none(),
        }
    }

    fn view(&self) -> Element<'_, Message, Theme> {
        let selected_device = self.selected_device.clone().unwrap_or_default();
        let update_available = self.update_state.self_update.latest_release.is_some();
        if matches!(self.view, View::Elder) {
            return self.simple_mode(&selected_device, update_available);
        }

        let navigation_container = nav_menu(Header {
            devices: &self.devices_list,
            selected: self.selected_device.clone(),
            finding: self.finding_devices,
            update_available,
        });

        let page = match self.view {
            View::List => Some(
                self.apps_view
                    .view(&self.settings_view, &selected_device)
                    .map(Message::AppsAction),
            ),
            View::About => Some(
                self.about_view
                    .view(&self.update_state)
                    .map(Message::AboutAction),
            ),
            View::Settings => Some(
                self.settings_view
                    .view(&selected_device, &self.apps_view)
                    .map(Message::SettingsAction),
            ),
            // 上面已经返回了
            View::Elder => None,
        };
        let Some(page) = page else {
            return self.simple_mode(&selected_device, update_available);
        };

        // 高级模式、设置、关于：细顶栏 + 统一留白的内容区
        let main_container = container(page)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding([sp::X4 + sp::X1, sp::X6 + sp::X1]);
        column![
            navigation_container,
            rule::horizontal(layout::HAIRLINE).style(style::Rule::Divider),
            main_container,
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    /// 简易模式：左侧栏 + 主区。有确认弹窗时盖住整个窗口，侧栏也点不到。
    /// 侧栏的高亮、步骤的弹跳、弹窗的进出都和主区画在同一个时刻上，所以这里只取一次时间
    fn simple_mode(&self, device: &Phone, update_available: bool) -> Element<'_, Message, Theme> {
        let now = crate::motion::now();
        let content = self
            .elder_view
            .view_at(device.adb_id.as_str(), &device.model, now)
            .map(Message::ElderAction);
        let panel = sidebar::sidebar(Sidebar {
            step: self.elder_view.step(),
            devices: &self.devices_list,
            selected: self.selected_device.clone(),
            finding: self.finding_devices,
            update_available,
            indicator: self.elder_view.sidebar_indicator(now),
            pops: self.elder_view.step_pops(now),
        });
        let panel = container(panel)
            .width(Length::Fixed(layout::SIDEBAR_WIDTH))
            .height(Length::Fill)
            .style(style::Container::Themed(|t| t.sidebar));

        let base: Element<'_, Message, Theme> = row![
            panel,
            rule::vertical(layout::HAIRLINE).style(style::Rule::Divider),
            content,
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into();

        match self.elder_view.dialog_progress(now) {
            Some(progress) => {
                let dialog = self.elder_view.confirm_dialog().map(Message::ElderAction);
                Modal::new(base, dialog)
                    .progress(motion::ease_out(progress))
                    .on_blur(Message::ElderAction(ElderMessage::CancelFix))
                    .into()
            }
            None => base,
        }
    }

    fn theme(&self) -> Theme {
        string_to_theme(&self.settings_view.general.theme)
    }
}

impl CypGui {
    pub fn start() -> iced::Result {
        // 窗口图标：擦机应用图标（与 Windows 可执行文件用的 icon.ico 同一个源文件
        // resources/icons/app-icon.svg）。深蓝圆底在深浅两种任务栏上都看得清，
        // 不需要再按系统配色分两张
        #[cfg(feature = "img")]
        let logo: &[u8] = include_bytes!("../../../resources/assets/icon.png");

        iced::application(CypGui::new, CypGui::update, CypGui::view)
            .title(CypGui::title)
            .theme(CypGui::theme)
            .subscription(CypGui::subscription)
            .settings(Settings {
                id: Some(String::from(NAME)),
                default_text_size: iced::Pixels(crate::theme::font_size::BODY),
                // HACK: avoid glyph clipping on some systems. Details:
                // https://github.com/Universal-Debloater-Alliance/universal-android-debloater-next-generation/pull/1337
                default_font: crate::i18n::zh_font(),
                ..Settings::default()
            })
            .window(Window {
                size: iced::Size {
                    width: 1040.0,
                    height: 720.0,
                },
                // 再窄的话步骤条和顶栏会挤成一团
                min_size: Some(iced::Size {
                    width: 880.0,
                    height: 620.0,
                }),
                resizable: true,
                decorations: true,
                #[cfg(feature = "img")]
                icon: icon::from_file_data(logo, Some(ImageFormat::Png)).ok(),
                ..iced::window::Settings::default()
            })
            .run()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::{at_min_size, both_themes};
    use crate::widgets::package_row::PackageRow;
    use cyp_core::sync::User;

    fn phone() -> Phone {
        Phone {
            model: "Xiaomi 14 (23127PN0CC)".to_string(),
            android_sdk: 34,
            user_list: vec![],
            adb_id: "9f8e7d6c".to_string(),
        }
    }

    /// 选手机只换手机，不换页面：在简易模式里选手机不应该被带到高级模式
    #[test]
    fn selecting_a_phone_keeps_the_current_view() {
        let mut gui = CypGui::default();
        let _ = gui.update(Message::DeviceSelected(phone()));
        assert_eq!(gui.view, View::Elder);

        let _ = gui.update(Message::AppsPress);
        let _ = gui.update(Message::DeviceSelected(phone()));
        assert_eq!(gui.view, View::List);
    }

    /// 自动检测到手机时自动选中它；手机被拔掉后状态清空
    #[test]
    fn polled_devices_update_the_selection() {
        let mut gui = CypGui::default();
        let _ = gui.update(Message::DevicesPolled(vec![phone()]));
        assert_eq!(
            gui.selected_device
                .as_ref()
                .map(|phone| phone.model.clone()),
            Some(phone().model)
        );

        let _ = gui.update(Message::DevicesPolled(vec![]));
        assert!(gui.selected_device.is_none());
        assert!(!gui.finding_devices);
    }

    /// 后台自动检测不闪「正在查找手机…」；手动点「重新检测」才显示
    #[test]
    fn only_manual_refresh_shows_the_searching_state() {
        let mut gui = CypGui::default();
        let _ = gui.update(Message::PollDevices);
        assert!(
            !gui.finding_devices,
            "后台轮询不该亮查找状态，否则顶栏每隔两秒闪一次"
        );

        let _ = gui.update(Message::RefreshDevices);
        assert!(gui.finding_devices);

        let _ = gui.update(Message::DevicesPolled(vec![]));
        assert!(!gui.finding_devices);
    }

    /// 外壳的四个页面在深浅两套主题下都画得出来；最小窗口下也不崩
    #[test]
    fn shell_screens_render() {
        let mut gui = CypGui::default();
        both_themes("shell-elder-no-phone", || gui.view());

        gui.finding_devices = true;
        both_themes("shell-elder-searching", || gui.view());
        gui.finding_devices = false;

        gui.devices_list = vec![phone()];
        gui.selected_device = Some(phone());
        both_themes("shell-elder-connected", || gui.view());
        at_min_size("shell-elder", || gui.view());

        let _ = gui.update(Message::AppsPress);
        both_themes("shell-advanced", || gui.view());

        // 高级模式的就绪状态：上游的列表页换了主题和字体之后也要站得住
        let _ = gui.update(Message::AppsAction(AppsMessage::ApplyFilters(vec![
            example_packages(),
        ])));
        gui.apps_view.loading_state = ListLoadingState::Ready;
        gui.apps_view.selected_user = Some(User::default());
        both_themes("shell-advanced-ready", || gui.view());

        let _ = gui.update(Message::SettingsPressed);
        both_themes("shell-settings", || gui.view());
        let _ = gui.update(Message::AboutPressed);
        both_themes("shell-about", || gui.view());
    }

    /// 带着手机的简易模式外壳（侧栏里显示已连接）
    fn connected_simple_mode() -> CypGui {
        CypGui {
            devices_list: vec![phone()],
            selected_device: Some(phone()),
            ..CypGui::default()
        }
    }

    /// 简易模式的每一屏连同侧栏一起再截一轮：步骤高亮的位置、擦痕、弹窗盖住整个窗口，
    /// 这些只有在外壳里才看得出来
    #[test]
    fn simple_mode_screens_render_with_sidebar() {
        use crate::views::elder::tests::reviewed_at_review;

        let mut gui = connected_simple_mode();
        gui.elder_view = reviewed_at_review();
        both_themes("shell-review", || gui.view());
        at_min_size("shell-review", || gui.view());
    }

    /// README 里的截图：和真实窗口一样的外壳（侧栏 + 页面），内容是演示数据
    /// （`views::elder::tests::demo_*`：体检走真管线，「手机上装了什么」是编的）。
    /// 设 `CYP_UI_SNAPSHOTS=1` 时落在 `target/ui-snapshots/readme-*.png`，
    /// 挑出来放进 `resources/screenshots/`。平时只渲染、断言不是空白，不落盘
    #[test]
    fn readme_screenshots_render() {
        use crate::snapshot::{WINDOW, shot, snapshot_scale};
        use crate::views::elder::Step;
        use crate::views::elder::tests::{demo_at, demo_checking, demo_confirm};
        use iced::time::Instant;
        use std::time::Duration;

        /// 浅色、正式窗口尺寸。`after` 是把时钟拨到截图开始后的第几毫秒（等动效走完）
        fn frame(name: &str, gui: &CypGui, start: Instant, after: u64) {
            motion::with_clock(start + Duration::from_millis(after), || {
                let image = shot(gui.view(), Theme::Light, WINDOW, snapshot_scale());
                let colors = image.distinct_colors();
                assert!(
                    colors > 64,
                    "{name}：几乎是空白的，只画出了 {colors} 种颜色"
                );
                image.save(name);
            });
        }

        let start = Instant::now();
        let mut gui = connected_simple_mode();
        frame("readme-01-connect", &gui, start, 0);

        // 读应用名称读到一半：占位条呼吸到明暗之间。
        // 演示视图在固定时钟里构造：进度补间从 `start` 起算，600 ms 后截图时已经走到 37%
        gui.elder_view = motion::with_clock(start, demo_checking);
        frame("readme-02-checkup", &gui, start, 600);

        gui.elder_view = demo_at(Step::Review);
        frame("readme-03-review", &gui, start, 0);

        // 卸载前的二次确认
        gui.elder_view = demo_confirm();
        frame("readme-03b-confirm", &gui, start, 0);

        gui.elder_view = demo_at(Step::Harden);
        frame("readme-04-harden", &gui, start, 0);

        gui.elder_view = demo_at(Step::Report);
        frame("readme-05-report", &gui, start, 0);
    }

    /// 主色的三个候选：同一屏（侧栏 + 确认清理）各渲染一张，给人挑。
    /// 设 `CYP_UI_SNAPSHOTS=1` 时落在 `target/ui-snapshots/accent-*.png`
    #[test]
    fn accent_variants_render() {
        use crate::snapshot::{WINDOW, shot, snapshot_scale};
        use crate::theme::{accent_variants, with_tokens};
        use crate::views::elder::tests::reviewed_at_review;

        let mut gui = connected_simple_mode();
        gui.elder_view = reviewed_at_review();
        for (name, tokens) in accent_variants() {
            with_tokens(tokens, || {
                let image = shot(gui.view(), Theme::Light, WINDOW, snapshot_scale());
                let colors = image.distinct_colors();
                assert!(
                    colors > 64,
                    "{name}：几乎是空白的，只画出了 {colors} 种颜色"
                );
                image.save(name);
            });
        }
    }

    /// 动效的中间帧（浅色）：换页、勾选、弹窗、忙碌循环、完成页各拍几帧。
    /// 设 `CYP_UI_SNAPSHOTS=1` 时落在 `target/ui-snapshots/motion-*.png`，
    /// 逐帧看有没有错位、闪白、裁剪过头。无头截图拍不出「顺不顺」，这里只看单帧站不站得住
    #[test]
    fn motion_filmstrip_renders() {
        use crate::snapshot::{WINDOW, shot, snapshot_scale};
        use crate::views::elder::Step;
        use crate::views::elder::tests::{
            busy_reading, busy_wiping, confirm_opened, first_row_toggled, moved_to,
        };
        use iced::time::Instant;
        use std::time::Duration;

        /// 所有动作都发生在同一刻；每一帧把时钟拨到动作之后的第 `after` 毫秒再画
        fn frame(gui: &CypGui, start: Instant, name: &str, after: u64) {
            motion::with_clock(start + Duration::from_millis(after), || {
                let image = shot(gui.view(), Theme::Light, WINDOW, snapshot_scale());
                let colors = image.distinct_colors();
                assert!(
                    colors > 64,
                    "{name}：几乎是空白的，只画出了 {colors} 种颜色"
                );
                image.save(name);
            });
        }

        let start = Instant::now();
        motion::with_clock(start, || {
            let mut gui = connected_simple_mode();

            // 换页：确认清理 → 加固
            gui.elder_view = moved_to(Step::Harden);
            frame(&gui, start, "motion-enter-000", 0);
            frame(&gui, start, "motion-enter-100", 100);
            frame(&gui, start, "motion-enter-220", 220);

            // 勾选：勾选框弹到最高点的那一帧
            gui.elder_view = first_row_toggled();
            frame(&gui, start, "motion-toggle-090", 90);

            // 忙碌：擦痕亮点从左滑到右、占位条呼吸到最亮
            gui.elder_view = busy_wiping();
            frame(&gui, start, "motion-sweep-000", 0);
            frame(&gui, start, "motion-sweep-700", 700);
            gui.elder_view = busy_reading();
            frame(&gui, start, "motion-breath-550", 550);
            frame(&gui, start, "motion-breath-1100", 1100);

            // 完成页：对勾弹出 → 星光 → 亮带扫过
            gui.elder_view = moved_to(Step::Report);
            frame(&gui, start, "motion-report-080", 80);
            frame(&gui, start, "motion-report-200", 200);
            frame(&gui, start, "motion-report-330", 330);
            frame(&gui, start, "motion-report-420", 420);
            frame(&gui, start, "motion-report-640", 640);

            // 弹窗：淡入
            gui.elder_view = confirm_opened();
            frame(&gui, start, "motion-dialog-000", 0);
            frame(&gui, start, "motion-dialog-090", 90);
            frame(&gui, start, "motion-dialog-180", 180);
        });
    }

    /// 高级模式列表页的几行示例包（只用来画界面，不代表这些包该不该删）
    fn example_packages() -> Vec<PackageRow> {
        use cyp_core::uad_lists::{PackageState, Removal, UadList};

        [
            (
                "com.miui.analytics",
                "系统分析服务",
                UadList::Oem,
                Removal::Recommended,
                PackageState::Enabled,
            ),
            (
                "com.miui.systemAdSolution",
                "系统广告组件",
                UadList::Oem,
                Removal::Recommended,
                PackageState::Enabled,
            ),
            (
                "com.google.android.youtube",
                "视频应用",
                UadList::Google,
                Removal::Advanced,
                PackageState::Enabled,
            ),
            (
                "com.qualcomm.qti.services.secureui",
                "安全显示服务",
                UadList::Unlisted,
                Removal::Unlisted,
                PackageState::Enabled,
            ),
            (
                "com.facebook.appmanager",
                "后台应用更新器",
                UadList::Misc,
                Removal::Recommended,
                PackageState::Uninstalled,
            ),
            (
                "com.android.localtransport",
                "系统传输服务",
                UadList::Aosp,
                Removal::Expert,
                PackageState::Disabled,
            ),
        ]
        .into_iter()
        .map(|(name, description, list, removal, state)| PackageRow {
            name: name.to_string(),
            description: description.to_string(),
            removal,
            state,
            list,
            selected: false,
            current: false,
        })
        .collect()
    }
}

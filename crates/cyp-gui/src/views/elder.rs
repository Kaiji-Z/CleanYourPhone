//! 简易模式：给子女一次性的「体检 → 确认 → 清理 → 加固 → 报告」流程。
//!
//! 五个步骤列在左侧栏里（[`crate::widgets::sidebar`]），每一屏只有一个实心主按钮，
//! 告诉用户下一步点哪；主区顶部有一条「擦痕」进度线：
//! - **连接**：手机连上没有；按品牌给出打开 USB 调试的步骤
//! - **体检**：读应用名称、对照规则库，显示进度
//! - **确认**：按「建议处理 / 需要你确认 / 提醒」分组列出发现项，整行可点选；
//!   含卸载时先弹窗二次确认
//! - **加固**：可勾选的自动加固 + 这台品牌的手动清单
//! - **完成**：保存可打印的报告
//!
//! 长时间的操作（读应用名、体检、执行清理）在后台线程上跑，进度经共享状态
//! 轮询刷新；安全护栏全部在核心层（[`cyp_core::cyp`]），界面只是如实展示。

use crate::motion;
use crate::style;
use crate::theme::{Theme, Tone, font_size as fs, layout, radius, spacing as sp};
use crate::widgets::icon::{self, Icon};
use crate::widgets::kit::{self, Kit};
use crate::widgets::text;
use cyp_core::adb::ACommand;
use cyp_core::cyp::apkmeta;
use cyp_core::cyp::appinfo;
use cyp_core::cyp::checkup::{self, CheckupResult, Finding, Severity};
use cyp_core::cyp::fixup::{self, AppliedAction, ExecutionReport};
use cyp_core::cyp::gkd;
use cyp_core::cyp::hardening::{self, HardeningItem, ManualStep, VendorGuide};
use cyp_core::cyp::plan::{Action, CleanPlan, PlanOptions, Tier};
use cyp_core::cyp::report::Report;
use cyp_core::cyp::rules;
use iced::time::Instant;
use iced::widget::{Space, button, column, container, row, scrollable, stack};
use iced::{Alignment, Element, Length, Renderer, Task};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

/// 流程的一步。声明顺序就是先后顺序
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Step {
    #[default]
    Connect,
    Checkup,
    Review,
    Harden,
    Report,
}

/// 侧栏里五个步骤的名字
pub(crate) const STEPS: [(&str, Step); 5] = [
    ("连接手机", Step::Connect),
    ("体检", Step::Checkup),
    ("确认清理", Step::Review),
    ("加固", Step::Harden),
    ("完成", Step::Report),
];

/// 卸载确认弹窗里最多列几个应用名，多出来的折叠成「等一共 N 个」
const CONFIRM_LIST_MAX: usize = 6;

/// 正在后台跑的工作
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Job {
    Labels,
    Checkup,
    Fix,
    Harden,
    GkdSetup,
}

/// 后台进度的共享快照：`(百分比, 一句话)`；`None` 表示还没开始
type SharedProgress = Arc<Mutex<Option<(u8, String)>>>;

fn set_progress(shared: &SharedProgress, percent: u8, message: &str) {
    *shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((percent, message.to_string()));
}

/// 一条做完的加固
#[derive(Debug, Clone)]
struct DoneItem {
    id: String,
    title: String,
    ok: bool,
}

/// GKD 的官方下载页
const GKD_RELEASES_URL: &str = "https://github.com/gkd-kit/gkd/releases";
/// 内置的保守订阅（`data/gkd/cyp-elder.json5`）：只关打扰弹窗，不做开屏广告跳过。
/// 说明见 `docs/gkd.md` 与 AGENTS.md 红线 7。
const GKD_SUBSCRIPTION: &str = include_str!("../../../../data/gkd/cyp-elder.json5");

/// 品牌选择的先后：常见的国产品牌排前面，通用清单垫底
const BRAND_ORDER: [&str; 8] = [
    "xiaomi", "huawei", "honor", "oppo", "vivo", "samsung", "meizu", "generic",
];

/// 连接页的品牌选项：`manual_tasks.json` 的键 + 短标签
static BRANDS: LazyLock<Vec<(String, String)>> = LazyLock::new(|| {
    let rules = rules::rules();
    let mut brands: Vec<(String, String)> = rules
        .tasks
        .vendors
        .iter()
        .map(|(key, tasks)| (key.clone(), tasks.label.clone()))
        .collect();
    if let Some(generic) = &rules.tasks.generic {
        brands.push(("generic".to_string(), generic.label.clone()));
    }
    brands.sort_by_key(|(key, _)| {
        BRAND_ORDER
            .iter()
            .position(|known| known == key)
            .unwrap_or(BRAND_ORDER.len())
    });
    brands
        .into_iter()
        .map(|(key, label)| {
            let short = if key == "generic" {
                "其它 / 不确定".to_string()
            } else {
                short_label(&label)
            };
            (key, short)
        })
        .collect()
});

/// 「小米 / 红米（MIUI、澎湃 OS）」→「小米 / 红米」
fn short_label(label: &str) -> String {
    label
        .split(['（', '('])
        .next()
        .unwrap_or(label)
        .trim()
        .to_string()
}

/// 简易模式视图的全部状态
#[derive(Default)]
pub struct Elder {
    step: Step,
    /// `Some(job)` 表示有后台工作在跑；`Tick` 订阅依赖它
    running: Option<Job>,
    progress: SharedProgress,
    progress_cache: (u8, String),
    checkup: Option<CheckupResult>,
    /// 这一轮体检对应的设备序列号。体检结果只能用到同一台手机上：
    /// 中途换了手机，旧结果不能拿去清理新连上的那台
    device: Option<String>,
    labels: HashMap<String, String>,
    /// `finding.id → 是否勾选`
    selected: HashMap<String, bool>,
    /// 等用户在弹窗里确认卸载
    confirm_fix: bool,
    execution: Option<ExecutionReport>,
    harden_done: Vec<DoneItem>,
    harden_pick: HashMap<String, bool>,
    /// GKD 订阅导出的结果提示：`(色调, 标题, 说明)`
    gkd_note: Option<(Tone, String, String)>,
    report_path: Option<String>,
    /// 连接页选的手机牌子（`manual_tasks.json` 的键）；`None` = 跟着体检结果自动判断
    brand: Option<String>,
    /// USB 调试步骤是否展开；`None` = 没连上手机时展开、连上以后收起
    usb_help: Option<bool>,
    /// 刚刚在手机上打开的设置页（命令原文），用来在步骤卡片上给出反馈
    opened_setting: Option<String>,
    /// `(标题, 怎么办)`
    error: Option<(String, String)>,

    // ---- 动效状态（规则见 `crate::motion`）
    /// 换页：新页面从下方落位、标题淡入
    enter: motion::Pulse,
    /// 侧栏里当前步骤的高亮块滑到第几行
    indicator: motion::Tween<{ motion::duration::SLIDE }>,
    /// 进度百分比平滑地追上后台报的数
    percent: motion::Tween<{ motion::duration::TWEEN }>,
    /// 弹窗的进场 / 退场
    dialog: motion::Tween<{ motion::duration::OVERLAY }>,
    /// 弹窗正在退场：淡完了才真正拿掉
    dialog_closing: bool,
    /// 勾选时的「弹一下」：`发现项 / 加固项的 id → 脉冲`
    pops: HashMap<String, motion::Pulse>,
    /// 三个体检阶段、五个步骤各自刚完成时的「弹一下」
    stage_pops: [motion::Pulse; 3],
    step_pops: [motion::Pulse; 5],
    /// 上一次看到的三个阶段状态，用来发现「刚做完」
    stages: [StepState; 3],
    /// 完成页的对勾、星光、亮带共用一个脉冲，靠延迟排出先后
    hero: motion::Pulse,
    /// 后台工作期间的循环：读应用名时占位条的呼吸、擦痕亮点的滑动
    wipe_loop: motion::Cycle,
}

/// 简易模式的消息
#[derive(Debug, Clone)]
pub enum Message {
    /// 连接页：开始体检
    StartCheckup,
    /// 后台进度轮询
    Tick,
    /// 外壳在有动画进行时每 16 ms 发一次：驱动重绘
    Frame,
    LabelsReady(Result<HashMap<String, String>, String>),
    CheckupDone(Box<CheckupResult>),
    /// 确认页：勾选某个发现项
    ToggleFinding(String, bool),
    /// 开始清理。勾选里有卸载时先弹窗确认
    StartFix,
    /// 确认弹窗：返回检查
    CancelFix,
    /// 确认弹窗：确认卸载并开始
    ConfirmFix,
    /// 什么都不清理，直接看加固建议
    SkipFix,
    FixDone(Box<Result<ExecutionReport, String>>),
    /// 加固页：勾选某个自动加固项
    ToggleHarden(String, bool),
    HardenDone(Box<Vec<(HardeningItem, bool)>>),
    /// 完成加固并生成报告（勾了自动加固就先执行）
    GoReport,
    /// 报告页：回到加固步骤
    BackToHarden,
    /// 保存报告
    SaveReport,
    SavedReport(Result<String, String>),
    /// 报告已保存后，打开它所在的文件夹
    OpenReportFolder,
    /// 加固页：把内置 GKD 订阅导出成文件（弹保存对话框）
    ExportGkd,
    /// 订阅文件写盘结果
    GkdExported(Result<String, String>),
    /// 加固页：一键装 GKD 并导入订阅（装 APK → 授权 → 开无障碍 → 导订阅）
    InstallGkd,
    /// 一键安装的完整结果（含每一步的执行清单）
    GkdSetupDone(Box<Result<gkd::SetupReport, String>>),
    /// 加固页：打开 GKD 官方下载页（系统浏览器）
    OpenGkdDownload,
    /// 连接页：选手机牌子
    PickBrand(String),
    /// 连接页：展开 / 收起 USB 调试步骤
    ToggleUsbHelp,
    /// 在手机上打开某个设置页（参数是规则库里的 adb 命令）
    OpenSetting(String),
    SettingOpened {
        command: String,
        result: Result<(), String>,
    },
    /// 请外壳重新找一次手机
    Refresh,
    DismissError,
    /// 回到连接页，重新来一轮
    Restart,
}

#[allow(
    clippy::too_many_lines,
    reason = "五个步骤的更新与视图各占一段，拆到别的文件反而要暴露内部状态"
)]
impl Elder {
    /// 有后台工作时启用 `Tick` 订阅
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.running.is_some()
    }

    /// 更新。`serial` 是当前选中设备的序列号，`user` 是要操作的用户
    pub fn update(&mut self, serial: &str, user: Option<u16>, msg: Message) -> Task<Message> {
        match msg {
            Message::StartCheckup | Message::LabelsReady(_) => self.update_scan(serial, user, msg),
            Message::CheckupDone(_)
            | Message::ToggleFinding(_, _)
            | Message::StartFix
            | Message::CancelFix
            | Message::ConfirmFix
            | Message::SkipFix
            | Message::FixDone(_) => self.update_fix(serial, user, msg),
            Message::ToggleHarden(_, _)
            | Message::HardenDone(_)
            | Message::GoReport
            | Message::BackToHarden
            | Message::InstallGkd
            | Message::GkdSetupDone(_) => self.update_harden(serial, msg),
            Message::OpenSetting(command) => open_setting(serial, command),
            // 步骤默认「没连上手机时展开」，所以要知道现在连没连上
            Message::ToggleUsbHelp => {
                let expanded = self.usb_help.unwrap_or(serial.is_empty());
                self.usb_help = Some(!expanded);
                Task::none()
            }
            Message::SettingOpened { command, result } => {
                match result {
                    Ok(()) => self.opened_setting = Some(command),
                    Err(e) => self.fail(
                        "没能打开手机上的设置页",
                        format!("{e}。可以按卡片里写的路径，在手机上手动找到它。"),
                    ),
                }
                Task::none()
            }
            // 外壳（`gui.rs`）会拦下 `Refresh` 去重新找手机；走到这里说明没有外壳
            Message::Refresh => Task::none(),
            // 外壳在有动画进行时每 16 ms 发一次：让界面重画，顺带收掉走完的动画
            Message::Frame => {
                self.settle();
                Task::none()
            }
            rest => self.update_misc(rest),
        }
    }

    fn fail(&mut self, title: &str, recovery: impl Into<String>) {
        self.error = Some((title.to_string(), recovery.into()));
    }

    /// 当前连着的是不是这一轮体检的那台手机
    fn is_same_device(&self, serial: &str) -> bool {
        !serial.is_empty() && self.device.as_deref() == Some(serial)
    }

    /// 屏幕上这一轮的体检结果不属于现在连着的手机（换了别的手机，或已经断开）
    fn belongs_to_another_phone(&self, serial: &str) -> bool {
        self.checkup.is_some() && !self.is_same_device(serial)
    }

    /// 体检结果和当前连着的手机对不上：不能拿它来清理或加固
    fn not_this_phone(&mut self) {
        self.fail(
            "这台手机不能按屏幕上的结果处理",
            "屏幕上的体检结果对应的是另一台手机（或手机已断开连接）。请只连着要清理的那一台，点「再给一台手机体检」重新开始。",
        );
    }

    /// 体检过程中手机断开或换了另一台：回到连接页，旧结果作废——
    /// 应用名、体检结果都是按当时那台手机读的，接着往下跑就会张冠李戴
    fn device_changed(&mut self) {
        self.set_running(None);
        self.progress_cache = (0, String::new());
        self.goto(Step::Connect);
        self.checkup = None;
        self.selected.clear();
        self.close_dialog();
        self.device = None;
        self.fail(
            "体检途中手机断开或换了手机",
            "体检结果是按当时连着的那台手机做的，不能用到另一台上。请只连着要清理的那一台，再重新点「开始体检」。",
        );
    }

    /// 连接与体检阶段：读应用名、跑体检
    fn update_scan(&mut self, serial: &str, user: Option<u16>, msg: Message) -> Task<Message> {
        match msg {
            Message::StartCheckup => {
                if serial.is_empty() {
                    self.fail(
                        "还没检测到手机",
                        "请先用数据线连上手机并打开 USB 调试，连上以后再点「开始体检」。",
                    );
                    return Task::none();
                }
                self.error = None;
                self.device = Some(serial.to_string());
                self.goto(Step::Checkup);
                self.set_running(Some(Job::Labels));
                self.progress = Arc::new(Mutex::new(None));
                self.progress_cache = (0, "正在读取应用列表…".to_string());
                let progress = self.progress.clone();
                let serial = serial.to_string();
                // adb 子进程调用是同步阻塞的：包进 smol::unblock，别占住 iced 的
                // 异步线程（否则 Tick 等订阅也被卡住，界面整个冻结）
                Task::perform(
                    smol::unblock(move || {
                        // 应用显示名按“包名 + APK 路径”缓存在磁盘上，第二次体检秒回
                        let packages = appinfo::list_third_party(&serial, user).unwrap_or_default();
                        let apks: Vec<apkmeta::ApkRef> = packages
                            .into_iter()
                            .filter_map(|entry| {
                                entry.apk_path.map(|apk_path| apkmeta::ApkRef {
                                    package: entry.package,
                                    apk_path,
                                })
                            })
                            .collect();
                        let labels = apkmeta::read_labels(&serial, apks, &|done, total| {
                            set_progress(
                                &progress,
                                u8::try_from((done * 50 / total.max(1)).min(50)).unwrap_or(50),
                                &format!("正在读取应用名称 {done}/{total}…"),
                            );
                        });
                        Ok::<_, String>(labels)
                    }),
                    Message::LabelsReady,
                )
            }
            // 读应用名期间换了手机：读出来的是上一台的，不能接着体检
            Message::LabelsReady(_) if !self.is_same_device(serial) => {
                self.device_changed();
                Task::none()
            }
            Message::LabelsReady(Ok(labels)) => {
                self.labels = labels;
                self.set_running(Some(Job::Checkup));
                self.progress_cache = (55, "正在对照规则库检查…".to_string());
                let progress = self.progress.clone();
                let serial = serial.to_string();
                let label_map = self.labels.clone();
                Task::perform(
                    smol::unblock(move || {
                        let result =
                            checkup::run_with_progress(&serial, user, &label_map, &|p, m| {
                                // p 可能到 100，u8 直接乘 50 会溢出（debug 下 panic）
                                let percent = u8::try_from(50 + u16::from(p) * 50 / 100)
                                    .unwrap_or(99)
                                    .min(99);
                                set_progress(&progress, percent, m);
                            });
                        Box::new(result)
                    }),
                    Message::CheckupDone,
                )
            }
            Message::LabelsReady(Err(e)) => {
                self.set_running(None);
                self.goto(Step::Connect);
                self.fail(
                    "没能读出手机上的应用名称",
                    format!(
                        "{e}。请拔掉数据线重新插一次，确认手机上已经点了「允许 USB 调试」，再重新体检。"
                    ),
                );
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// 清理阶段：勾选、确认、构建计划、执行
    fn update_fix(&mut self, serial: &str, user: Option<u16>, msg: Message) -> Task<Message> {
        match msg {
            // 体检完成前换了手机：结果属于上一台，作废
            Message::CheckupDone(_) if !self.is_same_device(serial) => {
                self.device_changed();
                Task::none()
            }
            Message::CheckupDone(result) => {
                self.set_running(None);
                self.progress_cache = (100, "体检完成".to_string());
                let checkup = *result;
                // A 档默认勾选；其余不勾
                self.selected = checkup
                    .findings
                    .iter()
                    .map(|finding| {
                        let pre = finding.tier == Tier::A
                            && !matches!(finding.suggested, Action::Review(_));
                        (finding.id.clone(), pre)
                    })
                    .collect();
                self.goto(Step::Review);
                self.checkup = Some(checkup);
                Task::none()
            }
            Message::ToggleFinding(id, on) => {
                self.selected.insert(id.clone(), on);
                self.pop(&id);
                Task::none()
            }
            // 屏幕上的体检结果不是这台手机的（体检完后换了手机或已断开）。
            // 要赶在弹「确认卸载」之前拦下：那是另一台手机上的应用
            Message::StartFix | Message::ConfirmFix if self.belongs_to_another_phone(serial) => {
                self.close_dialog();
                self.not_this_phone();
                Task::none()
            }
            Message::StartFix => {
                // 红线 3：第三方应用卸载前必须明确列出并确认
                if self
                    .picked()
                    .iter()
                    .any(|finding| matches!(finding.suggested, Action::Uninstall(_)))
                {
                    self.open_dialog();
                    return Task::none();
                }
                self.begin_fix(serial, user)
            }
            Message::CancelFix => {
                self.close_dialog();
                Task::none()
            }
            Message::ConfirmFix => self.begin_fix(serial, user),
            Message::SkipFix => {
                self.execution = None;
                self.init_harden();
                self.goto(Step::Harden);
                Task::none()
            }
            Message::FixDone(result) => {
                self.set_running(None);
                self.progress_cache = (100, "清理完成".to_string());
                match *result {
                    Ok(report) => self.execution = Some(report),
                    // `fixup::execute` 只在「还没动手机」的时候才会失败：计划撞上保护名单，或者快照没拍成
                    Err(e) => self.fail(
                        "清理没有执行，手机没有被改动",
                        format!("{e}。可以回到第一步重新体检。"),
                    ),
                }
                self.init_harden();
                self.goto(Step::Harden);
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// 真正开始清理（快照由核心层强制先拍）
    fn begin_fix(&mut self, serial: &str, user: Option<u16>) -> Task<Message> {
        self.close_dialog();
        // 同一时间只允许一个任务碰手机：GKD 安装进行中点清理、或同一帧内
        // 连点两次确认，都会让两批 adb 命令并发打向同一台手机（两次快照、
        // 两次 pm 命令），先完成的那个还会把界面切走、让后一个的结果没人接。
        // serial 为空同样拦下：adb 对空 serial 会挑「当时连着的任意一台」
        if self.running.is_some() || serial.is_empty() {
            return Task::none();
        }
        // 上面 `StartFix` / `ConfirmFix` 已经拦过一道，这里是兜底
        if self.belongs_to_another_phone(serial) {
            self.not_this_phone();
            return Task::none();
        }
        let Some(checkup) = &self.checkup else {
            return Task::none();
        };
        let picked = self.picked();
        if picked.is_empty() {
            return self.update(serial, user, Message::SkipFix);
        }
        let settings_backup = checkup.settings_backup.clone();
        self.set_running(Some(Job::Fix));
        self.progress_cache = (0, "正在清理，先保存一份快照…".to_string());
        let serial = serial.to_string();
        let plan = CleanPlan::build(
            &serial,
            &picked,
            PlanOptions {
                standard: true, // 用户明确勾选的 B 档项也要执行
                user,
            },
            settings_backup,
        );
        Task::perform(
            smol::unblock(move || Box::new(fixup::execute(&serial, &plan, false))),
            Message::FixDone,
        )
    }

    /// 加固阶段：勾选、执行自动加固、进入报告
    fn update_harden(&mut self, serial: &str, msg: Message) -> Task<Message> {
        match msg {
            Message::ToggleHarden(id, on) => {
                self.harden_pick.insert(id.clone(), on);
                self.pop(&id);
                Task::none()
            }
            // 一个按钮把「执行勾选的加固」和「生成报告」连起来：
            // 用户不会勾了加固却忘了执行
            Message::GoReport => {
                // 与 begin_fix / InstallGkd 同一道守卫：GKD 一键安装要跑几十秒，
                // 这期间页脚按钮要是还能点，加固命令就会和安装流程并发
                if self.running.is_some() || serial.is_empty() {
                    return Task::none();
                }
                let picks: Vec<HardeningItem> = hardening::auto_items()
                    .into_iter()
                    .filter(|item| self.harden_pick.get(&item.id).copied().unwrap_or(false))
                    .collect();
                if picks.is_empty() {
                    self.goto(Step::Report);
                    return Task::none();
                }
                // 勾选的加固项来自这台手机的体检流程，不能执行到中途换上的另一台上
                if self.belongs_to_another_phone(serial) {
                    self.not_this_phone();
                    return Task::none();
                }
                self.set_running(Some(Job::Harden));
                self.progress_cache = (0, "正在执行勾选的加固…".to_string());
                let serial = serial.to_string();
                Task::perform(
                    smol::unblock(move || {
                        let mut results = Vec::new();
                        for item in picks {
                            let mut ok = true;
                            for command in &item.commands {
                                if ACommand::new().shell(&serial).raw(command).is_err() {
                                    ok = false;
                                }
                            }
                            results.push((item, ok));
                        }
                        Box::new(results)
                    }),
                    Message::HardenDone,
                )
            }
            Message::HardenDone(results) => {
                self.set_running(None);
                self.progress_cache = (100, "加固完成".to_string());
                for (item, ok) in *results {
                    self.harden_pick.insert(item.id.clone(), false);
                    self.harden_done.push(DoneItem {
                        id: item.id,
                        title: item.title,
                        ok,
                    });
                }
                self.goto(Step::Report);
                Task::none()
            }
            Message::InstallGkd => {
                if self.running.is_some() || serial.is_empty() {
                    return Task::none();
                }
                self.set_running(Some(Job::GkdSetup));
                self.gkd_note = None;
                self.progress_cache = (0, "准备安装 GKD…".to_string());
                let serial = serial.to_string();
                let progress = self.progress.clone();
                Task::perform(
                    smol::unblock(move || {
                        // 装 APK / 授权 / 开无障碍 / 界面自动化导订阅，全是同步 adb 调用
                        let report = gkd::setup(&serial, false, &|p, m| {
                            set_progress(&progress, p, m);
                        });
                        Box::new(report)
                    }),
                    Message::GkdSetupDone,
                )
            }
            Message::GkdSetupDone(result) => {
                self.set_running(None);
                match *result {
                    Ok(report) => {
                        self.progress_cache = (100, "GKD 配置完成".to_string());
                        let failed: Vec<String> = report
                            .steps
                            .iter()
                            .filter(|step| !step.ok)
                            .map(|step| {
                                if step.detail.is_empty() {
                                    step.title.clone()
                                } else {
                                    format!("{}：{}", step.title, step.detail)
                                }
                            })
                            .collect();
                        if failed.is_empty() {
                            self.gkd_note = Some((
                                Tone::Success,
                                "GKD 已装好，订阅已导入".to_string(),
                                concat!(
                                    "手机上的 GKD 会自动点掉「去评分」「开启通知」这类打扰弹窗。",
                                    "可以在手机上打开 GKD 看一眼。"
                                )
                                .to_string(),
                            ));
                        } else {
                            self.gkd_note = Some((
                                Tone::Warning,
                                "GKD 装好了，但有几步没完成".to_string(),
                                format!(
                                    "{}。这几步可以按上面的说明手动补，不影响已完成的步骤。",
                                    failed.join("；")
                                ),
                            ));
                        }
                    }
                    Err(e) => {
                        self.progress_cache = (0, String::new());
                        self.gkd_note = Some((
                            Tone::Danger,
                            "GKD 没装好".to_string(),
                            format!("{e}。处理完再点一次「一键安装」。"),
                        ));
                    }
                }
                Task::none()
            }
            Message::BackToHarden => {
                self.goto(Step::Harden);
                self.report_path = None;
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// 报告、GKD 与进度轮询
    fn update_misc(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::SaveReport => {
                let Some(checkup) = &self.checkup else {
                    return Task::none();
                };
                let guide = self.guide();
                let report = Report::new(checkup, self.execution.as_ref(), Some(&guide));
                let dir = std::path::PathBuf::from("cyp-report");
                Task::perform(
                    smol::unblock(move || {
                        report.save(&dir).map(|(_, md)| md.display().to_string())
                    }),
                    Message::SavedReport,
                )
            }
            Message::SavedReport(Ok(path)) => {
                self.report_path = Some(path);
                Task::none()
            }
            Message::SavedReport(Err(e)) => {
                self.fail(
                    "报告没有保存成功",
                    format!("{e}。可以再点一次重试；还是不行的话，把这一页拍照留底。"),
                );
                Task::none()
            }
            Message::OpenReportFolder => {
                if let Some(path) = &self.report_path {
                    let folder = std::path::Path::new(path)
                        .parent()
                        .filter(|parent| !parent.as_os_str().is_empty())
                        .map_or_else(
                            || std::path::PathBuf::from(path),
                            std::path::Path::to_path_buf,
                        );
                    cyp_core::utils::open_url(folder);
                }
                Task::none()
            }
            Message::ExportGkd => Task::perform(
                async {
                    match rfd::AsyncFileDialog::new()
                        .set_title("保存 GKD 订阅文件")
                        .set_file_name("cyp-elder.json5")
                        .save_file()
                        .await
                    {
                        Some(handle) => {
                            let path = handle.path().to_path_buf();
                            std::fs::write(&path, GKD_SUBSCRIPTION)
                                .map(|()| path.display().to_string())
                                .map_err(|e| format!("{}：{e}", path.display()))
                        }
                        None => Err(String::from("已取消")),
                    }
                },
                Message::GkdExported,
            ),
            Message::GkdExported(Ok(path)) => {
                self.gkd_note = Some((
                    Tone::Success,
                    "订阅文件已保存".to_string(),
                    format!("把它传到老人手机上，在 GKD 的「订阅」设置里导入。文件在：{path}"),
                ));
                Task::none()
            }
            Message::GkdExported(Err(e)) => {
                if e != "已取消" {
                    self.gkd_note = Some((
                        Tone::Danger,
                        "订阅文件没有保存成功".to_string(),
                        format!("{e}。可以换一个位置再试。"),
                    ));
                }
                Task::none()
            }
            Message::OpenGkdDownload => {
                cyp_core::utils::open_url(std::path::PathBuf::from(GKD_RELEASES_URL));
                Task::none()
            }
            Message::PickBrand(key) => {
                self.brand = Some(key);
                self.usb_help = Some(true);
                Task::none()
            }
            Message::DismissError => {
                self.error = None;
                Task::none()
            }
            Message::Restart => {
                self.goto(Step::Connect);
                self.checkup = None;
                self.device = None;
                self.execution = None;
                self.selected.clear();
                self.close_dialog();
                self.harden_done.clear();
                self.harden_pick.clear();
                self.pops.clear();
                self.gkd_note = None;
                self.report_path = None;
                self.brand = None;
                self.usb_help = None;
                self.opened_setting = None;
                self.error = None;
                Task::none()
            }
            // 进度轮询：把共享快照拷进本视图缓存，再让进度平滑地追上去
            Message::Tick => {
                if let Some(snapshot) = self
                    .progress
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref()
                {
                    self.progress_cache = snapshot.clone();
                }
                self.sync_progress();
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// 进入加固页前的准备：自动加固项默认勾选「推荐的」
    fn init_harden(&mut self) {
        self.harden_pick = hardening::auto_items()
            .into_iter()
            .map(|item| (item.id.clone(), item.recommended))
            .collect();
        self.harden_done.clear();
    }

    /// 当前勾选要处理的发现项
    fn picked(&self) -> Vec<Finding> {
        self.checkup.as_ref().map_or_else(Vec::new, |checkup| {
            checkup
                .findings
                .iter()
                .filter(|finding| self.selected.get(&finding.id).copied().unwrap_or(false))
                .cloned()
                .collect()
        })
    }

    /// 这次该用哪个品牌的指引：用户选的优先，其次是体检识别出的品牌
    fn guide(&self) -> VendorGuide {
        let key = self
            .brand
            .as_deref()
            .or_else(|| {
                self.checkup
                    .as_ref()
                    .map(|checkup| checkup.device.vendor.key())
            })
            .unwrap_or("generic");
        hardening::vendor_guide(key)
    }

    /// 现在停在流程的哪一步（侧栏用）
    #[must_use]
    pub fn step(&self) -> Step {
        self.step
    }

    /// 切到某一步。流程里所有换步骤的地方都从这里走，所以动效不会漏：
    /// 新页面落位、侧栏高亮滑过去、刚做完的步骤弹一下、完成页入场
    fn goto(&mut self, step: Step) {
        let now = motion::now();
        let previous = self.step;
        self.step = step;
        self.enter.fire(now);
        self.indicator.go(row_of(step), now);
        for (index, (_, each)) in STEPS.iter().enumerate() {
            // 这一步是刚刚才做完的：上一刻还没做完，现在排在当前步骤前面
            if *each >= previous && *each < step {
                self.step_pops[index].fire(now);
            }
        }
        if step == Step::Report {
            self.hero.fire(now);
        }
    }

    /// 弹出卸载确认
    fn open_dialog(&mut self) {
        self.confirm_fix = true;
        self.dialog_closing = false;
        self.dialog.go(1.0, motion::now());
    }

    /// 收起卸载确认：先淡出，淡完了才真正拿掉
    fn close_dialog(&mut self) {
        self.confirm_fix = false;
        if self.dialog.target() > 0.0 {
            self.dialog_closing = true;
            self.dialog.go(0.0, motion::now());
        }
        self.settle();
    }

    /// 勾选了某一项：勾选框弹一下、行底色渐变
    fn pop(&mut self, id: &str) {
        self.pops
            .entry(id.to_string())
            .or_default()
            .fire(motion::now());
    }

    /// 后台报了新的进度：百分比平滑地追上去；某个阶段刚做完，对勾就弹一下
    fn sync_progress(&mut self) {
        let now = motion::now();
        let (percent, _) = self.progress_cache;
        self.percent.go(f32::from(percent), now);
        for (index, (start, done)) in STAGES.iter().enumerate() {
            let state = stage_state(percent, *start, *done);
            if state == StepState::Done && self.stages[index] != StepState::Done {
                self.stage_pops[index].fire(now);
            }
            self.stages[index] = state;
        }
    }

    /// 走完的动画收尾：弹窗淡完了就拿掉。外壳每帧、每次进度轮询都会调用
    fn settle(&mut self) {
        if self.dialog_closing && !self.dialog.is_running(motion::now()) {
            self.dialog_closing = false;
        }
    }

    /// 开始 / 结束一件后台工作。流程里改 `running` 的地方都从这里走，
    /// 所以「忙碌时的循环」（呼吸、擦痕滑动）不会漏掉开始或停下来的时机
    fn set_running(&mut self, job: Option<Job>) {
        self.running = job;
        match job {
            Some(_) => self.wipe_loop.start(motion::now()),
            None => self.wipe_loop.stop(),
        }
    }

    /// 还有动画在走。外壳据此决定要不要每帧重绘。
    /// 后台工作期间的「呼吸占位」和「擦痕滑动」是循环的，所以有后台工作时一直算在动；
    /// 系统关了「动画效果」时这两个循环不画，就不用每帧重绘了
    #[must_use]
    pub fn is_animating(&self, now: Instant) -> bool {
        self.enter.is_running(now, 0, motion::duration::ENTER)
            || self.indicator.is_running(now)
            || self.percent.is_running(now)
            || self.dialog.is_running(now)
            || self.hero.is_running(now, 0, motion::duration::HERO)
            || (self.running.is_some() && !motion::reduced())
            || self
                .stage_pops
                .iter()
                .any(|pulse| pulse.is_running(now, 0, motion::duration::POP))
            || self
                .step_pops
                .iter()
                .any(|pulse| pulse.is_running(now, 0, motion::duration::POP))
            || self
                .pops
                .values()
                .any(|pulse| pulse.is_running(now, 0, motion::duration::POP))
    }

    /// 侧栏里当前步骤的高亮块停在第几行（0 是第一行）。正在滑的时候是小数
    #[must_use]
    pub fn sidebar_indicator(&self, now: Instant) -> f32 {
        let row = row_of(self.step);
        if (self.indicator.target() - row).abs() < 0.5 {
            self.indicator.at(now)
        } else {
            // 步骤是被直接改的（测试里常这样），没有在滑：停在该停的位置
            row
        }
    }

    /// 侧栏里五个步骤的「刚做完，弹一下」各自的进度
    #[must_use]
    pub fn step_pops(&self, now: Instant) -> [f32; 5] {
        let mut pops = [1.0; 5];
        for (slot, pulse) in pops.iter_mut().zip(&self.step_pops) {
            *slot = pulse.at(now, 0, motion::duration::POP);
        }
        pops
    }

    #[must_use]
    pub fn view(&self, serial: &str, device_model: &str) -> Element<'_, Message, Theme, Renderer> {
        self.view_at(serial, device_model, motion::now())
    }

    /// 在指定的时刻画。测试用固定的时刻拍动画的中间帧
    #[must_use]
    pub fn view_at(
        &self,
        serial: &str,
        device_model: &str,
        now: Instant,
    ) -> Element<'_, Message, Theme, Renderer> {
        let page = match self.step {
            Step::Connect => self.connect_view(serial, device_model, now),
            Step::Checkup => self.checking_view(now),
            Step::Review if self.running == Some(Job::Fix) => self.busy_view(
                "正在清理…",
                "清理之前已经自动保存了一份快照，万一有问题可以恢复。项目多的手机要一两分钟，请不要拔线。",
                now,
            ),
            Step::Review => self.review_view(now),
            Step::Harden if self.running == Some(Job::Harden) => {
                self.busy_view("正在加固…", "马上就好。这期间请不要操作手机。", now)
            }
            Step::Harden => self.harden_view(serial, now),
            Step::Report => self.report_view(now),
        };
        self.frame(page, now)
    }

    /// 换页的进度（0..1）：0 是刚切过来，1 是落定了
    fn enter_at(&self, now: Instant) -> f32 {
        motion::ease_out(self.enter.at(now, 0, motion::duration::ENTER))
    }

    /// 弹窗该画到什么程度（0..1）。`None` = 屏幕上没有弹窗。
    /// 进场时从 0 走到 1，退场时往回走，走完才是 `None`
    #[must_use]
    pub fn dialog_progress(&self, now: Instant) -> Option<f32> {
        if self.confirm_fix {
            if self.dialog.is_running(now) {
                // 正在进场（或者退场到一半又被打开，往回走）
                Some(self.dialog.at(now))
            } else {
                // 已经完全显示，或者弹窗是被直接打开的（测试里常这样）。
                // 不管补间停在哪都按完全显示画：确认弹窗绝不能「开着却看不见」
                Some(1.0)
            }
        } else if self.dialog_closing {
            // 退场：淡到看不见为止
            let shown = self.dialog.at(now);
            (shown > 0.0).then_some(shown)
        } else {
            None
        }
    }

    /// 弹窗里的内容。外壳（`gui.rs`）把它盖在窗口上，侧栏也点不到
    #[must_use]
    pub fn confirm_dialog(&self) -> Element<'_, Message, Theme, Renderer> {
        self.confirm_dialog_content()
    }

    // ------------------------------------------------------------------ 页面骨架

    /// 页面骨架：擦痕 → 提示 → 可滚动的正文 → 底部操作区。
    /// 五个步骤在左侧栏里，所以这里不再有步骤条
    fn frame<'a>(&'a self, page: Page<'a>, now: Instant) -> Element<'a, Message, Theme, Renderer> {
        let Page { head, body, footer } = page;
        // 擦痕那一行永远占着位置：后台工作开始、结束时正文不会上下跳
        let mut layout = column![].width(Length::Fill).height(Length::Fill);
        let strip: Element<'a, Message, Theme, Renderer> = match self.wipe(now) {
            Some(wipe) => wipe_line(&wipe),
            None => Space::new()
                .width(Length::Fill)
                .height(Length::Fixed(layout::WIPE_LINE))
                .into(),
        };
        layout = layout.push(strip);

        if let Some((title, recovery)) = &self.error {
            let notice = kit::banner(
                Tone::Danger,
                title,
                Some(recovery.clone()),
                Some(Message::DismissError),
            );
            // 和正文同宽、同样的页边距
            layout = layout.push(centered(
                container(notice)
                    .max_width(layout::PAGE_WIDTH)
                    .width(Length::Fill)
                    .padding([sp::X4, layout::PAGE_PAD_X]),
            ));
        }

        // 换页：正文从下方轻轻落位
        let drop = (1.0 - self.enter_at(now)) * ENTER_DROP;
        let content = column![head, body].spacing(sp::X6).width(Length::Fill);
        let content = container(content)
            .max_width(layout::PAGE_WIDTH)
            .width(Length::Fill)
            .padding([layout::PAGE_PAD_Y + drop, layout::PAGE_PAD_X]);
        layout = layout.push(
            scrollable(centered(content))
                .width(Length::Fill)
                .height(Length::Fill)
                .style(style::Scrollable::Description),
        );

        if let Some((note, actions)) = footer {
            let mut bar = row![].spacing(sp::X2).align_y(Alignment::Center);
            bar = match note {
                Some(note) => bar.push(kit::flexible(note)),
                None => bar.push(kit::spacer()),
            };
            for action in actions {
                bar = bar.push(action);
            }
            let bar = container(bar)
                .max_width(layout::PAGE_WIDTH)
                .width(Length::Fill)
                .padding([sp::X3, layout::PAGE_PAD_X]);
            layout = layout.push(kit::divider());
            layout = layout.push(container(centered(bar)).width(Length::Fill));
        }

        layout.into()
    }

    /// 主区顶部「擦痕」的状态：`None` = 没有后台工作，不画
    #[must_use]
    fn wipe(&self, now: Instant) -> Option<Wipe> {
        Some(match self.running? {
            Job::Labels | Job::Checkup => Wipe {
                progress: self.shown_percent(now) / 100.0,
                sweep: None,
            },
            // 这几件工作没有百分比：亮点在轨道上来回滑
            Job::Fix | Job::Harden | Job::GkdSetup => Wipe {
                progress: 0.0,
                sweep: Some(self.wipe_loop.at(now, motion::duration::SWEEP)),
            },
        })
    }

    /// 画在屏幕上的百分比：后台报的数经补间平滑后的值。
    /// 还没开始追（比如测试里直接写进了进度）就显示原值
    fn shown_percent(&self, now: Instant) -> f32 {
        let reported = f32::from(self.progress_cache.0);
        if (self.percent.target() - reported).abs() < 0.5 {
            self.percent.at(now)
        } else {
            reported
        }
    }

    fn confirm_dialog_content(&self) -> Element<'_, Message, Theme, Renderer> {
        let names: Vec<String> = self
            .picked()
            .iter()
            .filter(|finding| matches!(finding.suggested, Action::Uninstall(_)))
            .map(|finding| {
                finding
                    .label
                    .clone()
                    .unwrap_or_else(|| finding.package.clone())
            })
            .collect();
        let shown = names.len().min(CONFIRM_LIST_MAX);
        let mut list = column![].spacing(sp::X2).width(Length::Fill);
        for name in &names[..shown] {
            list = list.push(
                row![
                    kit::icon_box::<Message>(Icon::TriangleAlert, |t| t.danger, 14.0, 18.0),
                    text::body(name.clone()),
                ]
                .spacing(sp::X2 + 2.0)
                .align_y(Alignment::Center),
            );
        }
        let mut content = column![
            row![
                kit::icon_box::<Message>(Icon::TriangleAlert, |t| t.danger, 22.0, 26.0),
                text::lead("确认要卸载这些应用吗？"),
            ]
            .spacing(sp::X3)
            .align_y(Alignment::Center),
            text::body(
                "卸载以后，这些应用和它们的数据会从手机上删除，不能一键恢复。\
                 其它项目只是「停用」系统组件，随时可以恢复。",
            )
            .style(style::Text::Secondary),
            kit::card(list),
        ]
        .spacing(sp::X4)
        .width(Length::Fill);
        if names.len() > shown {
            content = content.push(
                text::small(format!("……等一共 {} 个应用", names.len()))
                    .style(style::Text::Secondary),
            );
        }
        content = content
            .push(
                text::small("有爸妈自己在用的？点「返回检查」，取消勾选它再继续。")
                    .style(style::Text::Secondary),
            )
            .push(
                row![
                    kit::spacer(),
                    kit::secondary("返回检查", Some(Message::CancelFix)),
                    kit::cta_danger("确认卸载并开始清理", Message::ConfirmFix),
                ]
                .spacing(sp::X2 + 2.0)
                .align_y(Alignment::Center),
            );
        container(content)
            .max_width(520.0)
            .padding(sp::X8 - sp::X1)
            .style(style::Container::Dialog)
            .into()
    }

    // ------------------------------------------------------------------ 连接

    fn connect_view(&self, serial: &str, device_model: &str, now: Instant) -> Page<'_> {
        let connected = !serial.is_empty();
        let (headline, detail, action): (String, String, Option<Kit<'_, Message>>) = if connected {
            (
                format!("已连接：{device_model}"),
                format!("设备编号 {serial}"),
                None,
            )
        } else {
            (
                "还没检测到手机".to_string(),
                "用数据线把手机连到这台电脑上。手机屏幕如果弹出「允许 USB 调试吗？」，\
                 勾选「始终允许」再点「允许」。连上以后这里会自动变成绿色。"
                    .to_string(),
                Some(kit::secondary_with_icon(
                    "重新检测",
                    Icon::Refresh,
                    Some(Message::Refresh),
                )),
            )
        };

        let mut lines = column![
            text::lead(headline).style(if connected {
                style::Text::Default
            } else {
                style::Text::Warning
            }),
            text::small(detail).style(style::Text::Secondary),
        ]
        .spacing(sp::X1 + 2.0)
        .width(Length::Fill);
        if let Some(action) = action {
            lines = lines.push(action);
        }
        let status = kit::card(
            row![phone_art(connected), kit::flexible(lines)]
                .spacing(sp::X4)
                .align_y(Alignment::Center),
        );

        let start = kit::cta_with_icon(
            "开始体检",
            Icon::Stethoscope,
            connected.then_some(Message::StartCheckup),
        );
        let start_block = container(
            column![
                start,
                text::small("体检只是查看，不会改动手机上的任何东西。")
                    .style(style::Text::Secondary),
            ]
            .spacing(sp::X2 + 2.0)
            .width(Length::Fill)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .align_x(Alignment::Center);

        let body = column![status, start_block, self.usb_guide(connected)]
            .width(Length::Fill)
            .spacing(sp::X6);

        Page::new(
            page_title(
                "给爸妈的手机做一次大扫除",
                "全程大约 5 分钟：连上手机、确认要清理的项目、等它完成。中途不要拔线。",
                self.enter_at(now),
            ),
            body,
        )
    }

    /// 按品牌给出打开 USB 调试的步骤
    fn usb_guide(&self, connected: bool) -> Kit<'_, Message> {
        let guide = self.guide();
        let expanded = self.usb_help.unwrap_or(!connected);
        let chevron = if expanded {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        };
        let heading = format!("{}：怎么打开 USB 调试", short_label(&guide.label));
        let toggle = button(
            row![
                kit::icon_box::<Message>(chevron, |t| t.accent, 16.0, 18.0),
                text::heading(heading),
            ]
            .spacing(sp::X1 + 2.0)
            .align_y(Alignment::Center),
        )
        .padding([sp::X2, 0.0])
        .style(style::Button::Quiet)
        .on_press(Message::ToggleUsbHelp);

        let mut section = column![toggle].spacing(sp::X4).width(Length::Fill);
        if expanded {
            section = section
                .push(
                    text::body("手机是什么牌子？选一个，下面就是它的步骤：")
                        .style(style::Text::Secondary),
                )
                .push(self.brand_pills());
            let mut steps = column![].spacing(sp::X3).width(Length::Fill);
            for (index, step) in guide.connect.iter().enumerate() {
                if index > 0 {
                    steps = steps.push(kit::divider());
                }
                steps = steps.push(manual_step(
                    index + 1,
                    step,
                    connected,
                    self.last_opened_setting(),
                ));
            }
            section = section.push(steps);
            if let Some(drivers) = &guide.drivers {
                section = section.push(info_line("电脑认不出手机？", drivers));
            }
        }
        section.into()
    }

    /// 连接页选的手机牌子：一排分段按钮
    fn brand_pills(&self) -> Kit<'_, Message> {
        let mut pills = row![].spacing(sp::X1);
        for (key, label) in BRANDS.iter() {
            let selected = self.brand.as_deref() == Some(key.as_str());
            pills = pills.push(
                button(text::caption(label.clone()))
                    .padding([sp::X1 + 2.0, sp::X3])
                    .style(move |theme, status| style::Button::Pill(theme, status, selected))
                    .on_press(Message::PickBrand(key.clone())),
            );
        }
        container(pills.wrap())
            .padding(sp::X1)
            .style(style::Container::Rounded(|t| t.surface_alt))
            .into()
    }

    /// 这台手机上刚打开过的设置页（命令原文）
    fn last_opened_setting(&self) -> Option<&str> {
        self.opened_setting.as_deref()
    }

    // ------------------------------------------------------------------ 进度

    /// 体检进度：有百分比可显示
    fn checking_view(&self, now: Instant) -> Page<'_> {
        let percent = self.shown_percent(now);
        let (_, message) = &self.progress_cache;
        let stage = |index: usize| {
            let (start, done) = STAGES[index];
            (
                stage_state(whole(percent), start, done),
                self.stage_pops[index].at(now, 0, motion::duration::POP),
            )
        };
        let reading_names = self.running == Some(Job::Labels);
        let head = row![
            text::text(format!("{}%", whole(percent)))
                .size(fs::DISPLAY)
                .font(crate::i18n::medium_font())
                .style(style::Text::Accent),
            column![
                text::lead(message.clone()),
                text::small(
                    "体检只是查看，不会改动手机上的任何东西。第一次体检要读取应用名称，会慢一些。"
                )
                .style(style::Text::Secondary),
            ]
            .spacing(sp::X1)
            .width(Length::Fill),
        ]
        .spacing(sp::X6)
        .align_y(Alignment::Center);

        let mut body = column![head].width(Length::Fill).spacing(sp::X6);

        if reading_names {
            body = body.push(skeleton_rows(
                self.wipe_loop.at(now, motion::duration::BREATH),
            ));
        }

        let [first, second, third] = [stage(0), stage(1), stage(2)];
        body = body.push(kit::divider()).push(
            column![
                stage_row(first.0, "读取应用列表和名称", first.1),
                stage_row(second.0, "对照规则库逐个检查", second.1),
                stage_row(third.0, "整理结果", third.1),
            ]
            .spacing(sp::X3)
            .width(Length::Fill),
        );
        Page::new(
            page_title(
                "正在体检…",
                "请保持手机连接，不要拔线，也不要锁屏。",
                self.enter_at(now),
            ),
            body,
        )
    }

    /// 清理 / 加固进度：核心层不回报百分比，所以只说明正在做什么。
    /// 「做到哪了」由主区顶部的擦痕回答
    fn busy_view(&self, heading: &'static str, note: &'static str, now: Instant) -> Page<'_> {
        let (_, message) = &self.progress_cache;
        let body = column![
            row![
                kit::icon_box::<Message>(Icon::Loader, |t| t.accent, 22.0, 26.0),
                text::lead(message.clone()),
            ]
            .spacing(sp::X3)
            .align_y(Alignment::Center),
            text::small(note).style(style::Text::Secondary),
        ]
        .width(Length::Fill)
        .spacing(sp::X6);
        Page::new(
            page_title(
                heading,
                "这一步在手机上完成，电脑上不用做任何事。",
                self.enter_at(now),
            ),
            body,
        )
    }

    // ------------------------------------------------------------------ 确认

    fn review_view(&self, now: Instant) -> Page<'_> {
        let Some(checkup) = &self.checkup else {
            return Page::new(
                blank(),
                text::body("还没有体检结果。请回到第一步重新体检。"),
            );
        };
        let actionable = |finding: &&Finding| !matches!(finding.suggested, Action::Review(_));
        let (advised, to_confirm): (Vec<&Finding>, Vec<&Finding>) = checkup
            .findings
            .iter()
            .filter(actionable)
            .partition(|finding| finding.tier == Tier::A);
        let reminders: Vec<&Finding> = checkup
            .findings
            .iter()
            .filter(|finding| !actionable(finding))
            .collect();

        let summary = if checkup.findings.is_empty() {
            format!("共检查 {} 个应用，没有发现问题。", checkup.scanned_apps)
        } else {
            format!(
                "共检查 {} 个应用，{} 项需要处理，{} 项只需了解。点一下就能勾选或取消。",
                checkup.scanned_apps,
                advised.len() + to_confirm.len(),
                reminders.len()
            )
        };
        let mut body = column![].width(Length::Fill).spacing(sp::X6);

        if checkup.findings.is_empty() {
            body = body.push(empty_result_block());
        }

        for (title, items, selectable) in [
            ("建议处理", &advised, true),
            ("需要你确认", &to_confirm, true),
            ("提醒，不用处理", &reminders, false),
        ] {
            if items.is_empty() {
                continue;
            }
            let mut rows = column![].spacing(sp::X1).width(Length::Fill);
            for finding in items {
                rows = rows.push(self.finding_row(finding, selectable, now));
            }
            body = body.push(
                column![kit::section_heading(title, Some(items.len())), rows,]
                    .spacing(sp::X2 + 2.0)
                    .width(Length::Fill),
            );
        }

        let mut notes = column![].spacing(sp::X2).width(Length::Fill);
        let mut has_notes = false;
        if !checkup.warnings.is_empty() {
            has_notes = true;
            notes = notes.push(
                text::small(format!(
                    "有 {} 条信息没能读取到（不影响结论），报告里有记录。",
                    checkup.warnings.len()
                ))
                .style(style::Text::Secondary),
            );
        }
        if !advised.is_empty() || !to_confirm.is_empty() {
            has_notes = true;
            notes = notes.push(
                text::small(
                    "系统组件只会被「停用」，随时可以恢复；只有第三方应用才会被卸载，而且会先让你确认。",
                )
                .style(style::Text::Secondary),
            );
        }
        if has_notes {
            body = body.push(notes);
        }

        let picked = self.picked();
        let selected = picked.len();
        let (note, actions): (FooterNote<'_>, FooterActions<'_>) = if selected == 0 {
            (
                Some(text::body("没有勾选任何项目，不会改动手机。").into()),
                vec![kit::cta("下一步：加固建议", Some(Message::SkipFix))],
            )
        } else {
            let breakdown = summarize(&picked);
            (
                Some(
                    column![
                        text::body(format!("将处理 {selected} 项")),
                        text::small(breakdown).style(style::Text::Secondary),
                    ]
                    .spacing(sp::X1)
                    .into(),
                ),
                vec![
                    kit::secondary("暂不清理，看加固建议", Some(Message::SkipFix)),
                    kit::cta_with_icon(
                        &format!("清理选中的 {selected} 项"),
                        Icon::ShieldCheck,
                        Some(Message::StartFix),
                    ),
                ],
            )
        };
        Page::new(
            page_title("体检完成，请确认要处理的项目", summary, self.enter_at(now)),
            body,
        )
        .with_footer(note, actions)
    }

    /// 一个发现项，一行。可勾选的行整行都能点；只用于提醒的不带勾选框。
    /// 刚勾选过的那一下：勾选框弹一下、底色渐变
    fn finding_row(&self, finding: &Finding, selectable: bool, now: Instant) -> Kit<'_, Message> {
        let checked = selectable && self.selected.get(&finding.id).copied().unwrap_or(false);
        let name = finding.label.as_deref().unwrap_or(&finding.package);
        let heading = finding.title.replacen(name, &format!("「{name}」"), 1);

        let (tier_label, tier_tone) = tier_chip(finding);
        let mut tags = row![kit::tag(tier_label, tier_tone)].spacing(sp::X3);
        if let Some((action_label, action_tone)) = action_chip(&finding.suggested) {
            tags = tags.push(kit::tag(action_label, action_tone));
        }

        let mut lines = column![
            row![kit::flexible(text::label(heading)), tags]
                .spacing(sp::X3)
                .align_y(Alignment::Center),
            text::small(finding.detail.clone()).style(style::Text::Secondary),
        ]
        .spacing(sp::X1 + 2.0)
        .width(Length::Fill);
        if let Some(evidence) = finding.evidence.first() {
            lines = lines
                .push(text::caption(format!("依据：{evidence}")).style(style::Text::Secondary));
        }
        lines = lines.push(text::caption(finding.package.clone()).style(style::Text::Secondary));

        if selectable {
            let pop = self.pop_at(&finding.id, now);
            kit::check_row(
                lines,
                checked,
                kit::CHECK_SIZE + 4.0 * motion::bump(pop),
                motion::ease_out(pop),
                Message::ToggleFinding(finding.id.clone(), !checked),
            )
        } else {
            // 提醒项没有勾选框：放一个点占位，和上面的行左边缘对齐
            container(
                row![
                    container(kit::dot::<Message>(|t| t.border_strong, 6.0))
                        .width(Length::Fixed(kit::CHECK_SIZE))
                        .height(Length::Fixed(kit::CHECK_SIZE))
                        .align_x(Alignment::Center)
                        .align_y(Alignment::Center),
                    lines,
                ]
                .spacing(sp::X3)
                .align_y(Alignment::Start),
            )
            .padding([sp::X3, sp::X4])
            .width(Length::Fill)
            .into()
        }
    }

    /// 某一项上一次勾选的「弹一下」走到哪了（1 = 没在弹）
    fn pop_at(&self, id: &str, now: Instant) -> f32 {
        self.pops
            .get(id)
            .map_or(1.0, |pulse| pulse.at(now, 0, motion::duration::POP))
    }

    // ------------------------------------------------------------------ 加固

    fn harden_view(&self, serial: &str, now: Instant) -> Page<'_> {
        let connected = !serial.is_empty();
        let guide = self.guide();
        let mut body = column![].width(Length::Fill).spacing(sp::X6);

        body = body.push(self.result_block());

        if let Some(done) = self.done_block() {
            body = body.push(done);
        }

        let pending: Vec<HardeningItem> = hardening::auto_items()
            .into_iter()
            .filter(|item| !self.harden_done.iter().any(|done| done.id == item.id))
            .collect();
        if !pending.is_empty() {
            let mut rows = column![].spacing(sp::X1).width(Length::Fill);
            for item in &pending {
                rows = rows.push(self.harden_row(item, now));
            }
            body = body.push(
                column![
                    kit::section_heading("可以自动完成的加固", Some(pending.len())),
                    rows,
                ]
                .spacing(sp::X2 + 2.0)
                .width(Length::Fill),
            );
        }

        if !guide.hardening.is_empty() {
            let mut steps = column![].spacing(sp::X3).width(Length::Fill);
            for (index, step) in guide.hardening.iter().enumerate() {
                if index > 0 {
                    steps = steps.push(kit::divider());
                }
                steps = steps.push(manual_step(
                    index + 1,
                    step,
                    connected,
                    self.last_opened_setting(),
                ));
            }
            body = body.push(
                column![
                    kit::section_heading(
                        &format!("需要在手机上手动完成（{}）", short_label(&guide.label)),
                        Some(guide.hardening.len()),
                    ),
                    steps,
                ]
                .spacing(sp::X2 + 2.0)
                .width(Length::Fill),
            );
        }

        body = body.push(self.gkd_card(serial));

        let picked = pending
            .iter()
            .filter(|item| self.harden_pick.get(&item.id).copied().unwrap_or(false))
            .count();
        let (cta_label, note) = if picked > 0 {
            (
                format!("执行 {picked} 项加固并生成报告"),
                "会先执行勾选的加固，再生成报告。",
            )
        } else {
            (
                "下一步：生成报告".to_string(),
                "没有勾选自动加固也可以直接下一步。",
            )
        };
        let note: Element<'_, Message, Theme, Renderer> =
            text::small(note).style(style::Text::Secondary).into();
        // GKD 安装进行中按钮要显示成禁用（update 里还有一道守卫兜底）
        let idle = self.running.is_none();
        Page::new(
            page_title(
                "清理完成，再做几步加固",
                "加固能让手机以后也更难被流氓软件盯上。电脑上能做的都在这一页，\
                 做不了的列成了手机上的操作步骤。",
                self.enter_at(now),
            ),
            body,
        )
        .with_footer(
            Some(note),
            vec![kit::cta(&cta_label, idle.then_some(Message::GoReport))],
        )
    }

    /// 可勾选的自动加固，一行
    fn harden_row(&self, item: &HardeningItem, now: Instant) -> Kit<'_, Message> {
        let checked = self.harden_pick.get(&item.id).copied().unwrap_or(false);
        let content = column![
            text::label(item.title.clone()),
            text::small(item.detail.clone()).style(style::Text::Secondary),
        ]
        .spacing(sp::X1 + 2.0)
        .width(Length::Fill);
        let pop = self.pop_at(&item.id, now);
        kit::check_row(
            content,
            checked,
            kit::CHECK_SIZE + 4.0 * motion::bump(pop),
            motion::ease_out(pop),
            Message::ToggleHarden(item.id.clone(), !checked),
        )
    }

    /// 刚才清理的结果（跳过、演练、成功、有失败）
    fn result_block(&self) -> Element<'_, Message, Theme, Renderer> {
        let skipped = |line: &'static str| {
            row![
                kit::icon_box::<Message>(Icon::Info, |t| t.accent_text, 18.0, 22.0),
                text::body(line),
            ]
            .spacing(sp::X3)
            .align_y(Alignment::Center)
        };
        let Some(execution) = &self.execution else {
            return skipped("这一轮没有清理任何项目，手机没有被改动。").into();
        };
        if execution.dry_run {
            return skipped("这次是演练，没有改动手机。").into();
        }
        let ok = execution
            .applied
            .iter()
            .filter(|applied| succeeded(applied))
            .count();
        let failed = execution.applied.len() - ok;
        let headline = if execution.applied.is_empty() {
            "这次没有需要清理的项目".to_string()
        } else {
            format!("已处理 {ok} 项")
        };
        let (glyph, paint): (Icon, icon::Paint) = if failed > 0 {
            (Icon::TriangleAlert, |t| t.warning)
        } else {
            (Icon::CircleCheck, |t| t.success)
        };
        let mut lines = column![
            row![
                kit::icon_box::<Message>(glyph, paint, 22.0, 26.0),
                text::lead(headline),
            ]
            .spacing(sp::X3)
            .align_y(Alignment::Center),
        ]
        .spacing(sp::X1 + 2.0)
        .width(Length::Fill);
        if failed > 0 {
            lines = lines.push(
                text::small(format!(
                    "有 {failed} 项没有成功。可以重新体检再试一次，或者按报告里写的在手机上手动处理。"
                ))
                .style(style::Text::Warning),
            );
        } else if ok > 0 {
            lines = lines.push(
                text::small("系统组件只是被「停用」，随时可以在手机的「设置 → 应用管理」里恢复。")
                    .style(style::Text::Secondary),
            );
        }
        if let Some(path) = &execution.backup_path {
            lines = lines
                .push(text::small(format!("清理前的快照：{path}")).style(style::Text::Secondary));
        }
        lines.into()
    }

    /// 已经做完的自动加固
    fn done_block(&self) -> Option<Kit<'_, Message>> {
        if self.harden_done.is_empty() {
            return None;
        }
        let mut list = column![].spacing(sp::X2).width(Length::Fill);
        for item in &self.harden_done {
            let (glyph, paint): (Icon, icon::Paint) = if item.ok {
                (Icon::CircleCheck, |t| t.success)
            } else {
                (Icon::TriangleAlert, |t| t.warning)
            };
            let mut entry = row![
                kit::icon_box::<Message>(glyph, paint, 16.0, 20.0),
                text::body(item.title.clone()),
            ]
            .spacing(sp::X2 + 2.0)
            .align_y(Alignment::Center);
            if !item.ok {
                entry = entry.push(
                    text::small("没有成功，可以按下面的步骤手动完成").style(style::Text::Secondary),
                );
            }
            list = list.push(entry);
        }
        Some(
            column![
                kit::section_heading("已经做完的加固", Some(self.harden_done.len())),
                list,
            ]
            .spacing(sp::X2 + 2.0)
            .width(Length::Fill)
            .into(),
        )
    }

    /// 可选的 GKD 防打扰（docs/gkd.md；不做开屏广告跳过，红线 7）。
    /// 这一屏唯一的一张卡：主按钮留给页脚的「下一步」，这里的「一键安装」是次要按钮
    fn gkd_card(&self, serial: &str) -> Kit<'_, Message> {
        let busy = self.running == Some(Job::GkdSetup);
        let mut lines = column![
            row![
                kit::icon_box::<Message>(Icon::BellOff, |t| t.accent_text, 18.0, 22.0),
                text::heading("防打扰（GKD，可选）"),
            ]
            .spacing(sp::X2 + 2.0)
            .align_y(Alignment::Center),
            text::small(
                "GKD 是装在老人手机上的开源小工具，能自动点掉「开启通知才能接收消息」\
                 「去评分」这类打扰弹窗。擦机自带一份保守订阅：只关闭打扰弹窗，不做「跳过广告」。",
            )
            .style(style::Text::Secondary),
            text::small("一键完成：安装 GKD → 授权 → 开无障碍 → 导入订阅，全程不用在手机上点。")
                .style(style::Text::Secondary),
            row![
                kit::secondary_with_icon(
                    "一键安装到这台手机",
                    Icon::Smartphone,
                    (!busy && !serial.is_empty()).then_some(Message::InstallGkd),
                ),
                kit::quiet_with_icon("导出订阅文件", Icon::FileDown, Message::ExportGkd),
                kit::quiet_with_icon("官网下载页", Icon::ExternalLink, Message::OpenGkdDownload),
            ]
            .spacing(sp::X2)
            .wrap(),
        ]
        .spacing(sp::X3)
        .width(Length::Fill);
        if serial.is_empty() {
            lines = lines
                .push(text::small("先连上手机，再点「一键安装」。").style(style::Text::Secondary));
        } else if !busy {
            lines = lines.push(
                text::small("安装时请保持手机解锁、数据线插着。").style(style::Text::Secondary),
            );
        }
        if let Some((tone, title, detail)) = &self.gkd_note {
            lines = lines.push(kit::banner(*tone, title, Some(detail.clone()), None));
        }
        kit::card(lines).into()
    }

    // ------------------------------------------------------------------ 完成

    fn report_view(&self, now: Instant) -> Page<'_> {
        let guide = self.guide();
        let hero = container(
            column![
                hero_art(&self.hero, now),
                text::title("全部完成！"),
                text::body("可以在手机上检查一下：广告是不是少了、常用的应用是不是都在。")
                    .style(style::Text::Secondary),
            ]
            .spacing(sp::X3)
            .width(Length::Fill)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .align_x(Alignment::Center);

        let mut body = column![hero, self.summary_stats()]
            .spacing(sp::X8)
            .width(Length::Fill);

        if !guide.hardening.is_empty() {
            let mut list = column![].spacing(sp::X2).width(Length::Fill);
            for step in &guide.hardening {
                let mut lines = column![text::body(step.title.clone())]
                    .spacing(sp::X1)
                    .width(Length::Fill);
                if let Some(path) = &step.path {
                    lines = lines.push(
                        text::small(path.clone())
                            .style(style::Text::Secondary)
                            .width(Length::Fill),
                    );
                }
                list = list.push(
                    row![
                        kit::icon_box::<Message>(
                            Icon::ChevronRight,
                            |t| t.text_secondary,
                            14.0,
                            20.0
                        ),
                        lines,
                    ]
                    .spacing(sp::X2)
                    .align_y(Alignment::Start),
                );
            }
            body = body.push(
                column![
                    kit::section_heading(
                        &format!("还需要在手机上手动完成（{}）", short_label(&guide.label)),
                        Some(guide.hardening.len()),
                    ),
                    text::small("这些在电脑上做不了，报告里也写着步骤。")
                        .style(style::Text::Secondary),
                    list,
                ]
                .spacing(sp::X2 + 2.0)
                .width(Length::Fill),
            );
        }

        if let Some(path) = &self.report_path {
            body = body.push(kit::banner(
                Tone::Success,
                "报告已保存",
                Some(format!("{path}（同一个文件夹里还有可以直接打印的网页版）")),
                None,
            ));
        }
        body = body.push(centered_row(kit::quiet(
            "还想再加固一下？返回加固步骤",
            Message::BackToHarden,
        )));

        let saved = self.report_path.is_some();
        let (cta_label, cta_icon, cta_message) = if saved {
            ("再给一台手机体检", Icon::Refresh, Message::Restart)
        } else {
            ("保存体检报告", Icon::FileDown, Message::SaveReport)
        };
        let mut actions: FooterActions<'_> = Vec::new();
        if saved {
            actions.push(kit::secondary_with_icon(
                "打开报告所在文件夹",
                Icon::FolderOpen,
                Some(Message::OpenReportFolder),
            ));
        } else {
            actions.push(kit::secondary("再给一台手机体检", Some(Message::Restart)));
        }
        actions.push(kit::cta_with_icon(cta_label, cta_icon, Some(cta_message)));
        let note: Element<'_, Message, Theme, Renderer> =
            text::small("报告是一份网页文件，可以直接打印。")
                .style(style::Text::Secondary)
                .into();
        // 完成页的标题就是插图下面那句，不再另起一行标题
        Page::new(blank(), body).with_footer(Some(note), actions)
    }

    /// 报告页上的「这次做了什么」：三个数字并排，细线分开
    fn summary_stats(&self) -> Kit<'_, Message> {
        let (clean, reversible): (String, Option<String>) = match &self.execution {
            None => ("跳过".to_string(), None),
            Some(execution) if execution.dry_run => ("演练".to_string(), None),
            Some(execution) => {
                let ok = execution
                    .applied
                    .iter()
                    .filter(|applied| succeeded(applied))
                    .count();
                let disabled = execution
                    .applied
                    .iter()
                    .filter(|applied| {
                        succeeded(applied) && matches!(applied.action, Action::Disable(_))
                    })
                    .count();
                (format!("{ok} 项"), Some(format!("{disabled} 项")))
            }
        };
        let harden = if self.harden_done.is_empty() {
            "0 项".to_string()
        } else {
            format!("{} 项", self.harden_done.len())
        };

        let numbers = row![
            stat(&clean, "自动清理"),
            kit::vdivider(),
            stat(reversible.as_deref().unwrap_or("—"), "其中可恢复"),
            kit::vdivider(),
            stat(&harden, "自动加固"),
        ]
        .spacing(sp::X6)
        .align_y(Alignment::Center)
        .width(Length::Fill);

        let mut extra = column![].spacing(sp::X2 + 2.0).width(Length::Fill);
        let mut has_extra = false;
        if let Some(path) = self
            .execution
            .as_ref()
            .and_then(|execution| execution.backup_path.as_ref())
        {
            has_extra = true;
            extra = extra
                .push(text::small(format!("清理前的快照：{path}")).style(style::Text::Secondary));
        }
        if let Some(execution) = &self.execution {
            let failed = execution
                .applied
                .iter()
                .filter(|applied| !succeeded(applied))
                .count();
            if failed > 0 {
                has_extra = true;
                extra = extra.push(kit::banner(
                    Tone::Warning,
                    &format!("有 {failed} 项没有成功"),
                    Some("可以重新体检再试一次，或者按报告里写的在手机上手动处理。".to_string()),
                    None,
                ));
            }
        }

        let mut block = column![kit::divider(), numbers]
            .spacing(sp::X6)
            .width(Length::Fill);
        if has_extra {
            block = block.push(extra);
        }
        block.into()
    }
}

/// 某一步是侧栏里的第几行（0 是第一行）
fn row_of(step: Step) -> f32 {
    let mut index: u8 = 0;
    for (_, each) in &STEPS {
        if *each == step {
            break;
        }
        index += 1;
    }
    f32::from(index)
}

/// 三个体检阶段的起止：读完应用名是 50%，规则库检查最多报到 99%，100% 时已经切到确认页
const STAGES: [(u8, u8); 3] = [(0, 50), (50, 100), (100, 200)];

/// 屏幕上的百分比取整（0..=100）
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "先限制在 0..=100 再取整，不会溢出"
)]
fn whole(percent: f32) -> u8 {
    percent.clamp(0.0, 100.0).round() as u8
}

fn stage_state(percent: u8, start: u8, done: u8) -> StepState {
    if percent >= done {
        StepState::Done
    } else if percent >= start {
        StepState::Current
    } else {
        StepState::Todo
    }
}

/// 换页时正文从多远的地方落上来
const ENTER_DROP: f32 = 10.0;

/// 一个操作步骤：序号 + 标题 + 说明 + 设置路径 + （可选）在手机上直接打开
fn manual_step(
    number: usize,
    step: &ManualStep,
    connected: bool,
    opened_setting: Option<&str>,
) -> Kit<'static, Message> {
    let mut lines = column![text::label(step.title.clone())]
        .spacing(sp::X1 + 2.0)
        .width(Length::Fill);
    lines = lines.push(text::small(step.detail.clone()).style(style::Text::Secondary));
    if let Some(path) = &step.path {
        lines = lines.push(path_box(path));
    }
    if let Some(command) = &step.adb_open {
        let opened = opened_setting == Some(command.as_str());
        let mut actions = row![kit::secondary_with_icon(
            "在手机上打开这个页面",
            Icon::ExternalLink,
            connected.then(|| Message::OpenSetting(command.clone())),
        )]
        .spacing(sp::X2 + 2.0)
        .align_y(Alignment::Center);
        if opened {
            actions = actions.push(kit::tag("已在手机上打开", Tone::Success));
        } else if !connected {
            actions = actions.push(text::small("连上手机后可用").style(style::Text::Secondary));
        }
        lines = lines.push(actions);
    }
    row![kit::number_badge(number), lines]
        .spacing(sp::X3)
        .align_y(Alignment::Start)
        .into()
}

/// 主区顶部的擦痕。体检时有百分比（擦到哪）；清理、加固没有百分比，
/// 亮点在轨道上来回滑
struct Wipe {
    /// 已擦过的比例（0..1）
    progress: f32,
    /// 没有百分比的工作：亮点在轨道上的位置（0..1）
    sweep: Option<f32>,
}

/// 擦痕前端亮段的长度：布的边缘
const WIPE_LEAD: f32 = 28.0;

fn wipe_line(wipe: &Wipe) -> Kit<'static, Message> {
    match wipe.sweep {
        // 擦到哪了：擦过的是主色，前端一点亮色，没擦到的留一条很淡的轨道
        None => row![
            wipe_fill(wipe.progress, |t| t.accent),
            wipe_fill(WIPE_LEAD, |t| t.accent_bright),
            wipe_fill(1.0 - wipe.progress, |t| t.surface_alt),
        ]
        .into(),
        // 没有百分比：淡蓝的轨道，亮点来回滑
        Some(sweep) => row![
            wipe_fill(sweep, |t| t.accent_soft),
            wipe_fill(WIPE_LEAD, |t| t.accent),
            wipe_fill(1.0 - sweep, |t| t.surface_alt),
        ]
        .into(),
    }
}

/// 擦痕的一段。`part` 不超过 1 时按比例分配宽度，超过 1 时是固定的像素宽度
fn wipe_fill<'a, Message: 'a>(
    part: f32,
    paint: icon::Paint,
) -> container::Container<'a, Message, Theme, Renderer> {
    let width = if part <= 1.0 {
        portion(part)
    } else {
        Length::Fixed(part)
    };
    container(Space::new())
        .width(width)
        .height(Length::Fixed(layout::WIPE_LINE))
        .style(style::Container::Themed(paint))
}

/// 比例换成弹性的份额（`Length::FillPortion` 只收整数）。
///
/// 不能返回 `FillPortion(0)`：这版 iced 的弹性布局把它当成一个普通元素来排，
/// 而「普通元素」遇到弹性宽度会占满剩下的空间——结果是宽度为 0 的那一段吃掉整行，
/// 把旁边的固定宽度元素挤没。所以宽度为 0 时返回 `Fixed(0)`
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "已经限制在 0..=1000 的范围内"
)]
fn portion(fraction: f32) -> Length {
    let units = (fraction.clamp(0.0, 1.0) * 1000.0).round() as u16;
    if units == 0 {
        Length::Fixed(0.0)
    } else {
        Length::FillPortion(units)
    }
}

/// 连接页设备卡左边的小插图：一部手机（机身 + 屏幕）。连上以后屏幕是「擦干净」的天蓝，
/// 亮着一颗星光；没连上是灰的
fn phone_art(connected: bool) -> Kit<'static, Message> {
    let screen: icon::Paint = if connected {
        |t| t.accent_bright
    } else {
        |t| t.surface_alt
    };
    let inside: Kit<'static, Message> = if connected {
        icon::themed(Icon::Sparkles, |t| t.on_accent, 18.0).into()
    } else {
        icon::themed(Icon::Usb, |t| t.border_strong, 18.0).into()
    };
    let screen = container(inside)
        .width(Length::Fixed(42.0))
        .height(Length::Fixed(56.0))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(style::Container::RoundedWith(screen, radius::CONTROL - 2.0));
    // 机身：上下比屏幕各宽出一截，像一部手机
    container(screen)
        .width(Length::Fixed(58.0))
        .height(Length::Fixed(78.0))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(style::Container::Card)
        .into()
}

/// 完成页插图的画布边长：中间是 64 的圆底，星光落在两个角上
const HERO_SIZE: f32 = 84.0;
/// 圆底的边长
const HERO_TILE: f32 = 64.0;
/// 光环向外扩散的距离
const HERO_HALO: f32 = 8.0;

/// 完成页的插图：主色圆底 + 对勾，右上和左下各一颗星光。
/// 这是全界面唯一精心设计的一刻，入场的先后是：对勾弹出 → 两颗星光依次点亮 →
/// 一圈光环从圆底边缘向外扩散、渐隐。没开始入场时就是画完的样子
fn hero_art(hero: &motion::Pulse, now: Instant) -> Kit<'static, Message> {
    let layer =
        |content: Kit<'static, Message>, x: Alignment, y: Alignment| -> Kit<'static, Message> {
            container(content)
                .width(Length::Fixed(HERO_SIZE))
                .height(Length::Fixed(HERO_SIZE))
                .align_x(x)
                .align_y(y)
                .into()
        };

    // 对勾弹出：略微过冲再落回
    let grown = motion::pop(hero.at(now, 0, 300)).max(0.0);
    let side = (HERO_TILE * grown).max(0.01);
    let tile = container(icon::themed(
        Icon::Check,
        |t| t.on_accent,
        30.0 * grown.max(0.01),
    ))
    .width(Length::Fixed(side))
    .height(Length::Fixed(side))
    .align_x(Alignment::Center)
    .align_y(Alignment::Center)
    .style(style::Container::ThemedDot(|t| t.accent));

    // 光环：从圆底边缘向外扩散，同时渐隐。只在走动的那一段画，走完就拿掉。
    // （这版 iced 只能裁成方形，所以不做「亮带扫过」——那会在圆底上露出直角）
    let ripple = hero.at(now, 320, 320);
    let halo = (ripple > 0.0 && ripple < 1.0).then(|| {
        let spread = motion::ease_out(ripple);
        let halo_side = HERO_TILE + HERO_HALO * 2.0 * spread;
        container(Space::new())
            .width(Length::Fixed(halo_side))
            .height(Length::Fixed(halo_side))
            .style(style::Container::Ring(
                |t| t.accent_bright,
                0.6 * (1.0 - spread),
                2.0,
            ))
    });

    // 两颗星光依次点亮：淡入的同时从很小长出来
    let sparkle = |delay: u16, size: f32| -> Kit<'static, Message> {
        let lit = motion::ease_out(hero.at(now, delay, 220));
        let alpha = lit;
        icon::themed(
            Icon::Sparkles,
            move |t| iced::Color {
                a: alpha,
                ..t.accent_bright
            },
            size * (0.4 + 0.6 * lit),
        )
        .into()
    };

    let mut layers = stack![
        Space::new()
            .width(Length::Fixed(HERO_SIZE))
            .height(Length::Fixed(HERO_SIZE)),
        layer(tile.into(), Alignment::Center, Alignment::Center),
    ];
    // 光环垫在圆底下面：起点和圆底边缘重合，不会压住对勾
    if let Some(halo) = halo {
        layers = layers.push_under(layer(halo.into(), Alignment::Center, Alignment::Center));
    }
    layers
        .push(layer(sparkle(220, 20.0), Alignment::End, Alignment::Start))
        .push(layer(sparkle(300, 12.0), Alignment::Start, Alignment::End))
        .into()
}

/// 读应用名称时的占位行：和确认页的列表行一个样子，名字和说明都还是灰条。
/// `breath` 是呼吸的相位（0..1）：条在浅灰和深一点的灰之间来回
fn skeleton_rows(breath: f32) -> Kit<'static, Message> {
    let alpha = 0.22 + 0.36 * breath;
    let bar = |width: f32, height: f32| -> Kit<'static, Message> {
        container(
            container(Space::new())
                .width(Length::Fixed(width))
                .height(Length::Fixed(height))
                .style(style::Container::ThemedPick(
                    move |t| iced::Color {
                        a: alpha,
                        ..t.border_strong
                    },
                    4.0,
                )),
        )
        .padding([sp::X1, 0.0])
        .into()
    };
    let placeholder_row = |name: f32, detail: f32| -> Kit<'static, Message> {
        row![
            container(Space::new())
                .width(Length::Fixed(kit::CHECK_SIZE))
                .height(Length::Fixed(kit::CHECK_SIZE))
                .style(style::Container::Outline),
            column![bar(name, 10.0), bar(detail, 8.0)]
                .spacing(sp::X2)
                .width(Length::Fill),
        ]
        .spacing(sp::X3)
        .align_y(Alignment::Start)
        .padding([sp::X3, sp::X4])
        .into()
    };
    column![
        placeholder_row(120.0, 260.0),
        placeholder_row(170.0, 200.0),
        placeholder_row(96.0, 280.0),
    ]
    .width(Length::Fill)
    .into()
}

/// 完成页的一个数字：上面是值，下面是名字
fn stat(value: &str, label: &str) -> Kit<'static, Message> {
    column![
        text::lead(value.to_string()),
        text::caption(label.to_string()).style(style::Text::Secondary),
    ]
    .spacing(sp::X1)
    .width(Length::Fill)
    .align_x(Alignment::Center)
    .into()
}

/// 一屏的内容：标题、可滚动的正文、固定在底部的操作区
struct Page<'a> {
    /// 标题和一句说明（换页时淡入）；没有标题的页面放一个空的占位
    head: Element<'a, Message, Theme, Renderer>,
    body: Element<'a, Message, Theme, Renderer>,
    /// 底部：左边的说明 + 右边的按钮（主按钮永远在最右）
    footer: Option<(FooterNote<'a>, FooterActions<'a>)>,
}

impl<'a> Page<'a> {
    fn new(
        head: impl Into<Element<'a, Message, Theme, Renderer>>,
        body: impl Into<Element<'a, Message, Theme, Renderer>>,
    ) -> Self {
        Self {
            head: head.into(),
            body: body.into(),
            footer: None,
        }
    }

    fn with_footer(mut self, note: FooterNote<'a>, actions: FooterActions<'a>) -> Self {
        self.footer = Some((note, actions));
        self
    }
}

/// 底部操作区左边的说明
type FooterNote<'a> = Option<Element<'a, Message, Theme, Renderer>>;
/// 底部操作区右边的按钮
type FooterActions<'a> = Vec<Element<'a, Message, Theme, Renderer>>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum StepState {
    Done,
    Current,
    #[default]
    Todo,
}

/// 体检进度里的一行：图标 + 做什么 + 状态。刚做完的那一下对勾会弹一下
fn stage_row(state: StepState, label: &str, pop: f32) -> Kit<'static, Message> {
    let size = 18.0 * (1.0 + 0.3 * motion::bump(pop));
    let glyph: Kit<'static, Message> = match state {
        StepState::Done => icon::themed(Icon::CircleCheck, |t| t.success, size).into(),
        StepState::Current => icon::themed(Icon::Loader, |t| t.accent, size).into(),
        StepState::Todo => container(Space::new().width(18.0).height(18.0))
            .style(style::Container::Outline)
            .into(),
    };
    let note = match state {
        StepState::Done => "已完成",
        StepState::Current => "进行中",
        StepState::Todo => "等待",
    };
    let ink = match state {
        StepState::Todo => style::Text::Secondary,
        _ => style::Text::Default,
    };
    row![
        glyph,
        text::body(label.to_string()).style(ink),
        kit::spacer(),
        text::small(note).style(style::Text::Secondary),
    ]
    .spacing(sp::X3)
    .align_y(Alignment::Center)
    .into()
}

/// 内容居中，最宽不超过正文宽度（宽度由调用处的 `max_width` 限制）
fn centered<'a>(
    content: impl Into<Element<'a, Message, Theme, Renderer>>,
) -> Element<'a, Message, Theme, Renderer> {
    container(content)
        .width(Length::Fill)
        .align_x(Alignment::Center)
        .into()
}

/// 居中放一行内容（比如一个安静按钮）
fn centered_row<'a>(content: impl Into<Kit<'a, Message>>) -> Kit<'a, Message> {
    container(content)
        .width(Length::Fill)
        .align_x(Alignment::Center)
        .into()
}

/// 每屏的大标题 + 一句说明。`enter` 是换页的进度：刚切过来时是透明的
fn page_title(title: &str, subtitle: impl Into<String>, enter: f32) -> Kit<'static, Message> {
    let title_alpha = enter;
    let subtitle_alpha = enter;
    column![
        text::title(title.to_string()).style(style::Text::Pick(move |t| iced::Color {
            a: title_alpha,
            ..t.text
        })),
        text::body(subtitle.into()).style(style::Text::Pick(move |t| iced::Color {
            a: subtitle_alpha,
            ..t.text_secondary
        })),
    ]
    .spacing(sp::X2)
    .width(Length::Fill)
    .into()
}

/// 没有标题的页面：页头位置留空，正文和标题页从同一条线开始
fn blank<'a>() -> Element<'a, Message, Theme, Renderer> {
    Space::new().into()
}

/// 设置路径：主色浅底，一眼能找到
fn path_box(path: &str) -> Kit<'static, Message> {
    container(text::small(path.to_string()).style(style::Text::Accent))
        .width(Length::Fill)
        .padding([sp::X1 + 2.0, sp::X3])
        .style(style::Container::Rounded(|t| t.accent_soft))
        .into()
}

/// 一行说明：图标 + 一句话
fn info_line(lead: &str, detail: &str) -> Kit<'static, Message> {
    row![
        kit::icon_box::<Message>(Icon::Info, |t| t.accent_text, 16.0, 20.0),
        text::small(format!("{lead}{detail}")),
    ]
    .spacing(sp::X2 + 2.0)
    .align_y(Alignment::Start)
    .into()
}

fn empty_result_block() -> Kit<'static, Message> {
    kit::tinted(
        row![
            kit::icon_box::<Message>(Icon::CircleCheck, |t| t.success, 20.0, 24.0),
            column![
                text::lead("没发现问题"),
                text::small("这台手机挺干净的。接下来可以做几步加固，让它以后也更安全。")
                    .style(style::Text::Secondary),
            ]
            .spacing(sp::X1 + 2.0),
        ]
        .spacing(sp::X3)
        .align_y(Alignment::Center),
        Tone::Success,
    )
    .into()
}

/// 一条动作算不算成功：命令没报错，并且（如果校验了的话）执行后的状态对得上
fn succeeded(applied: &AppliedAction) -> bool {
    applied.ok && applied.verified.unwrap_or(true)
}

/// 底部操作区的「将处理」摘要：「卸载 2 个应用，停用 1 个系统组件，收回 3 项权限」
fn summarize(picked: &[Finding]) -> String {
    let (mut uninstall, mut disable, mut revoke) = (0, 0, 0);
    for finding in picked {
        match finding.suggested {
            Action::Uninstall(_) => uninstall += 1,
            Action::Disable(_) => disable += 1,
            Action::RevokeOverlay(_)
            | Action::RevokeRequestInstall(_)
            | Action::RemoveAccessibility(_)
            | Action::RemoveNotificationListener(_) => revoke += 1,
            Action::Enable(_) | Action::RestoreAppOp(_) | Action::Review(_) => {}
        }
    }
    [
        (uninstall, "卸载 {} 个应用"),
        (disable, "停用 {} 个系统组件"),
        (revoke, "收回 {} 项权限"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, template)| template.replace("{}", &count.to_string()))
    .collect::<Vec<_>>()
    .join("，")
}

/// 等级标签：决定条目右上角那个「点 + 词」的颜色和文字
fn tier_chip(finding: &Finding) -> (&'static str, Tone) {
    match finding.tier {
        Tier::A if finding.severity == Severity::High => ("严重", Tone::Danger),
        Tier::A => ("建议处理", Tone::Warning),
        Tier::B | Tier::C => ("需要你确认", Tone::Accent),
    }
}

/// 动作标签；没有对应界面说法的动作不显示
fn action_chip(action: &Action) -> Option<(&'static str, Tone)> {
    match action {
        Action::Uninstall(_) => Some(("卸载", Tone::Danger)),
        Action::Disable(_) => Some(("停用，可恢复", Tone::Warning)),
        Action::RevokeOverlay(_) => Some(("关闭悬浮窗权限", Tone::Accent)),
        Action::RevokeRequestInstall(_) => Some(("禁止安装未知应用", Tone::Accent)),
        Action::RemoveAccessibility(_) => Some(("关闭无障碍服务", Tone::Accent)),
        Action::RemoveNotificationListener(_) => Some(("关闭通知读取", Tone::Accent)),
        Action::Enable(_) | Action::RestoreAppOp(_) | Action::Review(_) => None,
    }
}

/// 在手机上打开一个系统设置页
fn open_setting(serial: &str, command: String) -> Task<Message> {
    // 没连手机时按钮本来就是灰的，走到这里什么都不做
    if serial.is_empty() {
        return Task::none();
    }
    if !is_safe_setting_command(&command) {
        // 不执行，但不能悄悄吞掉：否则点了按钮没有任何反应。
        // 走和「打开失败」同一条提示，告诉人可以按卡片里的路径手动找
        return Task::done(Message::SettingOpened {
            command,
            result: Err("这条指引里的打开命令不在允许的范围内（只能打开系统设置页）".to_string()),
        });
    }
    let serial = serial.to_string();
    let opened = command.clone();
    Task::perform(
        smol::unblock(move || ACommand::new().shell(&serial).raw(&command).map(|_| ())),
        move |result| Message::SettingOpened {
            command: opened,
            result,
        },
    )
}

/// 规则库可以远程更新，所以不能它给什么命令就执行什么：只放行
/// 「打开系统设置页」这一种写法——`am start -a android.settings.<名字>`。
///
/// 只查前缀不够：`adb shell` 会把整条字符串再交给手机上的 sh 解释一遍，
/// `am start -a android.settings.X; rm -rf …`、`$(…)`、反引号都能过前缀检查。
/// 所以前缀之后只允许出现设置 action 名字本身的字符（大写字母、数字、下划线、点），
/// 有别的任何东西（空白、`;`、`&`、`|`、`$`、引号……）一律不执行
#[must_use]
fn is_safe_setting_command(command: &str) -> bool {
    const SAFE_PREFIX: &str = "am start -a android.settings.";
    let Some(action) = command.strip_prefix(SAFE_PREFIX) else {
        return false;
    };
    !action.is_empty()
        && action
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_' || c == '.')
}

#[cfg(test)]
// 动效测试断言的是精确的起点 / 终点值（0、0.5、1），不是「差不多」
#[allow(clippy::float_cmp, reason = "见上")]
pub(crate) mod tests {
    use super::*;
    use cyp_core::cyp::checkup::Severity;
    use cyp_core::cyp::device_info::DeviceInfo;
    use std::time::Duration;

    /// 动效中间帧用（`gui.rs` 的截图）：体检完、刚换到 `step` 的那一刻
    pub(crate) fn moved_to(step: Step) -> Elder {
        let mut view = reviewed();
        view.goto(step);
        view
    }

    /// 动效中间帧用：刚弹出卸载确认的那一刻
    pub(crate) fn confirm_opened() -> Elder {
        let mut view = moved_to(Step::Review);
        let _ = view.update("serial", None, Message::StartFix);
        assert!(view.confirm_fix);
        view
    }

    /// 动效中间帧用：刚勾上「建议处理」里第一项的那一刻
    pub(crate) fn first_row_toggled() -> Elder {
        let mut view = moved_to(Step::Review);
        let _ = view.update(
            "serial",
            None,
            Message::ToggleFinding("rogue".to_string(), true),
        );
        view
    }

    /// 动效中间帧用：清理刚开始的那一刻（确认页，擦痕亮点开始滑动）
    pub(crate) fn busy_wiping() -> Elder {
        let mut view = reviewed();
        view.goto(Step::Review);
        view.set_running(Some(Job::Fix));
        view.progress_cache = (0, "正在清理，先保存一份快照…".to_string());
        view
    }

    /// 动效中间帧用：刚开始读应用名称的那一刻（体检页 37%，占位条开始呼吸）
    pub(crate) fn busy_reading() -> Elder {
        let mut view = Elder::default();
        view.goto(Step::Checkup);
        view.set_running(Some(Job::Labels));
        view.progress_cache = (37, "正在读取应用列表".to_string());
        view.sync_progress();
        view
    }

    /// 和外壳（`gui.rs`）一样的盖法：有确认弹窗时盖在整块内容上，进度跟着弹窗的补间走
    fn with_dialog<'a>(
        view: &'a Elder,
        base: impl Into<Element<'a, Message, Theme, Renderer>>,
    ) -> Element<'a, Message, Theme, Renderer> {
        let now = motion::now();
        match view.dialog_progress(now) {
            Some(progress) => crate::widgets::modal::Modal::new(base.into(), view.confirm_dialog())
                .progress(motion::ease_out(progress))
                .on_blur(Message::CancelFix)
                .into(),
            None => base.into(),
        }
    }

    fn finding(id: &str, tier: Tier, severity: Severity, action: Action) -> Finding {
        Finding {
            id: id.to_string(),
            package: format!("com.example.{id}"),
            label: Some(format!("应用{id}")),
            kind: "rogue_app".to_string(),
            tier,
            severity,
            title: format!("应用「{id}」曾被通报"),
            detail: "检测到的行为".to_string(),
            evidence: vec!["https://example.test/evidence".to_string()],
            suggested: action,
        }
    }

    /// 停在确认页的状态，给外壳的截图用（`gui.rs` 的测试拿不到这里的私有字段）
    pub(crate) fn reviewed_at_review() -> Elder {
        let mut view = reviewed();
        view.step = Step::Review;
        view
    }

    /// 一台序列号为 `serial` 的手机体检完、停在确认页的状态
    fn reviewed() -> Elder {
        let mut view = Elder::default();
        view.device = Some("serial".to_string());
        view.checkup = Some(CheckupResult {
            findings: vec![
                finding(
                    "rogue",
                    Tier::A,
                    Severity::High,
                    Action::Uninstall("com.example.rogue".into()),
                ),
                finding(
                    "bloat",
                    Tier::A,
                    Severity::Medium,
                    Action::Disable("com.example.bloat".into()),
                ),
                finding(
                    "overlay",
                    Tier::B,
                    Severity::Medium,
                    Action::RevokeOverlay("com.example.overlay".into()),
                ),
                finding(
                    "notice",
                    Tier::C,
                    Severity::Low,
                    Action::Review("com.example.notice".into()),
                ),
            ],
            scanned_apps: 42,
            ..CheckupResult::default()
        });
        view.selected = view
            .checkup
            .as_ref()
            .expect("checkup is set")
            .findings
            .iter()
            .map(|finding| (finding.id.clone(), finding.tier == Tier::A))
            .collect();
        view
    }

    // ------------------------------------------------------------------
    // README 的截图：真管线 + 假手机
    // ------------------------------------------------------------------

    /// 演示用的那台手机（和 `gui.rs` 测试里的 `phone()` 是同一个序列号）
    const DEMO_SERIAL: &str = "9f8e7d6c";

    /// 演示到某一步的界面，给 README 的截图用（`gui.rs` 的 `readme_screenshots_render`）。
    ///
    /// 体检结果走真实的 `checkup::analyze`：标题、证据、分档和真机上看到的一字不差。
    /// 「这台手机上装了什么」是编的——第三方应用是虚构的（包名都在 `com.example` 下），
    /// 被通报的应用和预装组件取自真实的规则库条目
    pub(crate) fn demo_at(step: Step) -> Elder {
        let checkup = demo_checkup();
        let mut view = Elder {
            device: Some(DEMO_SERIAL.to_string()),
            brand: Some("xiaomi".to_string()),
            selected: checkup
                .findings
                .iter()
                .map(|finding| {
                    (
                        finding.id.clone(),
                        DEMO_PICKED.contains(&finding.id.as_str()),
                    )
                })
                .collect(),
            execution: Some(demo_execution(&checkup.findings)),
            ..Elder::default()
        };
        view.checkup = Some(checkup);
        view.init_harden();
        if step == Step::Report {
            view.harden_done.push(DoneItem {
                id: "close_usb_debugging".to_string(),
                title: hardening::auto_items()[0].title.clone(),
                ok: true,
            });
        }
        view.step = step;
        view
    }

    /// 演示时在确认页上勾选的发现项：两个 A 档，外加悬浮窗和两个预装组件。
    /// 留一个「多看阅读」不勾，截图里看得出勾与不勾的区别
    const DEMO_PICKED: [&str; 5] = [
        "rogue:cjiaop.vnapd.navodeqw",
        "silent_install:com.example.assistant",
        "overlay:com.example.weather",
        "vendor_bloat:com.dragon.read",
        "vendor_bloat:cn.wps.moffice_eng",
    ];

    /// 演示用的体检进行中：读到一半应用名称（37%）
    pub(crate) fn demo_checking() -> Elder {
        let mut view = Elder {
            device: Some(DEMO_SERIAL.to_string()),
            step: Step::Checkup,
            ..Elder::default()
        };
        view.set_running(Some(Job::Labels));
        view.progress_cache = (37, "正在读取应用名称 14/38…".to_string());
        view.sync_progress();
        view
    }

    /// 演示用的卸载确认弹窗
    pub(crate) fn demo_confirm() -> Elder {
        let mut view = demo_at(Step::Review);
        view.confirm_fix = true;
        view
    }

    /// 一台普通国行小米上常见的第三方应用：从自带的应用商店装、没有危险开关、最近用过，
    /// 体检对它们无话可说。放在这里只是让「共检查 N 个应用」像个真数字
    const QUIET_APPS: [&str; 31] = [
        "com.tencent.mobileqq",
        "com.eg.android.AlipayGphone",
        "com.taobao.taobao",
        "com.jingdong.app.mall",
        "com.xingin.xhs",
        "com.ss.android.ugc.aweme",
        "com.tencent.qqlive",
        "com.qiyi.video",
        "com.netease.cloudmusic",
        "com.tencent.karaoke",
        "com.autonavi.minimap",
        "com.baidu.BaiduMap",
        "com.sdu.didi.psnger",
        "ctrip.android.view",
        "com.Meituan",
        "com.sankuai.meituan.takeoutnew",
        "com.dianping.v1",
        "com.tencent.mm",
        "com.tencent.WBlogS",
        "com.zhihu.android",
        "com.xueqiu.android",
        "com.unionpay",
        "com.icbc",
        "com.chinamworld.main",
        "com.android.bankabc",
        "com.cmbchina.ccd.pluto",
        "com.MobileTicket",
        "tv.danmaku.bili",
        "com.ss.android.article.news",
        "com.kugou.android",
        "com.tencent.soter.soterserver",
    ];

    /// 小米自带的应用商店
    const DEMO_STORE: &str = "com.miui.market";

    /// 演示用的手机：一台国行小米 14
    fn demo_device() -> DeviceInfo {
        use cyp_core::cyp::device_info::{Region, Rom, Vendor};

        DeviceInfo {
            vendor: Vendor::Xiaomi,
            rom: Rom::Hyperos,
            rom_version: Some("2.0".to_string()),
            region: Region::China,
            brand: "Xiaomi".to_string(),
            manufacturer: "Xiaomi".to_string(),
            model: "23127PN0CC".to_string(),
            market_name: Some("Xiaomi 14".to_string()),
            android_version: "14".to_string(),
            sdk: 34,
            security_patch: None,
            abi: None,
            adb_capable: true,
        }
    }

    /// 这台手机上的第三方应用：`QUIET_APPS` 里的正常应用，加 6 个各有问题的
    fn demo_apps() -> Vec<appinfo::ThirdPartyApp> {
        use appinfo::OpMode;

        let installed = |package: &str, installer: Option<&str>| appinfo::ThirdPartyApp {
            package: package.to_string(),
            installer: installer.map(str::to_string),
            version_name: Some("12.3.0".to_string()),
            first_install: Some("2025-03-08 10:24:00".to_string()),
            last_used: Some("2026-12-21 20:14:00".to_string()),
            ..appinfo::ThirdPartyApp::default()
        };

        let mut apps: Vec<appinfo::ThirdPartyApp> = QUIET_APPS
            .iter()
            .map(|&package| installed(package, Some(DEMO_STORE)))
            .collect();

        // 被主管部门通报过的应用（规则库里的真实条目）
        apps.push(installed("cjiaop.vnapd.navodeqw", Some(DEMO_STORE)));

        // 能不经确认装应用，而且自己就是用安装包文件装的
        let mut assistant = installed(
            "com.example.assistant",
            Some("com.google.android.packageinstaller"),
        );
        assistant.request_install = OpMode::Allowed;
        apps.push(assistant);

        // 开着悬浮窗权限
        let mut weather = installed("com.example.weather", Some(DEMO_STORE));
        weather.overlay = OpMode::Allowed;
        apps.push(weather);

        // 上次体检之后才装的
        let mut coupons = installed("com.example.coupons", None);
        coupons.first_install = Some("2026-12-19 16:05:00".to_string());
        coupons.last_used = Some("2026-12-19 16:09:00".to_string());
        apps.push(coupons);

        // 半年多没打开过
        let mut game = installed("com.example.puzzle", Some(DEMO_STORE));
        game.days_unused = Some(210);
        apps.push(game);

        // 被第三方手机助手装进来的
        apps.push(installed(
            "com.example.news",
            Some("com.tencent.android.qqdownloader"),
        ));

        apps
    }

    /// 演示用的体检结果：一台国行小米 14，装着几个虚构的应用、一个被通报的应用，
    /// 外加三个还在启用的预装组件。发现项由真实的 `checkup::analyze` 得出
    fn demo_checkup() -> CheckupResult {
        use cyp_core::cyp::history::{PreviousApp, PreviousScan};
        use cyp_core::uad_lists::PackageState;

        let device = demo_device();
        let apps = demo_apps();

        let labels: HashMap<String, String> = [
            ("com.example.assistant", "惠购助手"),
            ("com.example.weather", "天气精灵"),
            ("com.example.coupons", "天天领红包"),
            ("com.example.puzzle", "连连看"),
            ("com.example.news", "惠看新闻"),
        ]
        .into_iter()
        .map(|(package, label)| (package.to_string(), label.to_string()))
        .collect();

        // 上次体检（11 月 20 日）时除了「天天领红包」都在
        let previous = PreviousScan {
            scanned_at: "2026-11-20 10:02:00".to_string(),
            device: device.summary(),
            apps: apps
                .iter()
                .filter(|app| app.package != "com.example.coupons")
                .map(|app| (app.package.clone(), PreviousApp::default()))
                .collect(),
        };

        let snapshot = appinfo::ThirdPartySnapshot {
            apps,
            ..appinfo::ThirdPartySnapshot::default()
        };

        // 设备上还在启用的三个预装组件：都是规则库里简易模式可见的真实条目
        let system_states: HashMap<String, PackageState> =
            ["com.dragon.read", "cn.wps.moffice_eng", "com.duokan.reader"]
                .into_iter()
                .map(|package| (package.to_string(), PackageState::Enabled))
                .collect();

        let findings = checkup::analyze(&checkup::Input {
            device: &device,
            snapshot: &snapshot,
            labels: &labels,
            system_states: Some(&system_states),
            previous: Some(&previous),
        });

        CheckupResult {
            device_summary: device.summary(),
            settings_backup: checkup::settings_backup(&snapshot),
            scanned_apps: snapshot.apps.len(),
            new_apps: findings
                .iter()
                .filter(|finding| finding.kind == "new_app")
                .map(|finding| finding.package.clone())
                .collect(),
            findings,
            warnings: Vec::new(),
            device,
        }
    }

    /// 演示用的清理结果：确认页上勾着的 5 项都成功了
    fn demo_execution(findings: &[Finding]) -> ExecutionReport {
        ExecutionReport {
            dry_run: false,
            applied: DEMO_PICKED
                .iter()
                .map(|id| {
                    let finding = findings
                        .iter()
                        .find(|finding| finding.id == *id)
                        .unwrap_or_else(|| panic!("演示数据里没有发现项 {id}"));
                    AppliedAction {
                        action: finding.suggested.clone(),
                        ok: true,
                        output: "Success".to_string(),
                        verified: Some(true),
                    }
                })
                .collect(),
            backup_path: Some(
                r"C:\Users\child\Documents\cyp\9f8e7d6c\cyp_20261223_101542.json".to_string(),
            ),
            warnings: Vec::new(),
        }
    }

    /// 红线 3：勾选里有卸载时，必须先经过确认弹窗，不能直接开始
    #[test]
    fn uninstall_needs_confirmation_before_fixing() {
        let mut view = reviewed();
        let picked = view.picked();
        assert!(
            picked
                .iter()
                .any(|f| matches!(f.suggested, Action::Uninstall(_)))
        );

        let _ = view.update("serial", None, Message::StartFix);
        assert!(view.confirm_fix, "应弹出确认");
        assert!(!view.is_busy(), "确认之前不能开始清理");

        let _ = view.update("serial", None, Message::CancelFix);
        assert!(!view.confirm_fix && !view.is_busy(), "返回检查后什么都不做");

        let _ = view.update("serial", None, Message::StartFix);
        let _ = view.update("serial", None, Message::ConfirmFix);
        assert!(!view.confirm_fix);
        assert!(view.is_busy(), "确认后才开始清理");
    }

    /// 只勾了停用 / 收回权限时不弹窗（都可恢复）
    #[test]
    fn reversible_actions_start_without_dialog() {
        let mut view = reviewed();
        view.selected.insert("rogue".to_string(), false);
        let _ = view.update("serial", None, Message::StartFix);
        assert!(!view.confirm_fix);
        assert!(view.is_busy());
    }

    #[test]
    fn empty_selection_skips_to_hardening() {
        let mut view = reviewed();
        view.selected.clear();
        let _ = view.update("serial", None, Message::StartFix);
        assert_eq!(view.step, Step::Harden);
        assert!(!view.is_busy());
        assert!(view.execution.is_none());
    }

    #[test]
    fn checkup_without_phone_does_not_start() {
        let mut view = Elder::default();
        let _ = view.update("", None, Message::StartCheckup);
        assert_eq!(view.step, Step::Connect);
        assert!(!view.is_busy());
        assert!(view.error.is_some());
    }

    /// 体检结果只对体检过的那台手机有效：换了手机之后，
    /// 不能拿上一台的体检结果去清理现在连着的这台
    #[test]
    fn checkup_results_only_apply_to_the_phone_they_came_from() {
        let mut view = reviewed();
        let _ = view.update("other-phone", None, Message::StartFix);
        assert!(!view.is_busy(), "换了一台手机后不能开始清理");
        assert!(view.error.is_some(), "要说明为什么没开始");
        assert!(!view.confirm_fix, "不能先弹出另一台手机的「确认卸载」");

        // 确认弹窗开着的时候换了手机，再点确认：同样不执行
        let _ = view.update("", None, Message::DismissError);
        let _ = view.update("serial", None, Message::StartFix);
        assert!(view.confirm_fix);
        let _ = view.update("other-phone", None, Message::ConfirmFix);
        assert!(!view.is_busy());
        assert!(!view.confirm_fix);
        assert!(view.error.is_some());

        // 还是原来那台：照常走「确认 → 开始」
        let _ = view.update("", None, Message::DismissError);
        let _ = view.update("serial", None, Message::StartFix);
        assert!(view.confirm_fix);
        let _ = view.update("serial", None, Message::ConfirmFix);
        assert!(view.is_busy());
    }

    /// 勾选的加固项也来自这台手机的体检流程，不能执行到中途换上的另一台上
    #[test]
    fn hardening_picks_do_not_run_on_another_phone() {
        let mut view = reviewed();
        view.step = Step::Harden;
        view.init_harden();
        let id = hardening::auto_items()[0].id.clone();
        view.harden_pick.insert(id, true);

        let _ = view.update("other-phone", None, Message::GoReport);
        assert!(!view.is_busy());
        assert!(view.error.is_some());
        assert_eq!(view.step, Step::Harden, "不能跳到报告页");

        // 没勾任何加固项时只是看报告，和手机无关
        view.harden_pick.clear();
        let _ = view.update("", None, Message::DismissError);
        let _ = view.update("other-phone", None, Message::GoReport);
        assert!(!view.is_busy());
        assert_eq!(view.step, Step::Report);
    }

    #[test]
    fn switching_phones_mid_checkup_discards_the_result() {
        // 读应用名期间换机：应用名是从 phone-a 读的，不能接着给 phone-b 体检
        {
            let mut view = Elder::default();
            let _ = view.update("phone-a", None, Message::StartCheckup);
            assert!(view.is_busy());
            let _ = view.update("phone-b", None, Message::LabelsReady(Ok(HashMap::new())));
            assert!(!view.is_busy());
            assert_eq!(view.step, Step::Connect);
            assert!(view.checkup.is_none());
            assert!(view.error.is_some());
        }

        // 体检完成前断开：结果同样作废
        {
            let mut view = Elder::default();
            let _ = view.update("phone-a", None, Message::StartCheckup);
            let _ = view.update("phone-a", None, Message::LabelsReady(Ok(HashMap::new())));
            let _ = view.update("", None, Message::CheckupDone(Box::default()));
            assert!(!view.is_busy());
            assert_eq!(view.step, Step::Connect);
            assert!(view.checkup.is_none());
        }

        // 一直是同一台：正常走完体检，进入确认页
        {
            let mut view = Elder::default();
            let _ = view.update("phone-a", None, Message::StartCheckup);
            let _ = view.update("phone-a", None, Message::LabelsReady(Ok(HashMap::new())));
            let _ = view.update("phone-a", None, Message::CheckupDone(Box::default()));
            assert_eq!(view.step, Step::Review);
            assert!(!view.is_busy());
            assert!(view.error.is_none());
        }
    }

    /// 规则库里的命令不能随便执行：只放行「打开系统设置页」
    #[test]
    fn only_settings_pages_can_be_opened_on_the_phone() {
        let mut view = Elder::default();
        let _ = view.update(
            "serial",
            None,
            Message::OpenSetting("rm -rf /data/local/tmp".to_string()),
        );
        assert!(view.opened_setting.is_none());

        // 没连手机时也不执行
        let _ = view.update(
            "",
            None,
            Message::OpenSetting(
                "am start -a android.settings.APPLICATION_DEVELOPMENT_SETTINGS".to_string(),
            ),
        );
        assert!(view.opened_setting.is_none());

        let _ = view.update(
            "serial",
            None,
            Message::SettingOpened {
                command: "am start -a android.settings.APPLICATION_DEVELOPMENT_SETTINGS"
                    .to_string(),
                result: Ok(()),
            },
        );
        assert_eq!(
            view.opened_setting.as_deref(),
            Some("am start -a android.settings.APPLICATION_DEVELOPMENT_SETTINGS")
        );
    }

    /// `adb shell` 会把整条字符串再交给手机上的 sh 解释一遍，
    /// 所以前缀之后不能再有任何 shell 语法
    #[test]
    fn setting_command_rejects_shell_syntax_after_the_prefix() {
        let ok = [
            "am start -a android.settings.APPLICATION_DEVELOPMENT_SETTINGS",
            "am start -a android.settings.PRIVACY_SETTINGS",
            "am start -a android.settings.NOTIFICATION_SETTINGS",
            "am start -a android.settings.SECURITY_SETTINGS2",
        ];
        for command in ok {
            assert!(is_safe_setting_command(command), "should allow {command}");
        }

        let bad = [
            "am start -a android.settings.X; rm -rf /data/local/tmp",
            "am start -a android.settings.X && pm list packages",
            "am start -a android.settings.X | sh",
            "am start -a android.settings.X $(pm list packages)",
            "am start -a android.settings.X `pm list packages`",
            "am start -a android.settings.X\n rm -rf /",
            "am start -a android.settings.X &",
            "am start -a android.settings.X -n com.other/.Activity",
            "am start -a android.settings.",
            "am start -a android.settings",
            "am start -a android.settings.X; rm -rf /data/local/tmp",
            "su -c 'am start -a android.settings.X'",
            "",
        ];
        for command in bad {
            assert!(
                !is_safe_setting_command(command),
                "should reject {command:?}"
            );
        }
    }

    #[test]
    fn summary_counts_each_kind_of_action() {
        let mut view = reviewed();
        // 「仅提醒」的那一项勾不勾都不计入
        view.selected.insert("notice".to_string(), true);
        assert_eq!(
            summarize(&view.picked()),
            "卸载 1 个应用，停用 1 个系统组件"
        );
        view.selected.insert("overlay".to_string(), true);
        assert_eq!(
            summarize(&view.picked()),
            "卸载 1 个应用，停用 1 个系统组件，收回 1 项权限"
        );
        assert_eq!(summarize(&[]), "");
    }

    #[test]
    fn chips_follow_tier_and_action() {
        assert_eq!(
            tier_chip(&finding(
                "a",
                Tier::A,
                Severity::High,
                Action::Uninstall(String::new())
            )),
            ("严重", Tone::Danger)
        );
        assert_eq!(
            tier_chip(&finding(
                "a",
                Tier::A,
                Severity::Low,
                Action::Disable(String::new())
            )),
            ("建议处理", Tone::Warning)
        );
        assert_eq!(
            tier_chip(&finding(
                "b",
                Tier::B,
                Severity::Low,
                Action::Review(String::new())
            )),
            ("需要你确认", Tone::Accent)
        );
        assert_eq!(action_chip(&Action::Review(String::new())), None);
        assert_eq!(
            action_chip(&Action::Disable(String::new())),
            Some(("停用，可恢复", Tone::Warning))
        );
    }

    #[test]
    fn brand_labels_are_short_and_ordered() {
        assert_eq!(short_label("小米 / 红米（MIUI、澎湃 OS）"), "小米 / 红米");
        assert_eq!(short_label("三星（One UI）"), "三星");
        let keys: Vec<&str> = BRANDS.iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(keys.first().copied(), Some("xiaomi"));
        assert_eq!(keys.last().copied(), Some("generic"));
        assert!(keys.contains(&"huawei") && keys.contains(&"oppo"));
        assert!(BRANDS.iter().all(|(_, label)| !label.contains('（')));
    }

    /// 一份像样的清理结果：两成功一失败
    fn fake_execution() -> ExecutionReport {
        ExecutionReport {
            dry_run: false,
            applied: vec![
                AppliedAction {
                    action: Action::Disable("com.example.bloat".to_string()),
                    ok: true,
                    output: "done".to_string(),
                    verified: Some(true),
                },
                AppliedAction {
                    action: Action::Uninstall("com.example.rogue".to_string()),
                    ok: true,
                    output: "Success".to_string(),
                    verified: Some(true),
                },
                AppliedAction {
                    action: Action::RevokeOverlay("com.example.overlay".to_string()),
                    ok: false,
                    output: "java.lang.SecurityException".to_string(),
                    verified: None,
                },
            ],
            backup_path: Some(r"C:\Users\child\Documents\cyp-backup\ABC123-20261221".to_string()),
            ..ExecutionReport::default()
        }
    }

    /// 每一屏在深浅两套主题下都真的画出来：不 panic，也不是空白。
    /// 设 `CYP_UI_SNAPSHOTS=1` 跑时，截图落在 `target/ui-snapshots/`，可以打开来看
    #[test]
    fn every_screen_renders() {
        use crate::snapshot::both_themes;

        let mut view = Elder::default();
        both_themes("elder-01-connect-no-phone", || view.view("", ""));
        both_themes("elder-01-connect", || view.view("ABC123", "Pixel 7"));

        view.step = Step::Checkup;
        view.progress_cache = (72, "正在对照规则库检查 24/61…".to_string());
        both_themes("elder-02-checking", || view.view("ABC123", "Pixel 7"));

        view = reviewed();
        view.step = Step::Review;
        both_themes("elder-03-review", || view.view("ABC123", "Pixel 7"));

        // 弹窗里要列得出应用名，所以在还勾着「rogue」的时候截图
        view.confirm_fix = true;
        both_themes("elder-03-uninstall-confirm", || {
            with_dialog(&view, view.view("ABC123", "Pixel 7"))
        });

        view.confirm_fix = false;
        view.selected.clear();
        both_themes("elder-03-review-nothing-picked", || {
            view.view("ABC123", "Pixel 7")
        });

        view.fail(
            "清理没有执行，手机没有被改动",
            "快照没有保存成功。可以回到第一步重新体检。",
        );
        both_themes("elder-error-banner", || view.view("ABC123", "Pixel 7"));

        view = reviewed();
        view.set_running(Some(Job::Fix));
        both_themes("elder-03b-cleaning", || view.view("ABC123", "Pixel 7"));

        view = reviewed();
        view.execution = Some(fake_execution());
        view.init_harden();
        view.step = Step::Harden;
        both_themes("elder-04-harden", || view.view("ABC123", "Pixel 7"));
        view.harden_pick
            .insert("close_usb_debugging".to_string(), true);
        both_themes("elder-04-harden-picked", || view.view("ABC123", "Pixel 7"));

        view.set_running(Some(Job::Harden));
        both_themes("elder-04b-hardening", || view.view("ABC123", "Pixel 7"));
        view.set_running(None);

        // GKD 卡片单独截：整页里它在折叠线以下，截不到
        view.gkd_note = Some((
            Tone::Success,
            "GKD 已装好，订阅已导入".to_string(),
            "手机上的 GKD 会自动点掉「去评分」「开启通知」这类打扰弹窗。".to_string(),
        ));
        both_themes("elder-04c-gkd-card", || view.gkd_card("ABC123"));
        view.gkd_note = None;

        view.harden_done.push(DoneItem {
            id: "close_usb_debugging".to_string(),
            title: "关闭 USB 调试".to_string(),
            ok: true,
        });
        view.step = Step::Report;
        both_themes("elder-05-report", || view.view("ABC123", "Pixel 7"));
        view.report_path = Some("cyp-report/体检报告.md".to_string());
        both_themes("elder-05-report-saved", || view.view("ABC123", "Pixel 7"));

        // 什么都不用清理的那一轮
        view = Elder::default();
        view.checkup = Some(CheckupResult::default());
        view.execution = None;
        view.init_harden();
        view.step = Step::Report;
        both_themes("elder-05-report-nothing-done", || {
            view.view("ABC123", "Pixel 7")
        });
    }

    // ------------------------------------------------------------------
    // 动效：在固定的时刻上断言「画出来是多少」。
    // 所有动作都在 `t0` 这一刻发生，之后每 +N 毫秒看一眼
    // ------------------------------------------------------------------

    fn t0() -> Instant {
        static START: LazyLock<Instant> = LazyLock::new(Instant::now);
        *START
    }

    fn ms(after: u64) -> Duration {
        Duration::from_millis(after)
    }

    fn near(actual: f32, expected: f32, what: &str) {
        assert!(
            (actual - expected).abs() < 1e-3,
            "{what}：应该是 {expected}，实际 {actual}"
        );
    }

    /// 换页：新页面落位、侧栏高亮滑过去、刚做完的那一步弹一下；都停下来以后不再要帧
    #[test]
    fn changing_step_drives_enter_indicator_and_pop() {
        let t0 = t0();
        // 先按真实流程走到「确认清理」（侧栏高亮这时停在第 3 行），再换到下一步
        let mut view = reviewed();
        motion::with_clock(t0, || view.goto(Step::Review));
        let later = t0 + ms(1000);
        motion::with_clock(later, || view.goto(Step::Harden));

        near(view.enter_at(later), 0.0, "刚切过来时标题是透明的");
        let halfway = view.enter_at(later + ms(110));
        assert!(
            halfway > 0.5 && halfway < 1.0,
            "换页中途应该落了一大半：{halfway}"
        );
        near(view.enter_at(later + ms(220)), 1.0, "换页结束");

        near(view.sidebar_indicator(later), 2.0, "高亮从「确认清理」出发");
        let sliding = view.sidebar_indicator(later + ms(120));
        assert!(
            sliding > 2.0 && sliding < 3.0,
            "高亮应该滑到两步之间：{sliding}"
        );
        near(
            view.sidebar_indicator(later + ms(240)),
            3.0,
            "高亮停在「加固」",
        );

        // 刚做完的是「确认清理」，只有它弹
        let pops = view.step_pops(later + ms(90));
        near(pops[2], 0.5, "刚做完的那一步弹到一半");
        assert!(
            pops.iter()
                .enumerate()
                .filter(|(index, _)| *index != 2)
                .all(|(_, pop)| *pop == 1.0),
            "别的步骤不弹：{pops:?}"
        );

        assert!(view.is_animating(later + ms(50)));
        assert!(
            !view.is_animating(later + ms(300)),
            "都停下来之后不该再要帧"
        );
    }

    /// 回头（换了一台手机）不算「做完」：没有任何步骤弹
    #[test]
    fn going_backwards_pops_nothing() {
        let t0 = t0();
        let mut view = reviewed();
        motion::with_clock(t0, || view.goto(Step::Review));
        let later = t0 + ms(1000);
        motion::with_clock(later, || view.goto(Step::Connect));
        assert_eq!(view.step_pops(later + ms(90)), [1.0; 5]);
        near(
            view.sidebar_indicator(later + ms(240)),
            0.0,
            "高亮滑回第一步",
        );
    }

    /// 勾选：勾选框弹一下再恢复；没点的行不弹；弹完再点会重新弹
    #[test]
    fn toggling_a_row_pops_once_and_replays() {
        let t0 = t0();
        motion::with_clock(t0, || {
            let mut view = reviewed();
            let _ = view.update(
                "serial",
                None,
                Message::ToggleFinding("rogue".to_string(), true),
            );
            assert_eq!(view.selected.get("rogue"), Some(&true));
            near(view.pop_at("rogue", t0), 0.0, "点下去的那一下");
            near(view.pop_at("rogue", t0 + ms(90)), 0.5, "弹到最高点");
            near(view.pop_at("rogue", t0 + ms(180)), 1.0, "恢复");
            near(view.pop_at("bloat", t0 + ms(90)), 1.0, "没点的行不弹");
            assert!(view.is_animating(t0 + ms(60)));
            assert!(!view.is_animating(t0 + ms(300)));

            let later = t0 + ms(1000);
            motion::with_clock(later, || {
                let _ = view.update(
                    "serial",
                    None,
                    Message::ToggleFinding("rogue".to_string(), false),
                );
            });
            assert_eq!(view.selected.get("rogue"), Some(&false));
            near(view.pop_at("rogue", later), 0.0, "再点一次从头弹");
        });
    }

    /// 进度：百分比平滑地追上后台报的数；阶段刚做完时对勾弹一下；
    /// 忙碌时的循环从后台工作开始的那一刻起算，停下就归零
    #[test]
    fn progress_eases_to_the_reported_value_and_finished_stages_pop() {
        let t0 = t0();
        motion::with_clock(t0, || {
            let mut view = Elder::default();
            view.set_running(Some(Job::Checkup));
            view.progress_cache = (37, "正在读取应用列表".to_string());
            view.sync_progress();

            near(view.shown_percent(t0), 0.0, "从 0 出发");
            let midway = view.shown_percent(t0 + ms(200));
            assert!(
                midway > 18.0 && midway < 37.0,
                "一半时间应该走过半（减速曲线）：{midway}"
            );
            near(view.shown_percent(t0 + ms(400)), 37.0, "追上后台报的数");
            assert_eq!(
                view.stages,
                [StepState::Current, StepState::Todo, StepState::Todo],
                "37%：还在读应用名"
            );

            near(
                view.wipe_loop.at(t0, motion::duration::SWEEP),
                0.0,
                "亮点从左边出发",
            );
            near(
                view.wipe_loop.at(t0 + ms(700), motion::duration::SWEEP),
                1.0,
                "滑到最右边",
            );

            let later = t0 + ms(400);
            motion::with_clock(later, || {
                view.progress_cache = (100, "整理结果".to_string());
                view.sync_progress();
            });
            let mid = later + ms(90);
            near(
                view.stage_pops[0].at(mid, 0, motion::duration::POP),
                0.5,
                "第一阶段",
            );
            near(
                view.stage_pops[1].at(mid, 0, motion::duration::POP),
                0.5,
                "第二阶段",
            );
            near(
                view.stage_pops[2].at(mid, 0, motion::duration::POP),
                1.0,
                "第三阶段刚开始，不弹",
            );
            assert_eq!(
                view.stages,
                [StepState::Done, StepState::Done, StepState::Current]
            );

            motion::with_reduced(false, || assert!(view.is_animating(later + ms(600))));
            view.set_running(None);
            near(
                view.wipe_loop.at(later + ms(700), motion::duration::SWEEP),
                0.0,
                "停下就不画",
            );
            motion::with_reduced(false, || {
                assert!(!view.is_animating(later + ms(600)), "空闲时不要帧");
            });
        });
    }

    /// 弹窗：进场淡入、退场淡出后才拿掉；开着的时候不管补间停在哪都一定看得见
    #[test]
    fn dialog_fades_in_then_out_and_is_never_invisible_while_open() {
        let t0 = t0();
        motion::with_clock(t0, || {
            let mut view = reviewed();
            let _ = view.update("serial", None, Message::StartFix);
            assert!(view.confirm_fix);
            assert_eq!(view.dialog_progress(t0), Some(0.0));
            let midway = view.dialog_progress(t0 + ms(90)).expect("进场途中也要画");
            assert!(midway > 0.0 && midway < 1.0, "{midway}");
            near(
                view.dialog_progress(t0 + ms(180)).expect("进场完成"),
                1.0,
                "进场完成",
            );

            let later = t0 + ms(1000);
            motion::with_clock(later, || {
                let _ = view.update("serial", None, Message::CancelFix);
            });
            assert!(!view.confirm_fix);
            assert!(view.dialog_closing, "淡完之前还在退场");
            let fading = view
                .dialog_progress(later + ms(60))
                .expect("退场途中还看得见");
            assert!(fading > 0.0 && fading < 1.0, "{fading}");
            assert_eq!(view.dialog_progress(later + ms(200)), None, "淡完了才拿掉");
            // 外壳在这一帧上收尾
            motion::with_clock(later + ms(200), || view.settle());
            assert!(!view.dialog_closing);

            // 直接写开关（测试里常这样）：按完全显示画
            view.confirm_fix = true;
            assert_eq!(view.dialog_progress(later + ms(300)), Some(1.0));
        });
    }

    /// 擦痕的亮点在两头也要看得见。直接画出来数像素：
    /// `FillPortion(0)` 在这版 iced 里会占满整行、把亮点挤没（见 [`portion`]），
    /// 体检刚开始的 0% 和滑动擦痕的两端都栽在这上面
    #[test]
    fn wipe_lead_stays_visible_at_both_ends() {
        use crate::snapshot::shot;
        use iced::Size;

        /// 这条线宽 400；返回亮点（颜色 `lead`）像素落在的范围
        fn lead_of(wipe: &Wipe, lead: iced::Color) -> (u32, u32) {
            /// 颜色分量换成 0..=255 的整数，好和截图里的字节比
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "0..=1 的颜色分量乘 255 取整，不会溢出"
            )]
            fn byte(component: f32) -> i32 {
                (component * 255.0).round() as i32
            }

            let line: Element<'static, Message, Theme, Renderer> =
                container(wipe_line(wipe)).into();
            let width = 400.0;
            let image = shot(line, Theme::Light, Size::new(width, 8.0), 1.0);
            let expected = [byte(lead.r), byte(lead.g), byte(lead.b)];
            let found: Vec<String> = (0..image.width)
                .map(|x| image.pixel(x, 1))
                .scan(None, |previous, px| {
                    let rgb = [px[0], px[1], px[2]];
                    // 只在颜色变化的地方留一个，失败时打印得出每一段的范围
                    let changed = previous.map(|p: [u8; 3]| p) != Some(rgb);
                    if changed {
                        *previous = Some(rgb);
                    }
                    changed.then_some(rgb)
                })
                .flatten()
                .map(|rgb| format!("{rgb:?}"))
                .collect();
            let pixels: Vec<u32> = (0..image.width)
                .filter(|x| {
                    let px = image.pixel(*x, 1);
                    (0..3).all(|channel| (i32::from(px[channel]) - expected[channel]).abs() <= 1)
                })
                .collect();
            let first = pixels
                .first()
                .copied()
                .unwrap_or_else(|| panic!("要有亮点 {expected:?}；这条线上是 {found:?}"));
            let last = pixels.last().copied().expect("上面已经确认有亮点");
            (first, last)
        }

        let tokens = Theme::Light.tokens();
        // 体检进度：擦过的是主色，亮点是亮一点的蓝。0% 时亮点在最左边，100% 时在最右边
        for (progress, at_left) in [(0.0, true), (1.0, false)] {
            let (first, last) = lead_of(
                &Wipe {
                    progress,
                    sweep: None,
                },
                tokens.accent_bright,
            );
            if at_left {
                assert!(
                    first <= 1 && (26..=28).contains(&last),
                    "0%：{first}..={last}"
                );
            } else {
                assert!(
                    (372..=374).contains(&first) && last >= 398,
                    "100%：{first}..={last}"
                );
            }
        }

        // 滑动的擦痕：亮点是主色。从左端出发、到右端折返
        for (sweep, at_left) in [(0.0, true), (1.0, false)] {
            let (first, last) = lead_of(
                &Wipe {
                    progress: 0.0,
                    sweep: Some(sweep),
                },
                tokens.accent,
            );
            if at_left {
                assert!(
                    first <= 1 && (26..=28).contains(&last),
                    "左端：{first}..={last}"
                );
            } else {
                assert!(
                    (372..=374).contains(&first) && last >= 398,
                    "右端：{first}..={last}"
                );
            }
        }

        // 走到中间：亮点在正中
        let (first, last) = lead_of(
            &Wipe {
                progress: 0.5,
                sweep: None,
            },
            tokens.accent_bright,
        );
        assert!(
            (184..=188).contains(&first) && (210..=214).contains(&last),
            "{first}..={last}"
        );
    }

    /// 系统关了「动画效果」：每一样都直接落在终态，空闲时不要帧
    #[test]
    fn reduced_motion_lands_everything_on_its_end_state() {
        let t0 = t0();
        motion::with_reduced(true, || {
            motion::with_clock(t0, || {
                let mut view = reviewed_at_review();
                view.goto(Step::Report);
                let next = t0 + ms(16);
                near(view.enter_at(next), 1.0, "页面直接落定");
                near(view.sidebar_indicator(next), 4.0, "高亮直接到位");
                assert_eq!(view.step_pops(next), [1.0; 5]);
                near(view.hero.at(next, 0, 320), 1.0, "对勾直接画完");
                assert!(!view.is_animating(next), "空闲时不要帧");

                view.set_running(Some(Job::Fix));
                near(
                    view.wipe_loop.at(next, motion::duration::SWEEP),
                    0.0,
                    "循环停在起点",
                );
                assert!(!view.is_animating(next), "忙碌时也不需要每帧重绘");
            });
        });
        motion::with_reduced(false, || {
            let mut view = Elder::default();
            view.set_running(Some(Job::Fix));
            assert!(view.is_animating(Instant::now()), "没关动效时忙碌循环要帧");
        });
    }
}

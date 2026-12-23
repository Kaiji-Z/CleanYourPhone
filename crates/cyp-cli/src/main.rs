#![allow(
    clippy::needless_continue,
    clippy::collapsible_if,
    clippy::uninlined_format_args,
    clippy::map_unwrap_or,
    clippy::unnecessary_wraps,
    reason = "Suppress non-critical pedantic/style lints to keep build green"
)]

use clap::{Parser, Subcommand};
use clap_complete::Shell;
use cyp_core::uad_lists::PackageState;
use std::process::ExitCode;

mod commands;
mod device;
mod elder;
mod filters;
mod output;
mod repl;

use filters::{ListFilter, RemovalFilter, StateFilter};

#[derive(Parser)]
#[command(name = "cyp-cli")]
#[command(
    about = "CleanYourPhone 命令行：给爸妈的手机做体检和清理（无 root，走 ADB）",
    long_about = None
)]
#[command(version)]
#[command(propagate_version = true)]
pub struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// 列出已连接的安卓设备
    Devices,

    /// 列出设备上的系统包（高级模式）
    #[command(name = "list", visible_alias = "ls")]
    List {
        /// 设备序列号（不填则使用第一台设备）
        #[arg(short, long)]
        device: Option<String>,

        /// 按包状态过滤
        #[arg(short, long, value_enum)]
        state: Option<StateFilter>,

        /// 按建议等级过滤
        #[arg(short, long, value_enum)]
        removal: Option<RemovalFilter>,

        /// 按所属清单过滤
        #[arg(short, long, value_enum)]
        list: Option<ListFilter>,

        /// 搜索关键词（匹配包名或说明）
        #[arg(short = 'q', long)]
        search: Option<String>,

        /// 用户 ID（默认 0）
        #[arg(short, long)]
        user: Option<u16>,
    },

    /// 卸载系统包（高级模式的默认动作，执行前会拍快照）
    #[command(visible_alias = "rm")]
    Uninstall {
        /// 要卸载的包名
        packages: Vec<String>,

        /// 设备序列号（不填则使用第一台设备）
        #[arg(short, long)]
        device: Option<String>,

        /// 用户 ID（默认 0）
        #[arg(short, long)]
        user: Option<u16>,

        /// 演练：只显示将执行的操作，不修改设备
        #[arg(long)]
        dry_run: bool,
    },

    /// 恢复（重新启用）已卸载或停用的包
    #[command(visible_alias = "restore")]
    Enable {
        /// 要恢复的包名
        packages: Vec<String>,

        /// 设备序列号（不填则使用第一台设备）
        #[arg(short, long)]
        device: Option<String>,

        /// 用户 ID（默认 0）
        #[arg(short, long)]
        user: Option<u16>,

        /// 演练：只显示将执行的操作，不修改设备
        #[arg(long)]
        dry_run: bool,
    },

    /// 停用系统包（保留数据，但不再运行）
    Disable {
        /// 要停用的包名
        packages: Vec<String>,

        /// 设备序列号（不填则使用第一台设备）
        #[arg(short, long)]
        device: Option<String>,

        /// 用户 ID（默认 0）
        #[arg(short, long)]
        user: Option<u16>,

        /// 演练：只显示将执行的操作，不修改设备
        #[arg(long)]
        dry_run: bool,
    },

    /// 显示某个包的详细信息
    Info {
        /// 包名
        package: String,

        /// 设备序列号（不填则使用第一台设备）
        #[arg(short, long)]
        device: Option<String>,

        /// 用户 ID（默认 0）
        #[arg(short, long)]
        user: Option<u16>,
    },

    /// 从网络更新预装包清单（多源，自动选可用的镜像）
    Update,

    /// 简易模式：体检设备，生成清理计划和报告
    Checkup {
        /// 设备序列号（不填则使用第一台设备）
        #[arg(short, long)]
        device: Option<String>,

        /// 用户 ID（默认 0）
        #[arg(short, long)]
        user: Option<u16>,

        /// 标准档：把 B 档（建议确认）也纳入计划，默认只收 A 档
        #[arg(long)]
        standard: bool,

        /// 输出目录（默认 cyp-report）
        #[arg(short, long)]
        out: Option<std::path::PathBuf>,

        /// 包名<TAB>显示名 的标签文件，用于显示真实应用名
        #[arg(long)]
        labels: Option<String>,

        /// 跳过从设备读取应用名称（更快，但报告只显示包名）
        #[arg(long)]
        skip_labels: bool,
    },

    /// 简易模式：执行体检生成的清理计划
    Fix {
        /// checkup 生成的计划文件（plan.json）
        #[arg(long, default_value = "cyp-report/plan.json")]
        plan: std::path::PathBuf,

        /// Device serial number (optional, uses the serial recorded in the plan)
        #[arg(short, long)]
        device: Option<String>,

        /// 演练：只显示将要执行的命令，不修改设备
        #[arg(long)]
        dry_run: bool,

        /// 跳过交互确认
        #[arg(long)]
        yes: bool,
    },

    /// 简易模式：列出（或执行）自动加固项
    Harden {
        /// 设备序列号（不填则使用第一台设备）
        #[arg(short, long)]
        device: Option<String>,

        /// 执行加固项（默认只列出）
        #[arg(long)]
        apply: bool,

        /// 演练：不修改设备
        #[arg(long)]
        dry_run: bool,
    },

    /// 简易模式：列出设备上应用的真实名称（从 APK 读取，不用安装任何辅助程序）
    Labels {
        /// 设备序列号（不填则使用第一台设备）
        #[arg(short, long)]
        device: Option<String>,

        /// 不枚举应用，直接解析手机上的这个 APK 文件（可给出多次）
        #[arg(long = "apk")]
        apks: Vec<String>,

        /// 把解析到的图标保存到本机文件（只指定了一个 APK 时有效）
        #[arg(long)]
        icon: Option<std::path::PathBuf>,

        /// 不使用本机缓存，重新读取全部名称
        #[arg(long)]
        refresh: bool,
    },

    /// 简易模式：把报告 JSON 转成 Markdown（或可打印的 HTML）
    Render {
        /// 报告 JSON 文件
        report: std::path::PathBuf,

        /// 输出 Markdown 文件（缺省时打印到终端）
        #[arg(short, long)]
        md: Option<std::path::PathBuf>,

        /// 同时输出一份可打印的 HTML 文件
        #[arg(long)]
        html: Option<std::path::PathBuf>,
    },

    /// 简易模式：一键装 GKD 并导入擦机订阅（防打扰，可选；需解锁屏幕）
    Gkd {
        /// 设备序列号（不填则使用第一台设备）
        #[arg(short, long)]
        device: Option<String>,

        /// 演练：只列出将要做的动作，不修改设备
        #[arg(long)]
        dry_run: bool,
    },

    /// 生成 shell 自动补全脚本
    Completions {
        /// Shell to generate completions for
        #[arg(value_enum)]
        shell: Shell,
    },

    /// 进入交互式命令行（REPL）
    #[command(visible_alias = "shell")]
    Repl {
        /// 设备序列号（不填则使用第一台设备）
        #[arg(short, long)]
        device: Option<String>,

        /// 用户 ID（默认 0）
        #[arg(short, long)]
        user: Option<u16>,
    },
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("错误：{err}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    dispatch(cli.command)
}

/// 上游的包管理命令（list / uninstall / enable / …）
fn dispatch_upstream(command: Commands) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        Commands::Devices => {
            commands::list_devices()?;
        }
        Commands::List {
            device,
            state,
            removal,
            list,
            search,
            user,
        } => {
            commands::list_packages(device, state, removal, list, search, user)?;
        }
        Commands::Uninstall {
            packages,
            device,
            user,
            dry_run,
        } => {
            commands::change_package_state(
                &packages,
                device,
                user,
                dry_run,
                PackageState::Uninstalled,
                "Uninstalling",
            )?;
        }
        Commands::Enable {
            packages,
            device,
            user,
            dry_run,
        } => {
            commands::change_package_state(
                &packages,
                device,
                user,
                dry_run,
                PackageState::Enabled,
                "Enabling",
            )?;
        }
        Commands::Disable {
            packages,
            device,
            user,
            dry_run,
        } => {
            commands::change_package_state(
                &packages,
                device,
                user,
                dry_run,
                PackageState::Disabled,
                "Disabling",
            )?;
        }
        Commands::Info {
            package,
            device,
            user,
        } => {
            commands::show_package_info(&package, device, user)?;
        }
        Commands::Update => {
            commands::update_lists()?;
        }
        Commands::Completions { shell } => {
            commands::generate_completions(shell);
        }
        Commands::Repl { device, user } => {
            repl::repl_mode(device, user)?;
        }
        _ => unreachable!("简易模式的命令由 dispatch_cyp 处理"),
    }

    Ok(())
}

/// `CleanYourPhone` 新增的命令（checkup / fix / harden / labels / render）
fn dispatch_cyp(command: Commands) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        Commands::Checkup {
            device,
            user,
            standard,
            out,
            labels,
            skip_labels,
        } => {
            elder::checkup(
                device.as_deref(),
                user,
                standard,
                out.as_deref(),
                labels.as_deref(),
                skip_labels,
            )?;
        }
        Commands::Fix {
            plan,
            device,
            dry_run,
            yes,
        } => {
            elder::fix(device.as_deref(), &plan, dry_run, yes)?;
        }
        Commands::Harden {
            device,
            apply,
            dry_run,
        } => {
            elder::harden(device.as_deref(), apply, dry_run)?;
        }
        Commands::Labels {
            device,
            apks,
            icon,
            refresh,
        } => {
            elder::labels(device.as_deref(), &apks, icon.as_deref(), refresh)?;
        }
        Commands::Render { report, md, html } => {
            elder::render(&report, md.as_deref(), html.as_deref())?;
        }
        Commands::Gkd { device, dry_run } => {
            elder::gkd(device.as_deref(), dry_run)?;
        }
        _ => unreachable!("上游的命令由 dispatch_upstream 处理"),
    }

    Ok(())
}

/// 按命令分组分发
fn dispatch(command: Commands) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        Commands::Checkup { .. }
        | Commands::Fix { .. }
        | Commands::Harden { .. }
        | Commands::Labels { .. }
        | Commands::Render { .. }
        | Commands::Gkd { .. } => dispatch_cyp(command),
        _ => dispatch_upstream(command),
    }
}

#[cfg(test)]
mod tests {
    use super::Cli;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }
}

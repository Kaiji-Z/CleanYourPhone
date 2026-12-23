//! 简易模式命令：体检 → 清理 → 加固 → 报告。
//!
//! 这组命令是“子女一次上门服务”的命令行形态：
//! - `checkup`：体检并生成计划文件 + 报告
//! - `fix`：执行计划文件（默认先演练）
//! - `harden`：列出并可选执行自动加固项
//! - `render`：把报告 JSON 转成 Markdown

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use cyp_core::adb::ACommand;
use cyp_core::cyp::checkup;
use cyp_core::cyp::fixup;
use cyp_core::cyp::gkd as gkd_core;
use cyp_core::cyp::hardening;
use cyp_core::cyp::plan::{CleanPlan, PlanOptions, SettingsBackup, Tier};
use cyp_core::cyp::report::Report;
use cyp_core::cyp::{apkmeta, device_info};
use cyp_core::sync::get_devices_list;

use crate::device::get_target_device;

/// 读取 `包名<TAB>名称` 的标签文件（`#` 开头是注释），用于显示真实应用名
#[must_use]
pub fn load_labels(path: Option<&str>) -> HashMap<String, String> {
    let Some(path) = path else {
        return HashMap::new();
    };
    match std::fs::read_to_string(path) {
        Ok(text) => text
            .lines()
            .filter_map(|line| {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    return None;
                }
                let (pkg, label) = line.split_once('\t')?;
                Some((pkg.trim().to_string(), label.trim().to_string()))
            })
            .collect(),
        Err(e) => {
            eprintln!("警告：无法读取标签文件 {path}：{e}，将只显示包名");
            HashMap::new()
        }
    }
}

/// 从设备读取应用显示名（只拉取 APK 的必要片段，4 路并发，带磁盘缓存）。
/// 失败时返回空表，不阻塞体检
fn labels_from_device(serial: &str) -> HashMap<String, String> {
    let Ok(packages) = cyp_core::cyp::appinfo::list_third_party(serial, None) else {
        return HashMap::new();
    };
    let apks: Vec<apkmeta::ApkRef> = packages
        .into_iter()
        .filter_map(|entry| {
            let apk_path = entry.apk_path?;
            Some(apkmeta::ApkRef {
                package: entry.package,
                apk_path,
            })
        })
        .collect();
    if apks.is_empty() {
        return HashMap::new();
    }
    let started = std::time::Instant::now();
    let labels = apkmeta::read_labels(serial, apks, &|done, total| {
        if done == total {
            print!("\r");
        } else {
            print!("\r  正在读取应用名称 {done}/{total}…");
        }
        let _ = std::io::Write::flush(&mut std::io::stdout());
    });
    log::debug!(
        "读取 {} 个应用名称用时 {:.1?}",
        labels.len(),
        started.elapsed()
    );
    labels
}

fn find_serial(device_opt: Option<&str>) -> Result<String, Box<dyn std::error::Error>> {
    let device = get_target_device(device_opt.map(str::to_string))?;
    Ok(device.adb_id)
}

fn serial_is_online(serial: &str) -> bool {
    get_devices_list().iter().any(|p| p.adb_id == serial)
}

/// `cyp checkup`：体检并生成计划与报告
pub fn checkup(
    device: Option<&str>,
    user: Option<u16>,
    standard: bool,
    out: Option<&Path>,
    labels_file: Option<&str>,
    skip_device_labels: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let serial = find_serial(device)?;
    let info = device_info::detect(&serial);
    println!("设备：{}", info.summary());
    println!(
        "厂商：{} · 系统：{}",
        info.vendor.label(),
        info.rom.label(info.rom_version.as_deref())
    );

    let mut labels = load_labels(labels_file);
    if !skip_device_labels {
        println!("正在读取应用名称（每个应用约 1 秒，可用 --skip-labels 跳过）…");
        for (pkg, label) in labels_from_device(&serial) {
            labels.entry(pkg).or_insert(label);
        }
    }
    println!("已识别 {} 个应用名称", labels.len());

    let result = checkup::run(&serial, user, &labels);
    println!(
        "\n体检完成：共检查 {} 个第三方应用，发现 {} 项问题。\n",
        result.scanned_apps,
        result.findings.len()
    );
    for finding in &result.findings {
        let name = finding.label.as_deref().unwrap_or(&finding.package);
        let tier = match finding.tier {
            Tier::A => "A",
            Tier::B => "B",
            Tier::C => "C",
        };
        println!("  [{tier}] {} {}", name, finding.title);
        for evidence in &finding.evidence {
            println!("        证据：{evidence}");
        }
    }

    let out_dir = out.map_or_else(|| PathBuf::from("cyp-report"), Path::to_path_buf);
    std::fs::create_dir_all(&out_dir)?;
    let options = PlanOptions { standard, user };
    let clean_plan = CleanPlan::build(
        &serial,
        &result.findings,
        options,
        SettingsBackup::default(),
    );
    let plan_path = out_dir.join("plan.json");
    std::fs::write(&plan_path, serde_json::to_string_pretty(&clean_plan)?)?;

    let vendor_label = hardening::vendor_guide(info.vendor.key());
    let report = Report::new(&result, None, Some(&vendor_label));
    let (json_path, md_path) = report.save(&out_dir)?;

    let selected = clean_plan.selected().count();
    println!("\n已生成：");
    println!("  计划   {}", plan_path.display());
    println!("  报告   {}", md_path.display());
    println!("  数据   {}", json_path.display());
    if selected > 0 {
        println!("\n保守档已选中 {selected} 个动作。确认无误后执行：");
        println!("  先演练  cyp fix {} --dry-run", plan_path.display());
        println!("  真执行  cyp fix {}", plan_path.display());
    } else {
        println!("\n保守档没有可自动处理的动作。用 --standard 查看 B 档建议项。");
    }
    Ok(())
}

/// `cyp fix`：执行计划
pub fn fix(
    device: Option<&str>,
    plan_file: &Path,
    dry_run: bool,
    yes: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    use std::io::Write as _;

    let text = std::fs::read_to_string(plan_file)?;
    let plan: CleanPlan = serde_json::from_str(&text)
        .map_err(|e| format!("{} 不是有效的计划文件：{e}", plan_file.display()))?;
    let serial = device.map_or_else(|| plan.device_serial.clone(), str::to_string);
    if !serial_is_online(&serial) {
        return Err(format!("设备 {serial} 不在线，请重新连接后重试").into());
    }

    let selected: Vec<_> = plan.selected().collect();
    println!("计划包含 {} 个动作（设备：{serial}）：\n", selected.len());
    for planned in &selected {
        println!(
            "  [{}] {}",
            if dry_run { "演练" } else { "执行" },
            planned.action.describe()
        );
    }

    let commands = plan.preview_commands();
    if !commands.is_empty() {
        println!("\n将执行的命令：");
        for command in &commands {
            println!("  adb shell {command}");
        }
    }

    if !dry_run && !yes {
        print!("\n确认执行？（输入 yes 继续）");
        std::io::stdout().flush()?;
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if answer.trim().ne("yes") {
            println!("已取消。加 --yes 可跳过确认。");
            return Ok(());
        }
    }

    let report = fixup::execute(&serial, &plan, dry_run)?;
    println!();
    let mut failed = 0;
    for applied in &report.applied {
        let mark = if applied.ok { "✓" } else { "✗" };
        println!("  {mark} {}", applied.action.describe());
        if !applied.output.is_empty() {
            println!("      {}", applied.output);
        }
        if !applied.ok {
            failed += 1;
        }
    }
    if let Some(path) = &report.backup_path {
        println!("\n执行前快照：{path}");
    }
    if dry_run {
        println!("\n以上为演练结果，设备未修改。去掉 --dry-run 真正执行。");
    } else if failed == 0 {
        println!("\n全部完成。");
    } else {
        println!("\n有 {failed} 个动作失败，详情见上方输出。");
    }
    Ok(())
}

/// `cyp harden`：列出自动加固项，`--apply` 执行
pub fn harden(
    device: Option<&str>,
    apply: bool,
    dry_run: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let items = hardening::auto_items();
    println!("可自动执行的加固项：\n");
    for (i, item) in items.iter().enumerate() {
        println!(
            "  {}. {}{}",
            i + 1,
            item.title,
            if item.recommended {
                "（推荐）"
            } else {
                "（可选）"
            }
        );
        println!("     {}", item.detail);
        for command in &item.commands {
            println!("     命令：adb shell {command}");
        }
        for command in &item.undo_commands {
            println!("     恢复：adb shell {command}");
        }
        println!();
    }

    if !apply || items.is_empty() {
        println!("加 --apply 执行以上项目。");
        return Ok(());
    }
    let serial = find_serial(device)?;
    for item in &items {
        for command in &item.commands {
            if dry_run {
                println!("（演练）adb shell {command}");
            } else {
                match ACommand::new().shell(&serial).raw(command) {
                    Ok(out) => println!("✓ {command}\n    {out}"),
                    Err(e) => println!("✗ {command}\n    {e}"),
                }
            }
        }
    }
    if dry_run {
        println!("\n演练结束，设备未修改。");
    }
    Ok(())
}

/// `cyp gkd`：一键装 GKD 并导入擦机订阅（防打扰）。
/// 手机屏幕需要解锁（锁屏密码我们不知道）；其余动作都不用在手机上点
pub fn gkd(device: Option<&str>, dry_run: bool) -> Result<(), Box<dyn std::error::Error>> {
    use std::io::Write as _;

    let serial = find_serial(device)?;
    if dry_run {
        println!("演练：以下动作将作用于 {serial}（设备未修改）\n");
    }
    let report = gkd_core::setup(&serial, dry_run, &|pct, msg| {
        print!("\r  [{pct:3}%] {msg}\x1b[K");
        let _ = std::io::stdout().flush();
    })?;
    println!();
    println!("执行清单：\n");
    for step in &report.steps {
        println!("  {} {}", if step.ok { "✓" } else { "!" }, step.title);
        if !step.detail.is_empty() {
            println!("      {}", step.detail);
        }
    }
    if !dry_run {
        println!("\n下一步：打开手机上的 GKD，确认首页显示「无障碍正在运行」、");
        println!("订阅列表里有「擦机 · 长辈防打扰」。");
    }
    Ok(())
}

/// `cyp labels`：列出设备上应用的真实名称，或解析指定的 APK 文件
pub fn labels(
    device: Option<&str>,
    apks: &[String],
    icon_out: Option<&Path>,
    refresh: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let serial = find_serial(device)?;
    if refresh {
        apkmeta::clear_label_cache();
    }
    if !apks.is_empty() {
        let want_icon = icon_out.is_some();
        for apk in apks {
            match apkmeta::read_meta(&serial, apk, want_icon) {
                Ok(meta) => {
                    println!(
                        "{}\t{}{}",
                        apk,
                        meta.label.as_deref().unwrap_or("（没有读到名称）"),
                        if meta.icon_png.is_some() {
                            "\t有图标"
                        } else {
                            ""
                        }
                    );
                    if let (Some(path), Some(bytes)) = (icon_out, meta.icon_png.as_ref())
                        && apks.len() == 1
                    {
                        std::fs::write(path, bytes)?;
                        println!("图标已保存到 {}", path.display());
                    }
                }
                Err(e) => println!("{apk}\t读取失败：{e}"),
            }
        }
        return Ok(());
    }
    let packages = cyp_core::cyp::appinfo::list_third_party(&serial, None)
        .map_err(|e| format!("无法列出设备上的应用：{e}"))?;
    let refs: Vec<apkmeta::ApkRef> = packages
        .into_iter()
        .filter_map(|entry| {
            let apk_path = entry.apk_path?;
            Some(apkmeta::ApkRef {
                package: entry.package,
                apk_path,
            })
        })
        .collect();
    let total = refs.len();
    let labels = apkmeta::read_labels(&serial, refs, &|done, _| {
        eprint!("\r  读取中 {done}/{total}…");
        let _ = std::io::Write::flush(&mut std::io::stderr());
    });
    eprintln!();
    let mut keys: Vec<&String> = labels.keys().collect();
    keys.sort();
    for package in keys {
        println!("{}\t{}", package, labels[package]);
    }
    eprintln!("共 {} 个应用读到了名称", labels.len());
    Ok(())
}

/// `cyp render`：报告 JSON → Markdown（可选 HTML）
pub fn render(
    report_file: &Path,
    md_out: Option<&Path>,
    html_out: Option<&Path>,
) -> Result<(), Box<dyn std::error::Error>> {
    let text = std::fs::read_to_string(report_file)?;
    let report: Report = serde_json::from_str(&text)
        .map_err(|e| format!("{} 不是有效的报告文件：{e}", report_file.display()))?;
    if let Some(path) = html_out {
        std::fs::write(path, report.html())?;
        println!("已写入 {}", path.display());
    }
    let markdown = report.markdown();
    match md_out {
        Some(path) => {
            std::fs::write(path, markdown)?;
            println!("已写入 {}", path.display());
        }
        None => print!("{markdown}"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_file_parses_tabs_and_comments() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("labels.tsv");
        std::fs::write(
            &path,
            "# 注释行\ncom.a\t应用甲\ncom.b\t应用乙\n\n坏行没有制表符\n",
        )
        .unwrap();
        let labels = load_labels(path.to_str());
        assert_eq!(labels.len(), 2);
        assert_eq!(labels["com.a"], "应用甲");
        assert_eq!(labels.get("com.c"), None);
        assert_eq!(load_labels(None), HashMap::<String, String>::new());
    }
}

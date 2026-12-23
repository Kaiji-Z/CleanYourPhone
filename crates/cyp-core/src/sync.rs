use crate::{
    adb::{ACommand as AdbCommand, PM_CLEAR_PACK, PackageId},
    uad_lists::PackageState,
};
use log::{error, info};
use retry::{OperationResult, delay::Fixed, retry};
use serde::{Deserialize, Serialize};

/// An Android device, typically a phone
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Phone {
    /// Non-market name
    pub model: String, // could be `Copy`
    /// Android API level version
    pub android_sdk: u8,
    /// In theory, `len < u16::MAX` _should_ always be `true`.
    /// In practice, `len <= u8::MAX`.
    pub user_list: Vec<User>,
    /// Unique serial identifier
    pub adb_id: String, // could be `Copy`
}

impl Default for Phone {
    fn default() -> Self {
        Self {
            model: "fetching devices...".to_string(),
            android_sdk: 0,
            user_list: vec![],
            adb_id: String::default(),
        }
    }
}

impl std::fmt::Display for Phone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.model)
    }
}

/// `UserInfo` but relevant to this app
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct User {
    pub id: u16,
    pub index: usize,
    pub protected: bool,
}

impl std::fmt::Display for User {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "user {}", self.id)
    }
}

/// An enum to contain different variants for errors yielded by ADB.
#[derive(Debug, Clone)]
pub enum AdbError {
    Generic(String),
}

/// Run an arbitrary shell action via the typed ADB wrapper.
/// This replaces the deprecated `adb_shell_command`.
///
/// If `serial` is empty, it lets ADB choose the default device.
pub fn run_adb_shell_action<S: AsRef<str>>(
    device_serial: S,
    action: &str,
) -> Result<String, AdbError> {
    let serial = device_serial.as_ref();

    match AdbCommand::new().shell(serial).raw(action) {
        Ok(o) => {
            if ["Error", "Failure"].iter().any(|&e| o.contains(e)) {
                let friendly_msg = make_friendly_error_message(&o, action);
                return Err(AdbError::Generic(friendly_msg));
            }
            info!("{action} -> {o}");
            Ok(o)
        }
        Err(err) => {
            if !err.contains("[not installed for") {
                let friendly_msg = make_friendly_error_message(&err, action);
                return Err(AdbError::Generic(friendly_msg));
            }
            Err(AdbError::Generic(err))
        }
    }
}

/// Convert common OEM-specific ADB error messages into user-friendly explanations.
fn make_friendly_error_message(error_output: &str, action: &str) -> String {
    // Common Samsung errors
    if error_output.contains("DELETE_FAILED_USER_RESTRICTED") {
        return format!(
            "Cannot uninstall: This package is restricted by the device manufacturer (Samsung Knox or similar).\n\
            Error: {error_output}\n\
            Tip: Try disabling the package instead, or check device settings for Knox/security restrictions."
        );
    }

    if error_output.contains("NOT_INSTALLED_FOR_USER") {
        return format!(
            "Package is not installed for the current user.\n\
            Error: {error_output}\n\
            Tip: The package may be installed for a different user profile or work profile."
        );
    }

    // Empty package name error
    if error_output.contains("Shell cannot change component state for null") {
        return format!(
            "Invalid package: Empty package name detected.\n\
            Error: {error_output}\n\
            Tip: Please refresh the package list and try again."
        );
    }

    // Generic permission errors
    if error_output.contains("Permission denied")
        || error_output.contains("INSTALL_FAILED_PERMISSION_MODEL_DOWNGRADE")
    {
        return format!(
            "Permission denied: Insufficient privileges to perform this action.\n\
            Error: {error_output}\n\
            Tip: This may require root access or the package is protected by the system."
        );
    }

    // Work profile / managed device errors
    if error_output.contains("DELETE_FAILED_DEVICE_POLICY_MANAGER") {
        return format!(
            "Cannot modify: Package is managed by device policy (MDM/EMM).\n\
            Error: {error_output}\n\
            Tip: Contact your IT administrator if this is a work device."
        );
    }

    // Generic failure with context
    format!("{action} -> {error_output}")
}

/// If `None`, returns an empty String, not " --user 0"
#[must_use]
pub fn user_flag(user_id: Option<User>) -> String {
    user_id.map_or_else(String::new, |user| format!(" --user {}", user.id))
}

// Minimum information for processing adb commands
#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
pub struct CorePackage {
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub removal: crate::uad_lists::Removal,
    #[serde(default)]
    pub state: PackageState,
    #[serde(default)]
    pub list: crate::uad_lists::UadList,
}

#[must_use]
pub fn apply_pkg_state_commands(
    package: &CorePackage,
    wanted_state: PackageState,
    selected_user: User,
    phone: &Phone,
) -> Vec<String> {
    // CleanYourPhone 的护栏放在最后一道关口：禁止操作的系统组件（停用会导致变砖）
    // 和保护名单里的应用，无论界面怎么选都只能被恢复，不能被停用或卸载
    if wanted_state != PackageState::Enabled {
        let rules = crate::cyp::rules::rules();
        if rules.is_never_touch(&package.name) || rules.is_protected_app(&package.name, None) {
            error!("refusing to change protected package: {}", package.name);
            return Vec::new();
        }
    }
    // https://github.com/Universal-Debloater-Alliance/universal-android-debloater/wiki/ADB-reference
    // ALWAYS PUT THE COMMAND THAT CHANGES THE PACKAGE STATE FIRST!
    let commands = match wanted_state {
        PackageState::Enabled => match package.state {
            PackageState::Disabled => vec!["pm enable"],
            PackageState::Uninstalled => match phone.android_sdk {
                i if i >= 23 => vec!["cmd package install-existing"],
                21 | 22 => vec!["pm unhide"],
                19 | 20 => vec!["pm unblock", PM_CLEAR_PACK],
                _ => unreachable!("already prevented by the GUI"),
            },
            _ => vec![],
        },
        PackageState::Disabled => match package.state {
            PackageState::Uninstalled | PackageState::Enabled => {
                if supports_disabling(phone) {
                    vec!["pm disable-user", "am force-stop", PM_CLEAR_PACK]
                } else {
                    vec![]
                }
            }
            _ => vec![],
        },
        PackageState::Uninstalled => match package.state {
            PackageState::Enabled | PackageState::Disabled => match phone.android_sdk {
                sdk if sdk >= 23 => vec!["pm uninstall"], // > Marshmallow (6.0)
                21 | 22 => vec!["pm hide", PM_CLEAR_PACK], // Lollipop (5.x)
                _ => vec!["pm block", PM_CLEAR_PACK], // Disable mode is unavailable on older devices because the specific ADB commands need root
            },
            _ => vec![],
        },
        PackageState::All => vec![],
    }; // this should be a `tinyvec`, as `len <= 4`

    let user = supports_multi_user(phone).then_some(selected_user);
    request_builder(&commands, &package.name, user)
}

/// Build a command request to be sent via ADB to a device.
/// `commands` accepts one or more ADB shell commands
/// which act on a common `package` and `user`.
#[must_use]
pub fn request_builder(commands: &[&str], package: &str, user: Option<User>) -> Vec<String> {
    // Defense-in-depth: `package` is interpolated verbatim into a device-shell
    // action, so refuse any invalid name/ID. Every current caller already
    // reconciles the name against the live device package list before reaching
    // here, so this rejects nothing legitimate — it just keeps the no-injection
    // guarantee local to the sink instead of relying on each caller to sanitise.
    // Fail closed: emit no command for a malformed name rather than an injectable
    // device-shell string.
    if PackageId::new(package).is_none() {
        error!("request_builder: refusing invalid package name: {package:?}");
        return Vec::new();
    }
    let maybe_user_flag = user_flag(user);
    commands
        .iter()
        .map(|c| format!("{c}{maybe_user_flag} {package}"))
        .collect()
}

/// Get the model by querying the `ro.product.model` property.
///
/// If `serial` is empty, it lets ADB choose the default device.
#[must_use]
pub fn get_device_model(serial: &str) -> String {
    AdbCommand::new()
        .shell(serial)
        .getprop("ro.product.model")
        .unwrap_or_else(|err| {
            eprintln!("ERROR: {err}");
            error!("{err}");
            if err.contains("adb: no devices/emulators found") {
                "no devices/emulators found".to_string()
            } else {
                err
            }
        })
}

/// Get the brand by querying the `ro.product.brand` property.
///
/// If `serial` is empty, it lets ADB choose the default device.
#[must_use]
pub fn get_device_brand(serial: &str) -> String {
    AdbCommand::new()
        .shell(serial)
        .getprop("ro.product.brand")
        // `trim` is just-in-case
        .map_or_else(|_| String::new(), |s| s.trim().to_string())
}

/// Get Android SDK version by querying the
// `ro.build.version.sdk` property or defaulting to 0.
///
/// If `device_serial` is empty, it lets ADB choose the default device.
#[must_use]
pub fn get_android_sdk(device_serial: &str) -> u8 {
    AdbCommand::new()
        .shell(device_serial)
        .getprop("ro.build.version.sdk")
        // 属性不存在时 getprop 返回空串、设备中途掉线时可能只剩半截输出：
        // 这些情况按文档说的「当作 0」处理，不能让整个软件 panic
        .map_or(0, |sdk| sdk.trim().parse().unwrap_or(0))
}

/// Capture the current state of a package across all non-protected users.
/// This is used to detect cross-user behavior by comparing before and after states.
///
/// Only includes users where the package exists (Some state). Users where the package
/// doesn't exist (None) are not tracked.
#[must_use]
pub fn capture_cross_user_states(
    package_name: &str,
    device_serial: &str,
    target_user_id: u16,
    phone: &Phone,
) -> Vec<(u16, PackageState)> {
    phone
        .user_list
        .iter()
        .filter(|u| !u.protected && u.id != target_user_id)
        .filter_map(|u| {
            verify_package_state(package_name, device_serial, Some(u.id)).map(|state| (u.id, state))
        })
        .collect()
}

/// Detect cross-user behavior and return appropriate notification message.
/// This handles unexpected cross-user behavior:
/// - Case A: Uninstall → Restore (package appears on other users)
/// - Case B: Uninstall → Uninstall (package disappears from other users that previously had it)
/// - Case C: Restore → Restore (package appears on other users)
#[must_use]
pub fn detect_cross_user_behavior(
    package_name: &str,
    device_serial: &str,
    target_user_id: u16,
    wanted_state: PackageState,
    actual_state: PackageState,
    phone: &Phone,
    before_states: &[(u16, PackageState)],
) -> Option<String> {
    // Only check if operation was successful on target user
    if actual_state != wanted_state {
        return None;
    }

    // Only check if we have multiple users
    if phone.user_list.len() < 2 {
        return None;
    }

    let after_states =
        check_cross_user_package_existence(package_name, device_serial, target_user_id, phone);

    match wanted_state {
        PackageState::Uninstalled => {
            if after_states.is_empty() {
                // Case B: Uninstall → Uninstall (check if all users lost package)
                let affected_users: Vec<_> = before_states
                    .iter()
                    .filter(|(uid, before_state)| {
                        // Only flag if the package was installed/enabled/disabled before
                        *before_state != PackageState::Uninstalled
                            // And is NOT in after_states (doesn't exist in usable state anymore)
                            && !after_states.iter().any(|(after_uid, _)| after_uid == uid)
                    })
                    .map(|(uid, _)| uid)
                    .collect();

                if affected_users.is_empty() {
                    None
                } else {
                    let user_list = affected_users
                        .iter()
                        .map(|uid| format!("user {uid}"))
                        .collect::<Vec<_>>()
                        .join(", ");

                    Some(format!(
                        "Detected cross-user uninstall: package was also uninstalled from {user_list} after uninstalling from user {target_user_id}"
                    ))
                }
            } else {
                // Case A: Uninstall → Restore (package appears on other users)
                let user_list = after_states
                    .iter()
                    .map(|(uid, state)| format!("user {uid} ({state:?})"))
                    .collect::<Vec<_>>()
                    .join(", ");

                Some(format!(
                    "Detected cross-user restoration: package exists on {user_list} after uninstalling from user {target_user_id}"
                ))
            }
        }
        PackageState::Enabled | PackageState::Disabled => {
            // Case C: Restore → Restore (package appears on other users)

            // Check if a user didn't have the package before (not tracked or package didn't exist).
            // Detects packages that appear on users where they didn't exist previously (OEM cross-user restoration).
            let was_package_absent_before = |uid: &u16| {
                before_states
                    .iter()
                    .find(|(before_uid, _)| before_uid == uid)
                    .is_none_or(|(_, before_state)| *before_state == PackageState::Uninstalled)
            };

            let newly_appeared: Vec<_> = after_states
                .iter()
                .filter(|(uid, _after_state)| was_package_absent_before(uid))
                .collect();

            if newly_appeared.is_empty() {
                None
            } else {
                let user_list = newly_appeared
                    .iter()
                    .map(|(uid, state)| format!("user {uid} ({state:?})"))
                    .collect::<Vec<_>>()
                    .join(", ");

                Some(format!(
                    "Detected cross-user restoration: package exists on {user_list} after {} from user {target_user_id}",
                    if wanted_state == PackageState::Enabled {
                        "enabling"
                    } else {
                        "disabling"
                    }
                ))
            }
        }
        PackageState::All => None,
    }
}

#[must_use]
pub const fn supports_disabling(dev: &Phone) -> bool {
    // >= Marshmallow (6.0)
    dev.android_sdk >= 23
}

/// Check if it might support multi-user mode,
/// by simply comparing SDK version.
/// `true` isn't reliable, you can only trust `false`.
///
/// See:
/// - <https://source.android.com/docs/devices/admin/multi-user#applying_the_overlay>
/// - <https://developer.android.com/reference/android/os/UserManager#supportsMultipleUsers()>
#[must_use]
pub const fn supports_multi_user(dev: &Phone) -> bool {
    // >= Lollipop (5.0)
    dev.android_sdk >= 21
}

/// Check if a `user_id` is protected on a device by trying
/// to list associated packages.
///
/// If `device_serial` is empty, it lets ADB choose the default device.
pub fn is_protected_user<S: AsRef<str>>(user_id: u16, device_serial: S) -> bool {
    AdbCommand::new()
        .shell(device_serial)
        .pm()
        .list_packages_sys(None, Some(user_id))
        .is_err()
}

#[must_use]
pub fn list_users_idx_prot(device_serial: &str) -> Vec<User> {
    AdbCommand::new()
        .shell(device_serial)
        .pm()
        .list_users()
        .map_or_else(
            |_| Vec::new(),
            |out| {
                out.into_iter()
                    .enumerate()
                    .map(|(i, user)| {
                        let id = user.get_id();
                        User {
                            id,
                            index: i,
                            protected: is_protected_user(id, device_serial),
                        }
                    })
                    .collect()
            },
        )
}

/// This matches serials (`getprop ro.serialno`)
/// that are authorized by the user.
#[must_use]
pub fn get_devices_list() -> Vec<Phone> {
    retry(
        Fixed::from_millis(500).take(if cfg!(debug_assertions) { 3 } else { 10 }),
        || match AdbCommand::new().devices() {
            Ok(devices) => {
                let mut device_list: Vec<Phone> = vec![];
                if devices.iter().all(|(_, stat)| stat != "device") {
                    return OperationResult::Retry(vec![]);
                }
                for device in devices {
                    let serial = &device.0;
                    device_list.push(Phone {
                        model: format!("{} {}", get_device_brand(serial), get_device_model(serial)),
                        android_sdk: get_android_sdk(serial),
                        user_list: list_users_idx_prot(serial),
                        adb_id: serial.clone(),
                    });
                }
                OperationResult::Ok(device_list)
            }
            Err(err) => {
                error!("get_devices_list() -> {err}");
                let test: Vec<Phone> = vec![];
                OperationResult::Retry(test)
            }
        },
    )
    .unwrap_or_default()
}

#[must_use]
pub fn initial_load() -> bool {
    match AdbCommand::new().devices() {
        Ok(_devices) => true,
        Err(_err) => false,
    }
}

/// Get the current state of a package on a device
#[must_use]
pub fn get_package_state(
    device_serial: &str,
    package_name: &str,
    user_id: Option<u16>,
) -> Option<PackageState> {
    use crate::adb::{ACommand as AdbCommand, PmListPacksFlag};

    // Check if package is enabled
    if let Ok(enabled_packages) = AdbCommand::new()
        .shell(device_serial)
        .pm()
        .list_packages_sys(Some(PmListPacksFlag::OnlyEnabled), user_id)
        && enabled_packages.contains(&package_name.to_string())
    {
        return Some(PackageState::Enabled);
    }

    // Check if package is disabled
    if let Ok(disabled_packages) = AdbCommand::new()
        .shell(device_serial)
        .pm()
        .list_packages_sys(Some(PmListPacksFlag::OnlyDisabled), user_id)
        && disabled_packages.contains(&package_name.to_string())
    {
        return Some(PackageState::Disabled);
    }

    // Check if package exists at all (including uninstalled)
    if let Ok(all_packages) = AdbCommand::new()
        .shell(device_serial)
        .pm()
        .list_packages_sys(Some(PmListPacksFlag::IncludeUninstalled), user_id)
        && all_packages.contains(&package_name.to_string())
    {
        return Some(PackageState::Uninstalled);
    }

    // Package not found at all - it doesn't exist on this device/user
    None
}

/// States of every system package on a device, fetched with three `pm list packages` calls.
///
/// [`get_package_state`] runs the listing commands once per package, which is far too slow
/// when a whole ROM's worth of packages has to be checked.
pub fn get_system_package_states(
    device_serial: &str,
    user_id: Option<u16>,
) -> Result<std::collections::HashMap<String, PackageState>, String> {
    use crate::adb::{ACommand as AdbCommand, PmListPacksFlag};

    let list = |flag: PmListPacksFlag| {
        AdbCommand::new()
            .shell(device_serial)
            .pm()
            .list_packages_sys(Some(flag), user_id)
    };
    let uninstalled = list(PmListPacksFlag::IncludeUninstalled)?;
    let disabled = list(PmListPacksFlag::OnlyDisabled)?;
    let enabled = list(PmListPacksFlag::OnlyEnabled)?;
    Ok(merge_system_states(&uninstalled, &disabled, &enabled))
}

/// 三份 `pm list` 名单合成最终状态。`-u` 是全集（含已卸载但留有数据的），
/// 所以「停用」「启用」名单都必须**覆盖**写进去：
/// 之前启用这一档用的是 `or_insert`，而 `-u` 会把已启用的包也列出来——
/// 它们先被写成了 Uninstalled，后面再也改不回来，
/// 真机实测（vivo V2068A）：所有系统包都被标成 Uninstalled，预装检查一项都报不出来
fn merge_system_states(
    uninstalled: &[String],
    disabled: &[String],
    enabled: &[String],
) -> std::collections::HashMap<String, PackageState> {
    let mut states: std::collections::HashMap<String, PackageState> = uninstalled
        .iter()
        .map(|name| (name.clone(), PackageState::Uninstalled))
        .collect();
    for name in disabled {
        states.insert(name.clone(), PackageState::Disabled);
    }
    for name in enabled {
        states.insert(name.clone(), PackageState::Enabled);
    }
    states
}

/// Verify the current state of a package on a device.
/// Returns the package state, or `None` if the package doesn't exist.
#[must_use]
pub fn verify_package_state(
    package_name: &str,
    device_serial: &str,
    user_id: Option<u16>,
) -> Option<PackageState> {
    get_package_state(device_serial, package_name, user_id)
}

/// Check if a package exists on any other users besides the target user.
/// This helps detect OEM-specific cross-user restoration behavior.
///
/// Only includes users where the package exists in a non-uninstalled state
/// (i.e., Enabled or Disabled).
#[must_use]
pub fn check_cross_user_package_existence(
    package_name: &str,
    device_serial: &str,
    target_user_id: u16,
    phone: &Phone,
) -> Vec<(u16, PackageState)> {
    let mut other_user_states = Vec::new();

    for user in &phone.user_list {
        if user.id != target_user_id
            && !user.protected
            && let Some(state) = verify_package_state(package_name, device_serial, Some(user.id))
            && state != PackageState::Uninstalled
        {
            other_user_states.push((user.id, state));
        }
    }

    other_user_states
}

/// Creates a `CorePackage` with the specified state, preserving other fields from the original.
fn package_with_state(package: &CorePackage, state: PackageState) -> CorePackage {
    CorePackage {
        state,
        ..package.clone()
    }
}

/// Executes the first available command and returns the result.
fn execute_first_command(commands: &[String], phone: &Phone) -> Result<(), String> {
    if commands.is_empty() {
        return Err("No command available".to_string());
    }
    AdbCommand::new()
        .shell(&phone.adb_id)
        .raw(&commands[0])
        .map(|_| ())
        .map_err(|err| err.clone())
}

/// Attempt fallback action when package state verification fails
pub fn attempt_fallback(
    package: &CorePackage,
    wanted_state: PackageState,
    actual_state: PackageState,
    user: User,
    phone: &Phone,
) -> Result<String, String> {
    match (wanted_state, actual_state) {
        // Case 1: Tried to uninstall but package was reinstalled -> disable it
        (PackageState::Uninstalled, PackageState::Enabled) => {
            let pkg = package_with_state(package, PackageState::Enabled);
            let commands = apply_pkg_state_commands(&pkg, PackageState::Disabled, user, phone);
            execute_first_command(&commands, phone)
                .map(|()| "disabled package instead of uninstalling".to_string())
                .map_err(|e| format!("Failed to disable package: {e}"))
        }

        // Case 2: Tried to disable but package re-enabled itself -> try uninstall
        (PackageState::Disabled, PackageState::Enabled) => {
            let pkg = package_with_state(package, PackageState::Enabled);
            let commands = apply_pkg_state_commands(&pkg, PackageState::Uninstalled, user, phone);
            execute_first_command(&commands, phone)
                .map_err(|e| format!("Failed to uninstall: {e}"))?;

            // Verify the package was actually uninstalled
            match verify_package_state(&package.name, &phone.adb_id, Some(user.id)) {
                Some(PackageState::Uninstalled) | None => {
                    Ok("uninstalled package instead of disabling".to_string())
                }
                _ => Err("Package still exists after uninstall attempt".to_string()),
            }
        }

        // Case 3: Tried to enable but package was disabled -> try uninstall then reinstall
        (PackageState::Enabled, PackageState::Disabled) => {
            let pkg = package_with_state(package, PackageState::Disabled);
            let uninstall_cmds =
                apply_pkg_state_commands(&pkg, PackageState::Uninstalled, user, phone);
            execute_first_command(&uninstall_cmds, phone)
                .map_err(|e| format!("Failed to uninstall for reinstall: {e}"))?;

            // Now try to reinstall/enable
            let pkg_uninstalled = package_with_state(package, PackageState::Uninstalled);
            let enable_cmds =
                apply_pkg_state_commands(&pkg_uninstalled, PackageState::Enabled, user, phone);

            if enable_cmds.is_empty() {
                return Ok("uninstalled package but couldn't reinstall".to_string());
            }

            execute_first_command(&enable_cmds, phone)
                .map(|()| "uninstalled and reinstalled package to enable it".to_string())
                .map_err(|e| format!("Failed to reinstall package: {e}"))
        }

        // Other cases - no fallback available
        _ => Err(format!(
            "No fallback available for wanted state {wanted_state:?} and actual state {actual_state:?}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// vivo V2068A 实测：`pm list packages -u` 列出全部 335 个包（含已启用的），
    /// 所以启用、停用两份名单都必须覆盖 `-u` 先写入的占位状态。
    /// 回归样本：b 从未出现在启用名单里（被停用），c 只在启用名单里。
    #[test]
    fn enabled_and_disabled_lists_overwrite_the_uninstalled_fullset() {
        let uninstalled = [
            "a".to_string(),
            "b".to_string(),
            "c".to_string(),
            "d".to_string(),
        ];
        let disabled = ["b".to_string()];
        let enabled = ["a".to_string(), "c".to_string()];

        let states = merge_system_states(&uninstalled, &disabled, &enabled);

        assert_eq!(states["a"], PackageState::Enabled);
        assert_eq!(states["b"], PackageState::Disabled);
        // 修复前：or_insert 改不回 Uninstalled，c 被误报成「已卸载」
        assert_eq!(states["c"], PackageState::Enabled);
        assert_eq!(states["d"], PackageState::Uninstalled);
    }
}

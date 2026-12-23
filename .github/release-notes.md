## 下载

| 平台 | 下载这个 |
|---|---|
| Windows 11 / 10（64 位） | `CleanYourPhone-windows.zip`，解压后双击 `CleanYourPhone.exe` |
| macOS（Apple 芯片） | `CleanYourPhone-macos.zip`，解压后把 `CleanYourPhone.app` 拖进「应用程序」 |
| macOS（Intel） | `CleanYourPhone-macos-intel.zip`，同上 |
| Linux（x86_64） | `CleanYourPhone-linux.tar.gz`，`tar -xzf` 后运行 `./CleanYourPhone` |
| 命令行版 | `cyp-<平台>.zip`（Windows）或 `cyp-<平台>.tar.gz`（macOS / Linux） |

- **Windows**：没有代码签名证书，第一次运行时 SmartScreen 会拦一下，点「更多信息」→「仍以运行」。
- **macOS**：同样没有签名。第一次打开请在 `CleanYourPhone.app` 上**右键 → 打开**，或者在终端里执行
  `xattr -dr com.apple.quarantine /Applications/CleanYourPhone.app`。
- **macOS 和 Linux 版是实验性的**：能构建、测试通过，但还没有人在真机上完整用过。
- 校验下载是否完整：`SHA256SUMS.txt` 里有每个文件的 SHA-256。
- `CleanYourPhone-windows.exe` 和 `CleanYourPhone-*.tar.gz` 是给程序「关于」页里应用内更新用的，
  手动下载请用上表里的压缩包。

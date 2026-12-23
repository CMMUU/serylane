# Serylane GPUI Preview 0.1.2 覆盖安装

仅供已经安装 Serylane v0.7.54 或 GPUI Preview 0.1.0 / 0.1.1 的用户试用。两个目标独立，选一个即可。不会自动迁移两个应用之间的数据。

1. 从本次 GitHub 预发布下载与原安装相同系统和架构的完整 ZIP。x86_64 对应 x64（Mac 为 Intel 芯片），aarch64 对应 ARM64（Mac 为 Apple 芯片 M 系列）。核对 SHA256SUMS 和附带的更新签名，完整解压到原安装目录之外。macOS 和 Linux 请保留执行权限。安装无需 Python、Node 或 Rust。
2. 先用原应用备份配置。正常退出目标和相关服务，确保目标所在目录可写，磁盘空间足够存放新旧两份应用。安装器不会强杀进程或提权。保留整个解压目录和原路径旁的隐藏备份。
3. 在解压后的版本目录打开终端。按下表替换命令中的路径，使用原来的程序路径，不能指向解压出来的新程序。成功显示 installed，再次执行会显示 already installed。仍从原入口打开。

| 目标 | macOS | Windows | Linux |
| --- | --- | --- | --- |
| stable | Serylane.app | NSIS 或 MSI 已安装的 serylane.exe | 原 .AppImage |
| preview | Serylane GPUI Preview.app | serylane-gpui-preview.exe | serylane-gpui-preview |

macOS 示例（Linux 将路径换成上表对应文件）

```sh
./stable/Serylane-Install stable "/Applications/Serylane.app"
./preview/Serylane-Install preview "/Applications/Serylane GPUI Preview.app"
```

Windows PowerShell 示例（请按实际位置改写）

```powershell
.\stable\Serylane-Install.exe stable "C:\Apps\Serylane\serylane.exe"
.\preview\Serylane-Install.exe preview "C:\Apps\Preview\serylane-gpui-preview.exe"
```

## 恢复原程序

正常退出后使用同一份解压包和同一个目标路径，将参数 stable 改为 restore-stable，preview 改为 restore-preview。例如在 Mac 运行 `./stable/Serylane-Install restore-stable "/Applications/Serylane.app"`，在 Windows 运行 `.\preview\Serylane-Install.exe restore-preview "C:\Apps\Preview\serylane-gpui-preview.exe"`。出现 restored 后从原路径重新打开。回退只还原程序，保留使用期间写入的数据。备份在同目录的 `.原文件名.gpui-012/previous`（Windows 为 previous.exe）。程序替换后探测失败时会尝试自动恢复。改名中断、原路径空缺时可执行恢复命令。签名、旧包指纹、备份或权限异常时停止操作，保留现场，请勿手工覆盖备份。

## 功能与限制

- stable 保留正式版身份、原存储和 0.7.54 宿主。启动时 GPUI 仅显示本地计数概览。点击“打开完整管理界面”或关闭概览后由 Tauri 管理订阅、节点、规则及设置。隐藏启动或概览不可用时沿用原界面逻辑。旧固定出口待确认迁移时，规则和历史只读，请先确认迁移再编辑或启动。
- preview 仍为独立样例，保留山峦动画和拖拽排序。旧预览排序只存于内存，不会写入正式库。
- 只接受匹配的已发布原包，暂不支持 Linux deb/rpm。Windows 不改 MSI 组件或注册表，安装修复可能恢复旧版，回退后可能留下未使用的伴随程序。后续正式更新也可能替换覆盖版。
- 这是手动预览通道。应用进程重启与系统重启、开机登录、真实网络转发、TUN 服务授权及物理断电恢复须分别验证。不要依赖本次预览验证生产网络。

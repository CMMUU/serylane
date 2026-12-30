# Serylane GPUI Preview

**Serylane Atlas · Preview 0.1.5**。[安装与逐级回退](../scripts/direct/INSTALL.zh-CN.md) · [使用与性能记录](ATLAS.md) · [构建与验收](../scripts/direct/README.md)。独立库和连接宿主是两个不同的入口。

## 历史样例（不是 Atlas 实际入口）

下文仅为旧版本开发说明，不代表现有发行物能力。

隔离的界面样例，使用 Rust 1.100.0 与 GPUI 0.3.0。仅处理内存样例及临时测试数据。订阅、配置、排序、备份、热键、核心元数据和更新界面均不代表真实业务能力。不连接正式配置、代理、MCP 或更新清单。预览包只供测试，独立标识为 com.cmmuu.serylane.gpui.preview，更新渠道为手动获取预览包。

## 0.1.1 发行说明

进入订阅页，按 T 切换深浅主题，查看分层山峦动效，也可手动暂停。订阅名改为纯文字。拖动行内手柄调整顺序，按 Esc 取消，也可用 Shift + ↑ / ↓ 移动。排序不会改变当前选用的订阅。

- 下载的便携包采用全特性构建。仅两个身份已确认的隔离样例可互换显示位置。刷新成功后以新快照顺序为准，失败保留当前顺序，退出即丢弃。缺失的用量、节点和时间信息显示为未知。
- 从源码运行默认构建时，A、B 可排序，离线样例固定在末尾。顺序写入临时样例目录，正常退出时清理。显式设置有效的 SERYLANE_GPUI_FIXTURE_ORDER_SESSION 可在同一临时目录重开命名样例会话。两种构建都不会写入正式配置。

## 本地构建与隔离验证

在 src-gpui 运行下列命令。Python 3 脚本从 target/release 生成 QA ZIP 和 SHA-256，macOS 仅做临时签名。禁止将此工件作为已签名发行包。

```sh
cargo test --locked
cargo test --locked --all-features
cargo build --release --locked --all-features
python3 preview.py package
python3 preview.py smoke
python3 preview.py visible
```

两项检查都核对 ZIP 的 SHA-256，解压到独立目录并从中启动。macOS 使用 ditto 和用户缓存下的临时目录。每次先注入异步开窗错误，要求进程返回 1 且没有首帧。正常窗口通过 GPUI 派发方向键与 T 键，检查两次重新渲染、页面和主题变化及末窗退出。每个进程限时 30 秒。

- smoke 显式调用 Window::draw，直接检查进程退出码 0。
- visible 不主动绘制，要求两次按键后分别收到可见帧回调。macOS 通过 LaunchServices 前台打开，open -W 的返回码只表示启动器状态。窗口被遮挡时此检查可能失败。
- Linux 需设置 XDG_SESSION_TYPE 为 x11 或 wayland，脚本核对 GPUI 报告的后端。CI 使用 Xvfb 和嵌套 Weston。Weston 的 X11 后端提供 wl_seat，测试应用移除 DISPLAY 后只连接 Wayland。

自动化只覆盖便携包解压运行，不证明系统键盘、屏幕像素、无障碍、系统安装器或实体设备人工验收。

## macOS 发行前检查

独立预览不含稳定版的 Mihomo、登录或 TUN 服务。verify-preview-macos.sh 默认执行发行检查，需从受信环境提供 APPLE_TEAM_ID。qa 只验布局与代码完整性，identity 再验 Developer ID、团队、强化运行时和安全时间戳，release 还要求已附加的公证票据及 Gatekeeper 通过。检查脚本不访问签名私钥，不发起公证。只在同一候选三端通过后进入独立签名流程，禁止复用稳定更新清单。

## 历史 0.1.1 安装与验签

0.1.1 当时只提供独立便携包。按系统和架构选择一个 ZIP，使用 SHA256SUMS 核对摘要。仓库根目录可运行以下命令，分别验证校验清单与下载包的独立签名。将文件名替换为实际下载的版本。

```sh
node scripts/verify-update-signature.mjs src-tauri/tauri.conf.json SHA256SUMS SHA256SUMS.sig
file=serylane-gpui-preview-0.1.1-linux-x86_64.zip
node scripts/verify-update-signature.mjs src-tauri/tauri.conf.json "$file" "$file.sig"
```

解压到独立目录。macOS 用系统归档实用工具打开 ZIP，再打开 Serylane GPUI Preview.app。Windows 解压后运行 serylane-gpui-preview.exe。Linux 用 unzip 保留执行位，再运行 ./serylane-gpui-preview。退出后删除解压目录即可移除便携包。无需安装系统服务或替换正式版。

远程流程对同一提交执行六项原生测试和优化构建。两份 macOS 包单独完成签名、公证、附票与重新解压启动验证。最终签名任务仅接收公证后的 macOS 和通过验证的 Linux、Windows 包，验签完成后输出 signed-preview 工件。工作流不发布 GitHub Release。仅 QA 工件或中间工件不可用于分发。

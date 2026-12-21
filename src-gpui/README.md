# Serylane GPUI Preview

隔离的界面样例，使用 Rust 1.100.0 与 GPUI 0.3.0。仅处理内存样例及临时测试数据。订阅、配置、排序、备份、热键、核心元数据和更新界面均不代表真实业务能力。不连接正式配置、代理、MCP 或更新清单。预览包只供测试，独立标识为 com.cmmuu.serylane.gpui.preview，更新渠道为手动获取预览包。

在 src-gpui 运行下列命令。Python 3 脚本从 target/debug 生成 QA ZIP 和 SHA-256，macOS 仅做临时签名。禁止将此工件作为已签名发行包。

```sh
cargo test --locked
cargo test --locked --all-features
cargo build --locked --all-features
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

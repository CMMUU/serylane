# Serylane GPUI Preview

隔离的界面样例，使用 Rust 1.100.0 与 GPUI 0.3.0。仅处理内存样例及临时测试数据。订阅、配置、排序、备份、热键、核心元数据和更新界面均不代表真实业务能力。不连接正式配置、代理、MCP 或更新清单。预览包只供测试，独立标识为 com.cmmuu.serylane.gpui.preview，更新渠道为手动获取预览包。

在 src-gpui 运行下列命令。Python 3 脚本从 target/debug 生成 QA ZIP 和 SHA-256，macOS 仅做临时签名。禁止将此工件作为已签名发行包。

```sh
cargo test --locked
cargo test --locked --all-features
cargo build --locked --all-features
python3 preview.py package
python3 preview.py smoke
```

smoke 解压测试包，先注入开窗错误检查退出，再启动真实窗口，通过 GPUI 派发方向键与 T 键，显式调用 Window::draw 并检查页面和主题状态，关闭末窗并检查进程退出。限时 30 秒。自动化不证明系统键盘、屏幕像素、无障碍、安装、签名公证或实体设备验收。

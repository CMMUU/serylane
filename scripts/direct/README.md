# Serylane GPUI 0.1.2 本地覆盖候选

基线为 gpui-preview-0.1.1 的 fce217c9，正式宿主版本保留 0.7.54。仅用于隔离验证。未发布、未接入自动更新。候选不可直接用于真实安装。

## 随包安装入口（待签名发行）

用户从受信来源取得完整签名包，在解压目录选择一个目标，不需要安装 Python、Node、Rust 或开发工具。必须正常退出目标应用并拥有父目录的写权限。Mac 和 Linux 执行下列命令之一，Windows PowerShell 将程序名改为 `.\Serylane-Install.exe`。

```sh
./Serylane-Install stable "原正式应用完整路径"
./Serylane-Install preview "原预览应用完整路径"
```

构建方在对应原生平台执行 `cargo build --manifest-path scripts/direct/native/Cargo.toml --release --locked`，Windows 构建设置 RUSTFLAGS 为 `-C target-feature=+crt-static`。将产物 serylane-install（Windows 带 .exe）改名 Serylane-Install 并与 direct.json、direct.json.sig 和候选放在同一目录，再对整个分发包做可信签名。程序内置原更新公钥，使用 minisign-verify 校验清单并校验应用树摘要。QA 在隔离构建副本使用临时公钥，无运行时换钥参数。旧版 Python 工具仅用于开发回归。

Mac 指向 .app，Windows 指向原 exe，Linux 正式版指向原 AppImage，预览指向解压出的程序。安装器和验签程序本身必须来自受信分发包。测试包使用临时公钥，仅供隔离 CI 使用。本分支不发布安装包。

## 选择目标

同一套 GPUI 编译产物支持两个入口。必须明确指定 stable 或 preview 和完整目标路径。安装器不扫描配置，不上传文件，不猜测应覆盖哪个实例。

- stable 保留 com.cmmuu.mihomodesktop、serylane、原 Tauri AppStorage、Mihomo 和既有登录及 TUN 服务。macOS 覆盖整个 Serylane.app，Windows 对已安装的 serylane.exe 原位替换并增加摘要命名的伴随程序，Linux 替换原 AppImage。Windows 不重写注册表、升级码或 MSI 组件记录，安装器修复操作可能还原旧文件。deb/rpm 仍归包管理器管理。
- preview 保留 com.cmmuu.serylane.gpui.preview。macOS 替换 Serylane GPUI Preview.app，Windows 或 Linux 只替换 ZIP 解压出的 serylane-gpui-preview.exe 或 serylane-gpui-preview。旧公开包排序仅在内存中。样例与正式库没有导入、复制或合并路径。
- 正式宿主仅在编译时指定 SERYLANE_DASHBOARD_SHA256 且需要初始显示窗口时启用 GPUI。宿主通过正式存储读取启动快照，匿名管道仅发送六个计数，子进程不接收订阅地址、名称或节点内容。关闭概览或点击管理进入原完整界面。子进程缺失、摘要错误、读取或启动失败仍走原界面。隐藏登录保持原行为。原业务仍由 Tauri 负责，GPUI 目前只提供中文启动概览。
- 按 v0.7.28 完整包手动覆盖契约，先正常退出目标，检测到目标进程或相关服务则拒装。不会强杀、改代理或申请提权。进程名检查可能保守地阻止其他同名程序运行时安装。需目标父目录写权限。

以下为旧版开发回归命令，仍需要 Python 3.9+、Node 22 和受信仓库。随包 direct.json.sig 需由既有更新公钥验证，绑定通道、版本、系统架构、旧包白名单和新包大小、SHA-256 树摘要。签名的发布清单尚未生成。开发测试使用独立临时密钥和仓库副本，公开入口没有跳过验签的开关。

```sh
python3 scripts/direct/install.py stable "$STABLE_TARGET" "$PACKAGE/stable"
python3 scripts/direct/install.py preview "$PREVIEW_TARGET" "$PACKAGE/preview"
```

同卷锁目录 .目标名.gpui-012 保留 previous（Windows 为 previous.exe）。预检通过后原子改名备份，再改名放入新包。探测失败保留失败副本并恢复原包，两个改名间中断可重跑相同命令恢复后续装。已装相同字节再次执行只探测。身份不明、备份冲突、篡改或链接异常停止。Windows 可能遗留未引用的摘要伴随文件。两次改名有短暂空档，未证明断电持久性或与第三方安装器并发安全。macOS 候选仅临时签名，无法证明 Developer ID、公证、服务授权或 TUN 可用。

## 隔离复现

在空 QA 目录 D 下保存 gh api repos/CMMUU/serylane/releases/tags/TAG 的 TAG.json，按 TAG 同名子目录下载 v0.7.54 的 Serylane_0.7.54_aarch64.app.tar.gz、两个 gpui-preview-0.1.0 与 gpui-preview-0.1.1 的 darwin-arm64、win32-AMD64 和 linux-aarch64 ZIP，每个文件同时取 .sig。先对每个包运行 node scripts/verify-update-signature.mjs src-tauri/tauri.conf.json FILE FILE.sig。macOS ARM64 从已验签正式归档提取 Contents/MacOS/mihomo 到空构建目录的 src-tauri/binaries/mihomo-aarch64-apple-darwin。以下在仓库根执行。

```sh
set -e
export CARGO_PROFILE_DEV_DEBUG=0
npm run build
(cd src-gpui && cargo build --locked --all-features -j4 && cargo test --locked --all-features -j4)
SERYLANE_DASHBOARD_SHA256=$(shasum -a 256 src-gpui/target/debug/serylane-gpui-preview | cut -d' ' -f1) \
  cargo build -j4 --manifest-path src-tauri/Cargo.toml --locked --features tauri/custom-protocol --bin serylane
python3 scripts/direct/qa_mac.py "$D"
python3 scripts/direct/test_busy_mac.py
python3 scripts/direct/test_signature.py "$D/preview"
SERYLANE_QA_PACKAGES="$D" SERYLANE_ISOLATED_INSTALL_TEST="$PWD/scripts/direct/test_mac.py" \
  cargo test --manifest-path src-tauri/Cargo.toml --locked -j4 --lib gpui_host::tests::reopen_storage -- --nocapture
python3 scripts/direct/test_portable.py "$D" windows-model
docker run --rm --network none --read-only --tmpfs /tmp:exec,size=256m \
  -v "$PWD/scripts/direct:/qa/scripts/direct:ro" \
  -v "$D/gpui-preview-0.1.0:/data/gpui-preview-0.1.0:ro" \
  -v "$D/gpui-preview-0.1.1:/data/gpui-preview-0.1.1:ro" \
  public.ecr.aws/docker/library/python:3.13-alpine python /qa/scripts/direct/test_portable.py /data linux
node scripts/product-docs.mjs
```

Windows/Linux 独立原生构建入口如下。需要干净 runner、项目构建依赖、GPUI Rust 1.100、npm ci 和已验签的旧包。传入真实旧安装副本中的可执行文件或原 AppImage，预览传入两个已解压的旧程序。Linux 需可运行 AppImage。prepare.py 只接受受信构建输入，会启动候选的无窗口探测。输出待签名清单，不会签名、安装或发布。

```sh
python3 scripts/direct/build_portable.py "$OUT" --stable "$OLD_STABLE" --preview "$P010" "$P011"
```

## 2026-12-22 证据

- 上述 macOS 构建、七个旧包验签、两份预览 SHA256SUMS 验签、GPUI 97 项、临时签名 CLI 验签与篡改拒绝、三个同名无业务进程忙碌保护、真实旧包覆盖及探测、文档检查最终退出码均为 0。签名负例子进程按预期返回 1。
- 三份 macOS 旧包分别注入探测失败、模拟两次改名间中断、重复安装、共存检查。实际候选新进程仅运行 update probe 和 dashboard probe。Rust 测试在前后做合成数据及权限比对，并由独立测试进程重开 AppStorage 验证订阅、激活配置、手动节点、主题、规则及历史。未证明已安装 GUI 回读或真实网络可用。
- Linux ARM64 容器及 Windows x64 模型均退出 0。两个平台均用真实旧预览文件，正式基线与新程序为合成替身。Linux 执行探测脚本，Windows 模拟锁、进程及探测。原生构建、NSIS/MSI 安装修复、真实服务、GUI、登录重启、切流和六架构发布门禁均未验。未推送远程，仓库所有分支推送都触发镜像流程。

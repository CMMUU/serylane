# Serylane 应用内多语言门禁

## 安装与首次打开时选择语言

- 2026-11-21（Asia/Shanghai），用户选择方案二。官网 Windows NSIS 安装器在交互式新装时选择界面语言。macOS、Linux 和 Windows MSI 的新配置在首次打开主窗口时选择。
- 两处沿用 11 个母语名称及顺序，附加「跟随系统」，按系统语言列表预选。已经在安装阶段选择的用户进入主页。升级及保留数据的重装沿用已有语言。安装取消、静默或被动更新不产生新的语言偏好。
- 改动涉及 Windows 安装器模板与构建配置、设置读写与首启状态、首次打开界面、语言资源、安装器及设置回归和对应指南。基于 `042920e3588ada09e80a6bf4fbe376c2ce434ded` 的独立工作树。
- 通过隔离的 Windows 安装器、设置单元测试和独立浏览器验证交接、晚启动、一次性选择、升级与静默路径。在发行前核对六架构构建，发行后验证签名工件、下载中心及官网。上线状态和验收证据记入 CMMUU/project-docs。

## 目标与批准

- 用户于 2026-11-19（Asia/Shanghai）明确确认创建本门禁并实施首版应用内多语言。语言按用户给出的顺序展示母语名称。每次选择立即刷新当前窗口并自动保存。主窗口、应用自有菜单、日期数字和操作反馈采用生效语种。页面、光标、草稿、运行状态和在途任务用于切换回归比对。
- 源码基线为 GitHub main b7c01c3，树 e779b71c39206b1b8a3a4b56f087c654e7bb2773。分支 codex/app-i18n-v1 在独立工作树实施。基线 npm run test:ui 通过 180 项。
- 语言顺序为 zh-Hans 简体中文、zh-Hant 繁體中文、en English、ja 日本語、ko 한국어、de Deutsch、fr Français、es Español、pt-BR Português (Brasil)、ru Русский、ar العربية。已有 zh-CN 解析至简中。新配置跟随系统，无法匹配的系统语言回退英语。阿拉伯语使用 RTL，地址及代码标识保持 LTR。
- 用户于 2026-11-19（Asia/Shanghai）明确确认两项共同实施及验收。应用内更新按 GitHub 直连、经已运行的 Serylane 本地代理访问 GitHub、下载中心检查与下载。在自动检查开启时每次启动后台检查，只对可用的新版本显示可关闭的右下角卡片。点击直达设置的软件更新面板。卡片使用当前语言。重新使用其他路径时核对冻结的版本、平台、架构、大小、SHA-256 与签名。
- 更新工作以用户确认的应用内入口、传输、卡片、测试和规则更新为范围。发布与文档使用现有可信流水线。签名工件及用户已安装应用是验收边界。

## 已批准写入路径

- 新增 project-gate.md、locales/manifest.json、locales/{zh-Hans,zh-Hant,en,ja,ko,de,fr,es,pt-BR,ru,ar}.ftl、src/i18n.ts、src-tauri/src/i18n.rs、tests/i18n.test.mjs。
- 修改 index.html、src/{main,settings-view,ui,theme,api,types}.ts、src/{styles,desktop-theme}.css、src-tauri/src/{lib,models,storage,user_rules,macos_menu_panel,traffic_monitor}.rs。
- 修改 src/{subscription-cards,subscription-editor,subscription-import,subscription-task,proxy-state,connection-feedback,domain-routing,diagnostics,log-view,rule-manager,node-selection,node-test,manual-outbound,openai-costs,ai-health,session-resume,app-update,local-routing}.ts、src-tauri/src/{error,subscription,subscription_task,proxy_control,domain_routing,diagnostics,connection_feedback,session_resume,app_update}.rs。
- 修改 package.json、package-lock.json、src-tauri/{Cargo.toml,Cargo.lock,build.rs}、tests/{ui,theme,subscriptions,subscription-task,proxy-state,connection-feedback,diagnostics,domain-routing,session-resume,update}.test.mjs。
- 更新功能修改 src-tauri/src/app_update.rs、src-tauri/src/app_update/{transport,contract_tests,native_tests,recovery_tests}.rs、src/{main,settings-view,api,types,app-update}.ts、src/{styles,desktop-theme}.css、tests/{update,ui}.test.mjs 及上述语言资源。同步受影响的 AGENTS.md、README.md、docs/当前实现与业务契约.md、scripts/product-docs.mjs、官网双语使用说明和集中项目契约。
- 用户指定 CMMUU/project-docs 的 serylane/ 为集中项目文档位置。发布后文档与公开验证按项目 AGENTS.md 的适用要求处理。
- 验收接入 src-tauri/tests/macos_tray_native.rs，使用同一语言模块在一次性状态栏项目上测试。同步 scripts/check-branding.mjs 和官网双语 docs/verification.html 中原有的单路径断言与说明。
- 发行候选沿用版本流水线，更新 CHANGELOG.md、src-tauri/tauri.conf.json、现有版本字段和新版本发布说明 docs/发布说明-v0.7.44.md。集中验收记录由 serylane/README.md 链接，并随实际发行状态同步当前业务契约。

## 证据与恢复

- L1 主门禁覆盖 11 个原文选项及顺序、缺失词条与变量、运行中重绘、设置读写与重开。执行 node --test tests/i18n.test.mjs、npm run check、cargo test --manifest-path src-tauri/Cargo.toml。三端验收最小窗口、德语长文案、阿语混排、代理与任务状态。
- 基础链路时间盒为一个工作日。当前实施迭代 1，同一问题失败修复 0，连续无改善 0。分批回退隔离分支的对应差异，复用旧配置的语言字符串。

- 更新 L1 覆盖三路径顺序与去重、锁定相同工件、哈希和签名、禁止降级、失败与超时、发现新版才提示及点击定位。更新批次通过 npm run test:update、cargo test --manifest-path src-tauri/Cargo.toml --lib app_update 后与语言批次联验。

## v0.7.44 候选验收

- L1 `npm run check` 通过。本地 Node 379 项通过，含 183 项 UI 和 20 项更新测试。TypeScript、Vite 构建及 Rust 检查通过。11 个词库各有 1,884 条一致的消息，参数完整。
- L1 `cargo test --manifest-path src-tauri/Cargo.toml` 通过 464 项，5 项按平台或发行工件前置条件跳过。AppKit 原生菜单运行英文与阿拉伯文文本和方向断言。Rust fmt 和 Clippy 零告警门禁均通过。
- L1 Chrome/Playwright 隔离 IPC 验收覆盖 11 种语言原文及顺序、每项即时重绘与保存、重开恢复、焦点与端口草稿、阿拉伯语方向、新版卡片定位、同版本去重、最新版和失败时静默。英文、韩文、德文、法文、西班牙文、巴西葡萄牙文、俄文和阿拉伯文的 88 个空态与诊断视图组合通过残留中文检查。
- L1 `npm run test:core` 的隔离 Mihomo 配置通过。官网 `npm test` 通过 11 页、372 个链接与静态资源、16 项 Worker 和部署脚本测试。Python 3.12 发行脚本测试通过 151 项，Node 版本标签与恢复测试通过 9 项。
- 本轮保留新版发行的项目更新签名。macOS 沿用上一版兼容发行方式，Developer ID、Apple 公证、用户主机登录与重启验收单独记录。语言资源采用机器辅助翻译，主流程词条经过人工编辑，长尾文案的母语审校待补。
- L1 对已发行的 v0.7.43 核对 GitHub 与下载中心清单。隔离 Mihomo 实例通过本地 HTTP 代理读取 GitHub 发行 API 和固定版本清单。两来源的 10 个更新目标大小、SHA-256 与签名一致。

## v0.7.45：macOS TUN 签名发布门禁

- 用户于 2026-11-19（Asia/Shanghai）确认四文件修复及正式发布范围。生产代码仅限 `src-tauri/src/tun_service/{admin,launchd}.rs`、`src-tauri/src/{macos_service,macos_upgrade}.rs` 及其中的测试。发布另同步五个版本文件、README、CHANGELOG、本门禁、文档索引、业务契约、新发布说明、官网双语的首页／使用说明／路由／验证页，以及集中项目三份文档。现有工作流、签名校验和平台范围不变。
- L1 候选基于 GitHub main `673f7db` 与修复 `936e3cb`，已通过 Developer ID、Hardened Runtime、公证票据检查。隔离 macOS 27.2.1（26B131，ARM64）中重现旧登记 `78: EX_CONFIG`，按系统提示重新批准后台服务，未跳过系统授权；重新打开后确认 v0.7.45 Helper 就绪。未指定 HTTP 代理的 TCP 与外部 IPv4 HTTPS 经 `utun4`；停止后核心退出，路由和系统代理与基线相同。虚拟机关停，宿主代理与默认路由未改变。
- L1 候选前的标准 `npm run check` 覆盖 379 个 Node 测试；本机串行 Rust 测试 472 通过、5 项前置条件未满足而跳过。额外全量旧 Node 测试入口的 13 项错误与未修改的 v0.7.44 基线一致，不作为本次修复引入的回归。
- 发布顺序：现有 CI／站点检查 → 受审 main → GitHub 正式签名发布 → 下载中心归档 → 官网六架构入口与集中项目文档。上一公开版本 v0.7.44 的兼容包和标签保留。Intel 运行时、休眠唤醒及 IPv6 不用签名验收替代。

## v0.7.46 全屏菜单、主窗口恢复和更新门禁

- 用户已确认方案二、正式发布及集中验收同步。基线为已发布 GitHub main `feb001252bcbe391d35dd9525d2381316868fd30`，隔离工作树为 `codex/fullscreen-window-update-v0746`。以当前屏幕的全屏菜单可见且可操作、首次 WebKit 内容进程退出后能显示应用、已核对新版可从第二路下载为首要验收条件。
- 检查及下载顺序为 GitHub 直连 → GitHub 加速代理 → 经 Serylane 本地代理访问 GitHub → 下载中心。加速代理使用现有官网 Worker 和固定的 Serylane 正式版路径。固定版本工件继续校验平台、架构、大小、SHA-256 和签名。
- 自动检查在进程内调度。确认可用新版时，主窗口可见后显示右下角卡片。同一进程内关闭或打开卡片后，相同版本不再次弹出，侧栏版本红点继续显示。点击卡片或版本号进入软件更新并定位可用的下载或安装操作。
- 已批准修改 `src-tauri/src/{lib,macos_menu_panel,app_update}.rs`、`src-tauri/tests/macos_tray_native.rs`、`src-tauri/src/app_update/{transport,contract_tests,recovery_tests}.rs`、`src/{main,api,types,app-update,settings-view}.ts`、`src/desktop-theme.css`、`tests/update.test.mjs` 和 11 个现有语言包。新增 `src-tauri/src/macos_window_recovery.rs`、`website/src/github-updates.ts`，修改 `website/src/worker.ts` 和 `website/scripts/{test-worker,deploy-site,test-deploy-site}.mjs`。
- 文档及发行范围包括本门禁、`AGENTS.md`、`README.md`、`CHANGELOG.md`、`scripts/product-docs.mjs`、`docs/{index,当前实现与业务契约,自动更新与发版,发布说明-v0.7.46}.md`、`website/public/{docs,zh/docs}/{index,verification}.html` 和五个版本文件。发行验收进入 `CMMUU/project-docs` 的 `serylane/{README,当前实现与业务契约,发布说明-v0.7.46}.md`。
- 使用真实全屏空间、带流量宽度的状态项、隔离候选的 WebKit 首次加载中断以及四路失败注入和公开下载验收。签名、归档及官网沿现有发布流程。本地联验时间盒为一个工作日，失败可回退本工作树的具体批次。
- 用户追加确认使用 AppKit 非激活 NSPanel，保留现有菜单命令及 11 种语言。完整应用须在其他应用全屏时实际显示菜单，并从菜单打开、显示常规和遭遇首次 WebKit 中断后的主窗口。再核对四路更新、启动卡片与版本号红点，通过后发布 v0.7.46 并同步集中验收。

### 候选本地验收

- Apple 芯片 macOS 27.2.1 隔离虚拟机中，完整候选的 64pt 双行流量状态项在另一应用的真实全屏空间响应左键与右键。可再次点图标、点外部或按 Esc 收起。选「打开主窗口」切换到 Serylane 主窗口所在的桌面。
- 虚拟机的 WebKit WebContent 受到系统 IOSurface 权限限制，已发布 v0.7.45 也复现图层空白。改在实体 Mac 上以独立应用标识和配置运行完整候选。让首个文档保持尚未提交，结束该隔离 WebContent 进程，再调用 AppKit 面板的原生打开命令。新进程加载应用入口并挂载 11 个导航项，实际画面显示完整首页。
- 软件更新在冷进程实测发现 Rustls 尚未设置加密提供程序。GitHub 发行查询现在先初始化和更新插件一致的提供程序，再构建 HTTPS 客户端。独立运行的回归测试覆盖先于插件的 GitHub 两个入口。

## v0.7.47 软件更新面板

- 2026-11-20（Asia/Shanghai），用户反馈 v0.7.44 检查更新卡住，确认移除软件更新偏好区列出固定顺序的「更新来源」行。基线为已发布 v0.7.46 源码 `2f057714091c3dc0ba83153f2ea6bb4bf4fa4b50`。检查结果仍显示实际来源。
- v0.7.44 正式标签的 GitHub 查询先构建 HTTPS 客户端。使用同版 Reqwest 和构建调用在独立进程复现缺少默认 TLS 加密提供程序。v0.7.46 已初始化该提供程序，旧版可用正式完整包覆盖升级。
- 改动限于 `src/settings-view.ts`、`tests/update.test.mjs`、版本字段和相关发布及产品文档。验收实际设置页、更新结果和按钮焦点，执行更新、TLS、网站及发布检查。按既定流程发布签名补丁版并同步集中验收，保留既有正式版标签和工件。若验收失败，隔离工作树可回退。
- L1 `npm run check` 的 379 项 Node 测试、构建和 Rust 检查通过。冷进程 TLS 回归单独运行通过。官网 19 项测试与类型检查通过。
- L1 用 Chrome 与 Playwright 渲染构建产物，Browser 插件未安装。隔离状态验证 11 种语言的偏好行、实际来源、检查中与失败显示，以及卡片和版本红点到下载或安装操作的焦点。

## v0.7.48 macOS TUN 覆盖升级恢复

- 2026-11-20（Asia/Shanghai），用户确认方案二。先在隔离 macOS 实测有、无恢复记录的覆盖升级，以及用户批准后自动继续。通过后才修复宿主的 Serylane TUN 旧登记，实测接管和停止后的网络恢复，最后同步集中验收。
- 基线为正式 v0.7.47 `648209d4e106fbf26bfcc46123bdcd856632aa9f`。宿主的当前安装包和辅助程序通过签名校验，launchd 仍记录 v0.7.42 和 `78: EX_CONFIG`。旧恢复记录版本为 0.7.43 → 0.7.44。启动试图恢复，约 225 毫秒后失败。macOS 同次启动记录服务有效许可为 `disallowed`。
- 业务改动范围为 `src-tauri/src/{macos_upgrade,macos_service,lib,session_resume}.rs`、TUN 管理层 `src-tauri/src/tun_service/{admin,launchd}.rs` 和 `src/main.ts` 的状态刷新。复用同一服务的登记、移除确认和验签握手，保留原生许可、互斥、运行时及停止意图约束。发行包含版本字段、本门禁、现有发布与产品文档及受影响的官网说明。
- 隔离真机标准以有无标记两种覆盖升级进入同一恢复流程、许可变化后原进程自动就绪、旧登记被新版替代为准。宿主验收记录实包身份、实际流量路径、停止前后路由和系统代理。测试失败保留路径、阶段和系统错误码，必要时在隔离工作树回退。实施时间盒为一个工作日。
- 第一次签名候选实测中，系统许可为启用，旧登记已报告 `78: EX_CONFIG`，原有逻辑仍等待 XPC 到上限。第二轮以重新读回的旧登记和许可作为先行恢复条件。仍以新版认证握手和移除确认作为就绪条件。
- L1 隔离验收在两台 macOS 27.2.1 ARM64 虚拟机运行通过。SIP 与 Gatekeeper 已启用，完整候选通过 Developer ID 签名、公证及签名校验。两组启动前的 launchd 旧登记均为 v0.7.42、未运行、退出码 78。
- 有记录的一组读取旧的 v0.7.43 → v0.7.44 恢复记录。无记录的一组通过 Finder 替换安装，首次启动识别旧登记并写入记录。两组都先等系统许可，批准并返回应用后在原进程继续。各自只移除旧登记一次，随后 launchd 运行 v0.7.48，新 Helper 通过协议 2 的身份核对，恢复记录清除。隔离原生菜单启动 TUN 后，未走 HTTP 代理的 TCP 探针经 `utun4` 命中测试端点。停止后，测试路由和系统代理快照一致。

## v0.7.48 原生菜单与 TUN 模式切换

- 2026-11-20（Asia/Shanghai），用户确认恢复 v0.7.45 的 AppKit `NSMenu`，并采用方案二处理 TUN 切换系统代理的端口收尾。基线为 GitHub main `04d9c2a5ece10ba6a8be6f8527fe287836d01d2a`。独立工作树 `codex/native-menu-tun-handoff-v0748` 分别提交两项源码变更，与辅助服务修复合并发布。
- 菜单展示与触发改动限于 `src-tauri/src/macos_menu_panel.rs` 和 `src-tauri/tests/macos_tray_native.rs`。标准状态项挂接原生菜单，沿用现有命令、读回、语言、流量和主窗口调用。
- 端口处理限于 `src-tauri/src/{runtime,proxy_control}.rs` 及其中的回归测试。实体 Mac 日志两次记录混合端口 7895 返回 `EADDRINUSE`。隔离机在已确认退出的 TUN 内核端口上观察到 `TIME_WAIT`，且无监听进程。清理后系统代理使用同一端口启动。
- 网络和覆盖实测均使用隔离 macOS。内置屏菜单使用独立候选，在可以专用于验收的时段核对 28 pt 图标、64 pt 流量、左右键和普通桌面及原生全屏。标准菜单外观、点外部或 Esc 收起、长时间保持及确切的一次动作都需有记录。全屏失败先记录复现并暂停发布。本机正式应用及代理不参与测试。
- 相关说明、发行门禁及 `CMMUU/project-docs` 随 v0.7.48 同步。时间盒为一个工作日。任何一项验收未通过都保留独立提交和实测记录。

## v0.7.48 AppKit 菜单独立进程

- 2026-11-20（Asia/Shanghai），用户确认先完成菜单方案。实体内置屏双版本对照记录在 PR #49，Codex 全屏时常规 AppKit 应用创建了菜单窗口，系统窗口列表标为不可见。同一可执行文件的独立菜单进程原型通过隔离全屏及主窗口派发验证。
- 本轮改动范围包括 `src-tauri/src/{lib,macos_menu_panel,traffic_monitor}.rs`、`src-tauri/tests/macos_tray_native.rs` 和本门禁。主应用以常规 AppKit 进程保有 Dock、控制器和主窗口，独立辅助进程持有唯一的 `NSStatusItem` 与系统 `NSMenu`。通过匿名管道同步语言、已核对状态和流量，按操作标识识别拒绝反馈。父进程保管子进程生命周期和命令派发。
- L1 `cargo clippy --locked --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` 及 `cargo fmt --manifest-path src-tauri/Cargo.toml -- --check` 通过。在隔离 macOS 执行 `macos_tray_native`，通过原生绘制、语言、状态、旧操作拒绝、准确派发、独立进程启动、崩溃重启和退出。
- L1 Apple 芯片 macOS 27.2.1（26B131）安装 Developer ID 签名并公证的完整候选，Gatekeeper 与 SIP 均开启。SHA-256 为 `47309ed8f56b4af21d29a5cdffbe1280747c0df2f073bc52c13074b99fe21b09`。普通桌面与真实 TextEdit 全屏，两种宽度的八次左右键点击均由系统创建可见菜单，TextEdit 保持前台。菜单保持可见约八秒，期间流量行更新。Esc 与点击外部按原生行为收起，系统浅色和深色均显示原生外观。
- L1 从全屏菜单选择「打开主窗口」显示并切到原应用进程。普通桌面点击 Dock 也切到同一个常规主进程。试验中手动模式菜单启动只出现一个 Mihomo 进程，系统代理菜单显示标准勾选并成功接管隔离机。停止后系统代理和默认路由与基线一致。结束菜单进程后，同一主进程重建菜单。通过菜单退出及在跟踪菜单时结束主进程，均核对两个进程退出。
- L1 2026-11-20 在 Apple M1 Max 内置屏（macOS 27.2.1，26B131）运行由同一应用源码构建的独立标识候选。TextEdit 普通桌面与 Codex 原生全屏，两种状态项（标称 28 pt 和 64 pt）的八组左右键点击均显示可见 AppKit 菜单。展开和收起时前台应用保持不变，双行菜单持续显示约七秒并按 Esc 收起，点击外部也能收起。实测浅色和深色，圆角、背景和禁用样式随系统。
- L1 两种状态项都从 Codex 全屏选中「打开主窗口」，各派发一次命令，原主进程均显示完整首页。点击 Dock 激活同一主进程。隔离虚拟机中的 WebView 空白也发生在首次启动，主窗口渲染以实体机采集的界面为准。覆盖升级、真实接管和端口收尾在隔离 macOS 验证。
- 结束实体屏验收后，独立候选已退出，浅色外观及原前台应用已恢复。正式应用及核心进程、系统代理及默认路由快照与测试前一致。

## macOS 系统代理与 TUN 热切换

- 2026-11-20，用户确认采用热切换。以 GitHub main `1efc2f70349101f6356fe47df6a2971365b8ae73` 为基线。宿主 v0.7.48 两次切换分别约 11.95 秒和 32.60 秒。隔离验收使用已授权的助手并以受控流量到达作为计时终点。
- 普通用户 Mihomo 通过受签名保护的 XPC 接收 TUN 接口描述符，保持进程和本地监听端口。辅助服务核对会话和内核进程，按需修改路由和系统代理。主窗口与菜单沿用同一代理控制入口。
- L1 Developer ID 签名的完整测试应用在 Apple 芯片 macOS 27.2.1 虚拟机完成三组各 50 次。计时包括后端确认和受控业务成功，P95 分别为 562.7、435.9、853.4 毫秒。每个方向保留同一个普通用户核心进程。验证了 IPv4、IPv6、DNS、探测失败回退，以及停止后路由和系统代理恢复。
- L1 签名覆盖升级发现仍可响应的 0.7.48 助手会返回 Outdated。修复后核对来源版本、launchd 登记、系统许可和空闲状态，自动解绑一次并通过 0.7.49 协议 3 握手。升级后的两向切换和独立启动通过。
- 正式发行和集中文档同步按实际验收记录更新。实体宿主用于读取基线与复核代理快照。

## macOS 菜单栏图标首显

- 2026-11-21（Asia/Shanghai），用户确认按外框稳定后再显示首帧。基线为正式 v0.7.49，主分支提交 `c499987e321e37c679dd174de6f97403050df2d1`。
- 应用源码限于 `src-tauri/src/macos_menu_panel.rs`，现有 `src-tauri/tests/macos_tray_native.rs` 增加位置稳定及超时回归。本文件记录隔离验收结论。沿用独立菜单进程、同一原生状态项和系统菜单，继续用初始状态同步配置仅图标及双行流量。
- 隔离预检发现，AppKit 初次定位时仅图标和两种宽度配置的外框坐标均有变化，约 23–31 毫秒后稳定。稳定窗口的初始设置为 50 毫秒，等待预算为 300 毫秒。
- 在具备图形输出的隔离 macOS 对照正式包和候选，记录实际可见首帧及稳态位置，同时验证其他应用真全屏时左右键打开菜单及从菜单打开主窗口。首帧纵向误差上限为 1 pt。测试结束后同步集中文档。
- L1 候选在隔离 macOS 27.2.1 ARM64 的同一个原生状态项上，先以透明按钮初始化布局，确认外框稳定后重绘当前流量并恢复内容。实际首帧确认两行流量文字完整，正式包及首轮候选曾出现上行裁切。原生状态项及窗口派发经过既有托盘集成测试。
- L1 2× 模拟显示下，正式包和最终候选分别完成普通桌面／TextEdit 真全屏与仅图标／双行流量组合各 10 次，共 80 次。候选首帧和后续可见帧的最大纵向偏差为 0.036 pt，低于 1 pt 门槛。正式包在这组隔离画面也未复现实体屏的明显下落。80 次测量原始 JSON 的 SHA-256 为 `10fbc761539477fa5fbdc8e8592e8f4333b17b91b88bfdaa0da25e8a2567f4da`。正常样本没有触发 300 毫秒超时。
- L1 最终候选的两种宽度在 TextEdit 真全屏时，左右键四次均显示可见 AppKit 菜单，TextEdit 保持前台。选择「打开主窗口」后，两次均切到原 Serylane 进程并出现一个同 PID 主窗口。候选可执行文件 SHA-256 为 `6551d2931d7bb05c32644f43fe63528d2d2da2dfb2012b3d50e44bed9c6e5aef`。
- WebView 页面视觉项待独立验收。正式 v0.7.49 在同一隔离机直接打开也显示空白内容。第二台 1× 隔离机、全新应用数据和浅色外观复测仍可见原生窗口及空白内容。原生派发记录与页面画面的结果均同步到集中项目文档，保留草稿候选。
- L1 `cargo fmt --check`、带自定义协议的 `cargo clippy --all-targets -- -D warnings`、前端构建、隔离原生托盘集成测试通过。宿主 Serylane 进程、代理及默认路由快照相符。
- 2026-11-21，用户确认正式发行，采用补丁版本 v0.7.50。本次通过 PR #58 补齐版本字段、更新日志和说明，沿用六种架构签名发行、下载中心归档、官网部署及公开核验。隔离机的页面视觉结果保持为独立验收项。

## v0.7.52：手动固定失效提示与完整筛选选点

- 基线：v0.7.51；验收在隔离工作树、临时配置与独立回环控制器中进行，不读取或更改使用中的订阅、代理、TUN 或系统设置。
- 手动固定不被完整筛选覆盖。只有活动配置的受管组读回 REJECT 且固定节点已失效，AI 代理页才提示新连接已暂停，并提供在本页选点和恢复自动两个入口。
- 完整筛选提交后，自动模式按本轮排名选用仍然合格的首选，按活动配置、核心、选点模式及最新固定意图核对；读回不符不报成功。日常检查保留健康出口。
- 隔离 Mihomo 验证 REJECT → 首选 → 新首选；合成控制器验证零候选、手动并发、已是第一与写入回执成功但实际出口不同。真实前端用合成 IPC 在 1280、760 两种宽度验证两个按钮及等待状态。核心回读不代表真实模型会话成功。
- 发布沿用已有 GitHub Actions；正式构建、签名、公证、下载中心及官网验收以工作流和公开产物为准。保留已有标签、安装包与用户选择记录。

## v0.7.53 macOS 租约隔离与有界恢复

- 系统代理（含域名路由）走普通用户核心，只有显式 TUN 租约使用清醒时钟和看门狗。跨模式可控重启，保留已有预检、身份验证及回退。保留 v0.7.52 手动固定与排名首选行为。
- 门禁包括 18–27 秒延迟、冻结时钟、持续失联、受控切换与失败回退、真实子进程正常退出码、停止取消重试、三次预算及跨平台编译。实网与模拟分别记录，不在用户的宿主机运行接管测试；不调整睡眠设置。签名、公证、六架构、更新清单、下载中心与 11 语种官网检查沿用现有流程。

## v0.7.54 订阅列表验收

- 在隔离订阅样例上核对六列对齐、第二行选用、本地 YAML 不高亮、零与未知用量、刷新失败保留配置、窄屏详情及 11 种语言（含 RTL）。
- 展开和关闭详情不调用写入；选用、刷新、编辑和删除按 ID 操作，保留重复提交防护与删除确认。不使用真实订阅或修改宿主代理。
- 使用现有六目标构建、Apple 签名公证、分发及官网验收流程；测试界面和实机安装分别记录。


## GPUI 正式版对齐：第一批隔离预览

- 基线为 Serylane 0.7.54 加已验证的订阅表优化，功能对照仅采用 Clash Verge Rev v2.5.10。
- 本批只新增 src-gpui/ 内的独立 Cargo 应用。不改旧 Tauri 入口、实际订阅、代理、TUN、系统设置或发布配置。
- 以合成数据核对首帧、浅色与深色、窄屏和键盘导航。其余页面是明确标记的占位入口，不算功能迁移。未通过原生验证前不替换现有入口。

- 原生编译检查：macOS/Rust 1.99.1，GPUI f00a94318c059f03892e04f82343e899fbfaa844。Git 下载停滞后使用同一固定提交源码包在临时清单中离线 cargo check，退出 0；项目清单保持 Git 固定提交。使用 GPUI runtime_shaders，不安装 Metal 工具链。导航纯逻辑 2/2 通过。未启动应用、Mihomo、代理或本机子代理；原生界面与安装包验收未完成。

- macOS ARM64 预览二进制 `serylane-gpui-preview` 已用同一固定提交源码包离线链接，退出 0。SHA-256 `ff2dd0ed1598685d36fa3f1f8eef32918606054d05028a1fd693e078f6a47bf9`。产物位于本机临时构建目录，不是已签名安装包。没有运行产物或启动本机代理。

## GPUI 正式版对齐：配置展示排序后端

- 本批基线为 `6ebb6b87`，上游行为对照为 Clash Verge Rev v2.5.10。只更新该隔离工作副本的共享排序 crate、GPUI 预览和 Tauri 已批准的后端路径，保留原 WebView 和未提交的订阅表优化。
- 使用独立 `profile-order.v1.json` 存储配置 UUID 顺序。Tauri 两个展示列表共用此顺序；原更新时间列表仍供重复订阅检测、额度后台等非展示流程使用。两类配置组内按 ID 移动，失效请求拒绝提交；排序不切换当前配置、线路、版本或 AI 固定节点，损坏顺序文件不被覆盖。
- GPUI 的上移、下移和键盘交互连接同一排序服务，只处理合成配置。默认会话为临时隔离数据；显式命名的合成会话可重开，不能连接正式应用数据。旧 WebView 未增加排序控件，未做拖拽或原生交互验收。
- L1 macOS ARM64、Rust 1.99.1：隔离目录离线锁定依赖，独立共享 crate 15/15，Tauri `--lib storage::` 17/17，GPUI 8/8。Tauri 测试暂不嵌入前端/核心打包资产；GPUI 临时测试清单使用同一固定提交 `f00a94318c059f03892e04f82343e899fbfaa844` 的缓存源码，项目 Git pin 不变。GPUI 离线链接成功，预览二进制 SHA-256 `44367feaa2ef2e316c7da90478b059b29c33261222abf20c01da02cf72bb4040`。
- 排序测试确认重开恢复、过期操作不重放，以及合成设置、状态、运行 YAML、配置元数据和 AI 固定选择字节未变。未启动应用、Mihomo、代理、系统服务或本机子代理；不读取真实订阅，不作平台安装或正式版全功能验收。

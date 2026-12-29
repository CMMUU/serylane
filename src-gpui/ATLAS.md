# Serylane Atlas · 预览分支体验与性能

Atlas 是 Serylane 的预览设计名。这一页描述 `dev/preview-native-formats` 的**源码迭代**，不是发版公告。
对照基线是已经发布的 [GPUI Preview 0.1.3](https://github.com/CMMUU/serylane/tree/1e83366b33527ba55a89677379faaa38a7d2a830)。
旧安装包不会因为源代码改动自动变成 Atlas。安装器身份、可执行文件名、数据目录、正式版、更新源、签名要求不变。

## 用哪个入口

- **独立预览库**：从空库首页导入 HTTPS 订阅。只有确认后才读取剪贴板并直连下载，不回显链接。可选用、更新、排序，节点页提供统计。不会打开宿主代理或把独立库写回正式配置。
- **已连接主程序**：展示宿主确认的订阅与模式，可操作订阅、使用对应的节点检测或 AI 健康检查。检查能否执行以宿主实时校验为准。选择“完整管理”回到原有的详细操作界面。两种入口不交换数据库。
- **开发样例**：未启用 `live-preview` 的历史样例和离线 QA 命令只用于开发验证；不要拿它们判断安装后有哪些业务能力。

## 交互

1. **概览**：先看当前订阅、剩余用量与节点数，再从快捷列表选用。未提供流量不当成零，订阅被选用不代表已经联网。显示名称相同时仍按唯一标识定位。
2. **订阅库**：在手动顺序下拖动手柄，或打开详情用 Shift + ↑ / ↓；筛选/排序不改真实顺序。列表 Home / End 到首尾。操作先显示等待，确认回执才改选中状态；过期请求不自动重放。读取出错可显式重试。
3. **查找**：原生窗口 ⌘/Ctrl + K 或 F 打开，支持中文输入法、方向键、回车、Esc 和点外部关闭。选中订阅先打开详情，不会直接换线路。⌘/Ctrl + 1–5 切页，R 配合主修饰键重读；独立库可用 ⌘/Ctrl + I 导入。
4. **活动与偏好**：只保留最近 50 条本次操作。按 T 切换外观；跟随系统、浅色、深色、列表密度与减弱动效均为窗口内偏好，不改正式设置。
5. **完整管理**：原有 11 个页面共用预览外观。⌘/Ctrl + K 只检索可见导航，不在输入期间抢键。订阅和配置档案超过 25 条时均按页展示，可搜完整列表、定位活动项并跳转本地 YAML。由订阅进入版本记录会定位到对应配置页；绿勾是当前使用的配置，底色是正在查看的配置。11 种语言指完整管理，非 GPUI 新界面。语言文件随包安装，非默认资源在本地按需载入。

## 性能记录 · 2026-12-29

同一台 Apple 芯片 Mac，同一尺寸、合成数据与优化级别。以下是局部对照，不是网络、跨平台帧率或真实安装启动承诺。

| 测量项 | 0.1.3 对照 | Atlas |
| --- | ---: | ---: |
| GPUI 订阅视图 5 行，CPU P50 / P95 | 3.700 / 3.912 ms | 0.352 / 0.526 ms |
| 100 行 | 5.330 / 5.750 ms | 0.527 / 0.725 ms |
| 1,000 行 | 21.074 / 22.111 ms | 0.548 / 0.709 ms |
| 100 份 × 64 节点，首次快照 | 39.74 ms | 41.73 ms |
| 同一批订阅，重复读取 P50 / P95 | 72.00 / 73.23 ms | 9.07 / 9.88 ms |
| 完整管理测试页面，首次加载 JS（解压后） | 2,017,014 B | 491,672 B |
| 完整管理测试页面，首次可见导航到达首个 rAF 的时间戳中位数 | 120.0 ms | 79.8 ms |
| 重进订阅页点击处理 P50，5 / 100 / 1,000 条 | 6.4 / 102.1 / 1,022.2 ms | 1.5 / 4.6 / 4.5 ms |
| 1,000 条，点击到第二次 rAF 的 P50 | 1,694.1 ms | 16.6 ms |

- GPUI：1120 × 754，原生字体与离屏绘制，旧单页对比新订阅库。每组预热 5 次、测 50 次，交错运行 3 轮，取各轮指标的中位数。计时覆盖主动刷新到 `draw().clear()`，不是屏幕呈现时间。新窗口 1,000 条下五页轮换 P50 / P95 为 1.284 / 1.910 ms。旧激活窗口每 80 ms 检查并可触发重绘；新窗口模拟空闲 10 秒，收到 0 次视图通知、0 次宿主读取，正对照 1 次通知。不是进程 CPU 为零。
- 读取：临时库 100 份不同的合成 YAML，首读后重复 20 次、3 轮取中位数。新首次快照略慢，放到后台读取；重复读取不再为纯读取指令读两遍。只按当次实际源内容摘要复用节点数，最多 2,048 项，变更、损坏、删除后不沿用旧数。写操作和可能产生部分结果的失败仍重新读回。
- 管理页：Vite 生产构建、回环服务与无头 Chromium，1250 × 800，隔离宿主模拟。首屏丢弃首次、取 10 个新上下文的中位数。切页预热 2 次、测 10 次，点击处理不含异步网络与显示；双 rAF 只是调度近似。旧版重建整页，预览只挂载当前页。另测所有 1,000 个 ID 顺序、搜索及 40 页访问，避免把少显示数据算成提速。
- **快速切页补测**：另外对比第一轮 Atlas（`ae97bdf`）与本轮，不把这组数据算成 0.1.3 的基线。1,000 条订阅外加本地 YAML，11 页轮换预热两轮、再各测 20 轮（220 次）。配置页每次进入到下一次 rAF 的 P95 从 53.6 ms 降到 8.4 ms，Chromium 记录到的长任务从 2 次降到 0 次。末轮回收后 DOM 节点计数从 32,868 降至 13,628；JS 堆从约 5.69 MB 到 5.82 MB，不代表全进程内存降低。档案栏复用分页逻辑，选择器内容不变时不再重建选项。另覆盖过期响应、连点去重、窄屏 11 语种、从第 40 页跳转和键盘聚焦。
- **WebKit 补测**：同机 Playwright WebKit 27.2，同一份生产构建和 1,000 条数据，重复进入订阅的处理 P50 / P95 从 1,262 / 1,375 ms 降至 4 / 5 ms；到第二次 rAF 的 P50 从 1,588 ms 降至 33 ms。这是测试引擎调度指标，不是实机 WebView 完成上屏的时间。
- 变更不涉及正式代理、TUN、系统代理、路由策略或应用升级。macOS 离屏与 Chromium 检查不替代各平台实机、正式公证或网络验收。

## 如何复测

先安装仓库锁定依赖，遵循 [预览构建说明](../scripts/direct/README.md)。不要指向用户数据。图像和交互检查仅在 macOS 开启 QA 特性；发行用 `live-preview` 不包含这些命令。

```sh
cd src-gpui
cargo test --locked
cargo test --locked --all-features
cargo run --locked --features qa-atlas -- --atlas-interactions
cargo run --locked --features qa-atlas -- --atlas-snapshots "$TMPDIR/atlas-snapshots"
CARGO_PROFILE_RELEASE_OPT_LEVEL=1 cargo run --release --locked --features qa-atlas -- --atlas-bench
cd ..
CARGO_PROFILE_RELEASE_OPT_LEVEL=1 cargo test --release --locked --manifest-path src-tauri/Cargo.toml --lib --features isolated-preview -- --exact isolated_preview::tests::measure_preview_library_reads --ignored --nocapture
```

完整管理测试需要本地 Playwright/Chromium。也可用 `PLAYWRIGHT_MODULE` 与 `PLAYWRIGHT_EXECUTABLE` 指定模块和浏览器路径。性能脚本只在临时目录构建测试页并使用回环服务；参数为**尚不存在**的结果文件。1e83366 基线可在独立工作树用新脚本的绝对路径运行，取消预览环境变量并去掉 `--navigation`。快速切页对照用 ae97bdf 保留预览环境变量和该选项。历史 GPUI/读库数字来自给旧代码接入同一测试循环，不是旧发行二进制自带的测试。

```sh
SERYLANE_PREVIEW_EDITION=atlas node tests/atlas.perf.mjs /tmp/atlas-run.json --navigation
PLAYWRIGHT_ENGINE=webkit SERYLANE_PREVIEW_EDITION=atlas node tests/atlas.perf.mjs /tmp/atlas-wk.json
SERYLANE_PREVIEW_EDITION=atlas npm run build
SERYLANE_PREVIEW_EDITION=atlas npx --no-install vite --host 127.0.0.1 --port 15713 --strictPort
# 在另一个终端：
node tests/atlas.browser.mjs 15713
node tests/subscription-table.browser.mjs 15713
```

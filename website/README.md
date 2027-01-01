# Serylane 官网

当前官网采用 **Fiber** 视觉系统。11 种语言共用同一页眉、语言菜单和外观选择，默认跟随系统。首页展示可暂停的光纤 S 和 Atlas 交互示例。原生 HTML、CSS、JavaScript，自托管字体及资源，无跟踪脚本或外部运行库。Cloudflare Workers Static Assets 仅发布由 `public/`、`content/` 和构建脚本生成的 `.site/` 及公开查询 Worker。

**历史基线（2026-11-12）：已发布并完成线上验收。** 英文 <https://serylane.cmmuu.com/>，中文 <https://serylane.cmmuu.com/zh/>。分流光段周期为3.5秒（此前5秒），保持错峰、暂停和减少动态效果。[官网PR #36](https://github.com/CMMUU/serylane/pull/36) 经独立审查、官网检查和六平台回归后合并；[正式发布作业](https://github.com/CMMUU/serylane/actions/runs/43200982269)成功。首轮线上源码为76ed5cd737d7685f826a9f70e00e730e525309d8，Worker为305da7cc-8ea0-47a0-a743-a31dd617c0b6；17资源源码字节、真实404、六架构v0.7.39下载HEAD与8组真实浏览器验收均通过，没有下载安装包正文或操作用户客户端。后续纯文档记录同步不改变已验收网页/Worker代码；当前源码标记以 <https://serylane.cmmuu.com/build-info.json>为准。旧镜像可见性守卫另有故障，按既有契约独立保留，不改镜像、CI、DNS或下载来源。结果与限制见 [QA.md](QA.md)，授权范围见 [project-gate.md](project-gate.md)。

官网：<https://serylane.cmmuu.com/>。已于 **2026-09-08** 部署至 Cloudflare Workers Static Assets，首页与四篇文档 HTTPS 200、未知路径 404、`.html` 归一化 307、robots 和 sitemap 均已通过线上请求验收。首次边缘访问曾短暂超时，复核后上述页面均正常；本记录不代表持续可用性监控或搜索引擎已收录。

首次上线版本 ID：`3fdb1fbf-ace8-43dc-8fec-5e9aa1c96c4b`。先上传未绑定域名的新 Worker，再核对域名变更预检只包含该 hostname 的一个新增项、无更新/移除/冲突，最后以三个覆盖开关均为 `false` 绑定域名。回读确认指向 `serylane-website`，未替换已有 DNS 或其他网站。域名绑定会新增 Cloudflare 管理的 DNS 与证书。

历史部署记录（下述当时的渠道行为已由当前单一下载中心契约替代）：v0.7.6 官网更新已于 **2026-09-08** 上线，版本 ID：`ab83f410-fa93-422a-9394-dfff107e4707`，100% 流量；通过版本上传／部署完成，未重建或覆盖域名与 DNS。线上主页、`site.js`、`/docs/` 实际 GET 成功，v0.7.6 下载链接、国内缺失回退与唯一订阅路径均已核对；静态与下载交互离线检查通过。线上 IAB 复核连续超时，不将其记录为本次视觉验收通过。

## 官网十一语与使用指南

- 在每个主要页面使用同一个语言下拉，网址决定当前语言；站内导航、正文、下载进度和语言菜单跟随。语种按桌面清单排列，阿拉伯语使用 RTL，命令仍从 LTR 读取。仅显式指向存档的链接可切到标明语种的历史资料。
- 首页、文档入口、使用指南、网域路由、下载校验、隐私各有 11 个静态版本（共 66 页）。英文旧根路径与简体中文 `/zh/` 保留，旧文档锚点和六个安装包入口不变。使用指南桌面显示侧栏章节目录，窄屏使用页首目录，无 JavaScript 仍可切换语言和跳转。
- `pnpm run build` 只生成到忽略的 `.site/`；校验、Wrangler 预演和正式流程都读取这一份产物。主站安装包链接继续由下载中心验证；本次不发行桌面包。
- 使用指南正文在 [project-docs / Serylane 官网使用指南](https://github.com/CMMUU/project-docs/tree/main/serylane/%E5%AE%98%E7%BD%91%E4%BD%BF%E7%94%A8%E6%8C%87%E5%8D%97) 维护。修改后从 `website/` 运行 `node scripts/sync-guide.mjs --write /absolute/path/to/project-docs`，同一命令的 `--check` 验证 11 份文档逐字节一致。网站 CI 无需访问文档仓库的密钥。
- 网站首次打开跟随系统深浅色；如果浏览器已保存明确的深色或浅色偏好，继续使用该偏好。不写入语言偏好，也不调整下载链接或桌面代理设置。


## 本地检查

需要 Node.js 24、pnpm 11.19.0。

```sh
cd website
pnpm install --frozen-lockfile
pnpm test
pnpm dev
```

开发服务只监听 `127.0.0.1:4177`。它不会打开浏览器，也不会调用桌面客户端、本地代理或 Codex。可设置本进程的 `SERYLANE_PREVIEW_PORT` 改用其他空闲端口。

Cloudflare 的真实资源路由与安全头预览：

```sh
pnpm exec wrangler dev --local --ip 127.0.0.1 --port 4178 --show-interactive-dev-session=false
pnpm deploy:check
```

只需网页测试，无须启动、退出或切换桌面代理软件。`scripts/serve.mjs` 是便于审阅的静态开发服务；生产行为以 Wrangler / Cloudflare 为准。

## 上线

1. `pnpm exec wrangler whoami --json` 检查账号。尚未登录时，可执行 `pnpm exec wrangler login --device --browser=false`，由账号所有者在官方页面授权；不要在聊天、Git 或站点文件中放入 Token。
2. 在 Cloudflare 中确认 `cmmuu.com` 为正确账号的有效 zone。核对 `serylane.cmmuu.com` 的**准确 DNS 记录、Workers 自定义域名绑定和现有用途**。公共 DNS 返回 Cloudflare 地址也可能来自泛解析，不代表该子域名空闲。
3. 提交并推送已审阅的源码至 GitHub `main` 后，运行 `pnpm run deploy`（必须显式写 `run`，避免误用 pnpm 的同名工作区命令）。脚本仅上传版本并切换现有 Worker 的流量；不会修改根域名、其他网站或 DNS。
4. 验收英中两种语言的首页与四篇文档（共十个内容页）HTTPS 200，未知路径真实 404、`.html` 别名归一化、robots、sitemap、canonical、hreflang 和下载链接。成功后才更新仓库 About 的 Homepage、README 的部署状态。

注意：Wrangler 的直接 `deploy` 命令可能处理并覆盖自定义域名绑定，因此 `pnpm run deploy` 已封装为严格的版本上传／部署脚本。不要绕开脚本直接执行 `wrangler deploy` 或 `triggers deploy`。首次域名绑定不属于普通页面发布流程；CLI 升级后须重新核查行为。

GitHub Actions 的 `Website checks and deployment` 对官网源码推送／PR 执行检查；受信任 `main` 的官网改动推送、成功的本仓库正式构建工作流完成，以及主分支手动触发可部署。源码推送与正式发行后的部署不依赖旧镜像同步成功。兼容的旧同步／展示元数据工作流也可调用官网部署；生产部署串行并只检出最新受信任 `main`，PR 检查不使用生产凭据。账户专用 `CLOUDFLARE_API_TOKEN` 存入该仓库的 Actions Secrets，仅需目标账户的 Workers Scripts 编辑权限，不授予 DNS／域名路由编辑权限。缺失凭据会明确失败，不能把 dry-run 或源码同步成功当成网站已上线。

部署生成不入库的 `/build-info.json`，记录源码提交、website 树及公共页面摘要。上传后再次确认 `main` 未变化，再激活准确版本；回读线上标记和实际 HTML／JS／CSS／文档字节，并验收六个架构的最新下载跳转。校验失败会阻止报告同步成功，但不会擅自回滚或重写域名。若上传期间 `main` 已更新，停止激活，由新一轮同步部署最新源码。

每次功能变更还需人工／开发代理同步审阅官网功能文案、使用文档、README 和发布说明；自动部署负责发布已提交的内容，不会自动推断或编写新功能介绍。持续约束见根目录 `AGENTS.md`。

对于已经绑定正确域名的官网，更新静态资源优先使用 `wrangler versions upload --keep-vars`，再将返回的准确版本 ID 以 `wrangler versions deploy <VERSION_ID>@100` 上线；先执行 `versions upload --dry-run`。已核对 Wrangler 4.129.0：该路径不运行域名／路由触发器部署，不需要再次绑定域名。不要使用 `triggers deploy` 或覆盖选项来发布普通页面更新。新部署后再次核对公共页面和下载链接，记录版本 ID 以便回滚。

## 动态下载与发布契约

以下描述当前源码；是否已部署以线上 `build-info.json` 和实际六个下载入口的验收结果为准。页面主体为静态资源，只有 `/api/*` 与 `/download/*` 进入 Worker。无数据库、登录、分析脚本、代理探测或桌面接管。

- 正式安装包和最新正式版本信息**仅使用下载中心**。官网主按钮与六个同源 `/download/{target}` 链接覆盖 Windows/macOS/Linux × x64/arm64。Mac 明确区分 Intel 与 Apple 芯片（M 系列）。
- 首页和下载区的「下载预览版」是固定的[项目页深链接](https://downloads.cmmuu.com/projects/serylane#preview)。仅用于已有安装的 Atlas 更新助手，首次安装请选正式版。下载中心维护已核对的独立 R2 清单及同版本备用链接。官网不内嵌桶名或版本，不向预览源发后台请求，正式版也不回退到预览版。
- `GET /api/releases/latest` 每次从固定地址 `https://downloads.cmmuu.com/api/projects/serylane/releases/latest` 获取清单；不从其他发行站点重新解析、不读取旧缓存。要求 schemaVersion 1、项目 serylane、正式版本、60 秒内 checkedAt、完整六架构、准确文件名、正整数大小（最多 2 GiB）和 SHA-256。
- `GET /download/{target}` 和 `GET /api/download/{target}` 使用同一解析器。对照下载中心 `/assets/serylane-r2-{version}.json` 中六个正式包的文件名、字节数、SHA-256 与对象 ETag。完整匹配后才 HEAD 核对 `https://dl.cmmuu.com/serylane/stable/{version}/{filename}` 的长度、附件名、类型、ETag 和响应状态。前者 302，后者返回 JSON。页面显示实际文件域名。
- 回执由下载中心完成全文件 SHA-256 与断点读取核验后发布，不能指定 URL。该版本没有回执、回执异常或加速源不可用时，重新 HEAD 核验同版本同架构归档 `https://files.cmmuu.com/releases/serylane/{version}/{filename}`，绝不取另一个 latest。`/api/releases/latest`、桌面更新清单和签名不变。
- 最新正式元数据中的 `channel` 和 `fileUrl` 保留下载中心归档身份。实际传输仅接受 `r2` 和 `hk` 对应的固定地址，拒绝外部主机、参数、片段、用户信息、错误版本或架构。
- 旧 `?channel=github`、`?channel=gitee` 及其他查询参数返回 400，不进行上游请求。未知目标返回 404，非 GET/HEAD 返回 405；HEAD 响应没有正文。
- 中心查询失败或两个同版本来源均未通过验证时返回 503 和 `Retry-After: 30`，提示重试。所有动态响应均为 `no-store`，每次点击重新核对。
- 最新元数据最多 256 KiB，查询超时 8 秒；镜像回执最多 8 KiB，含镜像 HEAD 共用 3.2 秒；原归档 HEAD 超时 5 秒。禁止跟随上游重定向。日志仅含内部诊断代码，不含访问者数据、上游正文或凭据。
- 清单中的摘要与包身份来自下载中心已核验的发行契约；网站不重新下载完整包计算哈希。发布同步负责逐包哈希验证，客户端更新仍独立验签、核对大小和 SHA-256。浏览器开始传输后，官网不能保证持续连通或接管续传。
- “最新”指下载中心本次返回且通过全部校验的正式发行版。源码提交不等于安装包发布；其他仓库有新版本但中心未就绪时不绕开中心。

### 新版本接入与上线检查

发布流程在主包齐全和更新签名校验通过后生成 `downloads.json`，包括六个目标的 filename/size/sha256，清单纳入 `SHA256SUMS.txt`。下载中心同步验收后才提供最新正式版。官网不硬编码发行版本，不需要为每次版本号单独改页面。

历史安装包真实文件名、URL、摘要和签名不改写；历史品牌文件名仅在精确身份计算中保留，不作为页面文案。仓库链接用于查看源码、变更记录和提交问题，不是另一个下载渠道。

`scripts/deploy-site.mjs` 验收最新清单、六个同源中心专用架构入口的版本/来源/目标 URL，以及已停用渠道参数返回 400。验收使用 HEAD，不下载安装包正文；失败不能报告已完成上线。中心项目页是独立服务，其代码及部署不属于此官网目录，官网自身不依赖中心页面的跳转策略。

### 测试

`pnpm test` 对两份真实首页分别覆盖六个原生架构链接、Mac 芯片标签、键盘／修改键点击、加载/失败/重试、无 JavaScript 入口、在途请求去重，以及点击时重新核对并拒绝其他源。独立展示测试覆盖首绘主题、系统外观变化、单键存储失败降级、文档/404 控件、动效暂停/减少动态效果/离屏/后台状态。Worker 测试保留更新切换、过期/不完整/超大元数据、中心不可用、错误版本/架构/摘要/大小、外部地址、重定向、HEAD、错误隐私和无缓存。发布核验测试覆盖 66 个语言实页和 9 项公共资源、真实 noindex 404、六个中心专用入口与旧参数拒绝。

`pnpm typecheck` 生成 Cloudflare 运行时类型并检查 TypeScript。渲染变更还需本地桌面与手机浏览器检查，记录错误、交互和截图；模拟成功不等于线上中心可用性验证。本地静态预览不提供动态接口，会显示可重试错误，真实 Worker 可用 Wrangler 本地预览。无需启动、重启或切换桌面代理应用。

## SEO 与安全

- `/` 为默认英文，`/zh/` 为中文；不根据浏览器语言强制跳转。沿用旧链接，额外语种网址见语言菜单；没有 JavaScript 仍可读取正文、切换语种及使用六个下载入口。
- 每个内容页具有唯一且本地化的 title/description、一个 H1、自引用 canonical、双向 11 语种及 `x-default` hreflang；中文 canonical 不指向英文。旧文档章节锚点两种语言均保留，历史功能明确标注历史及当前停用边界。
- sitemap 列出 66 个 canonical 内容页并包含对应语言互链，不列 API、下载重定向或404。保留 robots 的搜索抓取入口，不伪造 lastmod、下载量、评分或排名。
- Open Graph/Twitter 使用本地品牌图、正确的语种与页面地址；WebPage/WebSite/SoftwareApplication JSON-LD 对应真实页面和软件事实，不硬编码源码版本为最新可下载包，不虚构 offers 或评价。
- 404 返回真实错误状态并使用 noindex；`.html`／`index.html` 别名由 Cloudflare 归一化到规范地址。无 JavaScript 下载失败页是英文优先并附中文说明，不改变 API JSON 或状态协议。
- 严格 CSP 不变：浏览器仅允许同源发布查询与下载解析，不连接外部 API 或本地代理，不执行内联可执行脚本或第三方脚本；网站没有登录、上传、支付、分析或接管程序功能。
- 唯一允许的浏览器持久化为 `serylane-theme`，值仅 `dark`、`light`、`system`；不存储语言、订阅、配置或用户数据，也不主动发送主题偏好。存储被拒绝时默认跟随系统，当前页仍可切换。静态安全检查扫描所有公共 JS，主题豁免仅限这一个键，下载脚本仍禁止存储。
- 正文即时重新验证缓存，`/assets/*`（含 S 标志、本地字体和插图）缓存一天；不对未带内容哈希的文件设置 immutable。
- 可被抓取不等于已被 Google 收录。上线后仍需域名所有者在 Search Console 验证站点并提交 sitemap；不得声称已提交或保证排名。
- 线上 robots 会叠加当前 Cloudflare 托管内容信号：普通搜索允许抓取，部分 AI 爬虫被阻止，项目 sitemap 仍保留。本次未修改这些区域级安全/爬虫设置。

## 设计与素材

Fiber 使用深色和冷白两套语义色板，不通过整页滤镜反色。右上角外观菜单提供深色、浅色与跟随系统三项，`aria-pressed` 标示偏好，Tab、Enter、Space 与 Escape 可操作。系统外观变化不会覆盖明确的选择。

首页从主要下载入口和交互示例，进入功能介绍、六种正式安装包及常见问题。文档保留原网址、章节锚点和移动端目录。

光纤 S 使用两张按主题择一加载的 WebP、SVG 路径和 CSS 动画。支持暂停、减少动态效果、离屏和后台暂停，避免逐帧 JavaScript 和全页横向裁切。Atlas 示例由 `scripts/atlas-demo.mjs` 和 `content/home/atlas.json` 生成本地化标记；`public/atlas.js` 仅操作内存中的演示状态。可切换节点、模拟连接、切换模式与放大查看，不获取或修改本机网络。禁用脚本后仍可使用静态下载和文档。

`public/assets/serylane-mark.png` 是仓库 `assets/brand/serylane-icon.png` 经 Tauri 官方图标转换生成的 256×256 PNG；`public/favicon.png` 为同源 32×32 PNG。新品牌源图来自内置 image_gen 对批准标志的提取，完整来源及提示词见 `assets/品牌素材来源.md`。没有使用整张设计图充当网页，也没有把生成资产留在外部临时路径供生产依赖。


## 全部官网文档的目录

文档入口、使用指南、域名路由、下载校验、隐私说明的 11 种语言版本（共 55 页）共用一个模板。宽屏并排显示目录和正文，窄屏在正文前显示可折叠目录。既有网址、章节 ID、历史直达链接和主题不变。官网不展示或读取 GitHub 留言。

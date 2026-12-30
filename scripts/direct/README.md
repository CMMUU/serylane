# Serylane GPUI Preview 0.1.5 · Atlas 原生安装

[安装、入口和回退](INSTALL.zh-CN.md) · [Atlas 动效与性能](../../src-gpui/ATLAS.md) · [0.1.3 历史材料](https://github.com/CMMUU/serylane/tree/1e83366b33527ba55a89677379faaa38a7d2a830/scripts/direct)

预览分支和正式更新通道隔离。宿主保持 0.7.54 和原更新协议。发行使用 `live-preview`；主程序的完整管理用 `SERYLANE_PREVIEW_EDITION=atlas` 构建。历史样例、调试命令和临时测试签名不用于分发。

安装向导与独立应用复用正式版图标。macOS 同时检查卷标志、安装器和两种安装结果的 ICNS；Windows 验证向导、主程序及独立预览的图标资源；Linux 核对 AppImage、DEB 和 RPM 的图标与应用菜单。

1. **旧版识别**：沿用 v0.7.54、0.1.0、0.1.1、0.1.2 的验证。0.1.3 与 0.1.4 使用原生向导，不能把它当 ZIP 或按文件名放行。`baselines.json` 中 0.1.3 的 size、digest 核对自独立签名的安装索引；installed 为 [0.1.3 已通过运行](https://github.com/CMMUU/serylane/actions/runs/51654001028) 两通道签名 direct.json 中的 new（总字节、目录指纹），不是整个安装器的摘要。0.1.4 同样核对[已签名清单](https://github.com/CMMUU/serylane/actions/runs/52558290037)，分别保留两个通道的指纹。
2. **覆盖与回退**：原生演练和成品验收各在全新的托管机器上，用已验签的 0.1.3 向导升级 0.1.2 副本，复核两份已装指纹和版本探针。分别从 0.1.3、0.1.4 覆盖到 0.1.5，核对重启、忙碌拒绝、数据与回退，最后用历史向导逐级恢复到 0.1.2。新版备份只写入 .gpui-015，保留 .gpui-014 和 .gpui-013。签名构建只读取固定指纹，不运行历史向导。
3. **签名与打包**：八项原生作业通过且绑定前序提交后，才允许在独立环境构建签名候选。宿主绑定同架构 GPUI 摘要，先签名公证 Mac 应用，再冻结 direct.json。两个通道的清单分别签名。macOS 向导和 DMG 校验签名、公证、装订及 Gatekeeper。Windows 使用 WiX 5，Linux 使用 squashfs-tools、dpkg-deb、rpmbuild。系统包只分发向导，不在安装脚本中改写目标。
4. **发行核对**：`formats.py index` 只接受 12 个原生安装器，并生成 installers.json 和 SHA256SUMS。对 14 个文件分别签名，用 `release_set.py` 验证完整 28 件。八项成品验收通过后，再以非 latest 预发布方式独立发布至 GitHub（构建工作流不发布）。公开下载 28 件附件，逐项比对长度、内容和 SHA-256，使用 `release_set.py` 再次验签。正式版、官网和旧预览资源不参与。

公开镜像使用独立前缀 `https://dl.cmmuu.com/serylane/preview/gpui-preview-0.1.5/`，保持签名索引内相对路径不变。使用 `release_set.py --public-r2` 完整回读验签后再切换下载中心。GitHub 同版本预发布为备用；构建、安装和回退均不依赖镜像。

macOS 覆盖时，主程序、仪表盘、登录组件或代理核心仍在运行会被拦截，图形界面允许退出后重新检查。常驻 Helper 单独核对：仅限 launchd 管理、PID 和目标路径一致、服务定义相同、Developer ID 有效、团队及代码摘要一致且主程序签名要求未变的同版本升级。未知进程、变更的服务或读取失败一律中止，不调用卸载或强制退出。独立预览不接管主程序。安装锁期间每个替换阶段重读进程，签名、指纹、备份、探针和失败回退不因重试而放宽。

安装流程使用同卷锁和备份。两次改名之间存在短暂空档，不能保证断电原子性。图形文件选择器依赖原路径存在。Windows 可能保留未引用的摘要命名伴随文件。旧版命令行事务仅供内部验收及故障分析。

# Serylane GPUI Preview 0.1.4 · Atlas 原生安装

[安装、入口和回退](INSTALL.zh-CN.md) · [Atlas 动效与性能](../../src-gpui/ATLAS.md) · [0.1.3 历史材料](https://github.com/CMMUU/serylane/tree/1e83366b33527ba55a89677379faaa38a7d2a830/scripts/direct)

预览分支和正式更新通道隔离。宿主保持 0.7.54 和原更新协议。发行使用 `live-preview`；主程序的完整管理用 `SERYLANE_PREVIEW_EDITION=atlas` 构建。历史样例、调试命令和临时测试签名不用于分发。

1. **旧版识别**：沿用 v0.7.54、0.1.0、0.1.1、0.1.2 的验证。0.1.3 已改为原生向导，不能把它当 ZIP 或按文件名放行。`baselines.json` 中 0.1.3 的 size、digest 核对自独立签名的安装索引；installed 为 [0.1.3 已通过运行](https://github.com/CMMUU/serylane/actions/runs/51654001028) 两通道签名 direct.json 中的 new（总字节、目录指纹），不是整个安装器的摘要。
2. **覆盖与回退**：原生演练和成品验收各在全新的托管机器上，用已验签的 0.1.3 向导升级 0.1.2 副本，复核两份已装指纹和版本探针。对其执行 0.1.4 覆盖、重启、忙碌拒绝、数据复核和回退，最后用旧向导实际恢复到 0.1.2。新版备份只写入 .gpui-014，保留 .gpui-013 的备份。签名构建只读取固定指纹，不运行历史向导。
3. **签名与打包**：八项原生作业通过且绑定前序提交后，才允许在独立环境构建签名候选。宿主绑定同架构 GPUI 摘要，先签名公证 Mac 应用，再冻结 direct.json。两个通道的清单分别签名。macOS 向导和 DMG 校验签名、公证、装订及 Gatekeeper。Windows 使用 WiX 5，Linux 使用 squashfs-tools、dpkg-deb、rpmbuild。系统包只分发向导，不在安装脚本中改写目标。
4. **发行核对**：`formats.py index` 只接受 12 个原生安装器，并生成 installers.json 和 SHA256SUMS。对 14 个文件分别签名，用 `release_set.py` 验证完整 28 件。八项成品验收通过后，再以非 latest 预发布方式独立发布至 GitHub（构建工作流不发布）。公开下载 28 件附件，逐项比对长度、内容和 SHA-256，使用 `release_set.py` 再次验签。正式版、官网和旧预览资源不参与。

R2 仅是可选的备用下载源，构建、签名、安装和回退均不依赖它。若另行启用镜像，只允许在独立测试桶创建新前缀 `gpui-preview-0.1.4/`，再用 `release_set.py --public-r2` 完整回读验签。索引中的 `key` 表示相对路径，不代表镜像已上线。

安装流程使用同卷锁和备份。两次改名之间存在短暂空档，不能保证断电原子性。图形文件选择器依赖原路径存在。Windows 可能保留未引用的摘要命名伴随文件。旧版命令行事务仅供内部验收及故障分析。

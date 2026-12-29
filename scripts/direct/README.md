# Serylane GPUI 0.1.3 原生安装候选

> 下面记录的是 0.1.3 安装与验收流程。当前预览分支上的 [Atlas 新界面](../../src-gpui/ATLAS.md) 不在这些历史安装包内。

[安装、通道和回退说明](INSTALL.zh-CN.md) · [0.1.2 历史材料](https://github.com/CMMUU/serylane/tree/1da8fe4637773239e8797a8e248e92edf0e75bd7/scripts/direct)

开发分支的 CI 先用一次性密钥演练。指定前序提交的全部原生作业通过后，独立作业才构建签名候选和验收最终安装器。CI 不自动创建标签或发布。正式宿主保持 0.7.54 和原更新协议。独立发行构建使用 live-preview。旧内容样例仅用于开发和冒烟测试。0.1.2 ZIP 是核验旧基线的输入。

1. distribute.py 校验旧安装、两个 0.1.2 覆盖指纹和签名。宿主绑定同架构 GPUI 摘要。先签名公证 Mac 应用，再冻结 direct.json。两通道清单分别签名。
2. formats.py build 接收含 stable 和 preview 的目录及全新输出目录，生成当前平台的安装器。macOS 在独立签名环境签署向导和 DMG，并验证公证、装订和 Gatekeeper。Windows 使用 WiX 5，Linux 使用 squashfs-tools、dpkg-deb、rpmbuild。系统包只分发向导，不在安装脚本中改写目标。
3. formats.py index 只接受完整 12 件，生成 installers.json 和 SHA256SUMS。对 14 个文件分别签名，用 release_set.py 校验完整 28 件。分发前独立验证实际签名包、旧安装覆盖、忙碌、重启和回退。无自动发布步骤。
4. 新版本前缀为 gpui-preview-0.1.3/。仅允许在独立测试桶创建新对象。release_set.py 加 --public-r2 会完整下载每个对象、比对长度和摘要并再次验签。稳定版、官网和旧预览资源不参与。

安装流程使用同卷锁和备份。两次改名之间存在短暂空档，不能保证断电原子性。图形文件选择器依赖原路径存在。Windows 可能保留未引用的摘要命名伴随文件。旧版命令行事务仅供内部验收及故障分析。

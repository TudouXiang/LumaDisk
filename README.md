<p align="center">
  <img src="desktop/icons/128x128@2x.png" width="80" alt="">
</p>
<h1 align="center">LumaDisk</h1>
<p align="center">从整块磁盘到一个文件，看清空间用在哪里。</p>
<p align="center">
  <a href="https://github.com/TudouXiang/LumaDisk/releases/tag/v0.1.0">下载预览版</a> ·
  <a href="#快速开始">快速开始</a> ·
  <a href="docs/assistant.md">只读 AI</a> ·
  <a href="docs/performance.md">性能实测</a> ·
  <a href="docs/development.md">开发与测试</a>
</p>

![LumaDisk 深色界面，左侧旭日图与右侧目录列表联动](docs/screenshots/space.png)

LumaDisk 是一款用 Rust 与 Tauri 构建的跨平台磁盘分析和清理工具。可以逐层查看目录、找出内容相同的副本，也可以按时间和大小查看可能闲置的文件与目录。扫描、查重和预览都在本机完成。无需账户或 AI 服务就能使用全部磁盘功能。

## 下载

[**v0.1.0 公开预览版**](https://github.com/TudouXiang/LumaDisk/releases/tag/v0.1.0) 提供以下文件。

- **Windows x64** · [便携版](https://github.com/TudouXiang/LumaDisk/releases/download/v0.1.0/LumaDisk-Windows-x64-portable.zip) 包含桌面应用和命令行工具。解压后运行 `lumadisk.exe`。也可使用[当前用户安装包](https://github.com/TudouXiang/LumaDisk/releases/download/v0.1.0/LumaDisk-Windows-x64-setup.exe)。桌面界面依赖 WebView2。
- **macOS** · [通用应用](https://github.com/TudouXiang/LumaDisk/releases/download/v0.1.0/LumaDisk-macOS-universal.zip) 和[命令行工具](https://github.com/TudouXiang/LumaDisk/releases/download/v0.1.0/LumaDisk-macOS-cli-universal.tar.gz) 均包含 Apple 芯片和 Intel 两种架构。
- **Linux x86-64** · [Debian 包](https://github.com/TudouXiang/LumaDisk/releases/download/v0.1.0/LumaDisk-Linux-amd64.deb) 或[桌面应用与命令行压缩包](https://github.com/TudouXiang/LumaDisk/releases/download/v0.1.0/LumaDisk-Linux-x64.tar.gz)。使用 Ubuntu 24.04 构建，桌面版需要 GTK 3、WebKitGTK 4.1 和 AppIndicator 等运行库。

Windows 包未进行发布者代码签名。macOS 使用临时签名，未通过 Apple 公证，系统可能阻止打开。请从本仓库下载并核对 [SHA256SUMS.txt](https://github.com/TudouXiang/LumaDisk/releases/download/v0.1.0/SHA256SUMS.txt)。也可以[自行构建](docs/development.md)。

## 快速开始

1. 打开**磁盘概览**查看各盘总量、已用和可用空间。点一个盘，或点**选择文件夹**，可以多选。第一次建议从下载目录开始。扫描期间可以暂停、继续或停止。
2. 在**空间分析**中悬停查看占比，点选扇区或目录逐层展开。点中心、面包屑或按 `Alt + ↑` 返回。可在旭日图、环形图、矩形树图和列表间切换。稀疏文件和压缩文件可切到**占用空间**查看分配量。
3. 在**重复文件**中设定最小大小，点击查找。支持优先保留最新或最早修改的副本。**选择多余副本**只会把候选加入清单。内容相同的文件也可能被不同应用依赖，请核实位置和用途。
4. 在**闲置大文件**中调整大小、天数、类型和扩展名。默认筛选至少 500 MiB、180 天未修改的项目。还可选择**未访问且未修改**，或将天数设为 0 只看大小。目录取自身和后代中最近的相关时间。访问时间可能被系统关闭、延迟更新，也可能因读取文件而变化。
5. 在**清理清单**核对路径和容量。移入回收站前还有一次确认。默认焦点在取消。应用会重新检查文件和保留副本，遇到变化会停止并报告结果。

<details>
<summary>磁盘概览与矩形树图</summary>

![磁盘概览](docs/screenshots/overview.png)
![矩形树图](docs/screenshots/treemap.png)
</details>

<details>
<summary>查重、闲置筛选和清理确认</summary>

![内容相同的文件分组](docs/screenshots/duplicates.png)
![浅色主题的闲置筛选](docs/screenshots/idle.png)
![清理前复核](docs/screenshots/confirm.png)
</details>

以上截图来自 Windows 版。图中使用合成文件库、示例路径和模拟磁盘容量。示例中的大文件多为稀疏文件。

## 只读 AI 助手

在**偏好设置 → AI 助手 → 连接设置**中填写支持 Chat Completions 的 API 地址、模型 ID 和密钥。本地兼容服务可填写 `http://127.0.0.1:11434/v1`，免认证服务可以留空密钥。远程地址须使用 HTTPS。默认仅在这次运行中保留密钥，也可以选择系统凭据库。

右键文件、打开详情或在重复组内点**询问 AI**，可解释常见用途、比较副本、评估风险。**发送预览**显示将附加的扫描资料。可隐藏名称、只发统计数字或只发问题。每次最多附带 12 项，可选附带最近两轮问答。

AI 客户端只返回文字，没有操作文件、选择清单、调用工具或确认清理的接口。模型看到的自动附加资料不含完整路径和文件正文。手动输入的问题和主动勾选的上文会发送给你配置的服务，请先确认其中没有敏感信息。详见[权限、提示词和数据边界](docs/assistant.md)。

![单组重复文件的只读咨询与建议问题](docs/screenshots/assistant.png)

## 桌面操作

- 右键或 `Shift + F10` 打开项目菜单。方向键选择，回车执行，`Esc` 收起。可查看详情、打开所在位置、向 AI 提问或调整清理清单。
- `Ctrl / ⌘ + F` 搜索整个索引，`F5` 或 `Ctrl / ⌘ + R` 重扫，`Ctrl / ⌘ + ,` 打开偏好设置。
- 支持深色、浅色和跟随系统。可关闭动效，应用也会尊重系统的减少动态效果偏好。
- 默认关闭主窗口即退出。支持系统托盘的桌面可选关闭时隐藏，托盘菜单可查看状态、选择目录、重扫、暂停、继续或停止。Linux 桌面需提供状态通知项支持。

## 数据与清理边界

- 分析范围来自用户选择。扫描跳过符号链接、部分云端占位符、回收站、跨卷挂载点和无权限项目。扫描报告显示跳过和错误情况。系统磁盘用量还可能包括快照、保留空间和共享数据块，因此和可见文件合计可能不同。
- 同一索引内可识别的硬链接只计一次。受保护和扫描不完整的目录不能整体回收。Windows 的批量枚举可能看不到范围外的硬链接，执行前会重新核实。
- 已知的同组副本至少保留一份。清理前会检查选择重叠、文件身份和目录内容，对要回收的已知副本与保留项逐字节复核。批量回收不具备事务性，执行中途失败时，已完成的项目仍在回收站中。
- 只调用系统回收站或废纸篓。系统拒绝回收时停止。应用没有永久删除兜底，也不会清空回收站。想释放实际空间时，请先检查回收站并自行决定是否清空。
- 本地索引和指纹缓存会在退出时释放，也可从偏好设置中清除。请先备份重要数据，避免在其他程序正写入的目录上执行清理。

## 构建与性能

安装 Rust stable 和 [Tauri 系统依赖](https://v2.tauri.app/start/prerequisites/)，在仓库根目录运行以下命令。

```sh
cargo run --locked --release -p lumadisk
```

[开发与测试](docs/development.md) 包括构建步骤、只读 CLI、跨平台自检和发布流程。[性能报告](docs/performance.md) 记录原始样本、测试条件和复现方法。

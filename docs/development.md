# 构建与验证

## 工程结构

- [core](../core/) 提供同步 Rust 扫描、目录聚合、查询、查重、清理复核和只读 CLI。可单独构建，不依赖 WebView。
- [desktop](../desktop/) 提供 Tauri 桌面宿主、扫描会话、原生选择器、系统托盘、回收站和凭据库。
- [advisor](../advisor/) 是独立的只读文本客户端。其依赖中不包含扫描或清理代码。
- [ui](../ui/) 是内嵌的 HTML、CSS 和 ES 模块。Canvas 绘制占用图表。没有前端运行时包下载、远程字体或前端构建步骤。
- [scripts](../scripts/) 用于合成数据、性能测量和桌面集成检查。测试脚本不打包到应用。

## 开发环境

安装 Rust stable、Cargo 和 [Tauri 所需的系统依赖](https://v2.tauri.app/start/prerequisites/)。Windows 使用 MSVC 工具链，macOS 需要 Xcode 命令行工具。Ubuntu 24.04 的桌面构建依赖可按下列方式安装。

```sh
sudo apt-get update
sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libdbus-1-dev patchelf
```

在仓库根目录运行。桌面端编译时嵌入 `ui/`，更改静态文件后需重新构建。

```sh
cargo run --locked --release -p lumadisk
cargo build --locked --release --workspace
cargo test --locked --workspace
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-targets -- -D warnings
npm test
```

前端测试用 Node.js 22 或以上的内置测试器，无需 `npm install`。只需核心与命令行时可运行 `cargo build --locked --release -p lumadisk-core`。

## 只读命令行

```sh
lumadisk-cli --top 12 -- ./sample
lumadisk-cli --duplicates --min-bytes 1048576 --repeat 3 -- ./sample ./archive
lumadisk-cli --workers 4 -- ./sample
lumadisk --scan ./sample ./archive
```

前三条命令向标准输出写入每轮一行 JSON。CLI 不提供清理或写文件命令。最后一条打开桌面端并扫描指定的目录。

- `--top N` 输出当前根位置下最大的 N 项名称和逻辑字节数，最多 500 项。指定多个位置时，顶层为这些位置本身。
- `--duplicates` 附加查重统计。`--min-bytes N` 设定非空文件的最小字节数，默认 1 MiB。
- `--workers 0` 自动选择并行度。`--repeat N` 在同一进程中重扫，保留有上限的查重指纹缓存，最多 100 轮。
- `--portable` 使用逐项元数据读取路径，便于在 Windows 对照批量枚举。`--` 之后的参数均按路径处理。

## 集成检查

[性能报告](performance.md) 提供基准复现命令。通用 CLI 测试使用系统临时目录内生成的三个文件。

```sh
python scripts/package_smoke.py target/release/lumadisk-cli
```

Windows 完整检查需要 Python 3.10+、Playwright Python 包和系统 WebView2。使用独立的临时 WebView 配置及回环调试端口，无需下载 Playwright 浏览器。请仅对自己构建或核实来源的程序运行。

```powershell
python -m pip install playwright==1.59.0
python scripts/package_smoke.py target/release/lumadisk-cli.exe
python scripts/windows_smoke.py target/release/lumadisk.exe
python scripts/advisor_smoke.py target/release/lumadisk.exe
python scripts/windows_tray_smoke.py target/release/lumadisk.exe
```

默认检查只会在合成目录上操作。若需要测真实回收站，给 `windows_smoke.py` 额外传入 `--recycle`。这会把一个新生成的副本移入系统回收站并验证保留文件，回收站中会留下该测试副本。另有跨平台原生回收单元测试，因同样的原因默认跳过。

Windows 打包任务另用 [原生窗口检查](../scripts/windows_package_smoke.py) 验证主窗口、独立的 WebView2 渲染窗口、托盘唤回和退出。有些托管环境没有提供 WebView2 调试端口，此时 CI 会明确提示未运行交互测试。发布时还应在支持调试端口的 Windows 桌面上对下载的便携版执行上方全部检查。

## 打包

CI 使用 [checks.yml](../.github/workflows/checks.yml) 和 [packages.yml](../.github/workflows/packages.yml)。发行流程在 Windows、Ubuntu 与 macOS 上分别构建，检查 CLI 和界面。macOS 同时构建 `aarch64-apple-darwin` 与 `x86_64-apple-darwin` 两个目标，验证通用程序架构。打包命令须从 `desktop/` 运行。

```sh
# Windows
npx --yes @tauri-apps/cli@2.13.1 build --ci --bundles nsis -- --locked
# Linux
npx --yes @tauri-apps/cli@2.13.1 build --ci --bundles deb -- --locked
# macOS
rustup target add x86_64-apple-darwin aarch64-apple-darwin
npx --yes @tauri-apps/cli@2.13.1 build --ci --target universal-apple-darwin --bundles app -- --locked
```

发布预览标签触发三个平台打包。全部通过后才创建带 SHA-256 汇总文件的 GitHub 预览版。请不要提交包含真实路径的扫描日志、密钥、凭据库数据或个人文件。

# Twilight Echo · Windows GPUI 便携版

将整个 ZIP 解压到一个新文件夹，双击 `TwilightEcho-GPUI\twilight-echo-gpui.exe`。不用安装 Node、Rust 或 Electron；不要把 EXE 从旁边的 DLL、音频子进程和资源目录中单独移走。此包用于 Windows x64。网页登录和通用 HTML 插件界面按需使用系统的 Microsoft Edge WebView2 Runtime。

便携版沿用独立资料目录 `%LOCALAPPDATA%\TwilightEchoGPUI\portable-preview`。此模式不自动导入 Electron 曲库、不替换开始菜单的 Electron 快捷方式，也不下载或运行 Electron 安装程序。需要改用其他资料目录时，在启动前设置 `TWILIGHT_GPUI_PROFILE`。保留包内的 `gpui-preview.txt`：它同时是便携模式的标识。

**导入设置：** 在「设置 → 备份与重置」选择 Electron v2 设置文件，先核对预览，再确认覆盖。打开文件后取消，不会写入设置。「个人音乐数据备份」是另一个入口。

**如果仍在使用旧包：** 早期数据库版本 17 的便携预览包和安装版会在选文件后直接写入，也会在重置播放与音效时改到输出设置。请勿在这两个旧版本上执行这两项操作；先退出并备份整个 GPUI 资料目录，再升级。

**替换或退回便携版：** 完全退出播放器，先备份整个便携版资料目录；把新版本解压到另一处。若要退回旧版，请同时恢复旧程序目录及其匹配的资料目录备份，不要让旧版直接读取已升级的数据库。原版客户端和原版资料目录不需要改动。

**检查安装内容：** 在 PowerShell 运行以下命令，报告目录须尚未存在：

```powershell
$p = Start-Process -FilePath .\twilight-echo-gpui.exe -ArgumentList '--check-installation', 'installation-check' -WindowStyle Hidden -Wait -PassThru
$p.ExitCode
```

成功返回 0，生成 `installation-check\installation-check.json`。程序使用临时资料、不可见的 GPUI 窗口和内存音频输出；会实际启动音频子进程，并在包内的独立插件子进程中加载内置网易云插件、读取本地插件索引。报告中的 `audioHostPid`、`pluginHostPid` 和 `pluginIsolation: "subprocess"` 可用于核对。Windows 构建会保存 `window.png`：它来自应用自身的 GPU 画面，不会截取桌面。这项检查不播放音乐，也不验证声卡、真实账号或硬件直通。

## 选择或更换安装目录

使用 Windows 安装版时，运行 `TwilightEcho-GPUI-<版本>-x64-setup.exe`，在「选择安装位置」页输入路径，或点「浏览」选择文件夹。首次安装可使用默认位置，也可以指定可写的本地空目录，例如 `D:\音乐软件\Twilight Echo`。不要选择磁盘根目录、目录链接或存放音乐的文件夹。

升级前完全退出播放器。安装程序会记住上次的位置；保留原路径即可原地更新。要换盘，选择新目录并确认迁移。只有程序文件会迁移，曲库和设置仍保留在原资料目录。

静默安装时，首次可用 `/S /D=D:\Apps\Twilight Echo` 指定目录，`/D=` 必须是最后一个参数，路径不要加引号。之后用 `/S` 即可在原目录升级；更换已有安装的位置需要在向导中确认。

## 从仓库制作一份包

Windows x64 发布包同时需要 x64 和 x86 两个 ASIO 助手。配置好 MinGW 音频引擎和 MSVC x86 工具链后，用 `node scripts/run-audio-engine-mingw.cjs build --with-asio-x86` 构建并暂存两者。也可以单独运行 `node scripts/build-asio-helper.cjs --arch x86`，再给音频暂存脚本传入 `--asio-x86-build-dir audio-engine/build/asio-helper-msvc-x86`。不要只把 EXE 放在 `target/release`，能力清单也必须同步生成。

在已配置 Windows x64 工具链、已安装 Node.js 并准备好 `resources/audio-engine` 的移植目录下：

```powershell
cargo build --release --locked -j 2 -p twilight-app --bin twilight-echo-gpui -p tae --bin twilight-audio-host -p twilight-plugins --bin twilight-plugin-host -p twilight-server --bin twilight-server
node scripts/package-gpui-windows.cjs release dist/gpui-candidate
```

制作每用户安装程序时，安装 NSIS 和完整的 7-Zip，再运行 `node scripts/package-gpui-managed-windows.cjs release dist/gpui-installer`。可通过 `MAKENSIS_EXE` 和 `SEVENZIP_EXE` 指定工具路径。

将验收留给人工时，在打包命令末尾增加 `--manual-acceptance`。该模式生成并解包成品，报告标记为 `pending-manual`，不会启动播放器或服务端；下文启动与服务端运行回执仅由默认检查模式生成。

制作调试包时，构建相同的四个程序，去掉 `--release`，再将打包参数改为 `debug`。脚本使用原项目锁定版本的 AutoMix ZIP 解码器，首次构建需有对应构建缓存或网络；用户运行时不会下载解码器。分轨增强模型包仍按原版方式另行安装。

输出包括 ZIP、解压可运行的目录，以及从 ZIP 在仓库外解压后生成的验证报告。目标目录必须不存在。此交付不安装系统服务、不注册文件关联，不替代正式安装程序与升级通道。

`verification/server-check.json` 另外记录同包服务端在系统 PATH、独立资料和 Bridge PCM 下的启动、健康检查、正常停止及备份恢复。它不使用播放器资料，也不注册服务。

## 验证市场音源

发布前，从仓库根目录运行以下命令，指定解压成品中的 `twilight-plugin-host.exe`。测试会用临时资料目录安装随包索引对应的 Bilibili、QQ 音乐、酷狗和 YouTube Music 原包，检查各音源能在独立进程中启动和注册，以及旧版启动失败后能否恢复。Bilibili 和 QQ 音乐还会检查搜索、媒体读取和 QQ 音质降级。账号和媒体响应均为离线样例。

```powershell
$previousHost = $env:TWILIGHT_PLUGIN_HOST_EXE
try {
    $env:TWILIGHT_PLUGIN_HOST_EXE = (Resolve-Path -ErrorAction Stop 'dist/gpui-candidate/TwilightEcho-GPUI/twilight-plugin-host.exe').Path
    cargo test --locked -p twilight-plugins --features provider-fixtures --test market_provider_compat --test qq_qr_login
    if ($LASTEXITCODE) { throw '市场音源验证失败' }
} finally {
    $env:TWILIGHT_PLUGIN_HOST_EXE = $previousHost
}
```

更新这四个市场条目时，把对应 `.tep` 原包放入 `crates/twilight-plugins/tests/fixtures/<音源>-<版本>/provider.tep`，核对索引校验值，审核桌面入口并更新对应适配器的 `PINS`。保留旧版回归样例。先发布带新适配的播放器，再上架新插件：未登记的版本在市场中不会提示更新，也不能安装，但 2026-12-23 之前的构建没有这项检查，会装上无法启动的版本。`provider-fixtures` 只用于测试，不用于构建发布包。

## 便携包与安装版从哪里更新

便携版从发布页取得完整 GPUI ZIP，解压到新目录。普通 GPUI 桌面构建在共享发布列表中只接受同架构的 `TwilightEcho-GPUI-<版本>-<架构>-setup.exe` 安装程序；不会选 Electron 安装程序、音频助手或便携压缩包。更新器使用 GPUI 专用缓存，从旧缓存只继承自动检查开关、频道和间隔。正式安装程序尚未发布时，更新服务会说明没有匹配的软件包。

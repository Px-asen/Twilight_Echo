# Twilight Echo GPUI 开发入门

本分支的桌面目标是 Windows x64。使用 Rust stable 和 Visual Studio C++ 工具链。运行桌面程序前，先把 C++ 音频运行时暂存到 `resources/audio-engine`。

```powershell
cargo desktop
.\target\debug\twilight-echo-gpui.exe
```

音频编译和设备验证见[原生音频引擎](../audio-engine/README.md)。Windows 便携包与安装程序使用同一套 Rust 程序和原生 DLL，见[构建和打包指南](./GPUI_PORTABLE.md)。

正式构建默认使用 `StrictWorker`。缺少 `twilight-plugin-host.exe` 时，插件和临时脚本都会拒绝运行；请修复安装或重新构建同版本的宿主。开启调试断言的开发构建默认使用 `Auto`，找不到宿主时允许进程内运行。

## 改一处，先检查一个包

在仓库根目录运行 `cargo check-module <包名>`，只检查这个包及其依赖，不链接整个桌面程序。例如修改音源后先检查插件，再运行对应的离线测试：

```powershell
cargo check-module twilight-plugins
cargo test --locked -p twilight-plugins --features provider-fixtures --test market_provider_compat --test qq_qr_login
```

歌词编辑器和外观工作室分别用 `cargo check-module twilight-lyric-editor` 和 `cargo check-module twilight-nova-studio`。修改跨包接口后，运行 `cargo check-module twilight-app --bin twilight-echo-gpui` 检查桌面调用方。

| 用途 | 命令 | 输出目录 |
| --- | --- | --- |
| 日常开发，保留调试断言和增量编译 | `cargo desktop` | `target/debug` |
| 本地验证发行行为，关闭 LTO，开启增量编译，限制为一个 Cargo 任务 | `cargo desktop-fast` | `target/release-fast` |
| 正式发行，沿用 ThinLTO 和单代码生成单元 | `cargo desktop --release` | `target/release` |

三个桌面命令都会构建主程序、音频宿主、插件宿主和服务端。首次切换配置需要单独编译依赖，反复调试时沿用同一配置。快速版用于本地验证，不用于正式打包或性能基准。打包流程见[构建和打包指南](./GPUI_PORTABLE.md)。

以上 Cargo 别名都启用 `--timings`。用 `Invoke-Item .\target\cargo-timings\cargo-timing.html` 打开最近一次报告。比较同一命令和缓存状态下的耗时；`check` 只反映检查成本，生成机器码和链接的成本要看 `build` 报告。

## 源码

- `crates/twilight-app` 是桌面入口。页面、窗口、主题和 GPU 特效分别由 `twilight-pages`、`twilight-windows`、`twilight-theme` 和 `twilight-gpu-fx` 维护。
- `twilight-lyric-editor` 管理歌词样式和预设；`twilight-nova-studio` 管理 Nova 外观和背景资源。主程序通过 `full` 特性接入两者，并向工作室提供播放栏视图和重新编辑的回调。
- `twilight-model` 共享语言、动效、播放顺序和版本信息。`twilight-core` 保留这些类型的原有导出路径；`twilight-windows` 直接依赖共享类型，不加载核心层或插件运行时。
- `patches/gpui-0.3.0` 保存基于官方 0.3.0 发布包的 Twilight 补丁。其余 GPUI crate 由 Cargo 从 crates.io 解析。
- `crates/twilight-server` 是独立 Rust 服务端。运行 `target/debug/twilight-server.exe --help` 查看命令，给服务端设置独立数据目录。旧 Node 容器部署已退役。
- `resources/remote` 提供远程控制 Web 页面。插件 API、脚手架和示例见[插件开发导读](./PLUGIN_README.md)。

### 大模块边界

桌面端的高复杂度模块按职责拆在目录中，入口文件只保留公共类型、组装和导出。修改时优先落到对应领域文件，避免把业务重新堆回入口：

- `crates/twilight-core/src/playback.rs` 只负责 `PlaybackCoordinator` 的共享状态与公共 API。时钟、持久化/会话、睡眠定时器、队列绑定与编辑、原生队列同步、原生轮询、监听统计、DSP 处理和投送逻辑分别位于同目录模块。
- `crates/twilight-core/src/hub.rs` 保留运行时配置、共享状态、服务访问器和导出。`hub/bootstrap.rs` 与 `shutdown.rs` 管理生命周期；网络流读取看 `network_input.rs`，缓存预热与入队看 `network_playback.rs`。插件调用和宿主回调分别在 `plugin_requests.rs` 与 `host_services.rs`，声区切换、远程服务与控制命令分别在 `zone_outputs.rs`、`remote_server.rs` 和 `remote_commands.rs`。
- `crates/twilight-ui/src/workspaces/dsp_workspace.rs` 只负责工作台元素、局部 UI 状态和模块装配。目录下的 `eq_response.rs`、`model.rs`、`catalog.rs` 处理纯数据与频响计算，各面板文件负责单一 tab 或 inspector 区域。
- `crates/twilight-shell/src/hub_pages.rs` 只负责共享主题/布局、`ActionBus` 和公共导出。Streaming、Login、Radio、Network、Zones、Plugins、Experience 和 Rhine Archive 各自位于 `hub_pages/` 下；页面内部的重复子视图继续放在对应子目录。
- `crates/twilight-pages/src/dialogs.rs` 定义 `DialogKind` 和宿主状态。新增弹窗时，在 `dialogs/host.rs` 的 `render_active_dialog` 选择专用视图或通用弹窗；只有使用通用弹窗的视图才在 `modal_shell.rs` 设置标题、按钮和禁用条件。声区草稿和校验在 `zone_draft.rs`，具体视图在 `zone_setup.rs`、`zone_handoff.rs` 和 `sync_groups.rs`。
- `crates/twilight-app/src/app_controller.rs` 保留 `TwilightDesktopApp` 与共享视图状态。排查桌面交互时，从 `app_controller/events.rs` 的队列与唤醒机制进入 `dispatch.rs`，再看 `shell_actions.rs` 或 `dialog_actions.rs`。播放命令在 `transport.rs`，快照投影在 `playback_projection.rs`，定时刷新和音频采样在 `live_state.rs`。
- `crates/twilight-plugins/src/runtime/manager.rs` 保留 `PluginManager` 的配置、共享状态与隔离模式选择。`manager/activation.rs` 处理依赖和启动，`lifecycle.rs` 处理休眠、停用与关闭，`health.rs` 处理崩溃、熔断与重启。插件内的 JS 调用与取消在 `sandbox_rpc.rs`，worker 反向调用在 `worker_ipc.rs`，服务注册和安装分别在 `registrations.rs`、`install.rs`。

新文件需要保持原有公开导出和调用入口不变；跨模块访问优先增加窄接口，而不是提升字段可见性。这样可以让 UI、业务状态和原生 I/O 分别演进，也让回归测试能按模块运行。

## 常用验证

```powershell
cargo check --locked -p twilight-app --bins --examples --features official-provider-tests
cargo test --locked -p twilight-gpu-fx --test shader_contract
cargo test --locked -p twilight-db --test queue_migration --test reader_budget
cargo test --locked --config 'profile.test.package.twilight-plugins.debug-assertions=false' -p twilight-plugins --test worker_isolation_and_recovery -- auto_mode_falls_back
$env:PATH = "$(Resolve-Path resources/audio-engine);$env:PATH"
cargo test --locked -p twilight-core --test queue_occurrence_commands --test queue_workspace --test player_volume
cargo test --locked -p twilight-app --lib --features official-provider-tests -- desktop_session::playback_poll audio_presentation
pnpm install --frozen-lockfile
pnpm run test:harness
pnpm run test:desktop --list
```

Node.js 24 和 pnpm 用于打包、插件工具和测试。桌面运行时由 Rust 程序与原生音频库组成。

使用带 FFmpeg 的本地引擎时，运行 `cargo test --locked -p twilight-core --test zone_independent_bridge -- rejected_zone_checkpoint` 可验证声区保存失败后仍有音频输出，并可重试退出。该测试使用临时曲库和内存接收端。

## CI 与发版验证

发版前，在 GitHub **Actions → CI → Run workflow** 选择候选分支，等全量检查通过再打标签。推送 `v*` 标签也会触发全量检查。两种情况下性能测试失败都会让 CI 失败；Linux 还会用带 FFmpeg 的引擎验证播放管线，覆盖 Windows 缺少解码库时会跳过的用例。

- 普通开发分支推送不单独跑 CI。每个 PR 在一个 Windows 任务中编译 GPUI，检查数据库、插件隔离、播放队列和崩溃恢复等核心行为。原生引擎默认只构建集成测试所需的 DLL。
- 涉及音频引擎、Rust 播放链路或相关构建脚本的 PR 会在同一任务中加跑完整原生测试和 x86 ASIO 验证。推送到 `main` 时始终执行这些检查，并加跑 Linux 和 macOS。
- PR 和 `main` 的日常检查中，WSOLA 和音频管线两项性能测试失败只发出警告。功能测试失败仍会让 CI 失败。
- 第三方音源兼容性测试在每周一 03:17 UTC 单独运行，也包含在全量检查中。具体触发条件见 [CI 工作流](../.github/workflows/audio-engine.yml)。

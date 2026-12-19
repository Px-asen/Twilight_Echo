# Twilight Echo GPUI 开发入门

本分支的桌面目标是 Windows x64。使用 Rust stable 和 Visual Studio C++ 工具链。运行桌面程序前，先把 C++ 音频运行时暂存到 `resources/audio-engine`。

```powershell
cargo build --locked -p twilight-app --bin twilight-echo-gpui -p tae --bin twilight-audio-host -p twilight-plugins --bin twilight-plugin-host -p twilight-server --bin twilight-server
.\target\debug\twilight-echo-gpui.exe
```

音频编译和设备验证见[原生音频引擎](../audio-engine/README.md)。Windows 便携包与安装程序使用同一套 Rust 程序和原生 DLL，见[构建和打包指南](./GPUI_PORTABLE.md)。

正式构建默认使用 `StrictWorker`。缺少 `twilight-plugin-host.exe` 时，插件和临时脚本都会拒绝运行；请修复安装或重新构建同版本的宿主。开启调试断言的开发构建默认使用 `Auto`，找不到宿主时允许进程内运行。

## 源码

- `crates/twilight-app` 是桌面入口。页面、窗口、主题和 GPU 特效分别由 `twilight-pages`、`twilight-windows`、`twilight-theme` 和 `twilight-gpu-fx` 维护。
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

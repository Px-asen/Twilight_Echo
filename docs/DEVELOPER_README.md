# Twilight Echo GPUI 开发入门

本分支的桌面目标是 Windows x64。使用 Rust stable 和 Visual Studio C++ 工具链。运行桌面程序前，先把 C++ 音频运行时暂存到 `resources/audio-engine`。

```powershell
cargo build --locked -p twilight-app --bin twilight-echo-gpui -p tae --bin twilight-audio-host -p twilight-plugins --bin twilight-plugin-host -p twilight-server --bin twilight-server
.\target\debug\twilight-echo-gpui.exe
```

音频编译和设备验证见[原生音频引擎](../audio-engine/README.md)。Windows 便携包与安装程序使用同一套 Rust 程序和原生 DLL，见[构建和打包指南](./GPUI_PORTABLE.md)。

## 源码

- `crates/twilight-app` 是桌面入口。页面、窗口、主题和 GPU 特效分别由 `twilight-pages`、`twilight-windows`、`twilight-theme` 和 `twilight-gpu-fx` 维护。
- `patches/gpui-0.3.0` 保存基于官方 0.3.0 发布包的 Twilight 补丁。其余 GPUI crate 由 Cargo 从 crates.io 解析。
- `crates/twilight-server` 是独立 Rust 服务端。运行 `target/debug/twilight-server.exe --help` 查看命令，给服务端设置独立数据目录。旧 Node 容器部署已退役。
- `resources/remote` 提供远程控制 Web 页面。插件 API、脚手架和示例见[插件开发导读](./PLUGIN_README.md)。

## 常用验证

```powershell
cargo check --locked -p twilight-app --bins --examples --features official-provider-tests
cargo test --locked -p twilight-gpu-fx --test shader_contract
pnpm install --frozen-lockfile
pnpm run test:harness
pnpm run test:desktop --list
```

Node.js 24 和 pnpm 用于打包、插件工具和测试。桌面运行时由 Rust 程序与原生音频库组成。

# Linux 与 macOS 原生桌面开发版

在仓库根目录执行 `bash scripts/desktop-unix.sh run`，会构建 GPUI 主程序、原生音频引擎、音频宿主、插件宿主和服务端，然后启动主窗口。首次体验建议指定一个新的独立资料目录：

```bash
TWILIGHT_GPUI_PROFILE="$HOME/TwilightEcho-test" bash scripts/desktop-unix.sh run
```

## 构建环境

两端都需要稳定版 Rust、CMake 3.25 或以上、C/C++ 编译器和 pkg-config。Linux 需要 Vulkan 驱动和 X11 或 Wayland 图形会话；托盘、通知、媒体控制还需桌面会话总线。Debian/Ubuntu 的开发依赖示例：

```bash
sudo apt-get install build-essential cmake pkg-config clang lld libasound2-dev libebur128-dev \
  ffmpeg libavformat-dev libavcodec-dev libavutil-dev libswresample-dev libswscale-dev \
  libdbus-1-dev libfontconfig1-dev libxkbcommon-x11-dev libxcb1-dev libx11-dev \
  libwayland-dev libssl-dev libvulkan1 dbus-daemon
```

macOS 使用完整 Xcode，确保 `xcrun -sdk macosx metal --version` 可用。用 Homebrew 安装 `pkgconf cmake ffmpeg@7 libebur128`。若系统还安装了其他 FFmpeg 版本，先指定同一套头文件、库和测试命令：

```bash
prefix=$(brew --prefix ffmpeg@7)
export PATH="$prefix/bin:$PATH"
export PKG_CONFIG_PATH="$prefix/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
export CMAKE_PREFIX_PATH="$prefix:$(brew --prefix)${CMAKE_PREFIX_PATH:+:$CMAKE_PREFIX_PATH}"
```

`bash scripts/desktop-unix.sh build` 只构建，`bash scripts/desktop-unix.sh test` 额外执行原生后端、独立进程恢复、设备路由、视频解码和界面测试。默认音频库位于 `audio-engine/build/desktop`，可用 `TAE_BUILD_DIR` 修改。主程序是 Cargo 的 debug 构建，不宜用来判断发行版帧率。

## 曲库和预览资料

| 运行方式 | 曲库、设置与播放状态 | 可重建的缓存 |
| --- | --- | --- |
| Linux | `$XDG_DATA_HOME/TwilightEchoGPUI` | `$XDG_CACHE_HOME/TwilightEchoGPUI` |
| macOS | `~/Library/Application Support/TwilightEchoGPUI` | `~/Library/Caches/TwilightEchoGPUI` |
| 指定 `TWILIGHT_GPUI_PROFILE` | 指定目录下的 `data` | 指定目录下的 `cache` |

Linux 忽略空值和相对 XDG 路径，分别使用 `~/.local/share`、`~/.cache`。带 `gpui-preview.txt` 标记的预览包默认使用曲库目录内独立的 `portable-preview/{data,cache}`。显式指定的资料目录始终优先。

早期 Unix 开发版可能在系统临时目录的 `TwilightEchoGPUI/data` 留有资料。程序不会自动读入共享临时目录。需要找回时先退出所有旧实例，核实目录和文件确实属于自己且没有符号链接，完整备份 `data`（包括 SQLite 日志和设置）到自己的新私有目录，再将 `TWILIGHT_GPUI_PROFILE` 指到新目录的根。不要覆盖已有曲库。

## 预览包与自检

打包需要 Node.js、独立版 `7zz` 和对应许可，Linux 还需要 `patchelf`。可用 `TWILIGHT_7ZA_EXE` 和 `TE_7ZIP_LICENSE` 指定本机可执行文件与对应许可的绝对路径。准备好与 `audio-engine/automix-native/dependencies.lock.json` 一致的公开 `.tamg` 模型，默认从 `resources/audio-engine/automix-native` 取用。仓库不附带模型；打包会检查模型和许可，并拒绝覆盖已有目录。

```bash
bash scripts/desktop-unix.sh build
TE_AUTOMIX_MODELS=/path/to/public-graphs node scripts/package-gpui-unix.cjs "$HOME/TwilightEcho-preview"
cd "$HOME"
./TwilightEcho-preview/twilight-echo-gpui --check-installation "$HOME/TwilightEcho-check"
```

报告目录须为新路径。检查在图形会话中用临时曲库启动音频和插件子进程，读取包内资源并回读隐藏窗口，生成 `installation-check.json` 和 `window.png`。检查使用内存音频桥，不会抢占声卡。候选目录仍需要构建时匹配的系统 FFmpeg、libebur128 和图形运行库。macOS 目录用于本地调试，不是已公证的应用安装包。

## 服务端凭据

Linux 服务端默认将凭据写入当前桌面的 Secret Service，macOS 使用登录钥匙串。备份保存的是系统凭据引用；在同一账户下恢复资料目录时保留 `server.json` 的资料 ID。迁移到另一台机器或另一平台时需要重新登录。没有桌面凭据服务的独立服务器可显式设置 `TWILIGHT_SERVER_CREDENTIALS_BACKEND=machine` 使用机器绑定的兼容存储。系统钥匙串不可用时不会自动切换。

`bash scripts/desktop-unix.sh test` 会检查资料隔离、管理接口、备份恢复和升级回滚。真实钥匙串读写会创建测试条目，只在隔离的测试账户或临时解锁的密钥环中执行，清除上述兼容存储变量并按构建脚本设置音频库搜索路径后运行：

```bash
TE_DISPOSABLE_KEYRING=1 cargo test --locked -p twilight-server --lib -- --ignored --exact credentials::tests::native_keyring_round_trip
```

## 快捷键和伴随窗口

Wayland 通过桌面 Portal 请求全局快捷键权限。系统批准后，设置页显示实际分配的组合键。余晖模式会等待恢复快捷键获批，撤销授权时恢复主窗口。Linux 测试使用 `dbus-run-session` 和独立的模拟 Portal，实机还需在 GNOME 或 KDE 中检查首次授权、改绑和撤销。

在有合成器的图形会话运行 `bash scripts/desktop-unix.sh overlays`，会打开三个伴随窗口，一分钟后自动退出。锁定的歌词应允许点击下方应用。将鼠标移到横排歌词窗口顶部中央（竖排时为左侧中央），悬停半秒后点击解锁。解锁后拖动歌词和迷你播放器，检查灵动岛展开与收起时透明区域的点击穿透。Wayland 上层协议可用时，置顶且不进任务栏的窗口使用 layer-shell；普通 xdg-toplevel 的位置、堆叠和任务栏显示由合成器管理。macOS Dock 以应用为单位，单个窗口的显示选项对应“窗口”菜单。

## 实机核验

运行 `bash scripts/desktop-unix.sh pixels /tmp/te-projection.png` 可直接核验字体、旋转圆角、透视插值、内容遮罩、视频裁切与偏移。此项需要图形会话，输出图片便于定位差异。

在图形会话中以 `bash scripts/desktop-unix.sh run --screenshot-tour /path/to/new-report` 检查页面、滚动区域和预览图。要比较流畅度，应在相同分辨率、缩放、刷新率和曲库下，分别记录 Windows 和目标平台的播放页切换、歌词滚动、封面动效和窗口缩放的呈现帧间隔及掉帧；软件 Vulkan 截图不能代替 GPU 性能测量。

Linux 的 ALSA 直连仅接受真实 `hw:` 设备。Native DSD 需要匹配格式、通道和传输时钟。macOS 的 CoreAudio 共享模式沿用当前设备采样率和缓冲大小。独占模式获得 Hog 所有权后才调整参数，正常退出或启动失败时在仍持有设备的前提下恢复参数并释放 Hog。

两端均只在明确选择 DoP 时尝试载波。CoreAudio 独占模式要求设备物理流、虚拟流和 AudioUnit 两端都匹配同一整数布局；不匹配时不能启用 DoP。首个完整缓冲区的多声道标记通过后才报告有效传输，后续标记错误会静音。CoreAudio 的整数 PCM 和 DoP 已通过模拟主机测试，仍需兼容 DAC 实测；不支持 Native DSD。

先用共享输出播放，再切到独占，检查实际后端、设备和采样率，验证第二个客户端不能同时独占。依次切换 44.1/96 kHz、暂停释放并恢复、切回共享、拔插设备并退出，确认设备可被其他应用重新打开。DSD/DoP 需用兼容 DAC 核对设备指示和实际传输格式。

Linux 已在软件 Vulkan 桌面上跑过页面巡检。macOS 的 Metal、设备独占与恢复、两端的硬件帧时间仍需实机验收。内嵌网页登录、部分玻璃和唱片效果与 Windows 仍有差异。

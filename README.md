<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./assets/readme/banner-dark.svg" />
    <img src="./assets/readme/banner-light.svg" width="100%" alt="TwilightEcho Nova" />
  </picture>
</p>

<h3 align="center">收藏你喜欢的音乐，找到下一首心动。</h3>

<p align="center">
  开源桌面音乐播放器 · 用 Rust + GPUI 原生重写 · 全新 Nova 界面<br />
  <sub>本地大曲库 / 在线发现 / 沉浸式歌词 / HiFi 音频与调音</sub>
</p>

<p align="center">
  <a href="https://github.com/Px-asen/Twilight_Echo/releases/latest"><img alt="最新版本" src="https://img.shields.io/github/v/release/Px-asen/Twilight_Echo?display_name=tag&style=flat-square&color=e0609e&label=release" /></a>
  <img alt="Rust · GPUI · Windows x64" src="https://img.shields.io/badge/Rust%20%C2%B7%20GPUI-Windows%20x64-8b6fd6?style=flat-square&logo=rust&logoColor=white" />
  <a href="#community"><img alt="官方 QQ 群 1093775290" src="https://img.shields.io/badge/QQ%20%E7%BE%A4-1093775290-4c83d9?style=flat-square&logo=tencentqq&logoColor=white" /></a>
  <a href="https://t.me/TwilightEcho_O"><img alt="加入 Telegram 交流群" src="https://img.shields.io/badge/Telegram-%E5%8A%A0%E5%85%A5%E7%BE%A4%E8%81%8A-26A5E4?style=flat-square&logo=telegram&logoColor=white" /></a>
  <a href="./LICENSE"><img alt="Apache 2.0 开源许可证" src="https://img.shields.io/badge/license-Apache--2.0-64748b?style=flat-square" /></a>
</p>

<p align="center">
  <strong>简体中文</strong> · <a href="./README.en.md">English</a>
</p>

<p align="center">
  <a href="#download"><strong>下载</strong></a>
  &nbsp;·&nbsp; <a href="#design">01 设计</a>
  &nbsp;·&nbsp; <a href="#listen">02 聆听</a>
  &nbsp;·&nbsp; <a href="#library">03 曲库</a>
  &nbsp;·&nbsp; <a href="#discover">04 发现</a>
  &nbsp;·&nbsp; <a href="#more">05 更多</a>
  &nbsp;·&nbsp; <a href="#faq">常见问题</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./assets/readme/hero-dark.webp" />
  <img src="./assets/readme/hero-light.webp" width="100%" alt="Nova 主页：正在播放卡片、封面点阵、曲库数据行与新近入库" />
</picture>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./assets/readme/stats-zh-dark.svg" />
    <img src="./assets/readme/stats-zh-light.svg" width="100%" alt="2 套界面风格 · 封面取色 3 色 · 32 段参量均衡 · 4 种网络源协议" />
  </picture>
</p>

<br />

## <a name="design" href="#design"><img src="./assets/readme/no-01.svg" height="28" alt="01" /></a> 每一页都是一张唱片海报

Nova 是 Twilight Echo 迁移到 Rust + GPUI 之后重新设计的界面。它不再用一排排相同的卡片填满窗口，而是像排一张唱片海报那样排每一页：一个大标题，一行数据，一张被印成网点的封面。

<a href="./assets/readme/wall.webp"><img src="./assets/readme/wall.webp" width="100%" alt="Nova 的四个页面：专辑、歌单、流派海报墙与艺术家" /></a>

<p align="center"><sub>专辑 · 歌单 · 流派 · 艺术家</sub></p>

<p>
  <img src="./assets/readme/mark-dot.svg" width="14" height="14" alt="" /> <strong>封面即配色</strong><br />
  从正在播放的封面里取出最多三种主色，标题卡、按钮、进度条和网点一起换色。深色与浅色分别调校，切歌时颜色平滑过渡。
</p>

<p>
  <img src="./assets/readme/mark-dome.svg" width="14" height="14" alt="" /> <strong>点阵印刷</strong><br />
  封面被转成六边形半调网点印在 Hero 卡片上。推荐页的日历数字、页脚的字标，还有这份 README 里的章节编号，用的都是同一套点阵。
</p>

<p>
  <img src="./assets/readme/mark-wedge.svg" width="14" height="14" alt="" /> <strong>海报式排版</strong><br />
  大字号标题配一行「曲库 · 总时长 · 累计聆听 · 连续聆听」。专辑页有唱片和唱臂，艺术家页有点阵光环，文件夹会露出里面的封面。
</p>

<p>
  <img src="./assets/readme/mark-ring.svg" width="14" height="14" alt="" /> <strong>随时切回经典版</strong><br />
  Nova 与经典版共用同一个曲库、歌单和设置。在「设置 → 通用 → 界面风格」切换，立即生效。
</p>

## <a name="listen" href="#listen"><img src="./assets/readme/no-02.svg" height="28" alt="02" /></a> 聆听：歌词、音质与调音

<a href="./assets/readme/listen.webp"><img src="./assets/readme/listen.webp" width="100%" alt="沉浸式播放页与 HiFi 控制台：正在解码 DSD64，链路显示比特完美" /></a>

<p align="center"><sub>沉浸式播放页 · HiFi 控制台正在解码 DSD64，链路显示比特完美</sub></p>

<table>
  <tr>
    <td width="50%" valign="top">
      <h4><img src="./assets/readme/mark-dot.svg" width="14" height="14" alt="" /> 沉浸式歌词</h4>
      <p><code>逐行 / 逐字</code> <code>TTML</code> <code>罗马音</code></p>
      <p>播放页背景随封面流光晕染，原文、翻译与罗马音分层显示，也可以按需开启背景 MV。桌面歌词支持横排与竖排，另有灵动岛和迷你播放器。</p>
    </td>
    <td width="50%" valign="top">
      <h4><img src="./assets/readme/mark-dome.svg" width="14" height="14" alt="" /> HiFi 音频引擎</h4>
      <p><code>WASAPI 独占</code> <code>原生 DSD</code> <code>比特完美</code></p>
      <p>WASAPI 共享与独占输出、高质量重采样，DSF / DFF / SACD ISO 原生 DSD 播放。播放栏最右侧的 HiFi 控制台实时展示「音源 → 处理 → 输出」链路，并判断是否比特完美。</p>
      <p><sub>ASIO 与 PCM→DSD 转换仍是实验性功能，尚未完成真实设备验证。</sub></p>
    </td>
  </tr>
  <tr>
    <td valign="top">
      <h4><img src="./assets/readme/mark-wedge.svg" width="14" height="14" alt="" /> Twilight EQ 与 DSP 工作台</h4>
      <p><code>32 段参量 EQ</code> <code>AutoEQ · OPRA</code> <code>VST3</code></p>
      <p>最多 32 段参量均衡，附带实时频谱与耳机频响校正。模块化效果链可以挂载 VST3 插件，并用等响度 A/B 快照对比调音前后。</p>
    </td>
    <td valign="top">
      <h4><img src="./assets/readme/mark-ring.svg" width="14" height="14" alt="" /> AutoMix 与余晖模式</h4>
      <p><code>自然 / DJ 过渡</code> <code>人声 · 贝斯分轨</code> <code>余晖模式</code></p>
      <p>除了无缝播放与交叉淡化，Twilight AutoMix 还提供自然过渡与 DJ 对拍两种混音，可选装人声/贝斯分轨增强包（CPU / GPU 均可）。余晖模式会在关闭界面后释放渲染资源，由音频引擎继续播放。</p>
    </td>
  </tr>
</table>

## <a name="library" href="#library"><img src="./assets/readme/no-03.svg" height="28" alt="03" /></a> 曲库：大曲库也井井有条

<a href="./assets/readme/library.webp"><img src="./assets/readme/library.webp" width="100%" alt="所有歌曲与文件夹：曲库统计、音质标识、筛选器，以及露出封面的彩色文件夹" /></a>

<p align="center"><sub>所有歌曲 · 文件夹</sub></p>

- **多文件夹实时监听**：添加任意多个音乐文件夹，文件变动会自动同步到曲库。
- **六种浏览方式**：按歌曲、专辑、艺术家、歌单、文件夹与流派浏览，每首歌都带音质标识。
- **Focus 组合查询**：筛选器之外，还能把多个条件组合成一次查询。
- **整理与维护**：艺术家资料、专辑评分与偏好、批量标签编辑，以及重新读取标签、库管理等维护工具。
- **整轨与镜像**：CUE 整轨自动分曲，SACD ISO 直接入库。

| 类别 | 支持格式 |
| :--- | :--- |
| **无损** | FLAC · WAV · AIFF · ALAC · APE · WavPack (WV) |
| **DSD** | DSF · DFF · SACD ISO |
| **有损与容器** | MP3 · AAC · M4A · OGG · Opus · WMA · MP4 · WebM |

## <a name="discover" href="#discover"><img src="./assets/readme/no-04.svg" height="28" alt="04" /></a> 发现：在线、网络源与电台

<a href="./assets/readme/discover.webp"><img src="./assets/readme/discover.webp" width="100%" alt="推荐主页与我的音乐库：点阵日历、每日推荐、私人漫游、心动模式与听歌排行" /></a>

<p align="center"><sub>推荐主页 · 我的音乐库</sub></p>

本地之外的音乐也收在同一个窗口里，搜索时本地与在线曲目一起出现。

- **网易云音乐**：内置插件提供每日推荐、私人漫游、私人雷达、心动模式、音乐云盘与听歌排行，推荐页的日期用点阵数字印在卡片上。
- **网络源**：WebDAV · SMB · SFTP · FTP，NAS 上的音乐不用下载，直接串流播放。
- **电台与播客**：收听网络电台，订阅 RSS 播客。
- **更多音源**：在扩展中心安装第三方音源插件。

## <a name="more" href="#more"><img src="./assets/readme/no-05.svg" height="28" alt="05" /></a> 更多细节

<table>
  <tr>
    <td nowrap><kbd>Ctrl</kbd> + <kbd>K</kbd></td>
    <td>命令面板，直达任意歌曲、歌单、页面或设置项</td>
  </tr>
  <tr>
    <td nowrap><strong>听歌统计</strong></td>
    <td>听歌报告与统计仪表盘：收听趋势、常听歌手与曲目排行</td>
  </tr>
  <tr>
    <td nowrap><strong>播放控制</strong></td>
    <td>命名队列、播放书签、变速、A-B 循环、睡眠定时</td>
  </tr>
  <tr>
    <td nowrap><strong>随手可控</strong></td>
    <td>全局快捷键、局域网远程控制</td>
  </tr>
  <tr>
    <td nowrap><strong>外观与字体</strong></td>
    <td>深浅双色与封面主题色，可选用本机任意中英日字体；经典版可用主题工坊做 2D/3D 预览并导出 <code>.tep</code> 主题</td>
  </tr>
  <tr>
    <td nowrap><strong>扩展中心</strong></td>
    <td>安装与管理第三方音源、主题、完整界面与侧边栏小组件</td>
  </tr>
  <tr>
    <td nowrap><strong>备份与迁移</strong></td>
    <td>歌单、队列、标签、书签与收听记录一起带到新电脑，旧路径一键映射到新目录</td>
  </tr>
  <tr>
    <td nowrap><strong>原生与隔离</strong></td>
    <td>界面由 GPUI 直接在 GPU 上绘制，不再依赖 Electron；音频引擎与插件各自运行在独立子进程</td>
  </tr>
</table>

<details>
<summary><strong>展开查看更多完整截图</strong></summary>

<br />

<table>
  <tr>
    <td width="50%"><a href="./assets/screenshots/nova/album.webp"><img src="./assets/screenshots/nova/album.webp" alt="专辑详情：唱片与唱臂、格式标识、简介、评分与偏好" /></a></td>
    <td width="50%"><a href="./assets/screenshots/nova/artist.webp"><img src="./assets/screenshots/nova/artist.webp" alt="艺术家：点阵光环头像、音乐背后的人与本地收藏" /></a></td>
  </tr>
  <tr>
    <td align="center"><sub><strong>专辑</strong> · 唱片与唱臂、格式标识、评分与偏好</sub></td>
    <td align="center"><sub><strong>艺术家</strong> · 点阵光环、音乐背后的人与你的收藏</sub></td>
  </tr>
  <tr>
    <td><a href="./assets/screenshots/nova/liked-playlist.webp"><img src="./assets/screenshots/nova/liked-playlist.webp" alt="歌单：波浪形 Hero、播放全部、随机与心动模式、歌单内搜索" /></a></td>
    <td><a href="./assets/screenshots/nova/genres-dark.webp"><img src="./assets/screenshots/nova/genres-dark.webp" alt="流派：按歌曲数量排序的彩色半调海报墙（深色）" /></a></td>
  </tr>
  <tr>
    <td align="center"><sub><strong>歌单</strong> · 波浪形 Hero、心动模式与歌单内搜索</sub></td>
    <td align="center"><sub><strong>流派</strong> · 深色模式下的彩色半调海报墙</sub></td>
  </tr>
  <tr>
    <td><a href="./assets/screenshots/nova/settings-appearance.webp"><img src="./assets/screenshots/nova/settings-appearance.webp" alt="设置 · 外观：主题与配色、封面主题色、自定义主题与界面风格" /></a></td>
    <td><a href="./assets/screenshots/nova/signal-path-light.webp"><img src="./assets/screenshots/nova/signal-path-light.webp" alt="HiFi 控制台：正在解码 DSD64，信号链路显示比特完美" /></a></td>
  </tr>
  <tr>
    <td align="center"><sub><strong>设置</strong> · 每个分区都有自己的配色与插画</sub></td>
    <td align="center"><sub><strong>HiFi 控制台</strong> · 音源 → 处理 → 输出</sub></td>
  </tr>
</table>

</details>

<br />

## <a name="download" href="#download"><img src="./assets/readme/mark-dot.svg" width="22" height="22" alt="" /></a> 下载

Nova（GPUI 版）的发行包面向 **Windows x64**。Linux 和 macOS 的原生开发版可按 [Unix 桌面构建指南](./docs/GPUI_UNIX.md) 从源码构建，使用 ALSA 或 CoreAudio 输出。

- **便携版**：在 [Releases](https://github.com/Px-asen/Twilight_Echo/releases) 下载 GPUI 便携 ZIP，整个解压到一个新文件夹，运行 `TwilightEcho-GPUI\twilight-echo-gpui.exe`。不要把 EXE 从旁边的 DLL、音频子进程和资源目录中单独移走。网页登录与 HTML 插件界面会按需使用系统自带的 Microsoft Edge WebView2 Runtime。
- **安装版**：下载 `TwilightEcho-GPUI-<版本>-x64-setup.exe`，按当前用户安装，之后可以在应用内检查更新。
- **从源码构建**：参阅 [GPUI 便携版指南](./docs/GPUI_PORTABLE.md)，里面有构建 ZIP 与安装程序的完整步骤。

<sub>仍在使用旧版 Electron？安装包见 [v2.0.2 发布页](https://github.com/Px-asen/Twilight_Echo/releases/tag/v2.0.2)。Arch Linux 用户可以用 `paru -S twilight-echo-bin` 或 `yay -S twilight-echo-bin` 安装 [AUR 社区包](https://aur.archlinux.org/packages/twilight-echo-bin)，它重新打包的是 Electron 版的 `.deb`，打包问题请在 AUR 页面反馈。</sub>

## <a name="quickstart" href="#quickstart"><img src="./assets/readme/mark-dome.svg" width="22" height="22" alt="" /></a> 上手

1. **挑一个界面**：首次启动的欢迎向导里可以选择新版（Nova）或经典版，之后随时在「设置 → 通用 → 界面风格」切换。
2. **导入本地音乐**：点击侧边栏左下角的「导入歌曲」添加音乐文件夹。扫描完成后，在「音乐库」下按所有歌曲、专辑、艺术家、歌单、文件夹与流派浏览。
3. **接入在线与 NAS 音乐**：「流媒体音乐」下有推荐主页、发现歌单、我的音乐库与音乐云盘。点击「导入歌曲」旁边的 ✎「编辑页面」，可以把电台与播客、网络源、统计仪表盘等页面固定到侧边栏。
4. **全局检索**：按 <kbd>Ctrl</kbd> + <kbd>K</kbd> 呼出命令面板。
5. **调出好声音**：在「设置 → 播放与音效」中选择输出设备、开启 WASAPI 独占或 Twilight AutoMix。顶部工具栏最左侧的推子图标打开 DSP 工作台与均衡器，播放栏最右侧的推子图标打开 HiFi 控制台。

## <a name="faq" href="#faq"><img src="./assets/readme/mark-wedge.svg" width="22" height="22" alt="" /></a> 常见问题

<details>
<summary><strong>新版（Nova）和经典版有什么区别？</strong></summary>

<br />

曲库、歌单、播放与音频功能都是同一套，区别在于页面怎么排版。Nova 用封面色彩、点阵网点和海报式大标题组织页面；经典版保留原来的卡片布局。两者共用同一个曲库、歌单与设置，在「设置 → 通用 → 界面风格」切换后立即生效。

</details>

<details>
<summary><strong>为什么我在主题工坊里改的样式，在 Nova 里只有一部分生效？</strong></summary>

<br />

主题工坊目前面向经典版。在 Nova 中，只有播放页、歌词和播放栏会同步主题工坊的改动，其余页面的颜色由当前封面决定。「设置 → 外观」里的深浅色、封面主题色与字体对两种界面都有效。

</details>

<details>
<summary><strong>只听本地音乐，需要联网或登录账号吗？</strong></summary>

<br />

不需要。本地曲库扫描、标签管理、Focus 筛选、均衡器调音与离线歌词都可以在纯离线环境下使用。只有在线推荐、在线歌词匹配、网络电台和播客才需要联网。

</details>

<details>
<summary><strong>开启 WASAPI 独占模式后，为什么其他软件没声音了？</strong></summary>

<br />

WASAPI 独占模式会让播放器直接接管声卡或 USB DAC，绕过系统混音器，让采样率与位深原样直通（Bit-Perfect），因此独占期间其他应用无法同时发声。如果需要边听歌边看视频或语音通话，切回 WASAPI 共享模式即可；也可以在「设置 → 播放与音效」开启「独占模式自动启停」，暂停时自动释放声卡。

</details>

<details>
<summary><strong>如何使用 Twilight AutoMix 的人声/贝斯分轨增强？</strong></summary>

<br />

在「设置 → 播放与音效 → Twilight AutoMix」选择自然模式或 DJ 模式即可开启自动混音，基础混音开箱即用。若想在切歌时让人声与伴奏/贝斯分开过渡，可以在 [Releases](https://github.com/Px-asen/Twilight_Echo/releases) 下载对应版本的分轨增强包（ZIP），在 AutoMix 设置中点击「安装分轨包…」导入，并选择 CPU 或 GPU 计算。

</details>

<details>
<summary><strong>从旧版 Electron 升级，或者更换电脑时，数据怎么迁移？</strong></summary>

<br />

打开「设置 → 系统与维护」：

- **个人数据备份与迁移**：导出歌单、音乐库标签、播放队列、歌词修改、播放书签与收听统计。在新电脑上导入时可以预览备份内容，并把旧路径一键映射到新的音乐文件夹。
- **设置备份**：可以导入 Electron v2 的设置文件。导入前会先显示预览，确认后才会覆盖当前设置。

GPUI 便携版使用独立的资料目录，不会自动改动旧版 Electron 的曲库与快捷方式。更多细节见 [GPUI 便携版指南](./docs/GPUI_PORTABLE.md)。

</details>

## <a name="community" href="#community"><img src="./assets/readme/mark-ring.svg" width="22" height="22" alt="" /></a> 交流、支持与许可

- **反馈问题**：[提交 GitHub Issue](https://github.com/Px-asen/Twilight_Echo/issues/new/choose)。音频相关问题可以在「设置 → 系统与维护 → 日志与问题排查」中导出诊断包，随 Issue 一起上传。
- **官方用户交流 QQ 群**：`1093775290`，交流听歌与调音心得、抢先体验新版本、获取更多音源与主题扩展。
- **Telegram 交流群**：[加入 TwilightEcho 交流群](https://t.me/TwilightEcho_O)。
- **开发者共建 QQ**：`3248974986`，欢迎对桌面端、音频引擎或插件生态感兴趣的开发者加入内部开发群。
- **支持项目**：点亮右上角的 **Star**、分享给身边的音乐同好，或通过 [爱发电](https://afdian.com/a/pxasen) 赞助项目的持续维护。所有赞助者都会永久载入软件内的感谢名单。

想开发音源、主题或完整界面插件，或者参与源码贡献，可以从这些文档开始：

[开发者指南](./docs/DEVELOPER_README.md) · [GPUI 构建与打包](./docs/GPUI_PORTABLE.md) · [文档中心](./docs/README.md) · [插件开发指南](./docs/PLUGIN_README.md) · [插件技术规范](./docs/twilight-echo-plugin-spec.md) · [主题插件制作](./docs/theme-plugin-authoring.md) · [完整界面插件](./docs/plugin-full-interface.md) · [侧边栏小组件](./docs/plugin-sidebar-widgets.md) · [官方与社区插件仓库](https://github.com/Px-asen/Twilight-Echo-plugins)

Twilight Echo 基于 [Apache License 2.0](./LICENSE) 开源，第三方组件的许可见 [THIRD-PARTY-NOTICES.txt](./THIRD-PARTY-NOTICES.txt)。如有版权或合作事宜，请联系 `Pxasen@outlook.com`。

<p align="center">
  <a href="https://star-history.com/#Px-asen/Twilight_Echo&Date">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=Px-asen/Twilight_Echo&type=Date&theme=dark" />
      <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=Px-asen/Twilight_Echo&type=Date" />
      <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=Px-asen/Twilight_Echo&type=Date" width="720" />
    </picture>
  </a>
</p>

<br />

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./assets/readme/footer-dark.svg" />
    <img src="./assets/readme/footer-light.svg" alt="TwilightEcho Nova" />
  </picture>
</p>

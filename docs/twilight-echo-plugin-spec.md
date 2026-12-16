# Twilight Echo 插件系统 — 规范与标准

## 1. Manifest 标准（`plugin.json`）

每个插件包根目录必须包含 `plugin.json`。

### 1.1 必填字段

| 字段                   | 类型     | 说明                                                                                                 |
| ---------------------- | -------- | ---------------------------------------------------------------------------------------------------- |
| `id`                   | string   | 反域名风格全局唯一 ID，如 `com.example.bili-source`                                                  |
| `name`                 | string   | 显示名称                                                                                             |
| `version`              | string   | 插件自身版本，遵循 semver                                                                            |
| `description`          | string   | 简短描述                                                                                             |
| `author`               | string   | 作者名或组织                                                                                         |
| `license`              | string   | SPDX 标识符                                                                                          |
| `type`                 | string[] | `provider` \| `tool` \| `ui` \| `theme` \| `dsp`，可组合                                             |
| `main`                 | string   | JS 轨入口文件（相对包根路径）；DSP 轨改用 `binary`；纯 theme 插件可省略                              |
| `binary`               | object   | DSP 轨：按平台声明动态库路径，如 `{ "win32-x64": "...", "darwin-arm64": "...", "linux-x64": "..." }` |
| `engines.twilightEcho` | string   | 兼容的宿主版本范围（semver range）                                                                   |
| `apiVersion`           | number   | 使用的插件 API 主版本                                                                                |
| `permissions`          | string[] | 权限声明（见 1.3）。**信任式安装下声明仍为必填**，安装时展示给用户                                   |

> JS 插件声明 `main`；DSP 插件声明 `binary`；纯 theme 插件可用 `contributes.themes`
> 声明 CSS 变量/样式表并省略 `main` 与 `binary`。`type` 含 `dsp` 时 `binary` 必填。
> `main`、`icon` 与 `binary.*` 统一规范化为 POSIX `/` 分隔的插件内相对路径；Windows
> drive/UNC/rooted path、POSIX absolute path 与任何逃逸根目录的 `..` 均拒绝。该结果同时
> 是索引签名 payload 的跨平台 canonical path，不能使用宿主平台的 `path.normalize`。

宿主版本与插件依赖版本范围支持 `*`、精确版本、`>=`、`^` 和 `~`。`^` 与 `~` 同时检查最低版本和上界；`^0.x.y` 不跨次版本，`^0.0.y` 不跨修订版本，上界版本的预发布版本也不匹配。

`engines.twilightEcho` 允许预发布宿主参与版本比较，`*` 也包含预发布宿主。例如 `1.3.0-perview` 满足 `>=0.20.0`、`>=1.2.0` 和 `^1.2.0`，但仍低于正式版 `1.3.0`，不满足 `>=1.3.0` 或精确版本 `1.3.0`。范围明确声明预发布版本时，仍按 semver 比较预发布标识的先后顺序。

插件 `dependencies` 保持预发布显式选择规则：预发布依赖仅匹配明确声明同一主、次、修订版本预发布标识的范围，`*` 不包含预发布依赖。

### 1.2 可选字段

| 字段                      | 说明                                                                                    |
| ------------------------- | --------------------------------------------------------------------------------------- |
| `contributes`             | 声明扩展点贡献：页面、设置项、命令、主题资源                                            |
| `dependencies`            | 可选插件依赖表，形态为 `{ "<pluginId>": "<semver range>" }`，用于启用校验与按依赖序加载 |
| `homepage` / `repository` | 主页与源码仓库                                                                          |
| `icon`                    | 图标路径                                                                                |
| `signature`               | 预留签名字段（未来收紧安全策略时启用，不破坏格式）                                      |

`signature` 属于包内 manifest 的预留字段。索引发布者签名使用索引 entry 专有的
`publisherSignature`，不得把两者混用；后者不写入 `.tep` 内的 `plugin.json`。

### 1.3 权限声明枚举（首批）

`network`、`filesystem:read`、`filesystem:write`、`player:control`、`player:observe`、`library:read`、`library:write`、`settings`、`clipboard`、`ui:inject`、`dsp:native`

## 2. 插件包格式

- 一个插件 = 一个目录或一个 zip 包（扩展名 **`.tep`**），根目录含 `plugin.json`。
- 安装位置：用户数据目录下 `plugins/<id>/<version>/`。
- 插件私有数据：`plugin-data/<id>/`，卸载时可选清除。
- 插件日志：`logs/plugins/<id>.log`，每插件独立通道。
- **禁止**插件写入自身目录与私有数据目录以外的应用文件。

插件更新必须先进入与 `plugins/` 同卷的私有 transaction staging 目录。宿主在 staging
中完成 manifest、包树、兼容性与试激活校验，成功后才以 rename 原子切换目标版本和
`plugin-state.json` 的 `activeVersion`。上一版本在新版本正式激活前不得删除；正式激活
失败时必须恢复目录、active version 和上一运行实例。`plugin-state.json` 由单写队列持久化，
每个 snapshot 使用同目录 temp + file fsync + atomic rename，并在替换 primary 前写好 `.bak`。
primary 损坏时从 backup 恢复并向用户显示告警；两份都损坏时保留 `.corrupt` 证据并显示错误，
不得静默当作全新状态。

同一 `plugin id` 的 install/update、enable、disable、uninstall 与 DSP 参数状态变更必须进入同一条
有界生命周期队列；卸载不得通过再次入队的 disable 造成自等待。JS 或 DSP 候选无论旧版本当前是否
启用，均须在 staging 中完成 activate/deactivate（DSP 须实际装入并移出 trial chain）后才能提交。
纯 theme 候选只允许 manifest 与包内 stylesheet 的静态校验，绝不执行脚本。

### 2.1 插件源码仓库边界

- Twilight Echo 主项目仓库不保存第三方插件源码、测试或第三方插件专属 `.tep` 发布包。
- 主项目只保存宿主能力、插件 API / tooling、内置基础插件和应用内插件市场客户端。
- 现有团队维护的第三方插件源码放在独立插件仓库：
  - GitHub：`https://github.com/Px-asen/Twilight-Echo-plugins/`
  - 本地：`D:\Twilight-Echo-plugins`
- 其他开发者在各自的公开仓库维护源码和 README，并将 `.tep` 发布为 GitHub Release
  资产；添加 `twilight-echo-plugin` Topic 后由目录仓库自动发现。申请人工审核时通过
  `D:\Twilight-Echo-plugins\catalog\<plugin-id>.json` 投稿。该仓库合并本地包、审核投稿
  和自动发现条目，生成统一的 `plugins.json`；主项目不接收其源码或安装包。
- 主项目通过 `TWILIGHT_PLUGIN_INDEX_URL` 指向 GitHub raw `plugins.json` 或未来自托管
  HTTPS `plugins.json` 来消费第三方插件。

## 3. API 版本与兼容性承诺

主题 contribution 可选声明独立版本化的 `editor.schemaVersion: 1`，用于自定义主题的高级工具
展示参数分组、图片槽位和变量控件；不改变 `structured` 的版本语义。控制项字段见
`@twilight-echo/plugin-api` 的 `TwilightThemeEditorDescriptor`。无效项和重复 ID 被忽略。
`selector` 仅用于生成 CSS 变量覆盖，不提供 DOM 或脚本权限。

主题编辑与文件接口是宿主内建能力，无需启用工具插件。旧
`com.twilightecho.tool.theme-workshop` 导航会话重定向到自定义主题；普通 `sidebarPage`
仍使用受控命令页面。导出的纯主题插件可独立安装与使用。

- 插件 API 独立于应用版本，使用 `apiVersion` 主版本号（1, 2, …）。
- **主版本内只加不改不删**；废弃 API 须先标记 deprecated 并保留至少一个主版本。
- 宿主升级时按 `engines.twilightEcho` 做兼容检查；不兼容插件标记为禁用而非崩溃。
- DSP C ABI 使用独立版本号 `tae_plugin_abi_version`；ABI 结构体只允许尾部追加字段。
- 官方发布纯类型包 `@twilight-echo/plugin-api`（npm），作为 API 的唯一权威 typings。

## 4. JS 插件运行模型

### 4.1 进程模型

- 所有 JS 插件默认运行在独立的插件宿主进程（Electron `utilityProcess`）中，通过 IPC 与主进程 API 网关通信。
- 目的是**崩溃隔离与可观测性**（信任式安装下不承诺安全沙箱）：插件死循环、内存泄漏、崩溃不得拖垮主进程与音频链路。
- UI 插件的渲染部分在 renderer 注入，业务逻辑仍在宿主进程；渲染入口只能拿到受限桥接对象。
- 仅纯 `provider` 插件的宿主按需存在：长时间（默认 5 分钟）没有 provider 调用、UI command 或已订阅事件时会被休眠（进程停止，注册的贡献由宿主保留），下一次调用时透明唤醒。纯 provider 不得依赖进程常驻的内存状态跨调用存活；需要跨调用保留的状态（登录态、设备 ID 等）必须写入 `context.settings`。包含 `tool`、`ui`、`theme` 或 `dsp` 类型的 JS 插件每次应用启动都会激活，并在启用期间保持运行，避免后台定时任务或文件监听被缓存和休眠跳过。
- 若 `getPlaybackUrl` 成功返回 HTTP(S) 回环地址（`127.0.0.0/8`、`localhost` 或 `::1`），当前宿主保持运行，直到显式停止、禁用、卸载或应用退出，避免休眠关闭本地媒体代理、使正在播放、暂停或队列中已准备的链接失效。普通 CDN 地址和本地缓存文件不触发此例外；宿主重新启动后重新判断。
- 从启动缓存恢复或休眠唤醒时，宿主保留原 provider/UI 贡献直到新进程完成激活，再整体切换到新注册；并发 provider 调用和 UI command 等待同一次唤醒，不向激活中的进程发送 RPC。激活失败时清理原贡献并保留真实失败信息。

### 4.2 生命周期

- `activate(context)`：插件被启用、应用启动或从休眠唤醒时调用。同一插件在一次应用会话中可能被多次 `activate`。
- `deactivate()`：插件被禁用、卸载、应用退出或进入休眠时调用，须释放全部资源。
- 已订阅 `app:ready` 的休眠插件在启动事件到达时唤醒，并在 `activate` 完成后收到事件；`app:before-quit` 不唤醒休眠插件。
- 激活失败或宿主异常退出后，当前会话显示失败并清理可调用贡献，但保留用户的启用意愿，下次应用启动重新尝试一次；不会在当前会话反复重启。旧版本因失败写为关闭且保留 `lastError` 的记录会恢复启用意愿，用户主动禁用（会清除错误）仍保持关闭。
- 插件描述符的 `requestedEnabled` 表达持久化启用意愿，`enabled` 表达当前可用状态。插件页开关依据启用意愿操作，失败插件也能显式停用并取消下次启动重试。
- 启用、禁用操作等待状态落盘后才返回成功。启动时某个依赖激活失败会阻止其下游插件启动，独立插件继续启动；应用开始退出后，不再创建新的插件宿主。
- `context` 注入内容：版本化 `twilight` API 句柄、插件私有存储目录路径、设置读写接口、日志器。
- `dependencies` 仅声明宿主内已安装插件之间的依赖关系；宿主不会自动安装或自动启用依赖。依赖缺失、版本不满足、未启用或循环依赖时，依赖方标记为失败并写入插件日志。

### 4.3 API 网关

- 插件**不得**直接 import 宿主内部模块、Electron API 或 Node 内置模块之外的宿主实现细节。
- 宿主能力一律经由 `twilight` API 对象访问；网关层是未来收紧权限的执法点。

`twilight.library`（需 `library:write`）是插件唯一能写入用户可见状态的入口，目前只有
`importPlaylists({ playlists: [{ name, paths }] })`：把一批歌单写进用户的本地歌单
（`playlists.json` 中 `kind` 缺省的那些）。约束：

- 曲目以**绝对文件路径**提交，由宿主按路径匹配本地音乐库；插件不提交、也拿不到本地曲目 ID。
- 名称规范化后最多 80 个字符，超长名称拒绝整个请求，不会截断或隐式合并歌单。
- 请求经主进程转发给渲染进程执行。**歌单状态归渲染进程所有**，写入复用宿主自带的
  导入匹配逻辑与带版本号的持久化，插件与主进程都不直接改写 `playlists.json`。
- 调用**即发即忘**：主进程接受请求后即返回，不等待 UI 完成，因此不会阻塞插件宿主，
  也不受 UI command 的 5 秒预算约束。导入结果由渲染进程以一条汇总提示告知用户。
- 已接受请求在当前应用会话的主进程内存中排队；主窗口完成音乐库和歌单加载后主动领取，
  因此启动阶段或窗口重载期间尚未注册监听也不会丢失请求。整批导入共享路径索引和一次持久化事务。
- 未声明 `library:write` 时网关拒绝调用。该命名空间是可选能力，旧宿主不提供，
  插件调用前必须自行探测。

API v4 宿主为带后台逻辑的插件（AI 助手、批量整理工具等）追加以下命名空间，全部在
主进程侧按 manifest 权限**强制校验**，参数有白名单与大小上限（详见
`@twilight-echo/plugin-api` typings 与 PLUGIN_README §7.1）：

- `twilight.library` 扩展：`queryTracks(query)` / `getTracksByIds(ids)`（`library:read`；
  返回含 bpm、响度增益与格式的完整曲目 payload）、`patchTracks(patches)`（`library:write`；
  乐观锁 `expectedVersion`，可写字段白名单：title/artist/album/genre/releaseDate/lyrics/bpm 等）、
  `getCover(trackId)`（封面 data URL）、`listPlaylists / createPlaylist / addTracksToPlaylist /
removeTracksFromPlaylist`（`library:write`）。
- `twilight.player` 扩展：`playTracks(ids, startIndex)` / `setVolume(0..1)` / `seek(s)` /
  `setPlayMode(mode)`（`player:control`）。
- `twilight.appSettings.get() / update(patch)`（`app:settings`；与设置页同一写入通道）。
- `twilight.host.captureScreenshot()`（`app:settings`；主窗口压缩 JPEG data URL，null 表示不可用）。
- `twilight.experience.onRequest(handler)` / `emit(event, value)`：experience iframe 经桥方法
  `plugin.request`（需 `network` 权限）把 JSON 请求送进本插件后台代码，事件反向推送。
  中继请求超时 15 分钟（长任务合法），iframe 卸载期间事件丢弃——后台状态必须以插件进程为准。

汽水音乐 provider 可使用可选的 `twilight.qishuiAuth` 宿主桥接完成二维码登录。
该桥接只返回二维码 DTO、上游轮询 JSON 与登录会话 Cookie，并由主进程托管动态安全参数和
隐藏验证窗口；插件不能通过它访问 Electron、执行任意 JavaScript 或请求任意地址。只有
`com.twilightecho.provider.qishui` 可调用该桥接，未提供桥接的旧宿主仍可使用 provider
自己的兼容回退流程。

Provider 方法和 UI command handler 的最后一个参数是宿主追加的 request context；这是 API v1
的向后兼容追加，旧 handler 可以忽略。context 的 `signal: AbortSignal` 会在超时、停用、卸载、
宿主 error/exit 或应用退出时 abort。Provider 的 `likeTrack`、`followArtist`、`followUser` 还会收到
`idempotencyKey`；插件必须把它传给上游幂等接口，或在本地按 key 去重，不能把它当作展示数据。

主进程与 plugin host 的 request/response 协议包含显式 `cancel`。取消或超时后，request id 进入
有界 quarantine，迟到结果不得再改变 caller 状态或健康统计。默认每个插件最多并发 4 个 RPC、
排队 32 个。资料识别与补全、MV 查询各自独立计数，和常规调用共享并发及排队上限。
同一类调用连续失败或超时 3 次后暂停 15 秒，继续失败时等待时间翻倍，最长 5 分钟。
补全或 MV 查询暂停时仍可浏览和播放歌曲；常规调用触发的插件级保护对所有调用生效。
写操作的同一逻辑重试必须复用同一 idempotency key；renderer
bridge 会在失败后保留该 key，payload 改变或上一次调用成功后才生成新 key。

### 4.4 扩展点清单（首批）

| 扩展点           | 类型     | 能力                                                                  |
| ---------------- | -------- | --------------------------------------------------------------------- |
| `MediaProvider`  | provider | 搜索、播放 URL/流、歌词、封面、歌单、登录态（可选实现）               |
| 事件总线         | tool     | 订阅曲目切换、播放/暂停、进度、队列变更、应用启停                     |
| 侧边栏页面       | ui       | 插件提供自定义页面渲染入口                                            |
| 侧栏小组件（v4） | ui       | `contributes.experiences[].launch: "sidebar"`，包内 HTML 独立嵌入侧栏 |
| PlayerBar 按钮   | ui       | 附加操作按钮                                                          |
| 设置页配置区     | ui       | 插件自有设置界面                                                      |
| 主题             | theme    | CSS 变量、样式表与宿主托管布局；**仅声明式，不执行脚本**              |
| DSP 节点         | dsp      | 挂入引擎 DSP 链（见第 5 节）                                          |

Phase 3 的受控 UI 注入只渲染宿主批准的 DTO：`sidebarPage`、`playerBarButton`
和 `settingsPanel` 均通过 command 回到插件宿主进程执行业务逻辑，不向插件开放
任意 DOM 权限。主题插件由用户在外观设置中显式选择后生效；宿主一次只应用一个
插件主题，且 stylesheet 必须位于插件包目录内。

API v4 的自定义 HTML 使用 `contributes.experiences` 和 `plugin-ui://` 隔离 iframe，
不改变上述 command 扩展的语义。`launch` 为 `page`（默认）、`panel` 或 `sidebar`；
侧栏小组件要求 `ui` 类型与 `ui:inject`，不会新增页面入口或完整界面选项。
仅 `sidebar` 可声明 `sidebar.height`（默认 144 CSS px，64–480 整数，显示时最多 55vh）。
展开／紧凑侧栏内嵌，图标栏通过宿主 flyout 打开；挂载时连接受限桥与外观事件，
收起、侧栏关闭和停用时移除 iframe 并释放端口与订阅。完整契约见
[侧栏小组件](./plugin-sidebar-widgets.md) 和 [experience 桥](./plugin-experiences.md)。

`contributes.themes[]` 在 API v1 内可选增加 `structured` 字段：`schemaVersion: 1`，
`variants.pureWhite/dark.tokens` 使用宿主登记的稳定主题令牌 ID，并可声明受控的
`windowDefaults`。原有 `variables + stylesheet` 字段不改名、不撤回；结构化字段只覆盖
登记令牌，stylesheet 仍是可使用自定义选择器的高级兼容路径，但不承诺跨版本布局兼容。

插件 API v2 允许 `structured.schemaVersion: 2` 在上述字段之外追加 `modes`。每个 mode ID、
值与可见性槽必须来自宿主注册表；未知 ID 或值独立忽略，写入所属插件日志，并作为 Theme
Studio 兼容提示返回。API v1 不接受 schemaVersion 2，不能通过回填字段改变已冻结的 v1
语义。API v2 仍接受 schemaVersion 1，`variables + stylesheet` 也继续兼容。完整机器可读目录
随 `@twilight-echo/plugin-api` 的 `theme-contract.json` 分发。

插件 API v3 允许 `structured.schemaVersion: 3` 追加 `layout`。`layout.desktop`（必填）及可选
`layout.compact` 使用宿主登记的 `titleBar`、`navigation`、`content`、`playerBar` 区域重排主窗口；
`titleBar` 和 `content` 必须存在，其他区域可用 `.` 省略。网格的每个区域必须为矩形，轨道仅可使用
`auto`、`content`、`narrow`、`standard`、`wide`、`fill`、`double`，从而由宿主生成 CSS Grid，不能注入
任意 CSS/DOM。`navigation` 仅支持 `toggle`、`persistent`、`hidden`。API v1/v2 不接受
schemaVersion 3；API v3 继续接受 schemaVersion 1/2 和 `variables + stylesheet`。布局只重排现有宿主
组件，不开放 Vue 组件注入、任意 DOM、Electron、Node、播放、DSP 或队列访问。

schemaVersion 3 还可携带 `appearance`、`appearanceLayers`、`toneSchedule` 和 `iconAssets`。
宿主规范化这些字段后分别应用外观、皮肤、深浅色计划和图标；图片、字体及图标资源通过
随包素材引用或内嵌数据保存。缺省字段沿用现有宿主设置，旧版结构化主题的含义不变。

### 4.5 多音源数据模型

- 曲目 ID 必须带 provider 前缀（如 `ncm:12345`、`local:<hash>`）。
- 来源标识贯穿播放队列、音乐库与会话持久化。
- 流媒体主页与“发现歌单”是 provider 无关的共享界面。宿主从插件注册时实际提供的
  handler 派生 `supportedMethods`，只把实现了对应方法的音源放入页面切换器，不能仅凭
  `library` / `playlist` 这类宽泛 capability 推测实现情况。
- 主页只对显式声明 `ui.streamingSections[]` 且实际实现对应 method 的音源开放，
  按区块的 `id/title/icon/method/args` 加载推荐内容；仅为能力兼容而提供空实现的
  provider 不得进入主页音源列表。`fetchRecommendPlaylists` 作为已准入首页的可选歌单架。
  可选的 `ui.streamingHome` 启用品牌首页版式：`subtitle` 为页首文案，
  `requiresLogin: false` 允许未登录时浏览公开推荐（包含推荐歌单）；
  缺省仍要求登录。分区可提供 `eyebrow` 与 `description`，说明内容来源，公开新歌和榜单不得标为个性化推荐。
  免责声明在安装并启用插件后，进入其扫码或授权登录页时以二级弹窗确认；同意后才生成二维码或打开授权窗口，
  取消或按 Esc 返回平台列表。同一次登录中的二维码刷新与失败重试不重复确认；已登录账号及服务器配置登录保持原流程。
  单个分区可声明 `requiresLogin: true`，未登录时跳过该请求并显示登录入口，不阻止其它公开分区加载。
  首页调用与普通 provider 调用均通过 `toProviderIpcArgs` 转换 Vue 响应式参数，再进入 preload。
  新字段的跨进程类型统一位于 `src/shared/providerHome.ts`。首页最多展示三个歌曲分区及十二张歌单，
  分区请求失败时保留其它成功内容，并提供重试；刷新保留已有内容，切源后废弃旧请求。
  私人 FM 续播按当前播放曲目的音源请求，切换首页音源不会向原 FM 队列混入其它音源。
  续播对现有播放队列去重，重复批次进入冷却；刷新或登录态变化后的首页不接收旧请求结果。
  发现页以 `fetchDiscoveryPlaylists` 为准入条件，
  `fetchPlaylistCategories` 与 `fetchHighQualityPlaylists` 均为可选增强；缺失时对应分类或精品
  控件必须隐藏。用户切换音源后，旧 provider 的迟到响应不得覆盖新页面状态。
  上游不支持排序时可声明 `ui.streamingDiscovery.supportsSort: false`。
  未返回总数的分页响应用 `total: 0` 与真实 `hasMore`，宿主仅显示当前页和前后翻页按钮，不推算总页数。
- `search` 能力可选提供 `searchAlbums(keywords, limit?, offset?, context?)`，返回
  `{ items: AlbumSummary[], total: number, incomplete?: boolean }`；`AlbumSummary.artist` 是可选展示字段。
  宿主仅对实际注册此方法的音源开放专辑搜索，并通过 request context 传递取消信号。
  供应商未报告总数、过滤了无效项或响应不完整时设置 `incomplete: true`；不能用当前数组长度证明完整搜索结果。
- `search` 能力可选提供 `searchRecordingIdentities(query, limit, offset, context?)`，返回 SDK 的 `PlatformRecordingPage`。
  返回原生歌曲 ID、完整曲名、全部有序艺人姓名／原生 ID（未知 ID 为 null）、原始精度秒数和所属专辑 ID／标题。
  `total` 必须是服务独立报告的总数，未知为 null；不携带播放 URL、图片或账号数据。Core 最多读取四页、每页十项，
  分页总数变化、重复条目、超出预算或缺少校验字段时不自动确认。旧 `searchSongs` 的行为不变，旧插件无须新增此方法。
- `library` 能力可选提供 `fetchArtistIdentity(artistId, context?)`，返回 SDK 的 `PlatformArtistIdentity`：
  相同原生 ID、姓名与官方别名 `aliases`。`searchRecordingIdentities` 的艺人也可携带归属于自身原生 ID 的官方别名，
  未知 ID 不得携带别名。Core 按具体 ID 缓存核对，拒绝错 ID 和配置变化后的迟到响应；旧插件无须新增方法。
  内置网易云匿名读取 `/artist/detail` 的姓名、别名与译名，不返回图片、账号或播放信息。
  无文件歌曲 ID 时，Core 结合原始曲名、时长、完整合作署名与专辑进行核对；搜索过宽时加入已观察的专辑名重查，
  不将截断搜索当作唯一命中，也不按姓名跨条目传播已确认身份。
- `playlist` 能力可选提供 `fetchAlbumIdentity(albumId, context?)`，返回 SDK 的 `PlatformAlbumIdentity` v1。
  该方法用于本地与平台的专辑身份核对，须实际注册 handler；旧 `fetchAlbumTracks(): Track[]` 继续负责播放曲目表。
  返回自身 provider、原生专辑 ID、完整标题和结构化艺人，独立服务总数 `trackCount`、取全标志 `complete`，
  以及最多 64 轨的原生 ID、完整标题、全部有序艺人、原始精度秒数、实际碟号／曲号和已知 ISRC。
  曲目 ID 返回服务原始 ID；Core 派生 recording 身份时映射为既有 `provider:id` 引用（如 `101 → ncm:101`，已有前缀不重复添加），人物／专辑仍使用各自的原生 ID。
  没有总数用 null；没有名称／名单保留空值；时长／碟号／曲号未知用 null，不按数组顺序或单碟默认值推断。
  `complete` 仅表示取全，不代表字段齐备；超限或部分返回须为 false。不得携带路径、播放 URL 或凭据。
  Core 只在完整候选集中有唯一整专辑匹配时确认该平台的 release 引用，不由此确认 MB 项目或具体压片；录音／人物再按实际曲序、完整结构化 credit 和各自状态逐层关联，不按同名全库绑定。
  内置网易云从 `/album` 的 size／songCount 核对取全，保留歌曲的 no／cd 与毫秒精度；缺字段仍进入复核。
- 平台正文可选提供 `fetchArtistMetadata(id, context?)`（library）与 `fetchAlbumMetadata(id, context?)`（playlist），
  返回 SDK 的 `PlatformMetadataResult`：`ok` 携带 `PlatformEntityMetadata` v1，或明确返回
  `not_found / not_provided / unsupported`。请求故障走原异常通道，不用空正文掩盖错误。
  DTO 保留 provider、原生 ID、artist／release 层次及最多 8 条纯文本（每条最多 20,000 字符），
  每条保留原语言、来源页面、修订、署名、许可与可选用途声明；来源未说明语言时用 `und`。
  release 可选 `releaseDate`，包含规范日历日期 `value`（`YYYY`、`YYYY-MM` 或 `YYYY-MM-DD`）及
  `url / revision / attribution / license / licenseUrl / usage?`；只描述该发行，不是作品的首次发行日。
  无正文但有日期也返回 `ok` 和空 `texts`。内置网易云按上海时区解释 `publishTime`，缺失值 0 不作为日期。
  可选 `artwork` 最多 3 条，携带 HTTPS `resource`、来源 `url`、`revision`、`attribution`、
  `license`、`licenseUrl` 和可选 `usage`；无正文但有图片时可以返回 `ok` 和空 `texts`。
  图片用途由宿主独立核准，不继承文字许可；原始资源 URL 只进入 Core 私有记录，界面仅获得图片句柄。
  `display / cache / crossSource / export` 受宿主部署已核准的文字权限进一步限制；未提供 usage 不表示允许所有用途。
  只有实际注册的新方法才参与能力路由；旧 `fetchArtistIntro(): string` 和 `fetchAlbumTracks(): Track[]` 不改变。
  内置网易云核对原生 ID，匿名获取人物完整简介／头像和具体发行的简介／图片／日期，保留取消上下文；
  图片只取人物自身字段或该发行封面，不推断开放许可或物理压片。本地资料按字段兜底，不取代已有公共源或手工内容。
  已确认身份可在版本校验后的人工复核中补充尚未归属其他身份的网易云引用；该操作不替换原身份、不合并不同目标。
- 网易云音乐是 Twilight Echo 自带基础 `MediaProvider` 插件：插件 ID 为
  `com.twilightecho.provider.ncm`，provider 前缀固定为 `ncm`，随软件分发并默认启用；
  用户可停用以隔离故障或隐藏在线音源，但不可像第三方插件一样卸载。
  内置网易云支持未登录的歌手／专辑搜索和曲目读取；已有登录 Cookie 时继续随请求携带。
  启动恢复登录须等待音源注册完成；登录检查失败或未返回用户资料时保留加密 Cookie，
  供后续检查重试，仅显式退出登录时删除凭据。
  `library` 能力可选提供 `fetchSavedAlbums()` / `fetchSavedArtists()`，返回标准
  `AlbumSummary[]` / `ArtistSummary[]`；内置网易云插件分页读取收藏列表，音乐库按批展示并复用详情导航。
  `AlbumSummary` 可选携带 `releaseType`，保留音源报告的发行类型。
  内置网易云将 `type` 原样规范为该字段，只在网易云艺人专辑区和收藏专辑区
  展示发行类型单选筛选与标签；缺失数据保留为“未标注”，不按曲数或标题推断 LP、EP 或 Mixtape。
  类型选项从返回数据生成，支持专辑、EP、Single、旧的 EP/Single 及后续新增值。
  `AlbumSummary.isExplicit` 可选携带音源提供的 Explicit 标记；网易云从专辑 `mark` 的
  `0x100000` 位读取，在专辑卡片和详情显示 E 标。缺失或无效的 `mark` 不推断为 Explicit。
  方法名称联合类型统一定义于 `src/shared/mediaProviderMethods.ts`，main/preload 共用，仍经现有 provider 调用桥接。
- Navidrome 是在独立插件仓库维护的服务器型 `MediaProvider` 插件：插件 ID 为
  `com.twilightecho.provider.navidrome`，provider 前缀固定为 `navidrome`，通过插件市场或本地 `.tep` 安装并启用。
  它通过 Subsonic API 的 `loginWithServer(serverUrl, username, password, context?)` 保存连接配置，
  提供搜索、播放、封面、歌词和歌单读取；密码由宿主插件设置存储加密。
- 第三方音源插件使用同一 Provider API。Bilibili 收藏夹音频插件作为外部插件仓库
  或私有插件索引分发，插件 ID 为 `com.twilightecho.provider.bilibili`，provider 前缀
  固定为 `bili`；仅在用户安装、启用并扫码登录后，流媒体 UI 才展示其视频收藏夹。
  该插件可通过 `getQrLogin()` 暴露 Web QR 登录，并可返回 `127.0.0.1` loopback 音频
  代理 URL 播放 DASH 音频，不下载或展示视频画面。

## 5. DSP 原生插件 C ABI 标准

### 5.1 接口形态

纯 C 接口，最小集合：

- `tae_plugin_get_info()` — 返回自描述信息（名称、版本、`tae_plugin_abi_version`、参数表）
- `create` / `destroy` — 实例生命周期
- `prepare(sampleRate, channels, format)` — 格式协商与资源准备
- `process(buffers, frames)` — 音频处理回调
- `set_param` / `reset` — 参数与状态控制

### 5.2 实时安全铁律（审核硬性项）

`process()` 内**禁止**：

1. 内存分配/释放
2. 加锁或任何可能阻塞的同步原语
3. 文件 / 网络 IO
4. 异常跨 ABI 边界传播（C++ 实现必须在边界内 catch 全部异常）

### 5.3 宿主侧防护

- 引擎对 `process()` 做耗时监控，连续超出预算自动 bypass 并经 `GetPlaybackInfo()` 诊断字段上报。
- 加载失败 / prepare 失败 / 运行异常一律自动 bypass，不中断播放。
- DSD / passthrough 路径下 DSP 插件自动 bypass（与 `outputPerfect` 语义一致）。
- Phase 4 的 ABI v1 仅支持 float32 interleaved PCM；宿主通过
  `TAE_SetDspPluginChain` 配置链路，通过 `TAE_GetDspPluginStatus` 和
  `PlaybackInfo.outputInfo.nativeDsp` 上报诊断。诊断字段包含加载状态、旁路原因、
  最近错误、处理耗时、超时次数与参数当前值。

### 5.4 参数体系

- 参数以 ID + 类型 + 范围 + 默认值在 `get_info` 中自描述；宿主据此自动生成设置 UI。

### 5.5 风险标注

- DSP 插件与 Twilight Audio Engine 同进程运行；生产宿主由可重启 Audio Engine
  Service 默认承载该引擎，避免原生 DSP 硬崩溃退出 Electron 主进程。`TWILIGHT_AUDIO_SERVICE=0`
  仅作为开发回退开关。管理 UI 必须单独分区并标注崩溃风险与服务重启行为。
- 纯 DSP 插件不启动 JS `utilityProcess`；混合插件的 JS 轨和 DSP 轨分别按各自规则运行。

## 6. 安全底线（信任式安装下的最低要求）

> 当前策略为信任式安装：插件即任意代码执行。签名和哈希只能证明来源与完整性，
> 不能证明代码安全。以下为不可省略的底线。

1. 安装时强制确认页：展示作者、权限、索引期望 SHA-256、最终 staged 包实际 SHA-256、索引实际来源与配置来源、远程/缓存/离线状态、获取与过期时间、签名状态、key ID、公钥 SHA-256 指纹，并明确警示插件可执行任意代码且拥有与应用相同的权限。宿主在确认页前必须重算最终 staged bytes；实际值与索引期望不一致时直接拒绝，不能沿用下载阶段的 `checksumVerified`。
2. **禁止插件运行时从远程加载并执行代码**——全部可执行代码必须随包分发。此条写入生态规范，并作为官方索引收录条件。
3. 社区插件可通过公开仓库 Topic 和 GitHub Release 自动进入索引，显示为未验证；人工审核收录需开源仓库可溯源。`verified: true` 只是索引发布者声明，不能单独触发官方徽章。非索引来源安装时给出额外警告。
4. manifest 预留 `signature` 字段，未来可平滑切换到签名校验而不破坏包格式。
5. 架构预留收紧路径：utilityProcess 宿主 + API 网关 + 强制权限声明已就位，未来启用强制权限只需在网关层加闸。

## 7. 质量与生态标准

### 7.1 官方维护义务

- API typings 包（`@twilight-echo/plugin-api`）
- 插件模板仓库（`create-twilight-plugin`，含 lint / test / 打包脚本）
- 每类插件至少一个官方示例

### 7.2 文档标准

- 每个扩展点须具备三件套：**概念说明 + 完整示例 + API 参考**。

### 7.3 宿主 CI 标准

- 插件 API 网关有契约测试，保证版本承诺（第 3 节）不被无意破坏。
- 网易云内置插件作为 Provider API 的回归基准。

### 7.4 官方索引收录标准

公开 GitHub 仓库添加 `twilight-echo-plugin` Topic，在最新 Release 附带唯一的 `<插件 ID>-<版本>.tep` 后，目录仓库定时扫描包内 manifest、来源和大小；自动发现条目带 `community` 标签并保持 `verified: false`。版本不得回退，同版本安装包不得替换，插件 ID 绑定首次发现的发布仓库。自动收录仅提供发现能力，不代表人工审核。开发者申请人工审核时向目录仓库 `catalog/` 提交收录记录；该记录优先于同 ID 社区条目，审核标准如下：

1. 开源且仓库可溯源
2. 有 README
3. 权限声明与实际行为一致
4. 通过基本冒烟测试
5. 不含运行时远程代码加载
6. 音源类插件自行承担合规责任；明显侵权源不予收录
7. 收录记录通过包哈希、manifest 和兼容性校验；签名是取得“官方验证”标识的额外条件

### 7.5 Phase 5 本地可发布生态形态

- `@twilight-echo/plugin-api` 是开发者侧权威 typings 包，API v1 与 v2 类型从这里导出；宿主内部实现可复用自身类型，但不得改变 v1 语义。
- `create-twilight-plugin` 提供 `init` 与 `pack`：模板覆盖 `tool`、`provider`、`ui-tool`、`theme`；`pack` 产物为 `.tep` zip，根目录必须包含 `plugin.json`。
- 官方索引为远程 `plugins.json`，当前 schemaVersion 固定为 `1`。索引 entry 复用 manifest 字段，并增加 `sourceUrl`、`checksumSha256`、`tags`、`verified` 与 `publisherSignature`。为兼容 API v1 保留 `verified`，但它严格表示“索引发布者声明已审核”，自定义索引、缓存索引和离线索引中的 `verified: true` 最多显示为“索引声明”。
- `publisherSignature` 格式固定为 `{ schemaVersion: 1, algorithm: "ed25519", keyId, value }`，其中 `value` 是 canonical base64 编码的 64-byte Ed25519 签名。签名 payload 是 canonical JSON：`{ schemaVersion: 1, indexOrigin, entry }`；`entry` 包含规范化后的完整 manifest、`sourceUrl`、`checksumSha256`、`tags` 和 `verified`，只排除 `publisherSignature` 及宿主派生的 `verification` / `installState` / `installedVersion`。manifest 的 nested `main` / `icon` / `binary.*` 路径必须先按 POSIX `/` canonicalize，因此 Windows host 与 Linux signer 产生完全相同的 bytes。修改来源 URL、checksum、审核声明、路径或任一 manifest 字段都会使签名失效。
- “官方验证”徽章必须同时满足：索引来源精确等于固定 URL `https://plugins.aaapi.fun/plugins.json`；本次为 fresh、未发生 redirect 的远程直连加载；实际 origin 已绑定且与配置一致；记录未 stale、未过期；`verified: true`；签名由当前有效且未吊销的可信发布者 key 验证通过。`list`、`getIndexStatus` 与下载边界每次都按当前时间重新计算 `expiresAt` 与 key `notBefore` / `notAfter`，加载时的 official 结果不得永久缓存。任一条件缺失都降级为“发布者签名有效”“索引声明”或“未验证”。URL 前后缀、相似域名和任何 redirected response 均不等价。
- 可信发布者公钥注册表位于 `resources/plugin-index/trusted-publishers.json`，允许多个 active key、`notBefore` / `notAfter` 有效期、key 状态和集中 `revokedKeyIds`，用于无中断轮换与紧急吊销。未知状态、重复 key ID、无效 key 或损坏注册表必须 fail closed。生产私钥禁止进入应用仓库；签名在外部插件发布仓库的受保护 CI 或离线签名环境完成，应用仓库只发布公钥。当前注册表在正式 release key 配置前保持空，现有未签名条目不会获得官方徽章。
- 应用内市场默认读取上述固定 URL；`TWILIGHT_PLUGIN_INDEX_URL` 可覆盖为自托管 HTTPS `plugins.json` 或本机 HTTP 测试索引。远程成功后以 `cacheSchemaVersion: 1` envelope 缓存，强制持久化 `origin`、`fetchedAt`、`expiresAt` 与原始 `index`。远程失败时可回退缓存，但缓存一律标记 stale；过期状态按持久化时间计算，envelope 自带的任何“可信”布尔值均被忽略，`originVerified` 只由持久化 origin 与当前配置精确相等推导。旧版裸 `plugins.json` cache 作为 `legacy` 读取时同时标记 stale、expired、origin unverified，永不升级信任。
- `resources/plugin-index/plugins.json` 是随应用分发的离线发现快照，不是官方审核或签名信任根；远程与缓存都不可用时才用于发现，任何字段都不能触发官方徽章。安装前仍必须校验 sourceUrl、包大小、sha256 与包内 manifest；manager 对最终私有 staging 包再次计算 SHA-256 并与索引期望比较，防止下载校验后包被替换。
- 并发索引刷新使用单调 generation：只有最新请求可以写入 cache envelope 或提交内存中的 entry、origin、status 与 base URL，晚到的旧响应必须返回最新快照且不得回写磁盘。插件包下载开始时绑定索引 origin 与完整 entry（含 manifest、source URL、审核声明和发布者签名）的 canonical SHA-256 指纹；下载期间任一字段变化都必须拒绝，不能只比较包 checksum。
- 远程索引和 `.tep` 获取必须使用 `redirect: 'manual'`，最多跟随 5 跳；每一跳都重新校验 URL、协议、凭据和 HTTPS 不得降级为 HTTP。`Content-Length` 在读取 body 前预检，未知长度响应按 chunk 累计上限并在超限时 abort。`.tep` 必须逐块写入与插件安装目标同卷的 user-data staging 目录，同时增量计算 SHA-256；任何下载、写入、校验或重定向失败都清理部分临时文件。
- Phase 5 仍是信任式安装：索引只提高可发现性和完整性校验，不代表运行时权限 enforcement 或恶意代码沙箱。

### 自定义主题高级工具与编辑项目

从设置 → 外观 →「自定义主题」进入统一画布，在主题选项中打开高级工具。常用调整或主题属性的当前草稿可以直接导出 `.TEP`，也可转入高级工具继续编辑；转移保留未应用修改，导出不应用主题或改写日常设置。

编辑描述 schemaVersion 1 的绑定三选一：`variable`、`token` 或宿主已登记的 `slot`；开关可声明 `checkedValue` / `uncheckedValue`，参数可声明 `description`。编译与导出保留 structured 布局、模式、深浅色参数、完整外观、图层与图标。项目包含素材及许可和上次应用版本，支持试用、自动保存、恢复及 `.teworkshop` 项目备份。本地背景、皮肤、主题图片和绑定字体随包导出；仅填写本机字体名时保留字体栈，跨设备保持一致需导入有授权的字体文件。主题源码和素材仍可在外部插件仓库维护。

服务器型音源可声明 `loginWithServer(serverUrl, username, password, context?)`，返回 `{ loggedIn, profile }`，并声明 `login` 能力。宿主根据已注册方法展示服务器地址、用户名和密码表单，经现有 provider 调用桥传递，不新增 IPC 通道；同一插件未实现该方法时继续使用原登录流程。Jellyfin 和 Navidrome provider 均位于独立插件仓库。Jellyfin 使用官方 AuthenticateByName、Items、Playlists 和 Audio universal 接口，只持久化服务端会话令牌；Navidrome 使用 Subsonic token/salt 认证，需要将密码存入宿主加密的插件设置。

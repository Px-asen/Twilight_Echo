<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./assets/readme/banner-dark.svg" />
    <img src="./assets/readme/banner-light.svg" width="100%" alt="TwilightEcho Nova" />
  </picture>
</p>

<h3 align="center">Collect the music you love, and find the next song you'll fall for.</h3>

<p align="center">
  An open-source desktop music player · rebuilt natively in Rust + GPUI · with the new Nova interface<br />
  <sub>Big local libraries / online discovery / immersive lyrics / HiFi audio and tuning</sub>
</p>

<p align="center">
  <a href="https://github.com/Px-asen/Twilight_Echo/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/Px-asen/Twilight_Echo?display_name=tag&style=flat-square&color=e0609e&label=release" /></a>
  <img alt="Rust · GPUI · Windows x64" src="https://img.shields.io/badge/Rust%20%C2%B7%20GPUI-Windows%20x64-8b6fd6?style=flat-square&logo=rust&logoColor=white" />
  <a href="#community"><img alt="QQ group 1093775290" src="https://img.shields.io/badge/QQ%20group-1093775290-4c83d9?style=flat-square&logo=tencentqq&logoColor=white" /></a>
  <a href="https://t.me/TwilightEcho_O"><img alt="Join the Telegram group" src="https://img.shields.io/badge/Telegram-Join%20group-26A5E4?style=flat-square&logo=telegram&logoColor=white" /></a>
  <a href="./LICENSE"><img alt="Apache 2.0 license" src="https://img.shields.io/badge/license-Apache--2.0-64748b?style=flat-square" /></a>
</p>

<p align="center">
  <a href="./README.md">简体中文</a> · <strong>English</strong>
</p>

<p align="center">
  <a href="#download"><strong>Download</strong></a>
  &nbsp;·&nbsp; <a href="#design">01 Design</a>
  &nbsp;·&nbsp; <a href="#listen">02 Listen</a>
  &nbsp;·&nbsp; <a href="#library">03 Library</a>
  &nbsp;·&nbsp; <a href="#discover">04 Discover</a>
  &nbsp;·&nbsp; <a href="#more">05 More</a>
  &nbsp;·&nbsp; <a href="#faq">FAQ</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./assets/readme/hero-dark.webp" />
  <img src="./assets/readme/hero-light.webp" width="100%" alt="Nova home page: now-playing card, halftone cover, library stats row and recently added" />
</picture>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./assets/readme/stats-en-dark.svg" />
    <img src="./assets/readme/stats-en-light.svg" width="100%" alt="2 interface styles · 3-hue cover palette · 32-band parametric EQ · 4 network source protocols" />
  </picture>
</p>

<br />

## <a name="design" href="#design"><img src="./assets/readme/no-01.svg" height="28" alt="01" /></a> Every page is a record poster

Nova is the interface Twilight Echo was redesigned around after moving to Rust + GPUI. Instead of filling the window with rows of identical cards, it lays out each page the way you'd lay out a record poster: one big title, one row of numbers, and a cover printed in halftone dots.

<a href="./assets/readme/wall.webp"><img src="./assets/readme/wall.webp" width="100%" alt="Four Nova pages: album, playlist, genre poster wall and artist" /></a>

<p align="center"><sub>Album · Playlist · Genres · Artist</sub></p>

<p>
  <img src="./assets/readme/mark-dot.svg" width="14" height="14" alt="" /> <strong>The cover sets the colors</strong><br />
  Nova pulls up to three hues from the cover that's playing, and the title card, buttons, progress bar and dots all follow. Light and dark are tuned separately, and colors blend smoothly when the track changes.
</p>

<p>
  <img src="./assets/readme/mark-dome.svg" width="14" height="14" alt="" /> <strong>Printed in dots</strong><br />
  Covers are turned into hexagonal halftone dots on the hero cards. The calendar digits on Discover Home, the footer wordmark and the chapter numbers in this README all use the same dot matrix.
</p>

<p>
  <img src="./assets/readme/mark-wedge.svg" width="14" height="14" alt="" /> <strong>Poster layouts</strong><br />
  Big titles sit over a stats row like Library · Duration · Listened · Streak. Album pages get a record and a tonearm, artist pages get a halo of dots, and folders show the covers inside them.
</p>

<p>
  <img src="./assets/readme/mark-ring.svg" width="14" height="14" alt="" /> <strong>Switch back to Classic any time</strong><br />
  Nova and Classic share one library, one set of playlists and one set of settings. Switch in <em>Settings → General → Interface style</em> and it takes effect right away.
</p>

## <a name="listen" href="#listen"><img src="./assets/readme/no-02.svg" height="28" alt="02" /></a> Listen: lyrics, sound and tuning

<a href="./assets/readme/listen.webp"><img src="./assets/readme/listen.webp" width="100%" alt="Immersive player page and HiFi console decoding DSD64 with a bit-perfect signal path" /></a>

<p align="center"><sub>Immersive player page · the HiFi console decoding DSD64 with a bit-perfect signal path</sub></p>

<table>
  <tr>
    <td width="50%" valign="top">
      <h4><img src="./assets/readme/mark-dot.svg" width="14" height="14" alt="" /> Immersive lyrics</h4>
      <p><code>Line / word sync</code> <code>TTML</code> <code>Romanization</code></p>
      <p>The player background glows with colors from the cover, and original lyrics, translations and romanization sit on separate layers. You can turn on a background MV when you want one. Desktop lyrics come in horizontal and vertical layouts, alongside a dynamic island and a mini player.</p>
    </td>
    <td width="50%" valign="top">
      <h4><img src="./assets/readme/mark-dome.svg" width="14" height="14" alt="" /> HiFi audio engine</h4>
      <p><code>WASAPI exclusive</code> <code>Native DSD</code> <code>Bit-perfect</code></p>
      <p>WASAPI shared and exclusive output, high-quality resampling, and native DSD playback for DSF / DFF / SACD ISO. The HiFi console at the far right of the player bar shows the live source → processing → output path and tells you whether it's bit-perfect.</p>
      <p><sub>ASIO and PCM→DSD conversion are still experimental and haven't been verified on real hardware yet.</sub></p>
    </td>
  </tr>
  <tr>
    <td valign="top">
      <h4><img src="./assets/readme/mark-wedge.svg" width="14" height="14" alt="" /> Twilight EQ and DSP workspace</h4>
      <p><code>32-band parametric EQ</code> <code>AutoEQ · OPRA</code> <code>VST3</code></p>
      <p>Up to 32 bands of parametric EQ with a live spectrum and headphone correction. The modular effects chain can host VST3 plugins, and loudness-matched A/B snapshots let you compare before and after.</p>
    </td>
    <td valign="top">
      <h4><img src="./assets/readme/mark-ring.svg" width="14" height="14" alt="" /> AutoMix and Afterglow Mode</h4>
      <p><code>Natural / DJ transitions</code> <code>Vocal · bass stems</code> <code>Afterglow Mode</code></p>
      <p>Beyond gapless playback and crossfades, Twilight AutoMix offers natural and beat-matched DJ transitions, with an optional vocal/bass stem pack that runs on CPU or GPU. Afterglow Mode frees rendering resources when you close the window and leaves the audio engine playing.</p>
    </td>
  </tr>
</table>

## <a name="library" href="#library"><img src="./assets/readme/no-03.svg" height="28" alt="03" /></a> Library: big collections, kept in order

<a href="./assets/readme/library.webp"><img src="./assets/readme/library.webp" width="100%" alt="All Songs and Folders: library stats, quality badges, filters and colored folders showing their covers" /></a>

<p align="center"><sub>All Songs · Folders</sub></p>

- **Live folder watching**: add as many music folders as you like, and file changes sync to the library automatically.
- **Six ways to browse**: by song, album, artist, playlist, folder and genre, with a quality badge on every track.
- **Focus queries**: beyond filters, you can combine several conditions into one query.
- **Tidy-up tools**: artist profiles, album ratings and preferences, batch tag editing, plus maintenance tools such as re-reading tags and library management.
- **Whole-disc rips**: automatic CUE splitting, and SACD ISO images go straight into the library.

| Category | Formats |
| :--- | :--- |
| **Lossless** | FLAC · WAV · AIFF · ALAC · APE · WavPack (WV) |
| **DSD** | DSF · DFF · SACD ISO |
| **Lossy and containers** | MP3 · AAC · M4A · OGG · Opus · WMA · MP4 · WebM |

## <a name="discover" href="#discover"><img src="./assets/readme/no-04.svg" height="28" alt="04" /></a> Discover: online, network sources and radio

<a href="./assets/readme/discover.webp"><img src="./assets/readme/discover.webp" width="100%" alt="Discover Home and My Music Library: dot-matrix calendar, daily picks, private FM, Heart Mode and listening rankings" /></a>

<p align="center"><sub>Discover Home · My Music Library</sub></p>

Music from beyond your disk lives in the same window, and search returns local and online tracks together.

- **NetEase Cloud Music**: the built-in plugin brings daily picks, private FM, private radar, Heart Mode, Cloud Drive and listening rankings. Discover Home prints the date on its card in dot-matrix digits.
- **Network sources**: WebDAV · SMB · SFTP · FTP. Stream music from your NAS without downloading it first.
- **Radio & Podcasts**: listen to internet radio and subscribe to RSS podcasts.
- **More sources**: install third-party source plugins from Extensions.

## <a name="more" href="#more"><img src="./assets/readme/no-05.svg" height="28" alt="05" /></a> More details

<table>
  <tr>
    <td nowrap><kbd>Ctrl</kbd> + <kbd>K</kbd></td>
    <td>Command Palette: jump to any song, playlist, page or setting</td>
  </tr>
  <tr>
    <td nowrap><strong>Listening Stats</strong></td>
    <td>Listening reports and a stats dashboard with trends and top artists and tracks</td>
  </tr>
  <tr>
    <td nowrap><strong>Playback control</strong></td>
    <td>Named queues, bookmarks, playback speed, A-B loop and a sleep timer</td>
  </tr>
  <tr>
    <td nowrap><strong>Control from anywhere</strong></td>
    <td>Global hotkeys and LAN remote control</td>
  </tr>
  <tr>
    <td nowrap><strong>Look and fonts</strong></td>
    <td>Light and dark themes plus the cover accent, and any Chinese, English or Japanese font on your system. In Classic, Theme Studio adds 2D/3D previews and exports <code>.tep</code> themes</td>
  </tr>
  <tr>
    <td nowrap><strong>Extensions</strong></td>
    <td>Install and manage third-party sources, themes, full interfaces and sidebar widgets</td>
  </tr>
  <tr>
    <td nowrap><strong>Backup & migration</strong></td>
    <td>Take playlists, queues, tags, bookmarks and listening history to a new PC, and remap old paths to new folders in one step</td>
  </tr>
  <tr>
    <td nowrap><strong>Native and isolated</strong></td>
    <td>GPUI draws the interface straight on the GPU with no Electron, and the audio engine and plugins each run in their own subprocess</td>
  </tr>
</table>

<details>
<summary><strong>More full-size screenshots</strong></summary>

<br />

<table>
  <tr>
    <td width="50%"><a href="./assets/screenshots/nova/album.webp"><img src="./assets/screenshots/nova/album.webp" alt="Album page: record and tonearm, format badges, notes, rating and preferences" /></a></td>
    <td width="50%"><a href="./assets/screenshots/nova/artist.webp"><img src="./assets/screenshots/nova/artist.webp" alt="Artist page: dot halo, the people behind the music and your local collection" /></a></td>
  </tr>
  <tr>
    <td align="center"><sub><strong>Album</strong> · record and tonearm, format badges, rating and preferences</sub></td>
    <td align="center"><sub><strong>Artist</strong> · dot halo, the people behind the music, your collection</sub></td>
  </tr>
  <tr>
    <td><a href="./assets/screenshots/nova/liked-playlist.webp"><img src="./assets/screenshots/nova/liked-playlist.webp" alt="Playlist page: wave hero, play all, shuffle, Heart Mode and in-playlist search" /></a></td>
    <td><a href="./assets/screenshots/nova/genres-dark.webp"><img src="./assets/screenshots/nova/genres-dark.webp" alt="Genres: a colorful halftone poster wall sorted by song count (dark)" /></a></td>
  </tr>
  <tr>
    <td align="center"><sub><strong>Playlist</strong> · wave hero, Heart Mode and in-playlist search</sub></td>
    <td align="center"><sub><strong>Genres</strong> · a halftone poster wall in dark mode</sub></td>
  </tr>
  <tr>
    <td><a href="./assets/screenshots/nova/settings-appearance.webp"><img src="./assets/screenshots/nova/settings-appearance.webp" alt="Settings · Appearance: theme and colors, cover accent, custom themes and interface style" /></a></td>
    <td><a href="./assets/screenshots/nova/signal-path-light.webp"><img src="./assets/screenshots/nova/signal-path-light.webp" alt="HiFi console decoding DSD64 with a bit-perfect signal path" /></a></td>
  </tr>
  <tr>
    <td align="center"><sub><strong>Settings</strong> · each section has its own colors and illustration</sub></td>
    <td align="center"><sub><strong>HiFi console</strong> · source → processing → output</sub></td>
  </tr>
</table>

</details>

<br />

## <a name="download" href="#download"><img src="./assets/readme/mark-dot.svg" width="22" height="22" alt="" /></a> Download

Nova (the GPUI build) currently supports **Windows x64**.

- **Portable**: download the GPUI portable ZIP from [Releases](https://github.com/Px-asen/Twilight_Echo/releases), extract the whole archive into a new folder and run `TwilightEcho-GPUI\twilight-echo-gpui.exe`. Don't move the EXE away from the DLLs, audio subprocess and resource folders next to it. Web sign-in and HTML plugin pages use the Microsoft Edge WebView2 Runtime that comes with Windows when they need it.
- **Installer**: download `TwilightEcho-GPUI-<version>-x64-setup.exe`. It installs for the current user, and you can check for updates inside the app afterwards.
- **Build from source**: see the [GPUI portable guide](./docs/GPUI_PORTABLE.md) for the full steps to build the ZIP and the installer.

<sub>Still on the legacy Electron version? Its installers are on the [v2.0.2 release page](https://github.com/Px-asen/Twilight_Echo/releases/tag/v2.0.2). On Arch Linux, install the [community AUR package](https://aur.archlinux.org/packages/twilight-echo-bin) with `paru -S twilight-echo-bin` or `yay -S twilight-echo-bin`. It repackages the Electron `.deb`, so report packaging issues on the AUR page.</sub>

## <a name="quickstart" href="#quickstart"><img src="./assets/readme/mark-dome.svg" width="22" height="22" alt="" /></a> Get started

1. **Pick an interface**: the welcome wizard on first launch lets you choose Nova or Classic. You can switch later in *Settings → General → Interface style*, and change the language in *Settings → General → Interface Language*.
2. **Import your music**: click *Import Music* at the bottom left of the sidebar and add your music folders. Once the scan finishes, browse by all songs, album, artist, playlist, folder and genre under *Music Library*.
3. **Add online and NAS music**: *Streaming* has Discover Home, Discover Playlists, My Music Library and Cloud Drive. Click ✎ *Edit Pages* next to *Import Music* to pin pages such as Radio & Podcasts, Network Sources and Listening Stats to the sidebar.
4. **Search everything**: press <kbd>Ctrl</kbd> + <kbd>K</kbd> to open the Command Palette.
5. **Dial in your sound**: in *Settings → Playback & Audio*, pick your output device and turn on WASAPI exclusive mode or Twilight AutoMix. The faders icon at the far left of the top toolbar opens the DSP workspace and EQ, and the one at the far right of the player bar opens the HiFi console.

## <a name="faq" href="#faq"><img src="./assets/readme/mark-wedge.svg" width="22" height="22" alt="" /></a> FAQ

<details>
<summary><strong>What's the difference between Nova and Classic?</strong></summary>

<br />

The library, playlists, playback and audio features are the same. What differs is how pages are laid out. Nova builds pages from cover colors, halftone dots and big poster titles, while Classic keeps the original card layout. Both share one library, one set of playlists and one set of settings, and switching in *Settings → General → Interface style* takes effect immediately.

</details>

<details>
<summary><strong>Why do only some of my Theme Studio changes show up in Nova?</strong></summary>

<br />

Theme Studio currently targets Classic. In Nova, only the player page, lyrics and player bar pick up Theme Studio changes, and the rest of the pages take their colors from the current cover. Light/dark mode, the cover accent and fonts in *Settings → Appearance* apply to both interfaces.

</details>

<details>
<summary><strong>Do I need to be online or signed in to play local music?</strong></summary>

<br />

No. Library scanning, tag management, Focus filters, EQ tuning and offline lyrics all work without a connection. Only online recommendations, online lyric matching, internet radio and podcasts need one.

</details>

<details>
<summary><strong>Why can't other apps play sound when WASAPI exclusive mode is on?</strong></summary>

<br />

Exclusive mode lets the player take over your sound card or USB DAC directly and bypass the Windows mixer, so sample rate and bit depth pass through untouched (bit-perfect). While it holds the device, other apps can't play audio. If you want to watch videos or take calls while listening, switch back to WASAPI shared mode, or turn on *Auto-release exclusive device* in *Settings → Playback & Audio* so the device is released when you pause.

</details>

<details>
<summary><strong>How do I use the Twilight AutoMix vocal/bass stem pack?</strong></summary>

<br />

Choose natural or DJ mode in *Settings → Playback & Audio → Twilight AutoMix* to turn on automatic mixing. Basic mixing works out of the box. If you want vocals and the backing track or bass to transition separately, download the matching stem pack (ZIP) from [Releases](https://github.com/Px-asen/Twilight_Echo/releases), click *Install Stem Pack…* in the AutoMix settings to import it, and choose CPU or GPU processing.

</details>

<details>
<summary><strong>How do I move my data from the Electron version or to a new PC?</strong></summary>

<br />

Open *Settings → Maintenance*:

- **Personal Data Backup & Migration** exports playlists, library tags, the play queue, lyric edits, bookmarks and listening stats. When you import on the new PC you can preview the backup and remap old paths to your new music folders in one step.
- **Settings Backup** can import Electron v2 settings files. You get a preview first, and current settings are only replaced after you confirm.

The GPUI portable build keeps its data in its own folder and doesn't touch the Electron version's library or shortcuts. See the [GPUI portable guide](./docs/GPUI_PORTABLE.md) for details.

</details>

## <a name="community" href="#community"><img src="./assets/readme/mark-ring.svg" width="22" height="22" alt="" /></a> Community, support and license

- **Report a problem**: [open a GitHub issue](https://github.com/Px-asen/Twilight_Echo/issues/new/choose). For audio problems, export a diagnostics bundle from *Settings → Maintenance → Logs & Troubleshooting* and attach it to the issue.
- **User community (QQ group)**: `1093775290`, for listening and tuning tips, early access to new builds, and extra source and theme extensions.
- **Telegram**: [Join the Twilight Echo group](https://t.me/TwilightEcho_O).
- **Developer contact (QQ)**: `3248974986`, for developers interested in the desktop app, the audio engine or the plugin ecosystem who'd like to join the internal dev group.
- **Support the project**: star the repo, share it with friends who love music, or support ongoing development on [Afdian](https://afdian.com/a/pxasen). Every supporter is listed permanently in the in-app thanks list.

Want to build a source, theme or full-interface plugin, or contribute to the code? These docs are a good place to start (most are written in Chinese):

[Developer guide](./docs/DEVELOPER_README.md) · [GPUI build and packaging](./docs/GPUI_PORTABLE.md) · [Documentation index](./docs/README.md) · [Plugin development guide](./docs/PLUGIN_README.md) · [Plugin specification](./docs/twilight-echo-plugin-spec.md) · [Theme plugin authoring](./docs/theme-plugin-authoring.md) · [Full-interface plugins](./docs/plugin-full-interface.md) · [Sidebar widgets](./docs/plugin-sidebar-widgets.md) · [Official and community plugin repository](https://github.com/Px-asen/Twilight-Echo-plugins)

Twilight Echo is licensed under the [Apache License 2.0](./LICENSE). Third-party licenses are listed in [THIRD-PARTY-NOTICES.txt](./THIRD-PARTY-NOTICES.txt). For copyright or partnership inquiries, contact `Pxasen@outlook.com`.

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

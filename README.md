<p align="center"><img src=".github/readme/banner.webp" width="800" alt="Vestra Player: the logo above the player playing Big Buck Bunny with its playlist in the sidebar, and the Plugin Store in front showing AMD Motion Smoothing, Clip Export, Silence Skipper and Shader Upscale"></p>
<p align="center"><b>Next-generation media player.<br>Built to extend, enhanced by AI.</b></p>
<p align="center">
  <a href="https://github.com/vestrasys/vestra-player/releases/latest/download/VestraPlayer-macos-arm64.dmg"><img src="https://img.shields.io/badge/Download_for-macOS-000000?style=for-the-badge&logo=apple&logoColor=white" alt="Download for macOS (Apple silicon, .dmg)"></a>
  <a href="https://github.com/vestrasys/vestra-player/releases/latest/download/VestraPlayer-windows-x64-setup.exe"><img src="https://img.shields.io/badge/Download_for-Windows-0078D4?style=for-the-badge&logo=windows&logoColor=white" alt="Download for Windows (x64 installer)"></a>
</p>

<p align="center">
  <a href="https://github.com/vestrasys/vestra-player/actions/workflows/main.yml"><img src="https://github.com/vestrasys/vestra-player/actions/workflows/main.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://github.com/vestrasys/vestra-player/releases"><img src="https://img.shields.io/github/v/release/vestrasys/vestra-player?label=release&color=blue" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/platforms-macOS%20%C2%B7%20Windows-lightgrey" alt="Platforms: macOS and Windows">
  <a href="https://vestrasys.github.io/vestra-player-sdk/"><img src="https://img.shields.io/badge/plugin%20API-vestra%2F1-6f42c1" alt="Plugin API vestra/1"></a>
  <a href="https://www.npmjs.com/package/@vestra-player/sdk"><img src="https://img.shields.io/npm/v/@vestra-player/sdk?label=SDK&logo=npm&color=cb3837" alt="SDK on npm"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-green" alt="License: GPL-3.0"></a>
</p>
<p align="center">
  <a href="https://github.com/vestrasys/vestra-player-sdk">Plugin SDK</a> ·
  <a href="https://github.com/vestrasys/vestra-player-plugins">Plugins</a> ·
  <a href="agentic-workflow/">Agentic Workflow</a>
</p>

Vestra Player is an open-source video player for macOS and Windows; Linux is not supported yet. It is written in Rust on top of [libmpv](https://mpv.io) for playback and [Slint](https://slint.dev) for its windows, and every feature is a TypeScript plugin running in Node. The AI features are AI Upscaling (NVIDIA RTX Video Super Resolution, built in) and the Shader Upscale plugin (Anime4K, FSR and others) for sharper low-resolution video, Motion Smoothing plugins for AMD, NVIDIA and Apple silicon that double the frame rate with real in-between frames, and Vestra Player AI, which writes plugins from a description.

## Why another player?

mpv, IINA and VLC are excellent players, and Vestra uses mpv underneath. What it does differently:

- **Every feature is a plugin.** The playback bar, playlist, subtitles and settings panels are TypeScript plugins on the same public API that anyone can use. Plugins run in Node, outside the player process, so a plugin that hangs or crashes does not stop playback.
- **A Plugin Store inside the player.** Install a plugin and it works right away, without a restart. The store has Clip Export, motion smoothing for AMD, NVIDIA and Apple, Shader Upscale, a loudness meter, a YouTube sidebar and a whole NES emulator.
- **Upscaling and motion smoothing on the GPU you already have.** RTX Video Super Resolution, Anime4K and FSR shaders, and frame interpolation from AMD's AMF, NVIDIA's optical flow or Apple's VideoToolbox.
- **Vestra Player AI writes plugins for you.** Describe a plugin and it writes, type-checks and tests it, then installs it with one click. It is experimental and uses your own API key (Anthropic, OpenAI, Google, OpenRouter, DeepSeek or a local model through Ollama).
- **The same player on macOS and Windows.** The macOS app is signed and notarized. Not there yet: Linux, and a signed Windows installer (SmartScreen warns before it runs).

<table>
  <tr>
    <td width="50%"><a href=".github/readme/plugin-store.webp"><img src=".github/readme/plugin-store.webp" alt="Plugin Store window: a grid of plugin cards with their icons, where each opens and Install buttons"></a><br><b>Plugin Store</b>: install a plugin and it appears right away, with no restart needed.</td>
    <td width="50%"><a href=".github/readme/playlist.webp"><img src=".github/readme/playlist.webp" alt="The Playlist tab in the sidebar listing five open movies with thumbnails and durations, beside Big Buck Bunny playing"></a><br><b>Playlist</b>: thumbnails and durations in the sidebar; plugins can add tabs of their own.</td>
  </tr>
  <tr>
    <td><a href=".github/readme/ai-video.webp"><img src=".github/readme/ai-video.webp" alt="Left: a Morevna close-up at low resolution with AI Upscaling off, and with Anime4K from the Shader Upscale plugin. Right: 30 fps frames shown twice against 60 fps with new in-between frames"></a><br><b>AI Upscaling and Motion Smoothing</b>: sharper low-res video, and 30 fps doubled to 60 fps.</td>
    <td><a href=".github/readme/ai-workshop.webp"><img src=".github/readme/ai-workshop.webp" alt="Vestra Player AI window, a new chat, over a playing video"></a><br><b>Vestra Player AI</b> (experimental): describe a plugin and it writes, checks and tests it.</td>
  </tr>
  <tr>
    <td><a href=".github/readme/clip-export.webp"><img src=".github/readme/clip-export.webp" alt="The Clip Export tab in the sidebar beside Sintel playing: three parts collected, the transition picker open with Crossfade chosen among Cut, two fades, Wipe and Slide, and Export Merged below"></a><br><b>Clip Export</b>: join the best moments into one clip, with a fade, wipe or slide between them.</td>
    <td><a href=".github/readme/vestranes.webp"><img src=".github/readme/vestranes.webp" alt="An NES game running in the player with the VestraNES window"></a><br><b>VestraNES</b>: a plugin can be a whole NES emulator, running inside the player.</td>
  </tr>
</table>

<sub>Footage: Big Buck Bunny © 2008, Caminandes 2, Sintel and Tears of Steel © Blender Foundation, <a href="https://creativecommons.org/licenses/by/3.0/">CC BY 3.0</a>; Elephants Dream © 2006 Blender Foundation / Netherlands Media Art Institute, <a href="https://creativecommons.org/licenses/by/2.5/">CC BY 2.5</a>; Spring © Blender Foundation, <a href="https://creativecommons.org/licenses/by/4.0/">CC BY 4.0</a>; Twin Dragons (open-source NES homebrew) by Garydos, surt and Shiru, code <a href="https://github.com/Garydos/twin-dragons-nes">zlib</a>, graphics <a href="https://opengameart.org/content/twin-dragons">CC BY 3.0</a>; Morevna © Morevna Project, <a href="https://creativecommons.org/licenses/by-sa/4.0/">CC BY-SA 4.0</a> (the AI Upscaling and Motion Smoothing image is shared under the same licence).</sub>

## Install

Download the [macOS .dmg](https://github.com/vestrasys/vestra-player/releases/latest/download/VestraPlayer-macos-arm64.dmg) or the [Windows installer](https://github.com/vestrasys/vestra-player/releases/latest/download/VestraPlayer-windows-x64-setup.exe), or pick a version from [Releases](https://github.com/vestrasys/vestra-player/releases). The player runs on macOS 15 or later (Apple silicon) and on Windows 10 or 11 (x64).

- **macOS:** open the .dmg and drag Vestra Player into Applications. The app is signed and notarized by Apple.
- **Windows:** run the installer. It installs for your user only, without administrator rights. It is not code-signed, so if SmartScreen warns, choose **More info**, then **Run anyway**. A portable zip is on the release page too.

### Build from source

You need three things first:

- rustup, which installs the toolchain in `rust-toolchain.toml`.
- Node 26 (`src/packaging/node.json`).
- The native dependency archive (libmpv, FFmpeg) of the release named in `src/packaging/deps.json`. Extract it, set `MPV_LIBRARY_DIR` to that folder, and put the folder on `PATH`.

Then, in `src/`:

```sh
npm ci
node scripts/stage-plugins.mjs <dir>/plugins           # build the built-in plugins
VESTRA_BUILTIN_PLUGINS=<dir>/plugins npm start          # run the player with them
# PowerShell: $env:VESTRA_BUILTIN_PLUGINS="<dir>/plugins"; npm start
npm run ci:local                                        # the checks CI runs
npm run package:windows                                 # or package:macos
```

## How it works

Every feature is a TypeScript plugin running in Node, outside the player. That covers the playback bar, playlist, adjustments, subtitles, capture and export, history, shortcuts, the Plugin Store and Vestra Player AI. Built-in plugins use the same public API as third-party plugins. The player keeps playback responsive whatever a plugin does.

- [doc/architecture.md](doc/architecture.md): how the player is put together (threads, plugin processes, the store, a code map).
- [SDK documentation](https://vestrasys.github.io/vestra-player-sdk/): how to write a plugin (tutorial, guides, API reference).

## License

Vestra Player is licensed under [GPL-3.0-or-later](LICENSE). The SDK and the plugins repository are Apache-2.0.

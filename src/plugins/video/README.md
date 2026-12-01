# Picture Adjustments

Adjusts the picture's color, effects, aspect ratio and how it is shown.

## Features

- **Color**: brightness, contrast, saturation, hue, gamma; four presets.
- **Image processing**: frame doubling; with GPU rendering also Sharpen, Edges (AMD FidelityFX CAS), Blur, Deband and Denoise (Light or Strong), each with a strength.
- **Flip and rotation**, **deinterlace** (auto, always, never; Auto is the player's own deinterlacer, only on interlaced frames and always by field (double rate); Always outputs by frame or by field).
- **Aspect ratio and crop**: keep or ignore the aspect ratio, fill the window; common and custom ratios; crop or stretch to a ratio.
- **Framing**: zoom and pan the picture.
- **GPU render options**: HDR tone mapping, pixel shaders, motion interpolation.
- **GPU rendering switch**: GPU Rendering at the top of the panel (Rendering) chooses GPU or software rendering for the next start and offers a restart (a Restart button while one is pending); a status line says what draws now (on the GPU, restart to apply, software rendering and why); greyed out with the player's reason where the GPU cannot be chosen, but always usable while checked.
- **AI Upscaling** (NVIDIA RTX Video Super Resolution, `plugin.video.upscaling`): a switch under GPU Rendering and the palette command Picture: AI Upscaling; saved and asked for again at each start. It needs Windows, an NVIDIA RTX GPU, GPU rendering and Super Resolution turned on in the NVIDIA app; elsewhere it is greyed out with the reason. The status line says what it does (Upscaling 1080p → 2160p on the GPU) or why it waits (the picture effects keep the frames in memory, which the upscaler cannot use).
- Color, effect and aspect settings carry over between files and restarts; flip, rotation and framing apply to the current file only.

## Entries

- **Picture…** (Alt+1; in the command palette, and the right-click menu's Adjustments and Effects opens the column at its last tab) opens the **Picture** tab of the adjust column beside the video, and closes it when that tab shows. One scrolling column: Rendering, Colour (with the presets in its heading), Effects (the chips Sharpen, Edges, Blur, Deband, Denoise, Doubling and Interpolate), Geometry and Advanced, a disclosure row closed by default that sums up its values. HDR Settings… opens Advanced and scrolls to it. Each control shows its key; a slider's double-click returns it to its default.
- Every other command (colour steps, effects, aspect, crop/stretch, framing, rotation, deinterlace, HDR, shaders, the resets) is in the command palette (Ctrl+Shift+P) with its keys, named "Category: Title".
- Brightness W/E, contrast R/T, saturation Y/U, hue I/O; Q resets the picture (the panel's Reset All).
- **Effects** in the panel are on/off chips: the GPU effects Sharpen, Edges, Blur, Deband and Denoise (a strength row each while on; Denoise Light or Strong; panel controls only, no command or key), then Frames' Doubling and Interpolate.
- **Geometry** in the panel is an editor: a still picture inside a screen frame, placed by the real settings. Drag it to pan, drag a corner or scroll to zoom, double-click to centre; crop mode (the crop button) sets a crop ratio and drags the crop box. Every change applies to the video at once.

## Third-party content

- `shaders/cas/CAS.glsl` (Edges): AMD FidelityFX CAS, ported to mpv by agyild, MIT (`shaders/cas/LICENSE`); `shaders/nlmeans/` (Denoise): non-local means by an3223, LGPL-2.1-or-later (`shaders/nlmeans/COPYING.LESSER`). Both unchanged; records and sha256 in `shaders/SOURCES.txt`. `shaders/blur/blur.glsl` is our own.
- `assets/still.jpg`, the geometry editor's picture, is a frame of Big Buck Bunny, © 2008 Blender Foundation | www.bigbuckbunny.org, CC BY 3.0; see `licenses/still/NOTICE.md`.

## Limits

- HDR, pixel shaders, motion interpolation and the GPU effects (Sharpen, Edges, Blur, Deband, Denoise) need GPU rendering; they are unavailable under software rendering (the GPU effects keep their settings). Edges, Blur and Denoise are shaders: they act when a frame is drawn, so processed snapshots and exports do not contain them. The colours, Sharpen and Deband are filter nodes, which the player runs on the GPU while playing and as FFmpeg filters in snapshots and exports, so those include them. Needs the player version with this (the release after 0.11.14).
- Under GPU rendering the colours, Deband and Sharpen, at the end of the chain, are run by the player as mpv options, not as a filter, and the shader effects add no filter. Under software rendering colours at their defaults add no filter. Deinterlace Auto is not a filter (the player deinterlaces only frames flagged interlaced, at double rate: 25i plays at 50 fps), so the default settings keep zero-copy decoding where the renderer allows it. While frame doubling, a flip, rotation, crop/stretch, Deinterlace Always or (software rendering) a colour is active, the player decodes with copy-back (hardware decoding still, but frames pass through system memory), which costs zero-copy decoding and makes exact seeks on long-GOP files slower. Deinterlace Output (by frame or by field) applies to Always only. On macOS Auto deinterlaces on the CPU: from the first interlaced frame of a file on, frames are copied from the GPU.
- Frame doubling runs on the CPU and is heavy for high-resolution video.
- The output is always SDR.

## Translations

Texts are English in the source; `locales/zh-Hans.po` has the Simplified Chinese (`vestra-plugin i18n extract`, `i18n check`).

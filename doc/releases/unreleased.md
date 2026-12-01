# Notes for the next release

User-facing notes of versions built since the last release that had no release of their own. The notes of 0.5.10–0.5.23 went into the 0.6.2 release notes. They are material for the next `v<version>.md`, not a release page: `release.yml` reads only `v<version>.md`.

## Changes

- **Picture effects are back, on the GPU.** Sharpen, Edges, Blur, Deband and Denoise (Light or Strong) return to Picture ▸ Effects, each with a strength. They now run on the graphics card, so 4K video stays smooth with them on. They need GPU rendering (Picture ▸ Rendering); with software rendering they are greyed out and keep their settings. They are panel controls for now, without shortcuts.
- **Colour changes no longer slow 4K playback.** With GPU rendering, brightness, contrast, saturation, hue and gamma are applied on the graphics card instead of by a video filter, so moving a colour slider keeps hardware decoding as fast as with the defaults. With GPU rendering, snapshots of the processed picture and exports no longer include the colour changes and the GPU effects: they are applied while the picture is drawn, like HDR tone mapping and pixel shaders. Moving a slider updates the picture about four times a second, since each change makes the video skip a few frames once.

## For plugin authors

- Picture Adjustments (`vestra.video`) 1.1.18 is the first built-in plugin to use `plugin.mpv`: under GPU rendering it sets mpv's `brightness`, `contrast`, `saturation`, `gamma`, `hue`, `sharpen`, `deband` and `deband-iterations` / `-threshold` / `-range`, and holds the shader handle `effects` (`plugin.video.shaders`). A plugin that sets the same mpv options competes with it (last write wins). No API change.

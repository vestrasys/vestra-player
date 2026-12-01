# Notes for the next release

User-facing notes of versions built since the last release that had no release of their own. The notes of 0.5.10–0.5.23 went into the 0.6.2 release notes. They are material for the next `v<version>.md`, not a release page: `release.yml` reads only `v<version>.md`.

## Changes

- **Picture effects are back, on the GPU.** Sharpen, Edges, Blur, Deband and Denoise (Light or Strong) return to Picture ▸ Effects, each with a strength. They now run on the graphics card, so 4K video stays smooth with them on. They need GPU rendering (Picture ▸ Rendering); with software rendering they are greyed out and keep their settings. They are panel controls for now, without shortcuts.
- **Colour changes no longer slow 4K playback.** With GPU rendering, brightness, contrast, saturation, hue and gamma, Sharpen and Deband are applied by the graphics card while the picture is drawn instead of by a video filter, so hardware decoding stays as fast as with the defaults. Snapshots of the processed picture and exports still include the colours, Sharpen and Deband; Edges, Blur and Denoise are drawn on screen only and are not in snapshots or exports, like HDR tone mapping and pixel shaders. Moving a slider updates the picture about four times a second, since each change makes the video skip a few frames once.

## For plugin authors

- Under GPU rendering the player now runs the tail of the combined processing chain, read forwards `deband` → `eq` / `hue` → `sharpen` (`small`), as mpv options itself (one acting node per kind; nodes before the tail stay FFmpeg filters), so a plugin whose chain ends in these nodes no longer makes the player decode with copy-back; snapshots and exports build FFmpeg filters from the same nodes as before. Picture Adjustments (`vestra.video`) 1.1.18 sends Deband and Sharpen as nodes again (GPU rendering only) and holds the shader handle `effects` (`plugin.video.shaders`). No API change.

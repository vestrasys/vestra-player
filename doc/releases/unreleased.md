# Notes for the next release

User-facing notes of versions built since the last release that had no release of their own. The notes of 0.5.10–0.5.23 went into the 0.6.2 release notes. They are material for the next `v<version>.md`, not a release page: `release.yml` reads only `v<version>.md`.

## Changes

- **Plugin tabs open at start-up show their content right away.** A sidebar or adjust-column tab open while the player starts now shows its content at once (Clip Export showed "Nothing to export" for an open file until the layout next changed).
- **Picture: Sharpen, Blur, Edges, Deblock, Deband and Denoise are removed.** They ran on the CPU and could not keep up with 4K video, so turning one on made playback stutter; GPU versions are planned. The colour sliders, Hue, Frame Doubling and Deinterlace stay. The removed effects' shortcuts Ctrl+R, Ctrl+B, Ctrl+H, Ctrl+N and Ctrl+M are free now. If one of them was on, the player now starts without it, with no message; the Soft preset now only lowers the contrast.

## For plugin authors

- The player now sends `layout.changed` once with the first confirmed layout of a run (until then `layout.state` answers `pending`); a plugin started later reads the layout as before and gets no such event. Same event and data; nobody must change anything.
- Picture Adjustments (`vestra.video`) no longer has the commands `video.sharpen`, `video.gaussian`, `video.edge`, `video.deblock`, `video.deband`, `video.denoise.d3`, `video.denoise.gradual` and `video.denoise.temporal`; `commands.run` with one of them now fails like any unknown command. The player's processing node kinds (`gblur`, `denoise`, `deblock`, `deband`, `sharpen`) are unchanged.

# Notes for the next release

User-facing notes of versions built since the last release that had no release of their own. The notes of 0.5.10–0.5.23 went into the 0.6.2 release notes. They are material for the next `v<version>.md`, not a release page: `release.yml` reads only `v<version>.md`.

## Changes

- **Plugin tabs open at start-up show their content right away.** A sidebar or adjust-column tab open while the player starts now shows its content at once (Clip Export showed "Nothing to export" for an open file until the layout next changed).

## For plugin authors

- The player now sends `layout.changed` once with the first confirmed layout of a run (until then `layout.state` answers `pending`); a plugin started later reads the layout as before and gets no such event. Same event and data; nobody must change anything.

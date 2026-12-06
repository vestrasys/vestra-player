//! Keeping the audio device running through short pauses (Windows).
//!
//! A Realtek or Bluetooth output that goes idle during a pause of more than
//! a few seconds took 270–290 ms to start again on resume, and mpv held the
//! video frame for that long (Windows, 2026-11-11: libmpv and the mpv player
//! alike; `ao=null` smooth). PotPlayer keeps its audio session active while
//! paused and resumes smoothly; mpv's `audio-stream-silence` does the same
//! (plays silence while paused instead of stopping the device). Measured on
//! the laptop's speakers, 10 s pause: 267–333 ms → 21–34 ms longest frame
//! interval, 15–19 → 0–1 missing frames.
//!
//! mpv's manual warns: "This modifies certain subtle player behavior, like
//! A/V-sync and underrun handling. Enabling this option is strongly
//! discouraged." It is used anyway for the measured resume, and only for
//! `HOLD`: a running audio stream keeps Windows from sleeping, and a paused
//! or finished player must never do that (user ruling 2026-11-11). So:
//!
//! - the player starts with silence on (`audio-stream-silence`);
//! - a pause longer than `HOLD`, the end of the file (keep-open's pause) and
//!   no source release it: silence off, then `ao-reload` (mpv reads the
//!   option only when it opens the audio output), and the device stops;
//! - the next file's load or playback after a long pause or the end arms it
//!   again, with the same reload when an output is open: the device has to
//!   start again then anyway. Normal playback never reloads.
//!
//! The rearm is done by the command that starts the audio, before it is sent
//! to mpv (`starting`: `loadfile`, unpausing, a seek from the end that plays
//! on), never from the state push once audio is under way. A reload that
//! lands after mpv opened the new file's output but before its audio started
//! (output queue full, no data request pending) is never followed by a new
//! output: `reload_audio_output` does not wake the audio filter chain, and
//! `ao_process` asks for data only when woken. The file then stays on its
//! first frame at 0 s with no audio output (libmpv 0.41.0, 2026-12-06: 1–7 of
//! 8–10 opens with the reload in the state push's window, none with the
//! reload before `loadfile`).
//!
//! Windows only; elsewhere mpv's default (no silence) stays untouched.
#![forbid(unsafe_code)]

use std::time::{Duration, Instant};

/// How long a pause keeps the audio device running, and GPU rendering's
/// GPU busy (`gpu_warm`): one window for both (user ruling 2026-11-11;
/// 60 s before).
pub const HOLD: Duration = Duration::from_secs(180);

/// What the source is doing, as the state push sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Ready and playing.
    Playing,
    /// Ready and paused (not at the end).
    Paused,
    /// At the end (keep-open's pause), closed, failed or never opened.
    Stopped,
    /// Loading (rearmed before its `loadfile`, `AudioHold::starting`).
    Loading,
}

/// A change to apply to mpv (`apply`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Silence off and reload: the device stops.
    Release,
    /// Silence on and reload: the device keeps running through pauses again.
    Rearm,
}

/// The state machine (tested below); `enabled` only on Windows.
///
/// `observe` (the state push) only releases; `starting` (before mpv is
/// told to load or play) only rearms.
#[derive(Debug)]
pub struct AudioHold {
    enabled: bool,
    /// Silence is on (the device runs through a pause).
    held: bool,
    /// The current pause began then.
    paused_since: Option<Instant>,
}

impl AudioHold {
    /// `enabled`: the player's mpv was started with silence on.
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            held: enabled,
            paused_since: None,
        }
    }
    /// The player's mpv: Windows only.
    pub fn for_player() -> Self {
        Self::new(cfg!(windows))
    }
    /// The source is `state` at `now`: what to change, if anything.
    pub fn observe(&mut self, state: Source, now: Instant) -> Option<Change> {
        if !self.enabled {
            return None;
        }
        match state {
            // Never a reload here: the rearm came before the command
            // (`starting`), and audio may be starting now.
            Source::Loading | Source::Playing => {
                self.paused_since = None;
                None
            }
            Source::Paused => {
                let since = *self.paused_since.get_or_insert(now);
                self.release_if(now.saturating_duration_since(since) >= HOLD)
            }
            Source::Stopped => {
                self.paused_since = None;
                self.release_if(true)
            }
        }
    }
    /// mpv is about to be told to load a file or to play (unpause, a seek
    /// from the end that plays on): call before sending the command, and
    /// apply the change first, so the output it opens or starts already
    /// has silence on and no reload follows while its audio starts.
    pub fn starting(&mut self) -> Option<Change> {
        if !self.enabled {
            return None;
        }
        self.paused_since = None;
        (!std::mem::replace(&mut self.held, true)).then_some(Change::Rearm)
    }
    fn release_if(&mut self, due: bool) -> Option<Change> {
        (due && std::mem::replace(&mut self.held, false)).then_some(Change::Release)
    }
}

impl Default for AudioHold {
    fn default() -> Self {
        Self::for_player()
    }
}

/// Apply `change`, if any; a failure is logged (the player plays on).
pub fn follow(mpv: &rsmpv::Mpv, change: Option<Change>) {
    if let Some(change) = change
        && let Err(error) = apply(mpv, change)
    {
        diag!("playback: audio device {change:?}: {error}");
    }
}

/// Apply `change` to the player's mpv: the option, then a reload of the
/// audio output if one is open (mpv reads the option when it opens one).
pub fn apply(mpv: &rsmpv::Mpv, change: Change) -> Result<(), rsmpv::Error> {
    mpv.set_property("audio-stream-silence", change == Change::Rearm)?;
    if mpv.get_property::<String>("current-ao").is_ok() {
        mpv.command(&["ao-reload"])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    #[test]
    fn a_short_pause_keeps_the_device_running() {
        let t = Instant::now();
        let mut hold = AudioHold::new(true);
        assert_eq!(hold.observe(Source::Playing, t), None);
        assert_eq!(hold.observe(Source::Paused, t + S), None);
        assert_eq!(hold.observe(Source::Paused, t + S + HOLD - S), None);
        assert_eq!(
            hold.observe(Source::Playing, t + HOLD),
            None,
            "nothing to rearm"
        );
    }

    #[test]
    fn a_long_pause_releases_once_and_playback_rearms() {
        let t = Instant::now();
        let mut hold = AudioHold::new(true);
        assert_eq!(hold.observe(Source::Paused, t), None);
        assert_eq!(
            hold.observe(Source::Paused, t + HOLD),
            Some(Change::Release)
        );
        assert_eq!(hold.observe(Source::Paused, t + HOLD * 2), None, "once");
        // The resume command rearms before it unpauses; the state push
        // that then sees playback changes nothing.
        assert_eq!(hold.starting(), Some(Change::Rearm));
        assert_eq!(hold.observe(Source::Playing, t + HOLD * 3), None);
        // A new pause starts its own `HOLD`.
        assert_eq!(hold.observe(Source::Paused, t + HOLD * 4), None);
        assert_eq!(hold.observe(Source::Paused, t + HOLD * 5 - S), None);
        assert_eq!(
            hold.observe(Source::Paused, t + HOLD * 5),
            Some(Change::Release)
        );
    }

    #[test]
    fn the_end_of_the_file_releases_at_once_and_the_next_load_rearms() {
        let t = Instant::now();
        let mut hold = AudioHold::new(true);
        assert_eq!(hold.observe(Source::Playing, t), None);
        assert_eq!(hold.observe(Source::Stopped, t + S), Some(Change::Release));
        assert_eq!(hold.observe(Source::Stopped, t + S * 2), None);
        // The next file rearms before its `loadfile`; loading and playing
        // then change nothing (no reload while its audio starts).
        assert_eq!(hold.starting(), Some(Change::Rearm));
        assert_eq!(hold.observe(Source::Loading, t + S * 3), None);
        assert_eq!(hold.observe(Source::Playing, t + S * 4), None);
    }

    #[test]
    fn the_start_up_release_is_undone_by_the_first_load() {
        let t = Instant::now();
        let mut hold = AudioHold::new(true);
        // Nothing open yet.
        assert_eq!(hold.observe(Source::Stopped, t), Some(Change::Release));
        assert_eq!(hold.starting(), Some(Change::Rearm));
        assert_eq!(hold.observe(Source::Loading, t + S), None);
        assert_eq!(hold.observe(Source::Loading, t + S * 2), None);
        assert_eq!(hold.observe(Source::Playing, t + S * 3), None);
    }

    /// The freeze at the start of a file (2026-12-06): a reload from the
    /// state push while the new file's audio starts. The state push never
    /// rearms, however the load or the playback is seen.
    #[test]
    fn the_state_push_never_rearms() {
        let t = Instant::now();
        let mut hold = AudioHold::new(true);
        assert_eq!(hold.observe(Source::Stopped, t), Some(Change::Release));
        for (i, state) in [Source::Loading, Source::Playing, Source::Loading]
            .into_iter()
            .enumerate()
        {
            assert_eq!(hold.observe(state, t + S * (i as u32 + 1)), None);
        }
        // Still released: the next command that starts audio rearms.
        assert_eq!(hold.starting(), Some(Change::Rearm));
        assert_eq!(hold.starting(), None, "once");
    }

    #[test]
    fn starting_while_held_changes_nothing_and_restarts_the_pause() {
        let t = Instant::now();
        let mut hold = AudioHold::new(true);
        assert_eq!(hold.starting(), None);
        assert_eq!(hold.observe(Source::Paused, t), None);
        // A file opened paused during a pause: its pause starts now.
        assert_eq!(hold.starting(), None);
        assert_eq!(hold.observe(Source::Paused, t + HOLD - S), None);
        assert_eq!(hold.observe(Source::Paused, t + HOLD * 2 - S * 2), None);
        assert_eq!(
            hold.observe(Source::Paused, t + HOLD * 2 - S),
            Some(Change::Release)
        );
    }

    /// On a real mpv (`ao=null`): each change sets the option, without an
    /// audio output and with one open (a generated tone, paused); the reload
    /// of the open output succeeds.
    #[test]
    fn apply_sets_the_option_and_reloads_the_output() {
        let mpv = rsmpv::Mpv::builder()
            .unwrap()
            .set_property("vo", "null")
            .unwrap()
            .set_property("ao", "null")
            .unwrap()
            .set_property("audio-stream-silence", true)
            .unwrap()
            .build()
            .unwrap();
        let silence = || mpv.get_property::<bool>("audio-stream-silence").unwrap();
        apply(&mpv, Change::Release).unwrap();
        assert!(!silence());
        apply(&mpv, Change::Rearm).unwrap();
        assert!(silence());
        mpv.set_property("pause", true).unwrap();
        mpv.command(&["loadfile", "av://lavfi:sine=frequency=440"])
            .unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        while mpv.get_property::<String>("current-ao").is_err() {
            assert!(Instant::now() < until, "no audio output opened");
            std::thread::sleep(Duration::from_millis(20));
        }
        apply(&mpv, Change::Release).unwrap();
        assert!(!silence());
        apply(&mpv, Change::Rearm).unwrap();
        assert!(silence());
    }

    #[test]
    fn a_pause_cut_short_by_the_end_does_not_carry_its_time_over() {
        let t = Instant::now();
        let mut hold = AudioHold::new(true);
        assert_eq!(hold.observe(Source::Paused, t), None);
        assert_eq!(hold.observe(Source::Playing, t + S), None);
        // The earlier pause's start is forgotten.
        assert_eq!(hold.observe(Source::Paused, t + HOLD), None);
        assert_eq!(hold.observe(Source::Paused, t + HOLD + S), None);
    }

    #[test]
    fn without_silence_nothing_changes() {
        let t = Instant::now();
        let mut hold = AudioHold::new(false);
        for state in [
            Source::Playing,
            Source::Paused,
            Source::Stopped,
            Source::Playing,
        ] {
            assert_eq!(hold.observe(state, t + HOLD * 2), None);
            assert_eq!(hold.starting(), None);
        }
        assert_eq!(hold.observe(Source::Paused, t + HOLD * 4), None);
    }

    #[test]
    fn only_windows_players_hold_the_device() {
        assert_eq!(AudioHold::for_player().enabled, cfg!(windows));
    }
}

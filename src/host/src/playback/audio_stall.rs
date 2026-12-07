//! Playing on without sound when the system's audio engine stops (Windows).
//!
//! A shared-mode audio engine can stop consuming for every client on an
//! endpoint, without an error: the device clock stays put and no buffer
//! event comes, for seconds or (once, on the owner's Realtek/THX endpoint)
//! for hours (research note `audio-engine-stall.md`, 2026-12). mpv's WASAPI
//! thread then waits forever, and with `video-sync=audio` the picture waits
//! with it: `pause=no`, `core-idle=no`, an audio output open, `time-pos` and
//! `audio-pts` frozen. mpv reloads its output only on an error, so it never
//! recovers; neither does PotPlayer.
//!
//! So the state push watches the position while playback should be
//! advancing (`Reading::armed`): a source playing (not paused, seeking,
//! buffering, at or near the end), with an audio track, on a real audio
//! output (`current-ao` set and not `null`), and not within `GRACE` of a
//! load, of a command that starts audio (the audio hold's reloads come with
//! those, `audio_hold`), of a device change or of a gap in the push itself
//! (the system slept or the thread stood still). Neither `time-pos` nor
//! `audio-pts` moving for `THRESHOLD` while armed is a stall:
//!
//! 1. the first one in a file reopens our audio output (`ao-reload`) and
//!    watches again after `GRACE` (a reopened output may start slowly); a
//!    stall that clears by itself (seen for up to ~6 s) costs that one
//!    reopen. Only forward progress of `time-pos` or `audio-pts` ends it
//!    (`audio-pts` is unavailable for a moment after a reload);
//! 2. a stall after it (still, or again later in the same file) plays on
//!    without sound: mpv's output becomes `null`, which paces the picture on
//!    the system clock;
//! 3. the next file's load, and a change of audio device, restore the
//!    output (and the one reopen); a stall then starts again at 1.
//!
//! Not the player hangs with their own fixes: bug B (`seeking=yes`, no
//! output, #525) and an output lost at the end of a file are never armed (no
//! output, near the end). No exclusive-mode reset (it kicks every other
//! application off the endpoint). Each step is written to host.log (`note`,
//! through `logged!`); only step 2 is shown: one OSD line of the player's
//! when the output is silenced (`Sources::watch_audio`, `Event::AudioSilenced`;
//! owner decision 2026-12-07), none for the reopen or the restore.
#![forbid(unsafe_code)]

use std::time::{Duration, Instant, SystemTime};

/// No progress for this long while armed is a stall (3–5 s in the research
/// note: a slow start ends well within it, the engine's short stalls of up
/// to ~6 s may reach it, and cost one reopen).
pub const THRESHOLD: Duration = Duration::from_secs(4);
/// Not armed for this long after a load, a command that starts audio, a
/// device change or a gap in the push (their audio may start slowly).
pub const GRACE: Duration = Duration::from_secs(3);
/// A push this much later than the one before: the system slept or the
/// thread stood still; treated as a resume (`GRACE`).
pub const GAP: Duration = Duration::from_secs(2);
/// Within this of the duration the end is near: not armed (an output lost
/// at the end is a player hang, and the end itself stops the position).
pub const NEAR_END: f64 = 0.5;
/// The fallback output: plays on the system clock, makes no sound.
pub const SILENT_AO: &str = "null";

/// What the state push read of mpv while the source plays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    /// The source is playing (`audio_hold::Source::Playing`), not a
    /// generated stream.
    pub playing: bool,
    pub seeking: bool,
    pub paused_for_cache: bool,
    pub core_idle: bool,
    pub eof_reached: bool,
    /// The demuxer still reads and has little ahead: waiting for data, not
    /// for the output (`demuxer-cache-idle` no, under a second buffered).
    pub starving: bool,
    /// The file plays an audio track (`current-tracks/audio`).
    pub audio_track: bool,
    /// `current-ao`, `None` while no output is open.
    pub current_ao: Option<String>,
    pub time_pos: Option<f64>,
    pub audio_pts: Option<f64>,
    pub duration: Option<f64>,
}

impl Reading {
    /// Read from mpv; `playing` as the state push sees the source. Nothing
    /// else is read when it is not playing.
    pub fn read(mpv: &rsmpv::Mpv, playing: bool) -> Self {
        if !playing {
            return Self::default();
        }
        let flag = |name: &str| mpv.get_property::<bool>(name).ok();
        let number = |name: &str| mpv.get_property::<f64>(name).ok();
        Self {
            playing,
            seeking: flag("seeking").unwrap_or(false),
            paused_for_cache: flag("paused-for-cache").unwrap_or(false),
            core_idle: flag("core-idle").unwrap_or(false),
            eof_reached: flag("eof-reached").unwrap_or(false),
            starving: flag("demuxer-cache-idle") == Some(false)
                && number("demuxer-cache-duration").unwrap_or(0.) < 1.,
            audio_track: mpv.get_property::<i64>("current-tracks/audio/id").is_ok(),
            current_ao: mpv
                .get_property::<String>("current-ao")
                .ok()
                .filter(|ao| !ao.is_empty()),
            time_pos: number("time-pos"),
            audio_pts: number("audio-pts"),
            duration: number("duration"),
        }
    }
    /// Playback should be advancing on a real audio output.
    fn armed(&self, null_is_real: bool) -> bool {
        let near_end = matches!(
            (self.time_pos, self.duration),
            (Some(position), Some(duration)) if duration > 0. && position >= duration - NEAR_END
        );
        self.playing
            && !self.seeking
            && !self.paused_for_cache
            && !self.core_idle
            && !self.eof_reached
            && !self.starving
            && self.audio_track
            && self
                .current_ao
                .as_deref()
                .is_some_and(|ao| null_is_real || ao != SILENT_AO)
            && self.time_pos.is_some()
            && !near_end
    }
    fn position(&self) -> Position {
        (self.time_pos, self.audio_pts)
    }
}

/// `time-pos` and `audio-pts`, as read.
type Position = (Option<f64>, Option<f64>);

/// Where the detector stands for the current file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    /// Our audio output as configured.
    Normal,
    /// A stall was seen and the output reopened; watching again.
    Reopened,
    /// Still stalled after the reopen: playing without sound (`SILENT_AO`)
    /// until the next file or a device change.
    Silent,
}

/// A change to apply to mpv (`follow`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// `ao-reload`: reopen our audio output.
    Reopen,
    /// The output becomes `SILENT_AO`; the one in use is remembered.
    Silence,
    /// Back to the remembered output.
    Restore,
}

/// The state machine (tested below); `enabled` only on Windows.
#[derive(Debug)]
pub struct AudioStall {
    enabled: bool,
    /// Tests: mpv's `null` output stands for a real one (`ao-null-speed=0`
    /// is how a test stalls an output).
    null_is_real: bool,
    output: Output,
    /// The one reopen of this file was used.
    reopened: bool,
    /// Not armed before then.
    grace_until: Option<Instant>,
    /// The previous push (monotonic and wall clock), for `GAP`.
    last_push: Option<(Instant, SystemTime)>,
    /// The position last seen moving, and since when it has not.
    still: Option<(Position, Instant)>,
    /// The output `Silence` replaced (`ao`), for `Restore`.
    restore_to: Option<String>,
}

impl AudioStall {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            null_is_real: false,
            output: Output::Normal,
            reopened: false,
            grace_until: None,
            last_push: None,
            still: None,
            restore_to: None,
        }
    }
    /// The player: Windows only (the stall is a WASAPI engine's).
    pub fn for_player() -> Self {
        Self::new(cfg!(windows))
    }
    /// A test's stalled output is `ao=null` with `ao-null-speed=0`.
    #[cfg(test)]
    pub fn with_null_as_real(mut self) -> Self {
        self.null_is_real = true;
        self
    }
    pub fn output(&self) -> Output {
        self.output
    }
    /// The state push at `now` (`wall`: the system clock then) read
    /// `reading`: what to change, if anything.
    pub fn observe(&mut self, reading: &Reading, now: Instant, wall: SystemTime) -> Option<Action> {
        if !self.enabled {
            return None;
        }
        // A gap in the pushes, on either clock: a resume from sleep (the
        // monotonic clock may not count the sleep) or a stalled thread.
        if let Some((last, last_wall)) = self.last_push.replace((now, wall))
            && (now.saturating_duration_since(last) >= GAP
                || wall.duration_since(last_wall).unwrap_or_default() >= GAP)
        {
            self.grace(now, "a gap in the state push (resume from sleep?)");
        }
        let in_grace = self.grace_until.is_some_and(|until| now < until);
        if self.output == Output::Silent || in_grace || !reading.armed(self.null_is_real) {
            self.still = None;
            return None;
        }
        let position = reading.position();
        let Some((seen, since)) = self.still else {
            self.still = Some((position, now));
            return None;
        };
        match progress(seen, position) {
            // Only forward progress ends a stall: a value that became
            // unavailable (`audio-pts` right after a reload) is not.
            Progress::Forward => {
                if self.output == Output::Reopened {
                    note(format_args!(
                        "playback: audio stall: playing again after the reopen"
                    ));
                    self.output = Output::Normal;
                }
                self.still = Some((position, now));
                return None;
            }
            // Moved back without a seek seen (a loop's wrap): counted anew.
            Progress::Back => {
                self.still = Some((position, now));
                return None;
            }
            Progress::None if now.saturating_duration_since(since) < THRESHOLD => return None,
            Progress::None => {}
        }
        let seen = format!(
            "time-pos {:?}, audio-pts {:?}, ao {:?}, no progress for {:.1} s while playing",
            reading.time_pos,
            reading.audio_pts,
            reading.current_ao.as_deref().unwrap_or(""),
            THRESHOLD.as_secs_f64()
        );
        self.still = None;
        if self.reopened {
            note(format_args!(
                "playback: audio stall: {seen} after a reopen; playing on without sound (ao={SILENT_AO}) until the next file or a device change"
            ));
            self.output = Output::Silent;
            Some(Action::Silence)
        } else {
            note(format_args!(
                "playback: audio stall: {seen}; reopening the audio output (ao-reload)"
            ));
            self.reopened = true;
            self.output = Output::Reopened;
            // The reopened output may take a while to start (Bluetooth):
            // counted again only after `GRACE`.
            self.grace_until = Some(now + GRACE);
            Some(Action::Reopen)
        }
    }
    /// mpv is about to be told to start audio (unpause, a seek from the
    /// end; the audio hold may reload with it): not armed for `GRACE`.
    pub fn starting(&mut self, now: Instant) {
        if self.enabled {
            self.grace(now, "");
        }
    }
    /// A file is about to load: the output comes back if it was silenced,
    /// and the file gets its own reopen.
    pub fn loading(&mut self, now: Instant) -> Option<Action> {
        self.probe_again(now, "the next file")
    }
    /// The audio device changed: as for a new file.
    pub fn device_changed(&mut self, now: Instant) -> Option<Action> {
        self.probe_again(now, "a device change")
    }
    fn probe_again(&mut self, now: Instant, why: &str) -> Option<Action> {
        if !self.enabled {
            return None;
        }
        self.grace(now, "");
        self.reopened = false;
        let output = std::mem::replace(&mut self.output, Output::Normal);
        (output == Output::Silent).then(|| {
            note(format_args!(
                "playback: audio stall: restoring the audio output for {why}"
            ));
            Action::Restore
        })
    }
    fn grace(&mut self, now: Instant, why: &str) {
        if !why.is_empty() && self.still.is_some() {
            note(format_args!(
                "playback: audio stall: watching again after {why}"
            ));
        }
        self.grace_until = Some(now + GRACE);
        self.still = None;
    }
}

/// How the position moved since `seen`.
#[derive(Debug, PartialEq, Eq)]
enum Progress {
    /// `time-pos` or `audio-pts` advanced past what was seen.
    Forward,
    /// `time-pos` went back.
    Back,
    /// Neither advanced (unchanged or unavailable).
    None,
}

fn progress(seen: Position, now: Position) -> Progress {
    let ahead =
        |seen: Option<f64>, now: Option<f64>| matches!((seen, now), (Some(a), Some(b)) if b > a);
    if ahead(seen.0, now.0) || ahead(seen.1, now.1) {
        Progress::Forward
    } else if ahead(now.0, seen.0) {
        Progress::Back
    } else {
        Progress::None
    }
}

/// Every step goes to host.log (`logged!`), release builds included.
fn note(args: std::fmt::Arguments<'_>) {
    logged!("{args}");
    #[cfg(test)]
    tests::NOTES.with(|notes| notes.borrow_mut().push(args.to_string()));
}

impl Default for AudioStall {
    fn default() -> Self {
        Self::for_player()
    }
}

/// Apply `action`, if any; a failure is logged (the player plays on).
pub fn follow(mpv: &rsmpv::Mpv, stall: &mut AudioStall, action: Option<Action>) {
    if let Some(action) = action
        && let Err(error) = apply(mpv, stall, &action)
    {
        note(format_args!("playback: audio stall {action:?}: {error}"));
    }
}

/// Apply `action` to the player's mpv.
fn apply(mpv: &rsmpv::Mpv, stall: &mut AudioStall, action: &Action) -> Result<(), rsmpv::Error> {
    match action {
        Action::Reopen => mpv.command(&["ao-reload"]),
        Action::Silence => {
            let ao = mpv.get_property::<String>("ao").unwrap_or_default();
            stall.restore_to.get_or_insert(ao);
            set_output(mpv, SILENT_AO)
        }
        Action::Restore => {
            let ao = stall.restore_to.take().unwrap_or_default();
            set_output(mpv, &ao)
        }
    }
}

/// `ao` becomes `driver`, and an open output reopens with it. A changed
/// `ao` reopens the output by itself (libmpv 0.41.0, 2026-12-07: also out
/// of an output that stopped consuming with its queue full, and playback
/// went on); an unchanged one does not, so it is reloaded here.
fn set_output(mpv: &rsmpv::Mpv, driver: &str) -> Result<(), rsmpv::Error> {
    if mpv.get_property::<String>("ao").ok().as_deref() != Some(driver) {
        return mpv.set_property("ao", driver);
    }
    if mpv.get_property::<String>("current-ao").is_ok() {
        mpv.command(&["ao-reload"])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        /// What `note` sent to the host log on this test's thread.
        pub(super) static NOTES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    const S: Duration = Duration::from_secs(1);
    const TICK: Duration = Duration::from_millis(100);

    fn playing(position: f64) -> Reading {
        Reading {
            playing: true,
            audio_track: true,
            current_ao: Some("wasapi".into()),
            time_pos: Some(position),
            audio_pts: Some(position),
            duration: Some(600.),
            ..Default::default()
        }
    }

    /// An injected clock: `run` pushes every 100 ms from `from` for
    /// `length`, `reading(t)` at each, and returns the actions with their
    /// offsets.
    struct Clock {
        start: Instant,
        wall: SystemTime,
    }
    impl Clock {
        fn new() -> Self {
            Self {
                start: Instant::now(),
                wall: SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000),
            }
        }
        fn at(&self, offset: Duration) -> (Instant, SystemTime) {
            (self.start + offset, self.wall + offset)
        }
        fn run(
            &self,
            stall: &mut AudioStall,
            from: Duration,
            length: Duration,
            reading: impl Fn(Duration) -> Reading,
        ) -> Vec<(Duration, Action)> {
            let mut actions = Vec::new();
            let mut t = from;
            while t < from + length {
                let (now, wall) = self.at(t);
                if let Some(action) = stall.observe(&reading(t), now, wall) {
                    actions.push((t, action));
                }
                t += TICK;
            }
            actions
        }
    }

    fn advancing(t: Duration) -> Reading {
        playing(t.as_secs_f64())
    }
    fn frozen(_: Duration) -> Reading {
        playing(12.5)
    }

    #[test]
    fn playback_that_advances_never_fires() {
        let clock = Clock::new();
        let mut stall = AudioStall::new(true);
        assert!(clock.run(&mut stall, S, S * 60, advancing).is_empty());
        // A slow start (still at 0 for under the threshold) is not a stall.
        let mut stall = AudioStall::new(true);
        let slow = |t: Duration| playing((t.as_secs_f64() - 3.5).max(0.));
        assert!(
            clock
                .run(&mut stall, Duration::ZERO, S * 30, slow)
                .is_empty()
        );
    }

    #[test]
    fn a_stall_reopens_once_then_plays_on_without_sound() {
        let clock = Clock::new();
        let mut stall = AudioStall::new(true);
        clock.run(&mut stall, Duration::ZERO, S * 10, advancing);
        let actions = clock.run(&mut stall, S * 10, S * 30, frozen);
        // First seen still at 10 s: the reopen at 14 s, then `GRACE` and 4 s
        // more the fallback; nothing after it.
        assert_eq!(
            actions,
            [(S * 14, Action::Reopen), (S * 21, Action::Silence)]
        );
        assert_eq!(stall.output(), Output::Silent);
    }

    #[test]
    fn the_threshold_is_between_three_and_five_seconds() {
        assert!(THRESHOLD >= S * 3 && THRESHOLD <= S * 5);
        let clock = Clock::new();
        let mut stall = AudioStall::new(true);
        clock.run(&mut stall, Duration::ZERO, S * 10, advancing);
        // Still for just under the threshold, then moving: nothing.
        let actions = clock.run(&mut stall, S * 10, S * 20, |t| {
            if t < S * 10 + THRESHOLD - TICK {
                playing(10.)
            } else {
                advancing(t)
            }
        });
        assert!(actions.is_empty(), "{actions:?}");
    }

    #[test]
    fn a_stall_that_clears_after_the_reopen_keeps_the_sound() {
        let clock = Clock::new();
        let mut stall = AudioStall::new(true);
        let actions = clock.run(&mut stall, Duration::ZERO, S * 20, |t| {
            if t < S * 6 { playing(5.) } else { advancing(t) }
        });
        assert_eq!(actions, [(S * 4, Action::Reopen)]);
        assert_eq!(stall.output(), Output::Normal);
        // The file's one reopen is spent: the next stall in it goes
        // straight to the fallback.
        let actions = clock.run(&mut stall, S * 20, S * 10, frozen);
        assert_eq!(actions, [(S * 24, Action::Silence)]);
    }

    #[test]
    fn the_next_file_and_a_device_change_restore_the_output_and_the_reopen() {
        for change in [AudioStall::loading, AudioStall::device_changed] {
            let clock = Clock::new();
            let mut stall = AudioStall::new(true);
            clock.run(&mut stall, Duration::ZERO, S * 12, frozen);
            assert_eq!(stall.output(), Output::Silent);
            assert_eq!(
                change(&mut stall, clock.at(S * 12).0),
                Some(Action::Restore)
            );
            assert_eq!(stall.output(), Output::Normal);
            assert_eq!(change(&mut stall, clock.at(S * 12).0), None, "once");
            // Its own grace, then a stall starts again at the reopen.
            let actions = clock.run(&mut stall, S * 12, S * 20, frozen);
            assert_eq!(
                actions,
                [(S * 19, Action::Reopen), (S * 26, Action::Silence)]
            );
        }
    }

    #[test]
    fn a_load_while_not_silent_restores_nothing_but_gives_back_the_reopen() {
        let clock = Clock::new();
        let mut stall = AudioStall::new(true);
        clock.run(&mut stall, Duration::ZERO, S * 5, frozen);
        assert_eq!(stall.output(), Output::Reopened);
        assert_eq!(stall.loading(clock.at(S * 5).0), None);
        let actions = clock.run(&mut stall, S * 5, S * 10, frozen);
        assert_eq!(actions, [(S * 12, Action::Reopen)]);
    }

    #[test]
    fn not_armed_unless_playback_should_advance() {
        let not_armed: [fn(&mut Reading); 13] = [
            |r| r.playing = false,
            |r| r.seeking = true,
            |r| r.paused_for_cache = true,
            |r| r.core_idle = true,
            |r| r.eof_reached = true,
            |r| r.starving = true,
            |r| r.audio_track = false,
            // No output (bug B, an output lost at the end).
            |r| r.current_ao = None,
            |r| r.current_ao = Some(SILENT_AO.into()),
            |r| r.time_pos = None,
            // Near the end (an output lost there is a player hang).
            |r| r.time_pos = Some(599.6),
            |r| r.time_pos = Some(600.),
            |r| r.time_pos = Some(601.),
        ];
        for (i, change) in not_armed.iter().enumerate() {
            let clock = Clock::new();
            let mut stall = AudioStall::new(true);
            let actions = clock.run(&mut stall, Duration::ZERO, S * 30, |_| {
                let mut reading = playing(12.5);
                change(&mut reading);
                reading
            });
            assert!(actions.is_empty(), "case {i}: {actions:?}");
        }
        // Without a duration (a stream), only the rest counts.
        let clock = Clock::new();
        let mut stall = AudioStall::new(true);
        let actions = clock.run(&mut stall, Duration::ZERO, S * 5, |_| Reading {
            duration: None,
            ..playing(12.5)
        });
        assert_eq!(actions, [(S * 4, Action::Reopen)]);
    }

    #[test]
    fn a_disarmed_moment_restarts_the_count() {
        let clock = Clock::new();
        let mut stall = AudioStall::new(true);
        let actions = clock.run(&mut stall, Duration::ZERO, S * 12, |t| {
            let mut reading = playing(12.5);
            // A brief pause every 3 s.
            reading.playing = t.as_millis() % 3000 >= 100;
            reading
        });
        assert!(actions.is_empty(), "{actions:?}");
    }

    #[test]
    fn commands_that_start_audio_give_it_a_grace() {
        let clock = Clock::new();
        let mut stall = AudioStall::new(true);
        clock.run(&mut stall, Duration::ZERO, S * 3, frozen);
        // An unpause or a seek from the end (with the hold's reload).
        stall.starting(clock.at(S * 3).0);
        // Grace until 6 s, still from 6 s, reopen at 10 s.
        let actions = clock.run(&mut stall, S * 3, S * 10, frozen);
        assert_eq!(actions, [(S * 10, Action::Reopen)]);
        let clock = Clock::new();
        let mut stall = AudioStall::new(true);
        stall.starting(clock.at(Duration::ZERO).0);
        let actions = clock.run(&mut stall, Duration::ZERO, S * 8, frozen);
        assert_eq!(actions, [(S * 7, Action::Reopen)]);
    }

    #[test]
    fn a_gap_in_the_pushes_is_a_resume_on_either_clock() {
        // Monotonic clock and wall clock both jump (sleep counted).
        let clock = Clock::new();
        let mut stall = AudioStall::new(true);
        clock.run(&mut stall, Duration::ZERO, S * 3, frozen);
        let actions = clock.run(&mut stall, S * 60, S * 8, frozen);
        assert_eq!(actions, [(S * 67, Action::Reopen)]);
        // Only the wall clock jumps (the monotonic clock skipped the sleep).
        let mut stall = AudioStall::new(true);
        let start = Instant::now();
        let wall = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let mut actions = Vec::new();
        for i in 0..120u32 {
            let slept = if i >= 30 { S * 3600 } else { Duration::ZERO };
            let t = TICK * i;
            if let Some(action) = stall.observe(&frozen(t), start + t, wall + t + slept) {
                actions.push((t, action));
            }
        }
        // Still from 0 s, a resume at 3 s: grace to 6 s, still from 6 s,
        // the reopen at 10 s (not at 4 s).
        assert_eq!(actions, [(S * 10, Action::Reopen)]);
    }

    #[test]
    fn a_stalled_push_thread_is_not_a_stall() {
        // The position did not move because nothing was read for 10 s.
        let clock = Clock::new();
        let mut stall = AudioStall::new(true);
        clock.run(&mut stall, Duration::ZERO, S * 2, advancing);
        let actions = clock.run(&mut stall, S * 12, S * 2, |_| playing(1.9));
        assert!(actions.is_empty(), "{actions:?}");
    }

    #[test]
    fn audio_pts_alone_moving_is_progress() {
        let clock = Clock::new();
        let mut stall = AudioStall::new(true);
        let actions = clock.run(&mut stall, Duration::ZERO, S * 20, |t| Reading {
            audio_pts: Some(t.as_secs_f64()),
            ..playing(3.)
        });
        assert!(actions.is_empty(), "{actions:?}");
    }

    #[test]
    fn disabled_does_nothing() {
        let clock = Clock::new();
        let mut stall = AudioStall::new(false);
        assert!(
            clock
                .run(&mut stall, Duration::ZERO, S * 30, frozen)
                .is_empty()
        );
        assert_eq!(stall.loading(clock.at(S * 30).0), None);
        assert_eq!(stall.output(), Output::Normal);
    }

    #[test]
    fn a_null_output_is_never_watched_outside_tests() {
        let clock = Clock::new();
        let mut stall = AudioStall::new(true);
        let actions = clock.run(&mut stall, Duration::ZERO, S * 10, |_| Reading {
            current_ao: Some(SILENT_AO.into()),
            ..playing(1.)
        });
        assert!(actions.is_empty());
        let mut stall = AudioStall::new(true).with_null_as_real();
        let actions = clock.run(&mut stall, Duration::ZERO, S * 5, |_| Reading {
            current_ao: Some(SILENT_AO.into()),
            ..playing(1.)
        });
        assert_eq!(actions, [(S * 4, Action::Reopen)]);
    }

    /// After the detector's own `ao-reload`, `audio-pts` is unavailable for
    /// a while: that is not progress, the output stays `Reopened`.
    #[test]
    fn an_unavailable_value_after_the_reopen_is_not_recovery() {
        let clock = Clock::new();
        let mut stall = AudioStall::new(true);
        let actions = clock.run(&mut stall, Duration::ZERO, S * 12, |t| {
            let mut reading = playing(12.5);
            if t >= S * 4 {
                reading.audio_pts = None;
            }
            reading
        });
        assert_eq!(
            actions,
            [(S * 4, Action::Reopen), (S * 11, Action::Silence)]
        );
        let clock = Clock::new();
        let mut stall = AudioStall::new(true);
        clock.run(&mut stall, Duration::ZERO, S * 4 + TICK, frozen);
        assert_eq!(stall.output(), Output::Reopened);
        clock.run(&mut stall, S * 4 + TICK, S * 6, |_| Reading {
            audio_pts: None,
            ..playing(12.5)
        });
        assert_eq!(stall.output(), Output::Reopened, "still stalled");
        // Moving forward again is.
        clock.run(&mut stall, S * 10, S, |t| playing(12.5 + t.as_secs_f64()));
        assert_eq!(stall.output(), Output::Normal);
    }

    /// An output that takes a few seconds to start again after the reopen
    /// (Bluetooth) is not silenced.
    #[test]
    fn the_reopen_gets_a_grace_for_a_slow_restart() {
        let clock = Clock::new();
        let mut stall = AudioStall::new(true);
        let actions = clock.run(&mut stall, Duration::ZERO, S * 30, |t| {
            if t < S * 9 {
                playing(12.5)
            } else {
                playing(12.5 + (t - S * 9).as_secs_f64())
            }
        });
        // Reopened at 4 s, silent at 7 s without the grace; restarted at 9 s.
        assert_eq!(actions, [(S * 4, Action::Reopen)]);
        assert_eq!(stall.output(), Output::Normal);
    }

    /// Each step reaches the host log (`note` → `logged!`), and nothing in
    /// the module writes to stderr alone.
    #[test]
    fn every_step_goes_to_the_host_log() {
        NOTES.with(|notes| notes.borrow_mut().clear());
        let clock = Clock::new();
        let mut stall = AudioStall::new(true);
        clock.run(&mut stall, Duration::ZERO, S * 12, frozen);
        stall.loading(clock.at(S * 12).0);
        let notes = NOTES.with(|notes| notes.take());
        let steps = [
            "reopening the audio output",
            "playing on without sound",
            "restoring the audio output for the next file",
        ];
        assert_eq!(notes.len(), steps.len(), "{notes:?}");
        for (note, step) in notes.iter().zip(steps) {
            assert!(
                note.starts_with("playback: audio stall: ") && note.contains(step),
                "{note}"
            );
        }
        let source = include_str!("audio_stall.rs");
        let code = &source[..source.find("#[cfg(test)]\nmod tests").unwrap()];
        assert!(
            !code.contains(concat!("diag", "!(")),
            "diag! is stderr only"
        );
        assert_eq!(code.matches(concat!("logged", "!(")).count(), 1);
    }

    #[test]
    fn only_windows_players_watch() {
        assert_eq!(AudioStall::for_player().enabled, cfg!(windows));
    }
}

/// `set_output` on a real mpv whose output stopped consuming (`ao=null`
/// with `ao-null-speed=0`, its queue full): another driver reopens it and
/// playback goes on; the same driver reloads it. Silent: `pcm` writes to
/// the null device, `null` plays nothing.
#[cfg(test)]
mod output_tests {
    use super::set_output;
    use std::time::{Duration, Instant};

    fn wait(what: &str, done: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < end, "timed out: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_new_driver_reopens_a_stalled_output_and_playback_goes_on() {
        let sink = if cfg!(windows) { "NUL" } else { "/dev/null" };
        let mpv = rsmpv::Mpv::builder()
            .unwrap()
            .set_property("vo", "null")
            .unwrap()
            .set_property("ao", "null")
            .unwrap()
            .set_property("ao-null-speed", 0.0)
            .unwrap()
            .set_property("ao-pcm-file", sink)
            .unwrap()
            .build()
            .unwrap();
        let position = || mpv.get_property::<f64>("time-pos").unwrap_or(-1.);
        let ao = || mpv.get_property::<String>("current-ao").ok();
        mpv.command(&["loadfile", "av://lavfi:sine=frequency=440"])
            .unwrap();
        wait("an output", || ao().is_some());
        std::thread::sleep(Duration::from_millis(500));
        let stood = position();
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(position(), stood, "the output consumes nothing");
        // Another driver: the output reopens with it, playback goes on.
        set_output(&mpv, "pcm").unwrap();
        assert_eq!(mpv.get_property::<String>("ao").unwrap(), "pcm");
        wait("pcm plays", || {
            ao().as_deref() == Some("pcm") && position() > stood + 1.
        });
        // Back to `null`, now at the system clock's speed.
        mpv.set_property("ao-null-speed", 1.0).unwrap();
        set_output(&mpv, "null").unwrap();
        wait("null", || ao().as_deref() == Some("null"));
        let moved = position();
        wait("null plays", || position() > moved + 0.5);
        // The same driver: reloaded, and plays on.
        set_output(&mpv, "null").unwrap();
        let moved = position();
        wait("null plays after the reload", || {
            ao().as_deref() == Some("null") && position() > moved + 0.5
        });
    }
}

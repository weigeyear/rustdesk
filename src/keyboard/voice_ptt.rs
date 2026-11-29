//! Push-to-talk voice input.
//!
//! While Ctrl+Win is held (and `voice-input-ptt` is on), the local microphone is streamed to the
//! peer through the existing voice call. The key events themselves are still forwarded to the
//! peer untouched, so the peer's own Ctrl+Win voice-input shortcut fires there while the audio
//! arrives on its (virtual) microphone.

use hbb_common::config::LocalConfig;
use rdev::{EventType, Key};
use std::sync::Mutex;

#[derive(Debug, PartialEq, Eq)]
pub enum Transition {
    Start,
    Stop,
}

#[derive(Debug)]
struct Chord {
    ctrl_l: bool,
    ctrl_r: bool,
    meta_l: bool,
    meta_r: bool,
    /// The completed chord was already looked at (so auto-repeat presses do nothing).
    handled: bool,
    /// A `Start` was emitted and its `Stop` is still owed.
    fired: bool,
}

impl Chord {
    const fn new() -> Self {
        Self {
            ctrl_l: false,
            ctrl_r: false,
            meta_l: false,
            meta_r: false,
            handled: false,
            fired: false,
        }
    }

    fn held(&self) -> bool {
        (self.ctrl_l || self.ctrl_r) && (self.meta_l || self.meta_r)
    }

    /// `enabled` is only evaluated when the chord has just been completed.
    fn update(
        &mut self,
        event_type: &EventType,
        enabled: impl FnOnce() -> bool,
    ) -> Option<Transition> {
        let (key, down) = match event_type {
            EventType::KeyPress(k) => (*k, true),
            EventType::KeyRelease(k) => (*k, false),
            _ => return None,
        };
        match key {
            Key::ControlLeft => self.ctrl_l = down,
            Key::ControlRight => self.ctrl_r = down,
            Key::MetaLeft => self.meta_l = down,
            Key::MetaRight => self.meta_r = down,
            _ => return None,
        }
        if self.held() {
            if !self.handled {
                self.handled = true;
                if enabled() {
                    self.fired = true;
                    return Some(Transition::Start);
                }
            }
        } else {
            self.handled = false;
            if self.fired {
                self.fired = false;
                return Some(Transition::Stop);
            }
        }
        None
    }
}

static CHORD: Mutex<Chord> = Mutex::new(Chord::new());

fn is_enabled() -> bool {
    LocalConfig::get_option(base::config::keys::OPTION_VOICE_INPUT_PTT) == "Y"
}

fn is_chord_key(event_type: &EventType) -> bool {
    match event_type {
        EventType::KeyPress(k) | EventType::KeyRelease(k) => matches!(
            k,
            Key::ControlLeft | Key::ControlRight | Key::MetaLeft | Key::MetaRight
        ),
        _ => false,
    }
}

/// Feed every keyboard event through here. `start` / `stop` are called (outside the lock) when
/// the chord is pressed / released.
pub fn on_event(event_type: &EventType, start: impl FnOnce(), stop: impl FnOnce()) {
    if !is_chord_key(event_type) {
        return;
    }
    let transition = {
        let mut chord = CHORD.lock().unwrap_or_else(|e| e.into_inner());
        chord.update(event_type, is_enabled)
    };
    match transition {
        Some(Transition::Start) => start(),
        Some(Transition::Stop) => stop(),
        None => {}
    }
}

/// Forget all key state (focus lost, session closed). Calls `stop` if a talk was in progress.
pub fn reset(stop: impl FnOnce()) {
    let was_talking = {
        let mut chord = CHORD.lock().unwrap_or_else(|e| e.into_inner());
        let fired = chord.fired;
        *chord = Chord::new();
        fired
    };
    if was_talking {
        stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(c: &mut Chord, k: Key, enabled: bool) -> Option<Transition> {
        c.update(&EventType::KeyPress(k), || enabled)
    }
    fn release(c: &mut Chord, k: Key, enabled: bool) -> Option<Transition> {
        c.update(&EventType::KeyRelease(k), || enabled)
    }

    #[test]
    fn start_on_chord_stop_on_first_release() {
        let mut c = Chord::new();
        assert_eq!(press(&mut c, Key::ControlLeft, true), None);
        assert_eq!(press(&mut c, Key::MetaLeft, true), Some(Transition::Start));
        // auto repeat
        assert_eq!(press(&mut c, Key::MetaLeft, true), None);
        assert_eq!(press(&mut c, Key::ControlLeft, true), None);
        assert_eq!(release(&mut c, Key::MetaLeft, true), Some(Transition::Stop));
        assert_eq!(release(&mut c, Key::ControlLeft, true), None);
    }

    #[test]
    fn right_keys_count_and_order_does_not_matter() {
        let mut c = Chord::new();
        assert_eq!(press(&mut c, Key::MetaRight, true), None);
        assert_eq!(
            press(&mut c, Key::ControlRight, true),
            Some(Transition::Start)
        );
        assert_eq!(
            release(&mut c, Key::ControlRight, true),
            Some(Transition::Stop)
        );
    }

    #[test]
    fn disabled_never_fires_and_checks_once() {
        let mut c = Chord::new();
        press(&mut c, Key::ControlLeft, false);
        assert_eq!(press(&mut c, Key::MetaLeft, false), None);
        let mut asked = false;
        let t = c.update(&EventType::KeyPress(Key::MetaLeft), || {
            asked = true;
            true
        });
        assert_eq!(t, None);
        assert!(!asked, "enabled() must not be re-evaluated while held");
        assert_eq!(release(&mut c, Key::MetaLeft, false), None);
    }

    #[test]
    fn turning_off_mid_hold_still_stops() {
        let mut c = Chord::new();
        press(&mut c, Key::ControlLeft, true);
        assert_eq!(press(&mut c, Key::MetaLeft, true), Some(Transition::Start));
        assert_eq!(release(&mut c, Key::MetaLeft, false), Some(Transition::Stop));
    }

    #[test]
    fn can_talk_again_after_release() {
        let mut c = Chord::new();
        press(&mut c, Key::ControlLeft, true);
        assert_eq!(press(&mut c, Key::MetaLeft, true), Some(Transition::Start));
        release(&mut c, Key::MetaLeft, true);
        assert_eq!(press(&mut c, Key::MetaLeft, true), Some(Transition::Start));
    }

    #[test]
    fn other_keys_are_ignored() {
        let mut c = Chord::new();
        assert_eq!(press(&mut c, Key::KeyA, true), None);
        assert_eq!(release(&mut c, Key::KeyA, true), None);
    }
}

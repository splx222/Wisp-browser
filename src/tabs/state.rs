//! The tab state machine. Pure logic: no windows, no WebView2, so it can be tested on its own.

/// What a tab is doing. `label` gives the only names the user ever sees.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// The visible tab.
    Live,
    /// Hidden but running: playing audio, "Keep alive", downloading and so on.
    WarmAudio,
    /// Just left. The controller is kept, suspended.
    Warm,
    /// No controller at all.
    Ghost,
    /// Visible, snapshot shown, page loading underneath.
    Reviving,
    /// A ghost whose renderer died.
    Crashed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Input {
    /// Another tab was selected. `exempt`: must keep running. `keep`: how long to stay paused.
    Leave { exempt: bool, keep: Keep },
    /// The user selected this tab.
    Activate,
    /// The revived page is on screen.
    Loaded,
    /// The unload timer ran out, the budget or the paused-tab cap wants the memory back.
    Unload { exempt: bool },
    /// "Unload now" from the menu. Works on every tab, exempt or not.
    ForceUnload,
    /// Audio started, or "Keep alive" was switched on, while hidden.
    BecameExempt,
    /// The last reason to keep running went away while hidden.
    LostExempt { keep: Keep },
    /// The renderer or browser process died.
    Crash,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Keep {
    /// "Immediately": skip Paused.
    Nothing,
    Paused,
}

/// What the app has to do to the WebView after a transition.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Effect {
    Nothing,
    /// Hide, then `TrySuspend`.
    Suspend,
    /// Hide, then `MemoryUsageTargetLevel = Low`; scripts keep running.
    LowMemory,
    /// `Resume` and show.
    Resume,
    /// Capture if needed, then close the controller.
    Close,
    /// Create a controller and navigate.
    Create,
}

impl State {
    pub fn has_controller(self) -> bool {
        !matches!(self, State::Ghost | State::Crashed)
    }

    pub fn label(self) -> &'static str {
        match self {
            State::Live | State::WarmAudio => "Live",
            State::Warm => "Paused",
            State::Ghost => "Unloaded",
            State::Reviving => "Reviving",
            State::Crashed => "Crashed",
        }
    }

    pub fn step(self, input: Input) -> (State, Effect) {
        use {Effect as E, Input as I, State as S};
        match (self, input) {
            (S::Live | S::Reviving, I::Leave { exempt: true, .. }) => (S::WarmAudio, E::LowMemory),
            (S::Live | S::Reviving, I::Leave { keep: Keep::Paused, .. }) => (S::Warm, E::Suspend),
            (S::Live | S::Reviving, I::Leave { keep: Keep::Nothing, .. }) => (S::Ghost, E::Close),

            (S::Warm | S::WarmAudio, I::Activate) => (S::Live, E::Resume),
            (S::Ghost | S::Crashed, I::Activate) => (S::Reviving, E::Create),
            (S::Reviving, I::Loaded) => (S::Live, E::Nothing),

            (S::Warm, I::Unload { exempt: false }) => (S::Ghost, E::Close),
            (s, I::ForceUnload) if s.has_controller() => (S::Ghost, E::Close),

            (S::Warm, I::BecameExempt) => (S::WarmAudio, E::LowMemory),
            (S::WarmAudio, I::LostExempt { keep: Keep::Paused }) => (S::Warm, E::Suspend),
            (S::WarmAudio, I::LostExempt { keep: Keep::Nothing }) => (S::Ghost, E::Close),

            (s, I::Crash) if s.has_controller() => (S::Crashed, E::Close),

            // Everything else changes nothing. In particular the live tab ignores `Unload`.
            (s, _) => (s, E::Nothing),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use {Effect as E, Input as I, State as S};
    const LEAVE: Input = I::Leave { exempt: false, keep: Keep::Paused };

    #[test]
    fn the_usual_round_trip() {
        let (s, e) = S::Live.step(LEAVE);
        assert_eq!((s, e), (S::Warm, E::Suspend));
        assert_eq!(s.step(I::Activate), (S::Live, E::Resume));
        let (s, e) = s.step(I::Unload { exempt: false });
        assert_eq!((s, e), (S::Ghost, E::Close));
        let (s, e) = s.step(I::Activate);
        assert_eq!((s, e), (S::Reviving, E::Create));
        assert_eq!(s.step(I::Loaded), (S::Live, E::Nothing));
    }

    #[test]
    fn immediately_skips_paused() {
        assert_eq!(S::Live.step(I::Leave { exempt: false, keep: Keep::Nothing }), (S::Ghost, E::Close));
    }

    #[test]
    fn exempt_tabs_keep_running() {
        for keep in [Keep::Nothing, Keep::Paused] {
            assert_eq!(S::Live.step(I::Leave { exempt: true, keep }), (S::WarmAudio, E::LowMemory));
        }
        assert_eq!(S::Warm.step(I::Unload { exempt: true }), (S::Warm, E::Nothing));
        assert_eq!(S::WarmAudio.step(I::Unload { exempt: false }), (S::WarmAudio, E::Nothing));
    }

    #[test]
    fn audio_that_stops_goes_back_to_paused() {
        assert_eq!(S::Warm.step(I::BecameExempt), (S::WarmAudio, E::LowMemory));
        assert_eq!(S::WarmAudio.step(I::LostExempt { keep: Keep::Paused }), (S::Warm, E::Suspend));
        assert_eq!(S::WarmAudio.step(I::LostExempt { keep: Keep::Nothing }), (S::Ghost, E::Close));
    }

    #[test]
    fn the_live_tab_is_never_unloaded_by_timer_or_budget() {
        for exempt in [true, false] {
            assert_eq!(S::Live.step(I::Unload { exempt }), (S::Live, E::Nothing));
            assert_eq!(S::Reviving.step(I::Unload { exempt }), (S::Reviving, E::Nothing));
        }
    }

    #[test]
    fn crash_and_force_unload() {
        for s in [S::Live, S::Warm, S::WarmAudio, S::Reviving] {
            assert_eq!(s.step(I::Crash), (S::Crashed, E::Close));
            assert_eq!(s.step(I::ForceUnload), (S::Ghost, E::Close));
        }
        assert_eq!(S::Ghost.step(I::Crash), (S::Ghost, E::Nothing));
        assert_eq!(S::Crashed.step(I::Activate), (S::Reviving, E::Create));
    }

    #[test]
    fn the_user_only_sees_the_public_names() {
        let all = [S::Live, S::WarmAudio, S::Warm, S::Ghost, S::Reviving, S::Crashed];
        let names: Vec<_> = all.iter().map(|s| s.label()).collect();
        assert_eq!(names, ["Live", "Live", "Paused", "Unloaded", "Reviving", "Crashed"]);
    }
}

//! Keyboard events and the text a key produces.

/// Modifier keys held during an input event.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    /// Shift is held.
    pub shift: bool,
    /// Control is held.
    pub control: bool,
    /// Alt or Option is held.
    pub alt: bool,
    /// The Windows or Command key is held.
    pub meta: bool,
}

impl Modifiers {
    /// No modifier held, as a constant for tables; `Default` gives the same value.
    pub(crate) const NONE: Self = Self {
        shift: false,
        control: false,
        alt: false,
        meta: false,
    };
}

/// The platform's convention for keyboard shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutStyle {
    /// Command shortcuts and Option word jumps, as on macOS and iOS.
    Apple,
    /// Control shortcuts and Control word jumps, as on Windows and Linux.
    Standard,
}

impl ShortcutStyle {
    /// The style of the build target: [`Apple`](Self::Apple) for macOS and iOS, otherwise
    /// [`Standard`](Self::Standard).
    ///
    /// A web build returns `Standard`; a host that knows the page runs on a Mac passes `Apple`
    /// itself. A control takes its style from its host or app context rather than calling this.
    #[must_use]
    pub const fn native() -> Self {
        Self::from_apple(cfg!(any(target_os = "macos", target_os = "ios")))
    }

    /// The style for a platform that is Apple's or is not.
    const fn from_apple(apple: bool) -> Self {
        if apple { Self::Apple } else { Self::Standard }
    }

    /// The modifier a shortcut of this style holds: Command on `Apple`, Control on `Standard`.
    #[must_use]
    pub const fn shortcut_modifier(self) -> Modifiers {
        match self {
            Self::Apple => Modifiers {
                meta: true,
                ..Modifiers::NONE
            },
            Self::Standard => Modifiers {
                control: true,
                ..Modifiers::NONE
            },
        }
    }
}

/// Whether a key went down or up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyState {
    /// A press, including an auto-repeat.
    Down,
    /// A release.
    Up,
}

/// A key's meaning in the current keyboard layout.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum KeyValue {
    /// The character or sequence the key represents, including a space.
    Character(String),
    /// A key with a standard name.
    Named(NamedKey),
    /// A dead key that combines with a subsequent character.
    Dead,
    /// A key the host could not identify.
    Unidentified,
}

/// Declares a UI Events vocabulary and its complete list for adapter tests.
macro_rules! w3c_names {
    ($(#[$doc:meta])* $name:ident { $($variant:ident,)+ }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum $name {
            $(
                #[doc = concat!("The UI Events `", stringify!($variant), "` value.")]
                $variant,
            )+
        }

        #[cfg(any(test, feature = "testing"))]
        impl $name {
            /// All names in declaration order.
            pub(crate) const ALL: &[Self] = &[$(Self::$variant,)+];
        }
    };
}

w3c_names! {
    /// A [UI Events key value](https://www.w3.org/TR/uievents-key/) with a name.
    NamedKey {
        Alt, AltGraph, CapsLock, Control, Fn, FnLock, NumLock, ScrollLock, Shift, Symbol,
        SymbolLock, Hyper, Meta, Enter, Tab, ArrowDown, ArrowLeft, ArrowRight, ArrowUp, End, Home,
        PageDown, PageUp, Backspace, Clear, Copy, CrSel, Cut, Delete, EraseEof, ExSel, Insert,
        Paste, Redo, Undo, Accept, Again, Attn, Cancel, ContextMenu, Escape, Execute, Find, Help,
        Pause, Play, Props, Select, ZoomIn, ZoomOut, BrightnessDown, BrightnessUp, Eject, LogOff,
        Power, PowerOff, PrintScreen, Hibernate, Standby, WakeUp, AllCandidates, Alphanumeric,
        CodeInput, Compose, Convert, FinalMode, GroupFirst, GroupLast, GroupNext, GroupPrevious,
        ModeChange, NextCandidate, NonConvert, PreviousCandidate, Process, SingleCandidate,
        HangulMode, HanjaMode, JunjaMode, Eisu, Hankaku, Hiragana, HiraganaKatakana, KanaMode,
        KanjiMode, Katakana, Romaji, Zenkaku, ZenkakuHankaku, Soft1, Soft2, Soft3, Soft4,
        ChannelDown, ChannelUp, Close, MailForward, MailReply, MailSend, MediaClose,
        MediaFastForward, MediaPause, MediaPlay, MediaPlayPause, MediaRecord, MediaRewind,
        MediaStop, MediaTrackNext, MediaTrackPrevious, New, Open, Print, Save, SpellCheck, Key11,
        Key12, AudioBalanceLeft, AudioBalanceRight, AudioBassBoostDown, AudioBassBoostToggle,
        AudioBassBoostUp, AudioFaderFront, AudioFaderRear, AudioSurroundModeNext, AudioTrebleDown,
        AudioTrebleUp, AudioVolumeDown, AudioVolumeUp, AudioVolumeMute, MicrophoneToggle,
        MicrophoneVolumeDown, MicrophoneVolumeUp, MicrophoneVolumeMute, SpeechCorrectionList,
        SpeechInputToggle, LaunchApplication1, LaunchApplication2, LaunchCalendar, LaunchContacts,
        LaunchMail, LaunchMediaPlayer, LaunchMusicPlayer, LaunchPhone, LaunchScreenSaver,
        LaunchSpreadsheet, LaunchWebBrowser, LaunchWebCam, LaunchWordProcessor, BrowserBack,
        BrowserFavorites, BrowserForward, BrowserHome, BrowserRefresh, BrowserSearch, BrowserStop,
        AppSwitch, Call, Camera, CameraFocus, EndCall, GoBack, GoHome, HeadsetHook,
        LastNumberRedial, Notification, MannerMode, VoiceDial, TV, TV3DMode, TVAntennaCable,
        TVAudioDescription, TVAudioDescriptionMixDown, TVAudioDescriptionMixUp, TVContentsMenu,
        TVDataService, TVInput, TVInputComponent1, TVInputComponent2, TVInputComposite1,
        TVInputComposite2, TVInputHDMI1, TVInputHDMI2, TVInputHDMI3, TVInputHDMI4, TVInputVGA1,
        TVMediaContext, TVNetwork, TVNumberEntry, TVPower, TVRadioService, TVSatellite,
        TVSatelliteBS, TVSatelliteCS, TVSatelliteToggle, TVTerrestrialAnalog,
        TVTerrestrialDigital, TVTimer, AVRInput, AVRPower, ColorF0Red, ColorF1Green,
        ColorF2Yellow, ColorF3Blue, ColorF4Grey, ColorF5Brown, ClosedCaptionToggle, Dimmer,
        DisplaySwap, DVR, Exit, FavoriteClear0, FavoriteClear1, FavoriteClear2, FavoriteClear3,
        FavoriteRecall0, FavoriteRecall1, FavoriteRecall2, FavoriteRecall3, FavoriteStore0,
        FavoriteStore1, FavoriteStore2, FavoriteStore3, Guide, GuideNextDay, GuidePreviousDay,
        Info, InstantReplay, Link, ListProgram, LiveContent, Lock, MediaApps, MediaAudioTrack,
        MediaLast, MediaSkipBackward, MediaSkipForward, MediaStepBackward, MediaStepForward,
        MediaTopMenu, NavigateIn, NavigateNext, NavigateOut, NavigatePrevious,
        NextFavoriteChannel, NextUserProfile, OnDemand, Pairing, PinPDown, PinPMove, PinPToggle,
        PinPUp, PlaySpeedDown, PlaySpeedReset, PlaySpeedUp, RandomToggle, RcLowBattery,
        RecordSpeedNext, RfBypass, ScanChannelsToggle, ScreenModeNext, Settings,
        SplitScreenToggle, STBInput, STBPower, Subtitle, Teletext, VideoModeNext, Wink,
        ZoomToggle, F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, F13, F14, F15, F16, F17,
        F18, F19, F20, F21, F22, F23, F24, F25, F26, F27, F28, F29, F30, F31, F32, F33, F34, F35,
    }
}

w3c_names! {
    /// A [UI Events code](https://www.w3.org/TR/uievents-code/) identifying a physical key.
    Code {
        Unidentified, Backquote, Backslash, BracketLeft, BracketRight, Comma, Digit0, Digit1,
        Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9, Equal, IntlBackslash,
        IntlRo, IntlYen, KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL,
        KeyM, KeyN, KeyO, KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ, Minus,
        Period, Quote, Semicolon, Slash, AltLeft, AltRight, Backspace, CapsLock, ContextMenu,
        ControlLeft, ControlRight, Enter, MetaLeft, MetaRight, ShiftLeft, ShiftRight, Space, Tab,
        Convert, KanaMode, Lang1, Lang2, Lang3, Lang4, Lang5, NonConvert, Delete, End, Help, Home,
        Insert, PageDown, PageUp, ArrowDown, ArrowLeft, ArrowRight, ArrowUp, NumLock, Numpad0,
        Numpad1, Numpad2, Numpad3, Numpad4, Numpad5, Numpad6, Numpad7, Numpad8, Numpad9,
        NumpadAdd, NumpadBackspace, NumpadClear, NumpadClearEntry, NumpadComma, NumpadDecimal,
        NumpadDivide, NumpadEnter, NumpadEqual, NumpadHash, NumpadMemoryAdd, NumpadMemoryClear,
        NumpadMemoryRecall, NumpadMemoryStore, NumpadMemorySubtract, NumpadMultiply,
        NumpadParenLeft, NumpadParenRight, NumpadStar, NumpadSubtract, Escape, Fn, FnLock,
        PrintScreen, ScrollLock, Pause, BrowserBack, BrowserFavorites, BrowserForward,
        BrowserHome, BrowserRefresh, BrowserSearch, BrowserStop, Eject, LaunchApp1, LaunchApp2,
        LaunchMail, MediaPlayPause, MediaSelect, MediaStop, MediaTrackNext, MediaTrackPrevious,
        Power, Sleep, AudioVolumeDown, AudioVolumeMute, AudioVolumeUp, WakeUp, Hyper, Turbo,
        Abort, Resume, Suspend, Again, Copy, Cut, Find, Open, Paste, Props, Select, Undo,
        Hiragana, Katakana, F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, F13, F14, F15, F16,
        F17, F18, F19, F20, F21, F22, F23, F24, F25, F26, F27, F28, F29, F30, F31, F32, F33, F34,
        F35,
    }
}

/// A key press or release, independent of the text it produces.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    /// The key's meaning in the current layout.
    pub logical: KeyValue,
    /// The key's physical location.
    pub physical: Code,
    /// Whether the key went down or up.
    pub state: KeyState,
    /// Whether the host repeated a held key.
    pub repeat: bool,
    /// The modifiers most recently reported for this surface.
    /// A host reports none while its surface lacks keyboard focus.
    /// Whether a modifier's own press includes it depends on the order in which the platform
    /// reports changes.
    pub modifiers: Modifiers,
}

/// Text produced by a key press.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TextInput {
    /// The text to insert.
    pub text: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    // Each vocabulary lists its names once, including the unidentified physical code.
    #[test]
    fn all_lists_hold_each_name_once() {
        assert!(!NamedKey::ALL.is_empty());
        assert!(Code::ALL.contains(&Code::Unidentified));
        assert_eq!(
            NamedKey::ALL.iter().collect::<HashSet<_>>().len(),
            NamedKey::ALL.len()
        );
        assert_eq!(
            Code::ALL.iter().collect::<HashSet<_>>().len(),
            Code::ALL.len()
        );
    }

    // The shared empty modifiers hold no modifier, the same value as the default.
    #[test]
    fn the_empty_modifiers_equal_the_default() {
        assert_eq!(Modifiers::NONE, Modifiers::default());
    }

    // The native style is Apple on macOS and iOS only, and each style names its own
    // shortcut modifier.
    #[test]
    fn native_style_follows_the_build_target() {
        let apple = cfg!(any(target_os = "macos", target_os = "ios"));
        assert_eq!(ShortcutStyle::native() == ShortcutStyle::Apple, apple);
        assert_eq!(ShortcutStyle::from_apple(true), ShortcutStyle::Apple);
        assert_eq!(ShortcutStyle::from_apple(false), ShortcutStyle::Standard);
        assert_eq!(
            ShortcutStyle::Apple.shortcut_modifier(),
            Modifiers {
                meta: true,
                ..Modifiers::default()
            }
        );
        assert_eq!(
            ShortcutStyle::Standard.shortcut_modifier(),
            Modifiers {
                control: true,
                ..Modifiers::default()
            }
        );
    }
}

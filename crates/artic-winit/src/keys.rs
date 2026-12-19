//! Maps the host's logical keys and physical codes to UI Events names.

use artic_platform::{Code, KeyValue, NamedKey};
use winit::keyboard::{Key, KeyCode, NamedKey as WinitNamedKey, PhysicalKey};

/// The key's meaning in the current layout.
pub(crate) fn logical(key: &Key) -> KeyValue {
    match key {
        Key::Named(WinitNamedKey::Super) => KeyValue::Named(NamedKey::Meta),
        Key::Named(WinitNamedKey::Space) => KeyValue::Character(" ".into()),
        Key::Named(key) => named(*key).map_or(KeyValue::Unidentified, KeyValue::Named),
        Key::Character(text) => KeyValue::Character(text.to_string()),
        Key::Dead(_) => KeyValue::Dead,
        Key::Unidentified(_) => KeyValue::Unidentified,
    }
}

/// The key's physical location.
pub(crate) fn physical(key: PhysicalKey) -> Code {
    match key {
        PhysicalKey::Code(KeyCode::SuperLeft) => Code::MetaLeft,
        PhysicalKey::Code(KeyCode::SuperRight) => Code::MetaRight,
        PhysicalKey::Code(key) => code(key).unwrap_or(Code::Unidentified),
        PhysicalKey::Unidentified(_) => Code::Unidentified,
    }
}

/// Maps identically spelled names and gives the completeness test their reverse mapping.
macro_rules! same_names {
    ($from:ident => $to:ident, $forward:ident, $reverse:ident: $($name:ident,)+) => {
        /// Maps a host name shared with UI Events.
        fn $forward(key: $from) -> Option<$to> {
            match key {
                $($from::$name => Some($to::$name),)+
                _ => None,
            }
        }

        #[cfg(test)]
        /// The host spelling for a UI Events name shared with the host.
        fn $reverse(key: $to) -> Option<$from> {
            match key {
                $($to::$name => Some($from::$name),)+
                _ => None,
            }
        }
    };
}

same_names! {
    WinitNamedKey => NamedKey, named, winit_name:
    Alt, AltGraph, CapsLock, Control, Fn, FnLock, NumLock, ScrollLock, Shift, Symbol, SymbolLock,
    Hyper, Enter, Tab, ArrowDown, ArrowLeft, ArrowRight, ArrowUp, End, Home, PageDown, PageUp,
    Backspace, Clear, Copy, CrSel, Cut, Delete, EraseEof, ExSel, Insert, Paste, Redo, Undo,
    Accept, Again, Attn, Cancel, ContextMenu, Escape, Execute, Find, Help, Pause, Play, Props,
    Select, ZoomIn, ZoomOut, BrightnessDown, BrightnessUp, Eject, LogOff, Power, PowerOff,
    PrintScreen, Hibernate, Standby, WakeUp, AllCandidates, Alphanumeric, CodeInput, Compose,
    Convert, FinalMode, GroupFirst, GroupLast, GroupNext, GroupPrevious, ModeChange,
    NextCandidate, NonConvert, PreviousCandidate, Process, SingleCandidate, HangulMode, HanjaMode,
    JunjaMode, Eisu, Hankaku, Hiragana, HiraganaKatakana, KanaMode, KanjiMode, Katakana, Romaji,
    Zenkaku, ZenkakuHankaku, Soft1, Soft2, Soft3, Soft4, ChannelDown, ChannelUp, Close,
    MailForward, MailReply, MailSend, MediaClose, MediaFastForward, MediaPause, MediaPlay,
    MediaPlayPause, MediaRecord, MediaRewind, MediaStop, MediaTrackNext, MediaTrackPrevious, New,
    Open, Print, Save, SpellCheck, Key11, Key12, AudioBalanceLeft, AudioBalanceRight,
    AudioBassBoostDown, AudioBassBoostToggle, AudioBassBoostUp, AudioFaderFront, AudioFaderRear,
    AudioSurroundModeNext, AudioTrebleDown, AudioTrebleUp, AudioVolumeDown, AudioVolumeUp,
    AudioVolumeMute, MicrophoneToggle, MicrophoneVolumeDown, MicrophoneVolumeUp,
    MicrophoneVolumeMute, SpeechCorrectionList, SpeechInputToggle, LaunchApplication1,
    LaunchApplication2, LaunchCalendar, LaunchContacts, LaunchMail, LaunchMediaPlayer,
    LaunchMusicPlayer, LaunchPhone, LaunchScreenSaver, LaunchSpreadsheet, LaunchWebBrowser,
    LaunchWebCam, LaunchWordProcessor, BrowserBack, BrowserFavorites, BrowserForward, BrowserHome,
    BrowserRefresh, BrowserSearch, BrowserStop, AppSwitch, Call, Camera, CameraFocus, EndCall,
    GoBack, GoHome, HeadsetHook, LastNumberRedial, Notification, MannerMode, VoiceDial, TV,
    TV3DMode, TVAntennaCable, TVAudioDescription, TVAudioDescriptionMixDown,
    TVAudioDescriptionMixUp, TVContentsMenu, TVDataService, TVInput, TVInputComponent1,
    TVInputComponent2, TVInputComposite1, TVInputComposite2, TVInputHDMI1, TVInputHDMI2,
    TVInputHDMI3, TVInputHDMI4, TVInputVGA1, TVMediaContext, TVNetwork, TVNumberEntry, TVPower,
    TVRadioService, TVSatellite, TVSatelliteBS, TVSatelliteCS, TVSatelliteToggle,
    TVTerrestrialAnalog, TVTerrestrialDigital, TVTimer, AVRInput, AVRPower, ColorF0Red,
    ColorF1Green, ColorF2Yellow, ColorF3Blue, ColorF4Grey, ColorF5Brown, ClosedCaptionToggle,
    Dimmer, DisplaySwap, DVR, Exit, FavoriteClear0, FavoriteClear1, FavoriteClear2,
    FavoriteClear3, FavoriteRecall0, FavoriteRecall1, FavoriteRecall2, FavoriteRecall3,
    FavoriteStore0, FavoriteStore1, FavoriteStore2, FavoriteStore3, Guide, GuideNextDay,
    GuidePreviousDay, Info, InstantReplay, Link, ListProgram, LiveContent, Lock, MediaApps,
    MediaAudioTrack, MediaLast, MediaSkipBackward, MediaSkipForward, MediaStepBackward,
    MediaStepForward, MediaTopMenu, NavigateIn, NavigateNext, NavigateOut, NavigatePrevious,
    NextFavoriteChannel, NextUserProfile, OnDemand, Pairing, PinPDown, PinPMove, PinPToggle,
    PinPUp, PlaySpeedDown, PlaySpeedReset, PlaySpeedUp, RandomToggle, RcLowBattery,
    RecordSpeedNext, RfBypass, ScanChannelsToggle, ScreenModeNext, Settings, SplitScreenToggle,
    STBInput, STBPower, Subtitle, Teletext, VideoModeNext, Wink, ZoomToggle, F1, F2, F3, F4, F5,
    F6, F7, F8, F9, F10, F11, F12, F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24,
    F25, F26, F27, F28, F29, F30, F31, F32, F33, F34, F35,
}

same_names! {
    KeyCode => Code, code, winit_code:
    Backquote, Backslash, BracketLeft, BracketRight, Comma, Digit0, Digit1, Digit2, Digit3,
    Digit4, Digit5, Digit6, Digit7, Digit8, Digit9, Equal, IntlBackslash, IntlRo, IntlYen, KeyA,
    KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO, KeyP,
    KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ, Minus, Period, Quote, Semicolon,
    Slash, AltLeft, AltRight, Backspace, CapsLock, ContextMenu, ControlLeft, ControlRight, Enter,
    ShiftLeft, ShiftRight, Space, Tab, Convert, KanaMode, Lang1, Lang2, Lang3, Lang4, Lang5,
    NonConvert, Delete, End, Help, Home, Insert, PageDown, PageUp, ArrowDown, ArrowLeft,
    ArrowRight, ArrowUp, NumLock, Numpad0, Numpad1, Numpad2, Numpad3, Numpad4, Numpad5, Numpad6,
    Numpad7, Numpad8, Numpad9, NumpadAdd, NumpadBackspace, NumpadClear, NumpadClearEntry,
    NumpadComma, NumpadDecimal, NumpadDivide, NumpadEnter, NumpadEqual, NumpadHash,
    NumpadMemoryAdd, NumpadMemoryClear, NumpadMemoryRecall, NumpadMemoryStore,
    NumpadMemorySubtract, NumpadMultiply, NumpadParenLeft, NumpadParenRight, NumpadStar,
    NumpadSubtract, Escape, Fn, FnLock, PrintScreen, ScrollLock, Pause, BrowserBack,
    BrowserFavorites, BrowserForward, BrowserHome, BrowserRefresh, BrowserSearch, BrowserStop,
    Eject, LaunchApp1, LaunchApp2, LaunchMail, MediaPlayPause, MediaSelect, MediaStop,
    MediaTrackNext, MediaTrackPrevious, Power, Sleep, AudioVolumeDown, AudioVolumeMute,
    AudioVolumeUp, WakeUp, Hyper, Turbo, Abort, Resume, Suspend, Again, Copy, Cut, Find, Open,
    Paste, Props, Select, Undo, Hiragana, Katakana, F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11,
    F12, F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24, F25, F26, F27, F28, F29, F30,
    F31, F32, F33, F34, F35,
}

#[cfg(test)]
mod tests {
    use super::*;
    use artic_core::testing::{CODES, NAMED_KEYS};
    use winit::keyboard::{NativeKey, NativeKeyCode};

    // Logical names, characters, dead keys and native unknowns keep their meaning.
    #[test]
    fn logical_keys_keep_their_names() {
        assert_eq!(
            logical(&Key::Named(WinitNamedKey::Enter)),
            KeyValue::Named(NamedKey::Enter)
        );
        assert_eq!(
            logical(&Key::Character("a".into())),
            KeyValue::Character("a".into())
        );
        assert_eq!(logical(&Key::Dead(Some('´'))), KeyValue::Dead);
        assert_eq!(logical(&Key::Dead(None)), KeyValue::Dead);
        assert_eq!(
            logical(&Key::Unidentified(NativeKey::Unidentified)),
            KeyValue::Unidentified
        );
    }

    // Physical codes preserve the key position or report that it is unknown.
    #[test]
    fn physical_keys_keep_their_names() {
        for (key, expected) in [
            (KeyCode::KeyA, Code::KeyA),
            (KeyCode::Enter, Code::Enter),
            (KeyCode::ShiftLeft, Code::ShiftLeft),
        ] {
            assert_eq!(physical(PhysicalKey::Code(key)), expected);
        }
        assert_eq!(
            physical(PhysicalKey::Unidentified(NativeKeyCode::Xkb(0))),
            Code::Unidentified
        );
    }

    // Super means Meta, Space is a character, and the legacy Meta key is unknown.
    #[test]
    fn renamed_logical_keys() {
        for (key, expected) in [
            (WinitNamedKey::Super, KeyValue::Named(NamedKey::Meta)),
            (WinitNamedKey::Space, KeyValue::Character(" ".into())),
            (WinitNamedKey::Meta, KeyValue::Unidentified),
        ] {
            assert_eq!(logical(&Key::Named(key)), expected);
        }
    }

    // Both Super keys use their Meta codes and the legacy Meta code stays unknown.
    #[test]
    fn renamed_physical_keys() {
        for (key, expected) in [
            (KeyCode::SuperLeft, Code::MetaLeft),
            (KeyCode::SuperRight, Code::MetaRight),
            (KeyCode::Meta, Code::Unidentified),
        ] {
            assert_eq!(physical(PhysicalKey::Code(key)), expected);
        }
    }

    // Renamed keys and unknown codes have no identically spelled host mapping.
    #[test]
    fn reverse_maps_skip_renamed_and_unknown_keys() {
        assert_eq!(winit_name(NamedKey::Meta), None);
        for code in [Code::MetaLeft, Code::MetaRight, Code::Unidentified] {
            assert_eq!(winit_code(code), None);
        }
    }

    // Every named key and known code has a host spelling that maps back to it.
    #[test]
    fn every_artic_name_round_trips() {
        for &name in NAMED_KEYS {
            let key = match name {
                NamedKey::Meta => WinitNamedKey::Super,
                _ => winit_name(name).unwrap_or_else(|| panic!("no key for {name:?}")),
            };
            assert_eq!(logical(&Key::Named(key)), KeyValue::Named(name));
        }
        for &code in CODES {
            let key = match code {
                Code::Unidentified => continue,
                Code::MetaLeft => KeyCode::SuperLeft,
                Code::MetaRight => KeyCode::SuperRight,
                _ => winit_code(code).unwrap_or_else(|| panic!("no code for {code:?}")),
            };
            assert_eq!(physical(PhysicalKey::Code(key)), code);
        }
    }
}

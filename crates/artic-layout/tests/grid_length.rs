use GridLength::{Auto, Fixed, Star};
use artic_core::{RustExpr, ToRust};
use artic_layout::finite::NumberProblem;
use artic_layout::{GridLength, GridLengthProblem, ParseGridLengthError};

// A star without a weight takes one share. Fixed tracks take logical pixels.
#[test]
fn parses_a_single_track() {
    for (text, expected) in [
        ("Auto", Auto),
        ("auto", Auto),
        ("AUTO", Auto),
        ("\tAuto ", Auto),
        ("*", Star(1.0)),
        ("1*", Star(1.0)),
        ("2*", Star(2.0)),
        ("2.0*", Star(2.0)),
        ("+2*", Star(2.0)),
        ("0*", Star(0.0)),
        (" 1.5* ", Star(1.5)),
        ("40", Fixed(40.0)),
        ("40.0", Fixed(40.0)),
        ("0", Fixed(0.0)),
    ] {
        assert_eq!(text.parse::<GridLength>(), Ok(expected), "{text:?}");
    }
}

// A space separates tracks even when a star follows a number.
#[test]
fn separates_tracks_by_commas_or_whitespace() {
    for text in ["Auto,*,2*", "Auto * 2*", " Auto, *, 2* ", "Auto\t*\n2*"] {
        assert_eq!(
            GridLength::parse_list(text, 3).expect("valid tracks"),
            [Auto, Star(1.0), Star(2.0)]
        );
    }
    assert_eq!(
        GridLength::parse_list("2 *", 3).expect("valid tracks"),
        [Fixed(2.0), Star(1.0)]
    );
}

// The first excess track ends the list before a later empty item can change the error.
#[test]
fn track_limit_stops_at_the_first_extra_item() {
    assert_eq!(
        GridLength::parse_list("Auto 20,*", 3).unwrap(),
        [Auto, Fixed(20.0), Star(1.0)]
    );
    for text in ["Auto,20,*,2*", "Auto 20 * 2*", "Auto 20,*,2*,,"] {
        let error = GridLength::parse_list(text, 3).expect_err("four tracks");
        assert_eq!(error.problem, GridLengthProblem::TooMany { limit: 3 });
        assert_eq!(error.text, text);
    }
}

// A refused list keeps its source but quotes only the start of it in the message.
#[test]
fn excerpt_of_oversized_list() {
    let text = vec!["Auto"; 200_000].join(",");
    let error = GridLength::parse_list(&text, 1024).expect_err("too many tracks");
    let message = error.to_string();
    assert_eq!(error.text, text);
    assert!(message.len() < 256, "{} bytes", message.len());
    assert!(message.starts_with("invalid GridLength 'Auto,"));
    assert!(message.contains("…': more than 1024 items"));
}

// An invalid number in a track length is shortened in both parts of the message.
#[test]
fn excerpt_of_invalid_length() {
    let error = "a".repeat(100).parse::<GridLength>().unwrap_err();
    let shown = format!("{}…", "a".repeat(64));
    assert_eq!(
        error.to_string(),
        format!(
            "invalid GridLength '{shown}': '{shown}' is not a number; expected Auto, *, 2* or 40"
        )
    );
}

// Negative zero has one spelling in debug output and generated Rust.
#[test]
fn normalizes_negative_zero_in_both_backends() {
    for (text, debug, expression) in [
        ("-0", "Fixed(0.0)", "GridLength::Fixed(0.0_f32)"),
        ("-0*", "Star(0.0)", "GridLength::Star(0.0_f32)"),
        ("Auto", "Auto", "GridLength::Auto"),
    ] {
        let length = text.parse::<GridLength>().expect("valid track");
        assert_eq!(format!("{length:?}"), debug);
        let mut out = RustExpr::new();
        out.path("artic_layout", "::artic::layout");
        length.to_rust(&mut out);
        assert_eq!(out.as_str(), format!("::artic::layout::{expression}"));
    }
}

// Empty comma-separated items are errors even in a list of otherwise valid tracks.
#[test]
fn refuses_empty_tracks() {
    for text in ["", "  ", "Auto,,*", ",Auto", "Auto,", "*, ,*"] {
        let error = GridLength::parse_list(text, 3).expect_err("empty track");
        assert_eq!(error.text, text);
        assert_eq!(error.problem, GridLengthProblem::Empty);
    }
    assert_eq!(
        "".parse::<GridLength>().expect_err("invalid track").problem,
        GridLengthProblem::Empty
    );
}

// A malformed weight or length reports the problem in the full input.
#[test]
fn rejects_invalid_lengths_and_weights() {
    for text in [
        "-1", "-1*", "NaN", "inf", "1e39", "40px", "**", "*2", "Auto*", "2 *",
    ] {
        let error = text.parse::<GridLength>().expect_err(text);
        assert_eq!(error.text, text);
    }
    let error: ParseGridLengthError =
        GridLength::parse_list("Auto,inf,*", 3).expect_err("invalid track");
    assert_eq!(
        error.problem,
        GridLengthProblem::Number(NumberProblem::NotFinite("inf".into()))
    );
    assert_eq!(error.text, "Auto,inf,*");
    let error = "-1".parse::<GridLength>().expect_err("invalid track");
    assert_eq!(
        error.to_string(),
        "invalid GridLength '-1': '-1' is negative; expected Auto, *, 2* or 40"
    );
}

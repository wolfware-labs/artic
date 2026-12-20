use artic_layout::{
    CornerRadius, FontFamily, FontWeight, GridLength, RelativePoint, Thickness, Transform,
};
use pretty_assertions::assert_eq;

/// Checks the stored input and every quoted piece of the ASCII text in the error.
fn assert_excerpts(input: &str, stored: &str, message: &str, inner: Option<&str>) {
    assert_eq!(stored, input);
    let pieces = [Some(input), inner];
    for piece in pieces.into_iter().flatten() {
        let prefix = &piece[..64];
        let count = pieces
            .into_iter()
            .flatten()
            .filter(|s| s.starts_with(prefix))
            .count();
        let quote = format!("'{prefix}…'");
        assert_eq!(message.matches(&quote).count(), count, "{message}");
        assert!(!message.contains(piece), "{message}");
    }
    for start in 0..input.len() - 64 {
        assert!(!message.contains(&input[start..start + 65]), "{message}");
    }
}

// An error keeps all the text but shortens each quote, including the one in its reason.
#[test]
fn excerpt_of_refused_layout_values() {
    let negative = format!("-1.{}", "0".repeat(97));
    let huge = format!("1{}", "0".repeat(99));
    let name = "a".repeat(100);
    let percent = format!("{}%%", "9".repeat(98));
    let family = format!("'Segoe' {name}");
    let sides = format!("4,{huge}");
    let functions = format!("scale(1) {name}(1)");
    let point = format!("50%,{percent}");
    let families = format!("Inter, {family}");

    let radius = negative.parse::<CornerRadius>().unwrap_err();
    let thickness = sides.parse::<Thickness>().unwrap_err();
    let transform = functions.parse::<Transform>().unwrap_err();
    let relative = point.parse::<RelativePoint>().unwrap_err();
    let length = negative.parse::<GridLength>().unwrap_err();
    let font = families.parse::<FontFamily>().unwrap_err();
    let weight = name.parse::<FontWeight>().unwrap_err();

    for (input, inner, stored, message) in [
        (&negative, Some(&negative), &radius.text, radius.to_string()),
        (&sides, Some(&huge), &thickness.text, thickness.to_string()),
        (
            &functions,
            Some(&name),
            &transform.text,
            transform.to_string(),
        ),
        (&point, Some(&percent), &relative.text, relative.to_string()),
        (&negative, Some(&negative), &length.text, length.to_string()),
        (&families, Some(&family), &font.text, font.to_string()),
        (&name, None, &weight.text, weight.to_string()),
    ] {
        assert_excerpts(input, stored, &message, inner.map(String::as_str));
    }
}

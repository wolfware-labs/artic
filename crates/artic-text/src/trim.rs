//! Cutting a line that doesn't fit, and putting "…" where its text was dropped.
//!
//! A line's text is its own: trimming never shows another line's. Every mode drops one run of it
//! and puts the ellipsis in its place, with the whitespace on either side of it dropped too, and
//! every mode first tries dropping nothing, with the ellipsis after the text: that fits only for a
//! line cut because the lines after it were dropped, which keeps its text and gains "…". The
//! ellipsis takes the style of the text kept just before it, or just after it when none is kept
//! before, and the kept text keeps its own styles. The modes differ only in which runs they try and
//! in what order: [`cut`] tries them, keeping the most text first, and returns the first that fits.
//! Widths are only nearly monotonic, because of kerning and ligatures, so the binary search steps
//! on toward keeping less while its pick doesn't fit, and back toward keeping more when nothing
//! after it fits: the result fits whenever any candidate does, and can keep a cluster or two less
//! than the best that would. [`trim_line`] shapes each candidate it tries once, and draws the one
//! it picks.

use crate::candidates::Candidates;
use crate::draft::DraftLine;
use artic_layout::text::{StyledText, TextTrimming};
use std::collections::HashMap;
use std::ops::Range;

const ELLIPSIS: &str = "\u{2026}";

const PREFIX_CLUSTERS: usize = 8;

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Clusters {
    pub(crate) starts: Vec<usize>,
    pub(crate) words: Vec<usize>,
}

pub(crate) struct Trimmed {
    pub(crate) line: DraftLine,
    pub(crate) lost: bool,
}

/// Trims `text`, one line, to `max_width`. `base` is the style the line is in where its own text
/// says none, as for a line that keeps only whitespace: the ellipsis and the direction mark take
/// it.
pub(crate) fn trim_line(
    candidates: &mut Candidates<'_>,
    text: &StyledText,
    base: usize,
    mode: TextTrimming,
    max_width: f32,
) -> Option<Trimmed> {
    if mode == TextTrimming::None {
        return None;
    }
    let clusters = candidates.clusters(text, base);
    let mut tried = HashMap::new();
    let dropped = cut(mode, text.text(), &clusters, &mut |dropped| {
        tried
            .entry(dropped.clone())
            .or_insert_with(|| candidates.line(&candidate(text, dropped, base), base))
            .width()
            <= max_width
    })?;
    let line = tried
        .remove(&dropped)
        .unwrap_or_else(|| candidates.line(&candidate(text, &dropped, base), base));
    Some(Trimmed {
        line,
        lost: loses_text(text.text(), &dropped),
    })
}

pub(crate) fn candidate(text: &StyledText, dropped: &Range<usize>, base: usize) -> StyledText {
    let whole = text.text();
    let before = whole[..dropped.start].trim_end().len();
    let after = whole.len() - whole[dropped.end..].trim_start().len();
    let style = before
        .checked_sub(1)
        .and_then(|last| text.style_at(last))
        .or_else(|| text.style_at(after))
        .or_else(|| text.style_at(dropped.start))
        .unwrap_or(base);
    let mut candidate = text.clone();
    candidate.replace_range(before..after, ELLIPSIS, style);
    candidate
}

pub(crate) fn loses_text(text: &str, dropped: &Range<usize>) -> bool {
    !text[dropped.clone()].trim().is_empty()
}

pub(crate) fn cut(
    mode: TextTrimming,
    text: &str,
    clusters: &Clusters,
    fits: &mut dyn FnMut(&Range<usize>) -> bool,
) -> Option<Range<usize>> {
    let all = 0..text.len();
    let whole = text.len()..text.len();
    if mode == TextTrimming::None {
        return None;
    }
    if fits(&whole) {
        return Some(whole);
    }
    Some(match mode {
        TextTrimming::None => return None,
        TextTrimming::CharacterEllipsis => trailing(text, &clusters.starts, fits).unwrap_or(all),
        TextTrimming::WordEllipsis => trailing(text, &clusters.words, fits)
            .or_else(|| trailing(text, &clusters.starts, fits))
            .unwrap_or(all),
        TextTrimming::PrefixCharacterEllipsis => prefix(text, &clusters.starts, fits)
            .or_else(|| trailing(text, &clusters.starts, fits))
            .unwrap_or(all),
        TextTrimming::LeadingCharacterEllipsis => leading(&clusters.starts, fits).unwrap_or(all),
        TextTrimming::PathSegmentEllipsis => path(text, fits)
            .or_else(|| leading(&clusters.starts, fits))
            .unwrap_or(all),
    })
}

fn trailing(
    text: &str,
    starts: &[usize],
    fits: &mut dyn FnMut(&Range<usize>) -> bool,
) -> Option<Range<usize>> {
    let len = text.len();
    let tries = starts
        .iter()
        .copied()
        .filter(|&start| start > 0)
        .chain([len])
        .rev()
        .map(|start| start..len)
        .collect::<Vec<_>>();
    first_fit(&tries, fits)
}

fn leading(starts: &[usize], fits: &mut dyn FnMut(&Range<usize>) -> bool) -> Option<Range<usize>> {
    let tries = starts.iter().map(|&start| 0..start).collect::<Vec<_>>();
    first_fit(&tries, fits)
}

fn prefix(
    text: &str,
    starts: &[usize],
    fits: &mut dyn FnMut(&Range<usize>) -> bool,
) -> Option<Range<usize>> {
    let kept = *starts.get(PREFIX_CLUSTERS)?;
    let tries = starts
        .iter()
        .copied()
        .filter(|&start| start > kept)
        .chain([text.len()])
        .map(|start| kept..start)
        .collect::<Vec<_>>();
    first_fit(&tries, fits)
}

fn path(text: &str, fits: &mut dyn FnMut(&Range<usize>) -> bool) -> Option<Range<usize>> {
    let mut segments = Vec::new();
    let mut start = 0;
    for (at, character) in text.char_indices() {
        if matches!(character, '/' | '\\') {
            segments.push(start..at);
            start = at + character.len_utf8();
        }
    }
    segments.push(start..text.len());
    if segments.len() < 3 {
        return None;
    }
    let last = segments.len() - 2;
    let middle = (segments.len() / 2).clamp(1, last);
    let (mut first, mut end) = (middle, middle);
    let mut right = true;
    loop {
        let dropped = segments[first].start..segments[end].end;
        if fits(&dropped) {
            return Some(dropped);
        }
        if first == 1 && end == last {
            return None;
        }
        if (right && end < last) || first == 1 {
            end += 1;
        } else {
            first -= 1;
        }
        right = !right;
    }
}

fn first_fit(
    tries: &[Range<usize>],
    fits: &mut dyn FnMut(&Range<usize>) -> bool,
) -> Option<Range<usize>> {
    let pick = tries.partition_point(|dropped| !fits(dropped));
    (pick..tries.len())
        .find(|&index| fits(&tries[index]))
        .or_else(|| (0..pick).rev().find(|&index| fits(&tries[index])))
        .map(|index| tries[index].clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use artic_layout::text::{FontFamily, TextStyle};
    use pretty_assertions::assert_eq;

    fn style(size: f32) -> TextStyle {
        TextStyle::new(FontFamily::default(), size)
    }

    fn plain(text: &str) -> StyledText {
        StyledText::plain(text, style(16.0))
    }

    fn shown_candidate(text: &str, dropped: Range<usize>) -> String {
        candidate(&plain(text), &dropped, 0).text().to_owned()
    }

    fn clusters(text: &str) -> Clusters {
        let starts = text.char_indices().map(|(at, _)| at).collect::<Vec<_>>();
        let words = text
            .char_indices()
            .filter(|&(at, _)| at > 0 && text[..at].ends_with(' '))
            .map(|(at, _)| at)
            .collect();
        Clusters { starts, words }
    }

    fn shown(mode: TextTrimming, text: &str, room: usize) -> String {
        let dropped = cut(mode, text, &clusters(text), &mut |dropped| {
            shown_candidate(text, dropped.clone()).chars().count() <= room
        })
        .unwrap();
        shown_candidate(text, dropped)
    }

    // The ellipsis takes the dropped range's place, and the whitespace beside it goes too.
    #[test]
    fn candidate_drops_whitespace_beside_the_ellipsis() {
        assert_eq!(shown_candidate("The quick brown", 10..15), "The quick…");
        assert_eq!(shown_candidate("one two three", 0..4), "…two three");
        assert_eq!(shown_candidate("abc", 3..3), "abc…");
        assert_eq!(shown_candidate("abc", 0..3), "…");
    }

    // The kept text keeps its style indices, and the ellipsis takes the style of the text kept just
    // before it, else of the text just after it, else of the dropped text.
    #[test]
    fn candidate_styles_the_ellipsis_from_the_text_beside_it() {
        let mut text = StyledText::plain("ab", style(10.0));
        text.push(" cd", style(11.0));
        text.push("ef", style(12.0));
        let spans = |dropped: Range<usize>| {
            let candidate = candidate(&text, &dropped, 0);
            (
                candidate.text().to_owned(),
                candidate.spans().collect::<Vec<_>>(),
            )
        };

        assert_eq!(spans(4..7), ("ab c…".into(), vec![(0..2, 0), (2..7, 1)]));
        assert_eq!(spans(2..5), ("ab…ef".into(), vec![(0..5, 0), (5..7, 2)]));
        assert_eq!(spans(0..3), ("…cdef".into(), vec![(0..5, 1), (5..7, 2)]));
        assert_eq!(spans(0..7), ("…".into(), vec![(0..3, 0)]));
        let mut spaced = StyledText::plain(" ", style(10.0));
        spaced.push("cd", style(11.0));
        let alone = candidate(&spaced, &(1..3), 0);
        assert_eq!(
            (alone.text(), alone.spans().collect::<Vec<_>>()),
            ("…", vec![(0..3, 1)])
        );
    }

    // A line loses text when the dropped range holds something other than whitespace.
    #[test]
    fn losing_text_ignores_whitespace() {
        assert!(loses_text("abc def", &(4..7)));
        assert!(!loses_text("abc def", &(3..4)));
        assert!(!loses_text("abc", &(3..3)));
    }

    // No trimming cuts nothing.
    #[test]
    fn no_trimming_cuts_nothing() {
        assert_eq!(
            cut(TextTrimming::None, "abc", &clusters("abc"), &mut |_| true),
            None
        );
    }

    // Every mode first tries the whole text with "…" after it, so a line that fits, cut only for
    // the lines dropped after it, keeps all its text.
    #[test]
    fn every_mode_first_keeps_the_whole_text() {
        for mode in [
            TextTrimming::CharacterEllipsis,
            TextTrimming::WordEllipsis,
            TextTrimming::PrefixCharacterEllipsis,
            TextTrimming::LeadingCharacterEllipsis,
            TextTrimming::PathSegmentEllipsis,
        ] {
            assert_eq!(shown(mode, "abcdefghijk", 100), "abcdefghijk…", "{mode:?}");
            assert_eq!(shown(mode, "a/b/c", 100), "a/b/c…", "{mode:?}");
        }
    }

    // CharacterEllipsis keeps the longest start that fits, and "…" alone when nothing does.
    #[test]
    fn character_cut_keeps_the_longest_start() {
        assert_eq!(
            shown(TextTrimming::CharacterEllipsis, "abcdefghij", 5),
            "abcd…"
        );
        assert_eq!(shown(TextTrimming::CharacterEllipsis, "abcdefghij", 0), "…");
    }

    // A line that fits whole, cut only for the lines dropped after it, keeps all its text.
    #[test]
    fn character_cut_keeps_text_that_fits() {
        assert_eq!(shown(TextTrimming::CharacterEllipsis, "abc", 10), "abc…");
    }

    // WordEllipsis cuts before a word, and falls back to characters when no word fits.
    #[test]
    fn word_cut_falls_at_word_starts() {
        assert_eq!(
            shown(TextTrimming::WordEllipsis, "one two three", 10),
            "one two…"
        );
        assert_eq!(shown(TextTrimming::WordEllipsis, "abcdefghij", 5), "abcd…");
    }

    // LeadingCharacterEllipsis keeps the longest end that fits.
    #[test]
    fn leading_cut_keeps_the_longest_end() {
        assert_eq!(
            shown(TextTrimming::LeadingCharacterEllipsis, "abcdefghij", 5),
            "…ghij"
        );
        assert_eq!(
            shown(TextTrimming::LeadingCharacterEllipsis, "abcdefghij", 0),
            "…"
        );
    }

    // PrefixCharacterEllipsis keeps 8 clusters and the longest end that fits after them, and falls
    // back to characters when 8 clusters and "…" don't fit or the text has no more than 8.
    #[test]
    fn prefix_cut_keeps_eight_clusters_and_the_end() {
        assert_eq!(
            shown(
                TextTrimming::PrefixCharacterEllipsis,
                "abcdefghijklmnopqrst",
                12
            ),
            "abcdefgh…rst"
        );
        assert_eq!(
            shown(
                TextTrimming::PrefixCharacterEllipsis,
                "abcdefghijklmnopqrst",
                6
            ),
            "abcde…"
        );
        assert_eq!(
            shown(TextTrimming::PrefixCharacterEllipsis, "abcdefgh", 4),
            "abc…"
        );
    }

    // PathSegmentEllipsis drops whole middle segments outward from the middle, keeping the first
    // and last, and falls back to the leading cut when that isn't enough.
    #[test]
    fn path_cut_drops_middle_segments_outward() {
        let path = r"C:\Users\ada\projects\artic\docs";

        assert_eq!(
            shown(TextTrimming::PathSegmentEllipsis, path, 28),
            r"C:\Users\ada\…\artic\docs"
        );
        assert_eq!(
            shown(TextTrimming::PathSegmentEllipsis, path, 22),
            r"C:\Users\ada\…\docs"
        );
        assert_eq!(
            shown(TextTrimming::PathSegmentEllipsis, path, 10),
            r"C:\…\docs"
        );
        assert_eq!(shown(TextTrimming::PathSegmentEllipsis, path, 6), r"…\docs");
    }

    // Fewer than three segments leaves nothing in the middle to drop: the leading cut takes over.
    #[test]
    fn short_path_falls_back_to_leading() {
        assert_eq!(
            shown(TextTrimming::PathSegmentEllipsis, "abc/defghij", 5),
            "…ghij"
        );
    }

    // A fitting candidate that the binary search passes over is still found, rather than falling
    // back to "…" alone.
    #[test]
    fn search_finds_a_fit_the_binary_search_passes_over() {
        let text = "abcdefghij";
        let dropped = cut(
            TextTrimming::CharacterEllipsis,
            text,
            &clusters(text),
            &mut |dropped| dropped.start == 9,
        );

        assert_eq!(dropped, Some(9..10));
    }

    // When widths aren't monotonic, the binary search's pick can fail to fit; the cut steps on to
    // keep less until one fits.
    #[test]
    fn search_steps_past_a_pick_that_does_not_fit() {
        let text = "abcdefghij";
        let mut asked = Vec::new();
        let dropped = cut(
            TextTrimming::CharacterEllipsis,
            text,
            &clusters(text),
            &mut |dropped| {
                asked.push(dropped.start);
                dropped.start <= 3 || dropped.start == 6
            },
        )
        .unwrap();

        assert!(dropped.start <= 6, "{dropped:?}");
        assert!(dropped.start == 6 || dropped.start <= 3);
        assert!(!asked.is_empty());
    }

    // Three segments are enough for a path cut: the middle one goes.
    #[test]
    fn three_segment_path_drops_its_middle() {
        assert_eq!(
            shown(TextTrimming::PathSegmentEllipsis, "a/bcdef/g", 5),
            "a/…/g"
        );
    }

    // The prefix cut always drops something after the prefix: an ellipsis there that drops nothing
    // is no candidate, so with only that fitting, the cut falls back to dropping everything.
    #[test]
    fn prefix_cut_never_drops_nothing_after_the_prefix() {
        let text = "abcdefghijkl";

        let dropped = cut(
            TextTrimming::PrefixCharacterEllipsis,
            text,
            &clusters(text),
            &mut |dropped| *dropped == (8..8),
        );

        assert_eq!(dropped, Some(0..12));
    }

    // The path cut widens the dropped run one segment at a time, alternating right and left: two
    // segments around the middle go before three to its right.
    #[test]
    fn path_cut_widens_alternately() {
        assert_eq!(
            shown(TextTrimming::PathSegmentEllipsis, "a/b/c/d/e/f/g/h", 11),
            "a/b/c/…/g/h"
        );
    }
}

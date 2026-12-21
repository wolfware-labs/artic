//! The measurements from one run and how to combine them across runs.

use serde_json::Value;
use std::collections::BTreeMap;
use std::io;

/// Which column carries the limit, if any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rule {
    Cold,
    Warm,
    Report,
}

/// One measurement shared by the child, budget reader and results table.
pub(super) struct Figure {
    pub key: &'static str,
    pub unit: &'static str,
    pub rule: Rule,
}

impl Figure {
    const fn new(key: &'static str, unit: &'static str, rule: Rule) -> Self {
        Self { key, unit, rule }
    }
}

/// All measurements, in display order.
pub(super) const FIGURES: &[Figure] = &[
    Figure::new("frame_p50_ms", "ms", Rule::Warm),
    Figure::new("frame_p95_ms", "ms", Rule::Warm),
    Figure::new("frame_p99_ms", "ms", Rule::Warm),
    Figure::new("layout_p50_ms", "ms", Rule::Warm),
    Figure::new("layout_p95_ms", "ms", Rule::Warm),
    Figure::new("layout_p99_ms", "ms", Rule::Warm),
    Figure::new("record_p50_ms", "ms", Rule::Warm),
    Figure::new("record_p95_ms", "ms", Rule::Warm),
    Figure::new("record_p99_ms", "ms", Rule::Warm),
    Figure::new("render_p50_ms", "ms", Rule::Warm),
    Figure::new("render_p95_ms", "ms", Rule::Warm),
    Figure::new("render_p99_ms", "ms", Rule::Warm),
    Figure::new("gpu_p50_ms", "ms", Rule::Warm),
    Figure::new("gpu_p95_ms", "ms", Rule::Warm),
    Figure::new("gpu_p99_ms", "ms", Rule::Warm),
    Figure::new("cpu_busy_percent", "%", Rule::Warm),
    Figure::new("cpu_idle_percent", "%", Rule::Warm),
    Figure::new("pss_growth_percent", "%", Rule::Warm),
    Figure::new("startup_cold_ms", "ms", Rule::Cold),
    Figure::new("startup_warm_ms", "ms", Rule::Warm),
    Figure::new("rss_start_bytes", "bytes", Rule::Report),
    Figure::new("pss_start_bytes", "bytes", Rule::Report),
    Figure::new("anon_start_bytes", "bytes", Rule::Report),
    Figure::new("file_start_bytes", "bytes", Rule::Report),
    Figure::new("gpu_start_bytes", "bytes", Rule::Report),
    Figure::new("rss_warm_bytes", "bytes", Rule::Report),
    Figure::new("pss_warm_bytes", "bytes", Rule::Report),
    Figure::new("anon_warm_bytes", "bytes", Rule::Report),
    Figure::new("file_warm_bytes", "bytes", Rule::Report),
    Figure::new("gpu_warm_bytes", "bytes", Rule::Report),
    Figure::new("rss_end_bytes", "bytes", Rule::Report),
    Figure::new("pss_end_bytes", "bytes", Rule::Report),
    Figure::new("anon_end_bytes", "bytes", Rule::Report),
    Figure::new("file_end_bytes", "bytes", Rule::Report),
    Figure::new("gpu_end_bytes", "bytes", Rule::Report),
    Figure::new("frames", "count", Rule::Report),
    Figure::new("gpu_samples", "count", Rule::Report),
    Figure::new("width", "px", Rule::Report),
    Figure::new("height", "px", Rule::Report),
    Figure::new("scale", "x", Rule::Report),
];

/// Requires an object with exactly the named fields.
pub(super) fn check_keys<'a>(
    value: &Value,
    keys: impl IntoIterator<Item = &'a str>,
) -> io::Result<()> {
    let fields = value
        .as_object()
        .ok_or_else(|| io::Error::other("expected an object"))?;
    let expected: std::collections::BTreeSet<_> = keys.into_iter().collect();
    for key in fields.keys() {
        if !expected.contains(key.as_str()) {
            return Err(io::Error::other(format!("unknown key {key}")));
        }
    }
    for key in expected {
        if !fields.contains_key(key) {
            return Err(io::Error::other(format!("missing key {key}")));
        }
    }
    Ok(())
}

/// One run. A missing reading is JSON null.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Figures(BTreeMap<&'static str, Option<f64>>);

impl Default for Figures {
    fn default() -> Self {
        Self(FIGURES.iter().map(|row| (row.key, None)).collect())
    }
}

impl Figures {
    /// Reads a figure, returning none for an unavailable measurement.
    pub(super) fn get(&self, key: &str) -> Option<f64> {
        self.0[key]
    }

    /// Stores one reading in its declared unit.
    pub(super) fn set(&mut self, key: &str, reading: Option<f64>) {
        *self.0.get_mut(key).expect("a declared figure") = reading;
    }

    /// Writes the JSON part of a child's figures line.
    pub(super) fn line(&self) -> String {
        serde_json::to_string(&self.0).expect("figure keys are strings")
    }

    /// Reads the JSON part of a child's figures line.
    pub(super) fn parse(line: &str) -> io::Result<Self> {
        let json: Value = serde_json::from_str(line)?;
        check_keys(&json, FIGURES.iter().map(|row| row.key))?;
        let mut run = Self::default();
        for row in FIGURES {
            let value = &json[row.key];
            if !value.is_null() && !value.is_number() {
                return Err(io::Error::other(format!("invalid figure {}", row.key)));
            }
            run.set(row.key, value.as_f64());
        }
        Ok(run)
    }
}

/// Returns the nearest-rank p50, p95 and p99, or no readings for an untimed stage.
pub(super) fn percentiles(samples: &mut [f64]) -> Option<[f64; 3]> {
    if samples.is_empty() {
        return None;
    }
    samples.sort_unstable_by(f64::total_cmp);
    Some([50, 95, 99].map(|p| samples[(samples.len() * p).div_ceil(100) - 1]))
}

/// Returns the median of the warm readings, averaging the middle pair for even counts.
pub(super) fn median(samples: &mut [f64]) -> Option<f64> {
    samples.sort_unstable_by(f64::total_cmp);
    let middle = samples.len() / 2;
    let &upper = samples.get(middle)?;
    Some(if samples.len().is_multiple_of(2) {
        upper.midpoint(samples[middle - 1])
    } else {
        upper
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Rebuilding each entry preserves the key, unit and budget rule.
    #[test]
    fn figure_fields() {
        for row in FIGURES {
            let figure = Figure::new(row.key, row.unit, row.rule);
            assert_eq!(figure.key, row.key);
            assert_eq!(figure.unit, row.unit);
            assert_eq!(figure.rule, row.rule);
        }
    }

    // A broken or mismatched report must fail before the harness compares runs.
    #[test]
    fn invalid_figures_name_the_key() {
        let mut payload: Value = serde_json::from_str(&Figures::default().line()).unwrap();
        payload["unexpected"] = Value::from(1);
        let check = |key: &str, payload: &Value| {
            let error = Figures::parse(&payload.to_string()).unwrap_err();
            assert!(error.to_string().contains(key), "{error}");
        };
        check("unexpected", &payload);
        payload.as_object_mut().unwrap().remove("unexpected");
        payload.as_object_mut().unwrap().remove("layout_p95_ms");
        check("layout_p95_ms", &payload);
        payload["layout_p95_ms"] = Value::from("slow");
        check("layout_p95_ms", &payload);
    }

    // Every listed key survives a child report, including unavailable readings.
    #[test]
    fn figure_line_round_trips() {
        let mut run = Figures::default();
        for (index, row) in FIGURES.iter().enumerate() {
            run.set(row.key, Some(index as f64 + 0.5));
        }
        let line = run.line();
        let json: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(json.as_object().unwrap().len(), FIGURES.len());
        assert_eq!(Figures::parse(&line).unwrap(), run);
        run.set("gpu_p50_ms", None);
        assert_eq!(Figures::parse(&run.line()).unwrap(), run);
    }

    // An even number of warm runs contributes the mean of the middle pair.
    #[test]
    fn warm_median() {
        assert_eq!(median(&mut []), None);
        assert_eq!(median(&mut [3.0]), Some(3.0));
        assert_eq!(median(&mut [4.0, 1.0, 8.0]), Some(4.0));
        assert_eq!(median(&mut [7.0, 1.0, 3.0, 4.0]), Some(3.5));
    }

    // Nearest rank rounds up, including on small sets and unsorted inputs.
    #[test]
    fn percentiles_use_nearest_rank() {
        assert_eq!(percentiles(&mut []), None);
        assert_eq!(percentiles(&mut [3.0]), Some([3.0; 3]));
        assert_eq!(percentiles(&mut [7.0, 2.0]), Some([2.0, 7.0, 7.0]));
        let mut hundred: Vec<_> = (1..=100).rev().map(f64::from).collect();
        assert_eq!(percentiles(&mut hundred), Some([50.0, 95.0, 99.0]));
    }
}

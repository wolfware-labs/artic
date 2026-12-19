//! The limits and reference machine for the stress example.

use crate::figures::{FIGURES, Figures, Rule, check_keys, median};
use serde_json::Value;
use std::fmt::Write as _;
use std::io;
use std::time::Duration;

/// Driver selection shared by the reference machine, parent and children.
pub(super) const VARIABLES: [&str; 4] = [
    "WGPU_BACKEND",
    "WGPU_POWER_PREF",
    "WGPU_ADAPTER_NAME",
    "VK_LOADER_DRIVERS_SELECT",
];

/// Validates the recorded hardware and the environment used by the harness.
fn check_machine(machine: &Value) -> io::Result<()> {
    let names = ["cpu", "gpu", "driver", "display"];
    let keys = names
        .into_iter()
        .chain(VARIABLES)
        .chain(["refresh_hz", "scale", "physical"]);
    check_keys(machine, keys)?;
    for key in names {
        if !machine[key].as_str().is_some_and(|s| !s.trim().is_empty()) {
            return Err(io::Error::other(format!("invalid machine.{key}")));
        }
    }
    for key in VARIABLES {
        if !machine[key].is_string() && !machine[key].is_null() {
            return Err(io::Error::other(format!("invalid machine.{key}")));
        }
    }
    for key in ["refresh_hz", "scale"] {
        if !machine[key].as_f64().is_some_and(|n| n > 0.0) {
            return Err(io::Error::other(format!("invalid machine.{key}")));
        }
    }
    if !machine["physical"].as_array().is_some_and(|size| {
        size.len() == 2 && size.iter().all(|n| n.as_u64().is_some_and(|n| n > 0))
    }) {
        return Err(io::Error::other("invalid machine.physical"));
    }
    Ok(())
}

/// The device and display reported at the end of warm-up.
#[derive(Debug, PartialEq)]
pub(super) struct Machine {
    pub(super) gpu: String,
    pub(super) driver: String,
    pub(super) refresh_hz: Option<f64>,
}

impl Machine {
    /// Formats the JSON part of the child's machine line.
    pub(super) fn line(&self) -> String {
        serde_json::json!({
            "gpu": self.gpu,
            "driver": self.driver,
            "refresh_hz": self.refresh_hz,
        })
        .to_string()
    }

    /// Reads exactly the reported fields, allowing a null refresh rate.
    pub(super) fn parse(line: &str) -> io::Result<Self> {
        let mut json: Value = serde_json::from_str(line)?;
        check_keys(&json, ["gpu", "driver", "refresh_hz"])?;
        Ok(Self {
            gpu: serde_json::from_value(json["gpu"].take())?,
            driver: serde_json::from_value(json["driver"].take())?,
            refresh_hz: serde_json::from_value(json["refresh_hz"].take())?,
        })
    }
}

/// The three phases in order of execution.
const PHASES: [&str; 3] = ["warmup", "busy", "idle"];

/// The reference measurements and the conditions under which they apply.
#[derive(Debug)]
pub(super) struct Budgets(Value);

impl Budgets {
    /// Reads the checked-in measurements.
    pub(super) fn parse(text: &str) -> io::Result<Self> {
        let file: Value = serde_json::from_str(text)?;
        check_keys(&file, ["machine", "set", "seconds", "budgets", "margins"])?;
        if !file["set"].as_str().is_some_and(|s| !s.trim().is_empty()) {
            return Err(io::Error::other("invalid set date"));
        }
        check_machine(&file["machine"]).map_err(|e| io::Error::other(format!("machine: {e}")))?;
        let seconds = &file["seconds"];
        check_keys(seconds, PHASES).map_err(|e| io::Error::other(format!("seconds: {e}")))?;
        let mut total = 60_u64;
        for key in PHASES {
            total = seconds[key]
                .as_u64()
                .filter(|n| *n > 0)
                .and_then(|n| total.checked_add(n))
                .ok_or_else(|| io::Error::other(format!("invalid seconds.{key}")))?;
        }
        if seconds["warmup"].as_u64() >= seconds["busy"].as_u64() {
            return Err(io::Error::other("warmup must be shorter than busy"));
        }
        let limits = &file["budgets"];
        let keys: Vec<_> = FIGURES
            .iter()
            .filter(|row| row.rule != Rule::Report || limits.get(row.key).is_some())
            .map(|row| row.key)
            .collect();
        for section in ["budgets", "margins"] {
            check_keys(&file[section], keys.iter().copied())
                .map_err(|e| io::Error::other(format!("{section}: {e}")))?;
            for key in &keys {
                let value = file[section][*key].as_f64();
                if !value.is_some_and(|n| n >= 0.0 && (section == "budgets" || n > 0.0)) {
                    return Err(io::Error::other(format!("invalid {section}.{key}")));
                }
            }
        }
        Ok(Self(file))
    }

    /// Returns warm-up, busy and idle durations, in that order.
    pub(super) fn phases(&self) -> [Duration; 3] {
        PHASES.map(|key| {
            Duration::from_secs(self.0["seconds"][key].as_u64().expect("validated duration"))
        })
    }

    /// Names every driver or display mismatch, with the reference and actual values.
    pub(super) fn mismatches(
        &self,
        env: &[Option<String>; 4],
        device: &Machine,
        run: &Figures,
    ) -> String {
        let machine = &self.0["machine"];
        let mut errors = String::new();
        for (key, actual) in VARIABLES.into_iter().zip(env) {
            let expected = machine[key].as_str();
            if expected != actual.as_deref() {
                writeln!(errors, "{key} expected {expected:?}, got {actual:?}").unwrap();
            }
        }
        for (key, actual) in [("gpu", &device.gpu), ("driver", &device.driver)] {
            let expected = machine[key].as_str().expect("validated device name");
            if expected != actual {
                writeln!(errors, "{key} expected {expected}, got {actual}").unwrap();
            }
        }
        let expected = machine["refresh_hz"]
            .as_f64()
            .expect("validated refresh rate");
        if device
            .refresh_hz
            .is_none_or(|hz| (expected - hz).abs() > 0.5)
        {
            writeln!(
                errors,
                "refresh_hz expected {expected}, got {:?}",
                device.refresh_hz
            )
            .unwrap();
        }
        for (key, expected) in [
            ("width", &machine["physical"][0]),
            ("height", &machine["physical"][1]),
            ("scale", &machine["scale"]),
        ] {
            let actual = run.get(key);
            if expected.as_f64() != actual {
                writeln!(errors, "{key} expected {expected}, got {actual:?}").unwrap();
            }
        }
        errors
    }

    /// Prints one row per reading. A required sample missing from any warm run fails its row.
    pub(super) fn table(&self, cold: &Figures, warm: &[Figures]) -> (String, bool) {
        let mut table = String::from("figure unit cold warm_median budget margin verdict\n");
        let mut passed = true;
        for row in FIGURES {
            let first = cold.get(row.key);
            let typical = warm
                .iter()
                .map(|run| run.get(row.key))
                .collect::<Option<Vec<_>>>()
                .and_then(|mut samples| median(&mut samples));
            let limit = self.limit(row.key);
            let reading = if row.rule == Rule::Cold {
                first
            } else {
                typical
            };
            let verdict = match (reading, limit) {
                (_, None) => "-",
                (None, _) => {
                    passed = false;
                    "FAIL (not reported)"
                }
                (Some(value), Some((budget, _))) if value > budget => {
                    passed = false;
                    "FAIL"
                }
                _ => "pass",
            };
            let show = |n: Option<f64>| n.map_or_else(|| "-".to_owned(), |n| format!("{n:.4}"));
            writeln!(
                table,
                "{} {} {} {} {} {} {verdict}",
                row.key,
                row.unit,
                show(first),
                show(typical),
                show(limit.map(|v| v.0)),
                show(limit.map(|v| v.1))
            )
            .expect("writing to a string");
        }
        (table, passed)
    }

    /// Returns the limit and the margin already included in it.
    pub(super) fn limit(&self, key: &str) -> Option<(f64, f64)> {
        Some((
            self.0["budgets"][key].as_f64()?,
            self.0["margins"][key].as_f64()?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Check each child against the reference display and each selected driver setting.
    #[test]
    fn report_environment_and_display_mismatches() {
        let budgets = Budgets::parse(&sample().to_string()).unwrap();
        let mut run = Figures::default();
        run.set("width", Some(1280.0));
        run.set("height", Some(800.0));
        run.set("scale", Some(1.0));
        let env = [
            Some("vulkan".into()),
            None,
            Some("Intel".into()),
            Some("intel_icd.json".into()),
        ];
        let machine = |gpu: &str, driver: &str, refresh_hz| Machine {
            gpu: gpu.into(),
            driver: driver.into(),
            refresh_hz,
        };
        let display = |rate| machine("GPU", "driver", rate);
        for rate in [59.5, 60.0, 60.5] {
            assert!(
                budgets
                    .mismatches(&env, &display(Some(rate)), &run)
                    .is_empty(),
                "rate {rate}"
            );
        }
        for (actual, expected) in [
            (
                machine("gpu", "driver", Some(60.0)),
                "gpu expected GPU, got gpu",
            ),
            (
                machine("GPU", "Driver", Some(60.0)),
                "driver expected driver, got Driver",
            ),
            (
                display(Some(59.49)),
                "refresh_hz expected 60, got Some(59.49)",
            ),
            (
                display(Some(60.51)),
                "refresh_hz expected 60, got Some(60.51)",
            ),
            (display(None), "refresh_hz expected 60, got None"),
        ] {
            assert_eq!(budgets.mismatches(&env, &actual, &run).trim(), expected);
        }
        run.set("width", Some(1920.0));
        run.set("height", Some(1080.0));
        run.set("scale", Some(1.5));
        let mismatches = budgets.mismatches(
            &VARIABLES.map(|_| Some("other".into())),
            &display(Some(60.0)),
            &run,
        );
        for key in VARIABLES
            .into_iter()
            .chain(["width", "height", "scale", "1280", "1920", "1.5"])
        {
            assert!(mismatches.contains(key), "{key}: {mismatches}");
        }
    }

    // Show every failed budget and missing reading. Margins have already been applied.
    #[test]
    fn report_each_budget_failure() {
        let budgets = Budgets::parse(&sample().to_string()).unwrap();
        let mut cold = Figures::default();
        for row in FIGURES {
            cold.set(row.key, Some(10.0));
        }
        let mut warm = cold.clone();
        cold.set("startup_warm_ms", None);
        warm.set("startup_cold_ms", None);
        assert!(budgets.table(&cold, &[warm.clone(), warm.clone()]).1);
        cold.set("startup_cold_ms", Some(11.0));
        warm.set("gpu_p99_ms", None);
        warm.set("cpu_idle_percent", Some(12.0));
        let (table, passed) = budgets.table(&cold, &[warm.clone(), warm]);
        assert!(!passed);
        for (key, reason) in [
            ("startup_cold_ms", "FAIL"),
            ("cpu_idle_percent", "FAIL"),
            ("gpu_p99_ms", "not reported"),
            ("layout_p95_ms", "pass"),
        ] {
            assert!(
                table
                    .lines()
                    .any(|line| line.starts_with(key) && line.contains(reason)),
                "{table}"
            );
        }
    }

    // A budget needs a nonblank date in text form.
    #[test]
    fn invalid_set_date() {
        for date in [
            Value::from(""),
            Value::from("  "),
            Value::from(1),
            Value::Null,
        ] {
            let mut file = sample();
            file["set"] = date;
            refused(&file, "invalid set date");
        }
    }

    // Reject a malformed machine or phase schedule before starting any children.
    #[test]
    fn validate_machine_and_schedule() {
        let mut file = sample();
        file["other"] = Value::Null;
        refused(&file, "other");
        for (section, key, bad) in [
            ("seconds", "warmup", Value::from(60)),
            ("seconds", "idle", Value::from(0)),
            ("seconds", "busy", Value::from(1.5)),
            ("seconds", "busy", Value::from(u64::MAX)),
            ("machine", "cpu", Value::Null),
            ("machine", "scale", Value::from(-1)),
            ("machine", "physical", serde_json::json!([1280])),
            ("machine", "physical", serde_json::json!([1280, 0])),
            ("machine", "WGPU_BACKEND", Value::from(42)),
        ] {
            let mut file = sample();
            file[section][key] = bad;
            refused(&file, key);
            file[section].as_object_mut().unwrap().remove(key);
            refused(&file, key);
        }
        let budgets = Budgets::parse(&sample().to_string()).unwrap();
        assert_eq!(budgets.phases().map(|time| time.as_secs()), [5, 60, 5]);
    }

    /// Checks that rejected input identifies the field to fix.
    fn refused(file: &Value, key: &str) {
        let error = Budgets::parse(&file.to_string()).unwrap_err();
        assert!(error.to_string().contains(key), "{key}: {error}");
    }

    // Invalid limits, recording factors and unknown fields fail before a run starts.
    #[test]
    fn budgets_must_match_the_figures() {
        let mut file = sample();
        assert!(Budgets::parse(&file.to_string()).is_ok());
        file["budgets"]["surprise"] = Value::from(3);
        refused(&file, "surprise");
        for (section, bad) in [
            ("budgets", Value::from(-1)),
            ("budgets", Value::from("slow")),
            ("margins", Value::from(0)),
            ("margins", Value::Null),
        ] {
            let mut file = sample();
            file[section]["frame_p95_ms"] = bad;
            refused(&file, "frame_p95_ms");
            file[section]
                .as_object_mut()
                .unwrap()
                .remove("frame_p95_ms");
            refused(&file, "frame_p95_ms");
        }
        let mut file = sample();
        file["margins"]["extra"] = Value::from(1);
        refused(&file, "extra");
    }

    /// A budget with one limit for every required measurement.
    fn sample() -> Value {
        let mut file = serde_json::json!({
            "machine": {
                "cpu": "CPU", "gpu": "GPU", "driver": "driver",
                "display": "Wayland", "refresh_hz": 60, "scale": 1,
                "physical": [1280, 800], "WGPU_BACKEND": "vulkan",
                "WGPU_POWER_PREF": null, "WGPU_ADAPTER_NAME": "Intel",
                "VK_LOADER_DRIVERS_SELECT": "intel_icd.json"
            },
            "set": "2026-12-17",
            "seconds": {"warmup": 5, "busy": 60, "idle": 5},
            "budgets": {}, "margins": {}
        });
        for row in FIGURES.iter().filter(|row| row.rule != Rule::Report) {
            file["budgets"][row.key] = Value::from(10);
            file["margins"][row.key] = Value::from(1.5);
        }
        file
    }

    // Every reported key can carry a limit, and every limit has a margin on record.
    #[test]
    fn all_figures_can_have_limits() {
        let mut file = sample();
        for row in FIGURES {
            file["budgets"][row.key] = Value::from(0);
            file["margins"][row.key] = Value::from(1);
        }
        let budgets = Budgets::parse(&file.to_string()).unwrap();
        for row in FIGURES {
            assert_eq!(budgets.limit(row.key), Some((0.0, 1.0)), "{}", row.key);
        }
    }
}

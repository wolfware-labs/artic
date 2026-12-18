//! Process memory and CPU time from Linux procfs.

use std::io;

/// Reads one kB field from a status or rollup file, converting it to bytes.
fn bytes(text: &str, field: &str) -> io::Result<u64> {
    let invalid = || io::Error::other(format!("missing or invalid {field} in procfs"));
    let value = text
        .lines()
        .find_map(|line| line.strip_prefix(field))
        .ok_or_else(invalid)?;
    let mut parts = value.split_ascii_whitespace();
    let number = parts
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .ok_or_else(invalid)?;
    if parts.next() != Some("kB") || parts.next().is_some() {
        return Err(invalid());
    }
    number.checked_mul(1024).ok_or_else(invalid)
}

/// Returns resident, anonymous and file-backed bytes in that order.
pub(super) fn resident(status: &str) -> io::Result<[u64; 3]> {
    Ok([
        bytes(status, "VmRSS:")?,
        bytes(status, "RssAnon:")?,
        bytes(status, "RssFile:")?,
    ])
}

/// Returns the proportional share of resident memory in bytes.
pub(super) fn proportional(rollup: &str) -> io::Result<u64> {
    bytes(rollup, "Pss:")
}

/// Adds user and system ticks at fields 14 and 15. The command in field 2 may contain ')'.
pub(super) fn ticks(stat: &str) -> io::Result<u64> {
    let invalid = || io::Error::other("invalid CPU times in /proc/self/stat");
    let (_, rest) = stat.rsplit_once(')').ok_or_else(invalid)?;
    let mut fields = rest.split_ascii_whitespace().skip(11);
    let mut read = || {
        fields
            .next()
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or_else(invalid)
    };
    read()?.checked_add(read()?).ok_or_else(invalid)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The last parenthesis ends the command, even when the command contains spaces and ')'.
    #[test]
    fn process_ticks() {
        let stat = "123 (a ) b) R 4 5 6 7 8 9 10 11 12 13 140 15 16 17";
        assert_eq!(ticks(stat).unwrap(), 155);
        assert!(ticks("123 (a) R").is_err());
        assert!(ticks(&stat.replace("140", "bad")).is_err());
        assert!(ticks(&stat.replace("140", "18446744073709551615")).is_err());
    }

    // The rollup's Pss line counts shared pages in proportion to this process's share.
    #[test]
    fn proportional_bytes() {
        let rollup = "Rss: 11 kB\nPss:   8 kB\nPss_Anon: 6 kB\n";
        assert_eq!(proportional(rollup).unwrap(), 8192);
        assert!(proportional("Pss_Anon: 6 kB").is_err());
    }

    // Linux reports resident pages in kB, with anonymous and file-backed pages separate.
    #[test]
    fn resident_bytes() {
        let status = "Name:\tstress\nVmRSS:\t 14 kB\nRssAnon: 9 kB\nRssFile: 4 kB\n";
        assert_eq!(resident(status).unwrap(), [14 * 1024, 9 * 1024, 4 * 1024]);
        for bad in ["", "bad kB", "9 MB", "9 kB extra", "18014398509481984 kB"] {
            assert!(resident(&status.replace("9 kB", bad)).is_err(), "{bad}");
        }
        assert!(resident("VmRSS: 1 kB\nRssFile: 1 kB").is_err());
    }
}

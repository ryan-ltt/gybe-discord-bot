//! Small shared helpers: Toronto time, snowflakes, JSON files, number formatting.

use chrono::{DateTime, Datelike, NaiveDate, TimeZone, Utc};
use chrono_tz::America::Toronto;
use serde::{Serialize, de::DeserializeOwned};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T = ()> = std::result::Result<T, Error>;

pub const COLOR: u32 = 0x4a90d9;
const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;

pub fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

/// When a Discord id was created, in ms since the Unix epoch.
pub fn snowflake_ms(id: u64) -> i64 {
    (id >> 22) as i64 + DISCORD_EPOCH_MS
}

/// Calendar date in Toronto (EST/EDT) of a Unix ms timestamp.
pub fn toronto_date(ms: i64) -> NaiveDate {
    Toronto.timestamp_millis_opt(ms).unwrap().date_naive()
}

pub fn toronto_today() -> NaiveDate {
    toronto_date(now_ms())
}

/// "December 2026"
pub fn month_label(date: NaiveDate) -> String {
    date.format("%B %Y").to_string()
}

/// How long until the next `hour`:00 in Toronto.
pub fn until_next_toronto_hour(hour: u32) -> Duration {
    let now = Utc::now();
    let local = now.with_timezone(&Toronto);
    let mut day = local.date_naive();
    loop {
        let naive = day.and_hms_opt(hour, 0, 0).unwrap();
        if let Some(at) = Toronto.from_local_datetime(&naive).earliest() {
            let at: DateTime<Utc> = at.with_timezone(&Utc);
            if at > now {
                return (at - now).to_std().unwrap_or(Duration::from_secs(1));
            }
        }
        day = day.succ_opt().unwrap();
    }
}

/// 12,345
pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// First `max` characters of `s`.
pub fn truncate(s: &str, max: usize) -> &str {
    match s.char_indices().nth(max) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

/// Whether `s` is exactly YYYY-MM-DD in digits.
pub fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() })
}

pub fn year_month(date: NaiveDate) -> (i32, u32) {
    (date.year(), date.month())
}

// ---------------------------------------------------------------------------
// Files

/// Live state (DATA_DIR, e.g. a Railway volume), default src/data.
pub fn data_dir() -> PathBuf {
    std::env::var_os("DATA_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("src/data"))
}

/// Files that always live next to the source, whatever DATA_DIR says.
pub fn source_data_dir() -> PathBuf {
    PathBuf::from("src/data")
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let file = std::fs::File::open(path).ok()?;
    serde_json::from_reader(std::io::BufReader::new(file)).ok()
}

pub fn write_json<T: Serialize>(path: &Path, value: &T, pretty: bool) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let bytes = if pretty { serde_json::to_vec_pretty(value)? } else { serde_json::to_vec(value)? };
    std::fs::write(path, bytes)
}

// ---------------------------------------------------------------------------
// Snowflakes stored as JSON strings, the way the JS bot writes them

pub mod sf {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(id: &u64, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(id)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        let s = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        s.parse().map_err(D::Error::custom)
    }
}

pub mod sf_vec {
    use serde::{Deserialize, Deserializer, Serializer, de::Error, ser::SerializeSeq};

    pub fn serialize<S: Serializer>(ids: &[u64], s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(ids.len()))?;
        for id in ids {
            seq.serialize_element(&id.to_string())?;
        }
        seq.end()
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u64>, D::Error> {
        let strings = <Vec<std::borrow::Cow<'de, str>>>::deserialize(d)?;
        strings.iter().map(|s| s.parse().map_err(D::Error::custom)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_thousands() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(1234567), "1,234,567");
    }

    #[test]
    fn checks_dates() {
        assert!(is_date("1997-10-05"));
        assert!(!is_date("1997-10-5"));
        assert!(!is_date("1997/10/05"));
    }

    #[test]
    fn snowflake_time() {
        // 175928847299117063 is Discord's docs example: 2016-04-30T11:18:25.796Z
        assert_eq!(snowflake_ms(175928847299117063), 1462015105796);
    }
}

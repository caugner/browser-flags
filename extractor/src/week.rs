use chrono::{DateTime, Datelike, Utc};

fn datetime(unix_secs: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(unix_secs, 0).unwrap_or_default()
}

/// ISO week of a UTC unix timestamp, e.g. `2023-W38` (ISO year, zero-padded week).
pub fn iso_week(unix_secs: i64) -> String {
    let week = datetime(unix_secs).iso_week();
    format!("{}-W{:02}", week.year(), week.week())
}

/// `YYYY-MM-DDTHH:MM:SSZ` in UTC.
pub fn iso_datetime(unix_secs: i64) -> String {
    datetime(unix_secs).format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Case {
        name: &'static str,
        date: &'static str,
        week: &'static str,
    }

    fn unix(date: &str) -> i64 {
        DateTime::parse_from_rfc3339(&format!("{date}T12:00:00Z"))
            .unwrap()
            .timestamp()
    }

    #[test]
    fn iso_week_edges() {
        let cases = [
            Case {
                name: "2020-12-31 is in week 53 of 2020",
                date: "2020-12-31",
                week: "2020-W53",
            },
            Case {
                name: "2021-01-03 still belongs to 2020-W53",
                date: "2021-01-03",
                week: "2020-W53",
            },
            Case {
                name: "2021-01-04 starts 2021-W01",
                date: "2021-01-04",
                week: "2021-W01",
            },
            Case {
                name: "2026-12-28 is 2026-W53",
                date: "2026-12-28",
                week: "2026-W53",
            },
            Case {
                name: "2024-12-30 belongs to 2025-W01",
                date: "2024-12-30",
                week: "2025-W01",
            },
            Case {
                name: "week numbers are zero-padded",
                date: "2023-01-09",
                week: "2023-W02",
            },
            Case {
                name: "1998-03-28 (initial import)",
                date: "1998-03-28",
                week: "1998-W13",
            },
        ];
        for case in cases {
            assert_eq!(iso_week(unix(case.date)), case.week, "{}", case.name);
        }
    }

    #[test]
    fn week_boundary_is_utc_midnight_monday() {
        let sunday_end = DateTime::parse_from_rfc3339("2023-09-17T23:59:59Z")
            .unwrap()
            .timestamp();
        assert_eq!(iso_week(sunday_end), "2023-W37");
        assert_eq!(iso_week(sunday_end + 1), "2023-W38");
    }

    #[test]
    fn datetime_format() {
        assert_eq!(iso_datetime(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_datetime(1_695_055_514), "2023-09-18T16:45:14Z");
    }
}

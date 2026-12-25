use chrono::{DateTime, Utc};
use jiff::{Timestamp, tz::TimeZone};

/// Parsed 5-field cron expression (`minute hour day-of-month month day-of-week`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronSchedule {
    minutes: Vec<u32>,
    hours: Vec<u32>,
    days_of_month: Vec<u32>,
    months: Vec<u32>,
    days_of_week: Vec<u32>,
}

impl CronSchedule {
    /// Parses a standard 5-field cron expression (`*`, `*/n`, `a`, `a-b`, `a-b/n`, comma lists).
    pub fn parse(expr: &str) -> Result<Self, String> {
        let trimmed = expr.trim();
        let fields: Vec<&str> = trimmed.split_whitespace().collect();
        if fields.len() != 5 {
            return Err(format!(
                "cron expression must have 5 whitespace-separated fields, got {}",
                fields.len()
            ));
        }

        let minutes = parse_field(fields[0], 0, 59, false)?;
        let hours = parse_field(fields[1], 0, 23, false)?;
        let days_of_month = parse_field(fields[2], 1, 31, false)?;
        let months = parse_field(fields[3], 1, 12, false)?;
        let days_of_week = parse_field(fields[4], 0, 7, true)?;

        Ok(Self {
            minutes,
            hours,
            days_of_month,
            months,
            days_of_week,
        })
    }

    /// Returns `true` if the instant `dt` matches the schedule on the clock of `timezone` (an IANA
    /// name like `Europe/Vienna`; an unknown one counts as UTC). Minute precision.
    ///
    /// As in every cron, a day matches either field when both day of month and weekday are limited.
    pub fn matches(&self, dt: DateTime<Utc>, timezone: &str) -> bool {
        let Ok(instant) = Timestamp::from_second(dt.timestamp()) else {
            return false;
        };
        let local = instant.to_zoned_datetime(TimeZone::get(timezone).unwrap_or(TimeZone::UTC));
        let has = |values: &[u32], v: i8| u32::try_from(v).is_ok_and(|v| values.contains(&v));

        let dom = has(&self.days_of_month, local.day());
        let dow = has(&self.days_of_week, local.weekday().to_sunday_zero_offset());
        let both_limited = self.days_of_month.len() < 31 && self.days_of_week.len() < 7;
        let day = if both_limited { dom || dow } else { dom && dow };

        day && has(&self.minutes, local.minute())
            && has(&self.hours, local.hour())
            && has(&self.months, local.month())
    }
}

/// Checks that `timezone` is a known IANA time zone name.
pub fn validate_timezone(timezone: &str) -> Result<(), String> {
    TimeZone::get(timezone)
        .map(|_| ())
        .map_err(|_| format!("unknown time zone '{timezone}'"))
}

fn parse_field(field: &str, min: u32, max: u32, is_dow: bool) -> Result<Vec<u32>, String> {
    let mut values = Vec::new();
    for part in field.split(',') {
        if part.is_empty() {
            return Err(format!("empty segment in cron field '{field}'"));
        }
        let (range_part, step) = match part.split_once('/') {
            Some((lhs, rhs)) => {
                let s: u32 = rhs
                    .parse()
                    .map_err(|_| format!("invalid cron step '{rhs}' in '{field}'"))?;
                if s == 0 {
                    return Err(format!("cron step must be > 0 in '{field}'"));
                }
                (lhs, s)
            }
            None => (part, 1),
        };

        let (start, end) = if range_part == "*" {
            (min, max)
        } else if let Some((a_str, b_str)) = range_part.split_once('-') {
            let a = parse_val(a_str, min, max)?;
            let b = parse_val(b_str, min, max)?;
            if a > b {
                return Err(format!("invalid cron range '{range_part}' in '{field}'"));
            }
            (a, b)
        } else {
            let v = parse_val(range_part, min, max)?;
            if step > 1 { (v, max) } else { (v, v) }
        };

        let mut cur = start;
        while cur <= end {
            let normalized = if is_dow && cur == 7 { 0 } else { cur };
            if !values.contains(&normalized) {
                values.push(normalized);
            }
            cur = cur.saturating_add(step);
        }
    }
    if values.is_empty() {
        return Err(format!("cron field '{field}' matched no values"));
    }
    values.sort_unstable();
    Ok(values)
}

fn parse_val(s: &str, min: u32, max: u32) -> Result<u32, String> {
    let v: u32 = s
        .parse()
        .map_err(|_| format!("invalid cron number '{s}'"))?;
    if v < min || v > max {
        return Err(format!("cron value {v} out of range {min}..={max}"));
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone as _;

    use super::*;

    #[test]
    fn parses_and_matches_cron_expressions() {
        let sched = CronSchedule::parse("*/15 2-4 * * 1-5,7").unwrap();
        let mon = Utc.with_ymd_and_hms(2026, 12, 7, 3, 30, 0).unwrap();
        let sun = Utc.with_ymd_and_hms(2026, 12, 6, 2, 0, 0).unwrap();
        let sat = Utc.with_ymd_and_hms(2026, 12, 5, 2, 0, 0).unwrap();
        assert!(sched.matches(mon, "UTC"));
        assert!(sched.matches(sun, "UTC"));
        assert!(!sched.matches(sat, "UTC"));
    }

    #[test]
    fn follows_the_clock_of_the_time_zone_through_the_year() {
        let four = CronSchedule::parse("0 4 * * *").unwrap();
        let winter = Utc.with_ymd_and_hms(2026, 12, 24, 3, 0, 0).unwrap();
        let summer = Utc.with_ymd_and_hms(2026, 7, 1, 2, 0, 0).unwrap();
        assert!(four.matches(winter, "Europe/Vienna"));
        assert!(four.matches(summer, "Europe/Vienna"));
        assert!(!four.matches(winter, "UTC"));
        // Late in the evening in New York is already the next weekday in UTC.
        let sunday = CronSchedule::parse("30 22 * * 0").unwrap();
        let monday_utc = Utc.with_ymd_and_hms(2026, 12, 7, 3, 30, 0).unwrap();
        assert!(sunday.matches(monday_utc, "America/New_York"));
        assert!(validate_timezone("Europe/Vienna").is_ok());
        assert!(validate_timezone("Mars/Olympus").is_err());
    }

    #[test]
    fn day_of_month_and_weekday_add_up_when_both_are_set() {
        let sched = CronSchedule::parse("0 0 1 * 1").unwrap();
        let first_tuesday = Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap();
        let monday = Utc.with_ymd_and_hms(2026, 12, 7, 0, 0, 0).unwrap();
        let wednesday = Utc.with_ymd_and_hms(2026, 12, 2, 0, 0, 0).unwrap();
        assert!(sched.matches(first_tuesday, "UTC"));
        assert!(sched.matches(monday, "UTC"));
        assert!(!sched.matches(wednesday, "UTC"));
    }

    #[test]
    fn rejects_invalid_cron_expressions() {
        assert!(CronSchedule::parse("* * *").is_err());
        assert!(CronSchedule::parse("60 * * * *").is_err());
        assert!(CronSchedule::parse("*/0 * * * *").is_err());
        assert!(CronSchedule::parse("5-2 * * * *").is_err());
    }
}

//! Calendar groups use the Mac's local dates, including its DST offset.
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy)]
struct Day {
    serial: i64,
    year: i32,
    month: usize,
    weekday: i32,
}
fn day(timestamp_ms: i64) -> Option<Day> {
    if timestamp_ms <= 0 {
        return None;
    }
    let seconds: libc::time_t = timestamp_ms.div_euclid(1000);
    let mut tm = std::mem::MaybeUninit::<libc::tm>::uninit();
    // localtime_r writes only to this caller-owned value and applies the system timezone.
    if unsafe { libc::localtime_r(&seconds, tm.as_mut_ptr()) }.is_null() {
        return None;
    }
    let tm = unsafe { tm.assume_init() };
    Some(Day {
        serial: (seconds + tm.tm_gmtoff).div_euclid(86400),
        year: tm.tm_year + 1900,
        month: tm.tm_mon as usize,
        weekday: tm.tm_wday,
    })
}

pub(crate) struct Groups(Day);
impl Groups {
    pub fn now() -> Self {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        Self(day(timestamp).expect("current local calendar date"))
    }
    pub fn today(&self) -> i64 {
        self.0.serial
    }
    pub fn heading(&self, timestamp_ms: i64) -> String {
        self.classify(day(timestamp_ms))
    }
    fn classify(&self, date: Option<Day>) -> String {
        let Some(date) = date else {
            return "Undated".into();
        };
        let now = self.0;
        if date.serial == now.serial {
            return "Today".into();
        }
        if date.serial == now.serial - 1 {
            return "Yesterday".into();
        }
        // Monday starts the calendar week; buckets never overlap.
        let week = now.serial - i64::from((now.weekday + 6) % 7);
        if (week..now.serial).contains(&date.serial) {
            return "This Week".into();
        }
        if date.year == now.year && date.month == now.month {
            return "This Month".into();
        }
        let months = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        format!("{} {}", months[date.month], date.year)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calendar_groups_have_non_overlapping_day_week_month_and_year_boundaries() {
        // Friday the 13th: Monday is four calendar days back.
        let now = Day {
            serial: 100,
            year: 2026,
            month: 10,
            weekday: 5,
        };
        let groups = Groups(now);
        let label = |serial| groups.classify(Some(Day { serial, ..now }));
        assert_eq!(label(100), "Today");
        assert_eq!(label(99), "Yesterday");
        assert_eq!(label(96), "This Week");
        assert_eq!(label(95), "This Month");
        assert_eq!(
            groups.classify(Some(Day {
                serial: 70,
                month: 9,
                ..now
            })),
            "October 2026"
        );
        assert_eq!(
            groups.classify(Some(Day {
                serial: -200,
                month: 11,
                year: 2025,
                ..now
            })),
            "December 2025"
        );
        assert_eq!(groups.classify(None), "Undated");
        let monday = Groups(Day { weekday: 1, ..now });
        assert_eq!(
            monday.classify(Some(Day { serial: 98, ..now })),
            "This Month"
        );
    }
}

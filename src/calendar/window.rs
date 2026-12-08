//! The time window `calendar list` queries, and the order it lists events in.

use jiff::{Span, Timestamp};

use super::time::{EventZone, TimeInput, TimeRange};
use crate::error::CalendarError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub start: Timestamp,
    pub end: Timestamp,
    /// List the latest events first.
    pub newest_first: bool,
}

impl Window {
    /// `--from WHEN --days N`: the N days after `from`, or with `reverse` the N
    /// days before it (listed newest first). Days follow the zone's calendar,
    /// so a day across a DST change is 23 or 25 hours.
    pub fn from_days(
        from: TimeInput,
        days: i64,
        reverse: bool,
        zone: &EventZone,
    ) -> Result<Self, CalendarError> {
        if days < 1 {
            return Err(CalendarError::BadDays);
        }
        let from = from.start(zone)?;
        let span = Span::new().try_days(days)?;
        let (start, end) = if reverse {
            (from.checked_sub(span)?, from)
        } else {
            let end = from.checked_add(span)?;
            (from, end)
        };
        Self::checked(start.timestamp(), end.timestamp(), reverse)
    }

    /// `--range START..END`; a date-only END includes that whole day.
    pub fn range(range: TimeRange, reverse: bool, zone: &EventZone) -> Result<Self, CalendarError> {
        let start = range.start.start(zone)?.timestamp();
        let end = range.end.end_inclusive(zone)?.timestamp();
        Self::checked(start, end, reverse)
    }

    fn checked(
        start: Timestamp,
        end: Timestamp,
        newest_first: bool,
    ) -> Result<Self, CalendarError> {
        if end <= start {
            return Err(CalendarError::EmptyWindow);
        }
        Ok(Self {
            start,
            end,
            newest_first,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn zone() -> EventZone {
        EventZone::resolve(Some("UTC")).unwrap()
    }

    fn ts(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn reverse_counts_days_back_from_the_start() {
        let from: TimeInput = "2026-12-10".parse().unwrap();
        let forward = Window::from_days(from, 7, false, &zone()).unwrap();
        assert_eq!(
            (forward.start, forward.end),
            (ts("2026-12-10T00:00Z"), ts("2026-12-17T00:00Z"))
        );
        let back = Window::from_days(from, 7, true, &zone()).unwrap();
        assert_eq!(
            (back.start, back.end),
            (ts("2026-12-03T00:00Z"), ts("2026-12-10T00:00Z"))
        );
        assert!(back.newest_first);
    }

    #[test]
    fn rejects_empty_windows() {
        let from: TimeInput = "2026-12-10".parse().unwrap();
        assert!(Window::from_days(from, 0, false, &zone()).is_err());
        let range: TimeRange = "2026-12-10 12:00..2026-12-10 09:00".parse().unwrap();
        assert!(Window::range(range, false, &zone()).is_err());
    }
}

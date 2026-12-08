//! Start/end planning for `calendar new` and `calendar edit`: turns the time
//! options (and, when editing, the event's current times) into the start and
//! end Graph stores. A time given with an offset (or `Z`) is written in UTC;
//! any other time is a wall-clock time written in the event zone.

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Span, Timestamp, ZonedDateTime};

use super::time::{EventZone, TimeInput};
use crate::error::CalendarError;

const DEFAULT_LENGTH_MINUTES: i64 = 30;

/// One end of an event as Graph stores it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    /// A wall-clock time in the event zone.
    Local(DateTime),
    /// An exact instant, written with `timeZone: "UTC"`.
    Utc(Timestamp),
}

impl Moment {
    fn zoned(self, zone: &EventZone) -> Result<ZonedDateTime, CalendarError> {
        match self {
            Self::Local(local) => zone.at(local),
            Self::Utc(instant) => Ok(instant.to_zoned_datetime(TimeZone::UTC)),
        }
    }

    /// The same kind of moment, `span` later (calendar units follow the
    /// moment's own zone).
    fn after(self, zone: &EventZone, span: Span) -> Result<Self, CalendarError> {
        let later = self.zoned(zone)?.checked_add(span)?;
        Ok(self.with(later))
    }

    fn plus(self, zone: &EventZone, length: SignedDuration) -> Result<Self, CalendarError> {
        let later = self.zoned(zone)?.checked_add(length)?;
        Ok(self.with(later))
    }

    fn with(self, at: ZonedDateTime) -> Self {
        match self {
            Self::Local(_) => Self::Local(at.datetime()),
            Self::Utc(_) => Self::Utc(at.timestamp()),
        }
    }
}

/// An event's start and end. All-day events are always `Local` midnights; the
/// end is exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventTimes {
    pub start: Moment,
    pub end: Moment,
    pub all_day: bool,
}

/// The time options of `new`/`edit`; every field is optional on `edit`.
#[derive(Debug, Clone, Copy, Default)]
pub struct TimeChange {
    pub start: Option<TimeInput>,
    /// Inclusive for all-day events: `--end 2026-12-11` ends after that day.
    pub end: Option<TimeInput>,
    pub duration: Option<Span>,
    pub all_day: Option<bool>,
}

impl TimeChange {
    fn is_empty(&self) -> bool {
        self.start.is_none()
            && self.end.is_none()
            && self.duration.is_none()
            && self.all_day.is_none()
    }
}

/// Plan the event's times. `current` is `None` for a new event. Returns `None`
/// when an edit leaves the times alone. Without an end or duration, an edit
/// keeps the event's length; a new event lasts 30 minutes (or one day).
pub fn plan(
    zone: &EventZone,
    current: Option<EventTimes>,
    change: TimeChange,
) -> Result<Option<EventTimes>, CalendarError> {
    if change.is_empty() && current.is_some() {
        return Ok(None);
    }
    let all_day = change
        .all_day
        .or(current.map(|c| c.all_day))
        .unwrap_or(false);
    let times = if all_day {
        plan_all_day(zone, current, change)?
    } else {
        plan_timed(zone, current, change)?
    };
    if times.end.zoned(zone)? <= times.start.zoned(zone)? {
        return Err(CalendarError::EndBeforeStart);
    }
    Ok(Some(times))
}

/// A current all-day boundary as a date (Graph returns midnights).
fn local_date(moment: Moment, zone: &EventZone) -> Result<Date, CalendarError> {
    Ok(moment.zoned(zone)?.date())
}

fn plan_all_day(
    zone: &EventZone,
    current: Option<EventTimes>,
    change: TimeChange,
) -> Result<EventTimes, CalendarError> {
    let date_of = |input: TimeInput| input.date(zone)?.ok_or(CalendarError::NeedsDate);
    let start = match (change.start, current) {
        (Some(input), _) => date_of(input)?,
        (None, Some(current)) => local_date(current.start, zone)?,
        (None, None) => return Err(CalendarError::MissingStart),
    };
    let start = start.to_datetime(Time::midnight());
    let end = match (change.end, change.duration, current) {
        (Some(input), _, _) => date_of(input)?.tomorrow()?.to_datetime(Time::midnight()),
        (None, Some(span), _) => {
            let end = start.checked_add(span)?;
            if end.time() != Time::midnight() {
                return Err(CalendarError::PartialDays);
            }
            end
        }
        (None, None, Some(current)) if current.all_day => {
            let days = local_date(current.start, zone)?.until(local_date(current.end, zone)?)?;
            start.checked_add(days)?
        }
        (None, None, _) => start.checked_add(Span::new().try_days(1)?)?,
    };
    Ok(EventTimes {
        start: Moment::Local(start),
        end: Moment::Local(end),
        all_day: true,
    })
}

fn plan_timed(
    zone: &EventZone,
    current: Option<EventTimes>,
    change: TimeChange,
) -> Result<EventTimes, CalendarError> {
    let moment_of = |input: TimeInput| match input {
        TimeInput::Instant(instant) => Ok(Moment::Utc(instant)),
        other => other
            .local(zone)?
            .map(Moment::Local)
            .ok_or(CalendarError::NeedsTime),
    };
    let timed_current = current.filter(|c| !c.all_day);
    let start = match (change.start, timed_current) {
        (Some(input), _) => moment_of(input)?,
        (None, Some(current)) => current.start,
        (None, None) => return Err(CalendarError::MissingStart),
    };
    let end = match (change.end, change.duration, timed_current) {
        (Some(input), _, _) => moment_of(input)?,
        (None, Some(span), _) => start.after(zone, span)?,
        (None, None, Some(current)) if change.start.is_none() => current.end,
        (None, None, Some(current)) => {
            let length = current
                .start
                .zoned(zone)?
                .duration_until(&current.end.zoned(zone)?);
            start.plus(zone, length)?
        }
        (None, None, None) => {
            start.after(zone, Span::new().try_minutes(DEFAULT_LENGTH_MINUTES)?)?
        }
    };
    Ok(EventTimes {
        start,
        end,
        all_day: false,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn zone() -> EventZone {
        EventZone::resolve(Some("Europe/London")).unwrap()
    }

    fn input(text: &str) -> Option<TimeInput> {
        Some(text.parse().unwrap())
    }

    fn timed(start: (i8, i8), end: (i8, i8)) -> EventTimes {
        EventTimes {
            start: Moment::Local(date(2026, 12, 10).at(start.0, start.1, 0, 0)),
            end: Moment::Local(date(2026, 12, 10).at(end.0, end.1, 0, 0)),
            all_day: false,
        }
    }

    fn utc(text: &str) -> Moment {
        Moment::Utc(text.parse().unwrap())
    }

    #[test]
    fn offset_times_are_written_in_utc() {
        let change = TimeChange {
            start: input("2026-12-10T14:00:00+02:00"),
            ..TimeChange::default()
        };
        let times = plan(&zone(), None, change).unwrap().unwrap();
        assert_eq!(times.start, utc("2026-12-10T12:00:00Z"));
        assert_eq!(times.end, utc("2026-12-10T12:30:00Z"));
    }

    #[test]
    fn moving_to_a_utc_start_keeps_the_length() {
        let change = TimeChange {
            start: input("2026-12-10T16:00:00Z"),
            ..TimeChange::default()
        };
        let moved = plan(&zone(), Some(timed((9, 0), (10, 15))), change)
            .unwrap()
            .unwrap();
        assert_eq!(
            (moved.start, moved.end),
            (utc("2026-12-10T16:00:00Z"), utc("2026-12-10T17:15:00Z"))
        );
    }

    #[test]
    fn new_timed_event_defaults_to_thirty_minutes() {
        let change = TimeChange {
            start: input("2026-12-10 14:00"),
            ..TimeChange::default()
        };
        assert_eq!(
            plan(&zone(), None, change).unwrap(),
            Some(timed((14, 0), (14, 30)))
        );
    }

    #[test]
    fn moving_an_event_keeps_its_length() {
        let change = TimeChange {
            start: input("2026-12-10 16:00"),
            ..TimeChange::default()
        };
        let moved = plan(&zone(), Some(timed((9, 0), (10, 15))), change).unwrap();
        assert_eq!(moved, Some(timed((16, 0), (17, 15))));
    }

    #[test]
    fn editing_only_the_end_keeps_the_start() {
        let change = TimeChange {
            end: input("2026-12-10 11:00"),
            ..TimeChange::default()
        };
        let edited = plan(&zone(), Some(timed((9, 0), (10, 0))), change).unwrap();
        assert_eq!(edited, Some(timed((9, 0), (11, 0))));
    }

    #[test]
    fn all_day_end_date_is_inclusive() {
        let change = TimeChange {
            start: input("2026-12-10"),
            end: input("2026-12-11"),
            all_day: Some(true),
            ..TimeChange::default()
        };
        let times = plan(&zone(), None, change).unwrap().unwrap();
        assert_eq!(
            times.start,
            Moment::Local(date(2026, 12, 10).at(0, 0, 0, 0))
        );
        assert_eq!(times.end, Moment::Local(date(2026, 12, 12).at(0, 0, 0, 0)));
    }

    #[test]
    fn rejects_mismatched_inputs() {
        let date_for_timed = TimeChange {
            start: input("2026-12-10"),
            ..TimeChange::default()
        };
        assert!(plan(&zone(), None, date_for_timed).is_err());
        let partial_day = TimeChange {
            start: input("2026-12-10"),
            duration: Some("36h".parse().unwrap()),
            all_day: Some(true),
            ..TimeChange::default()
        };
        assert!(plan(&zone(), None, partial_day).is_err());
        let backwards = TimeChange {
            start: input("2026-12-10 14:00"),
            end: input("2026-12-10 13:00"),
            ..TimeChange::default()
        };
        assert!(plan(&zone(), None, backwards).is_err());
    }

    #[test]
    fn untouched_edit_plans_nothing() {
        assert_eq!(
            plan(&zone(), Some(timed((9, 0), (10, 0))), TimeChange::default()).unwrap(),
            None
        );
    }
}

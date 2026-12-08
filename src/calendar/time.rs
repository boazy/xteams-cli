//! The event time zone and user-supplied points in time.

use std::str::FromStr;

use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};

use crate::error::CalendarError;

/// The zone events are written in and read back in (`Prefer: outlook.timezone`):
/// `--timezone`, else the system zone. Graph needs its IANA name.
#[derive(Debug, Clone)]
pub struct EventZone {
    name: String,
    tz: TimeZone,
}

impl EventZone {
    pub fn resolve(explicit: Option<&str>) -> Result<Self, CalendarError> {
        match explicit {
            Some(name) => {
                let tz =
                    TimeZone::get(name).map_err(|_| CalendarError::UnknownZone(name.to_owned()))?;
                Ok(Self {
                    name: name.to_owned(),
                    tz,
                })
            }
            None => {
                let tz = TimeZone::system();
                let name = tz
                    .iana_name()
                    .ok_or(CalendarError::NoSystemZone)?
                    .to_owned();
                Ok(Self { name, tz })
            }
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn now(&self) -> ZonedDateTime {
        Timestamp::now().to_zoned_datetime(self.tz.clone())
    }

    pub fn today(&self) -> Date {
        self.now().date()
    }

    /// A wall-clock time in this zone.
    pub fn at(&self, local: DateTime) -> Result<ZonedDateTime, CalendarError> {
        Ok(local.to_zoned_datetime(self.tz.clone())?)
    }

    pub fn at_instant(&self, instant: Timestamp) -> ZonedDateTime {
        instant.to_zoned_datetime(self.tz.clone())
    }

    pub fn start_of(&self, date: Date) -> Result<ZonedDateTime, CalendarError> {
        Ok(date.to_zoned_datetime(self.tz.clone())?)
    }
}

/// A user-supplied point in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeInput {
    Now,
    /// `today` (0), `tomorrow` (1), `yesterday` (-1).
    RelativeDay(i8),
    /// `YYYY-MM-DD`.
    Date(Date),
    /// `YYYY-MM-DD[T ]HH:MM[:SS]`, a wall-clock time in the event zone.
    Local(DateTime),
    /// RFC 3339 with an offset or `Z`.
    Instant(Timestamp),
}

impl FromStr for TimeInput {
    type Err = CalendarError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let text = input.trim();
        let bad = || CalendarError::BadTime(input.to_owned());
        match text.to_ascii_lowercase().as_str() {
            "now" => return Ok(Self::Now),
            "today" => return Ok(Self::RelativeDay(0)),
            "tomorrow" => return Ok(Self::RelativeDay(1)),
            "yesterday" => return Ok(Self::RelativeDay(-1)),
            _ => {}
        }
        if !text.contains(':') {
            return text.parse().map(Self::Date).map_err(|_| bad());
        }
        if let Ok(instant) = text.parse::<Timestamp>() {
            return Ok(Self::Instant(instant));
        }
        text.parse().map(Self::Local).map_err(|_| bad())
    }
}

impl TimeInput {
    /// The calendar date this input names, if it names a whole day. `now` names
    /// today.
    pub fn date(self, zone: &EventZone) -> Result<Option<Date>, CalendarError> {
        Ok(match self {
            Self::Now => Some(zone.today()),
            Self::RelativeDay(offset) => Some(
                zone.today()
                    .checked_add(jiff::Span::new().try_days(offset)?)?,
            ),
            Self::Date(date) => Some(date),
            Self::Local(_) | Self::Instant(_) => None,
        })
    }

    /// The wall-clock time in `zone`; `None` for a bare date.
    pub fn local(self, zone: &EventZone) -> Result<Option<DateTime>, CalendarError> {
        Ok(match self {
            Self::Now => Some(zone.now().datetime()),
            Self::Local(local) => Some(local),
            Self::Instant(instant) => Some(zone.at_instant(instant).datetime()),
            Self::RelativeDay(_) | Self::Date(_) => None,
        })
    }

    /// The instant this input starts at: dates start at midnight in `zone`.
    pub fn start(self, zone: &EventZone) -> Result<ZonedDateTime, CalendarError> {
        self.instant_or_day(zone, 0)
    }

    /// The instant a window ending at this input ends: a date includes that
    /// whole day (the window ends at the next midnight).
    pub fn end_inclusive(self, zone: &EventZone) -> Result<ZonedDateTime, CalendarError> {
        self.instant_or_day(zone, 1)
    }

    /// Exact instants stay exact (no wall-clock round trip, which would pick
    /// the earlier offset inside a DST fold); dates resolve to the midnight
    /// `plus_days` after them.
    fn instant_or_day(
        self,
        zone: &EventZone,
        plus_days: i8,
    ) -> Result<ZonedDateTime, CalendarError> {
        match self {
            Self::Now => Ok(zone.now()),
            Self::Instant(instant) => Ok(zone.at_instant(instant)),
            Self::Local(local) => zone.at(local),
            Self::RelativeDay(_) | Self::Date(_) => {
                let date = self.date(zone)?.ok_or(CalendarError::NeedsDate)?;
                zone.start_of(date.checked_add(jiff::Span::new().try_days(plus_days)?)?)
            }
        }
    }
}

/// `START..END` for `calendar list --range`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeRange {
    pub start: TimeInput,
    pub end: TimeInput,
}

impl FromStr for TimeRange {
    type Err = CalendarError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let (start, end) = input
            .split_once("..")
            .ok_or_else(|| CalendarError::BadRange(input.to_owned()))?;
        Ok(Self {
            start: start.parse()?,
            end: end.parse()?,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn zone() -> EventZone {
        EventZone::resolve(Some("Asia/Tokyo")).unwrap()
    }

    #[test]
    fn parses_each_input_form() {
        assert_eq!("NOW".parse::<TimeInput>().unwrap(), TimeInput::Now);
        assert_eq!(
            "2026-12-10".parse::<TimeInput>().unwrap(),
            TimeInput::Date(date(2026, 12, 10))
        );
        let local = TimeInput::Local(date(2026, 12, 10).at(14, 0, 0, 0));
        assert_eq!("2026-12-10 14:00".parse::<TimeInput>().unwrap(), local);
        assert_eq!("2026-12-10T14:00".parse::<TimeInput>().unwrap(), local);
        assert_eq!("2026-12-10T14:00:00".parse::<TimeInput>().unwrap(), local);
        assert!(matches!(
            "2026-12-10T14:00:00Z".parse::<TimeInput>().unwrap(),
            TimeInput::Instant(_)
        ));
        assert!("next week".parse::<TimeInput>().is_err());
    }

    #[test]
    fn instants_convert_to_event_zone_wall_time() {
        let input: TimeInput = "2026-12-10T05:00:00Z".parse().unwrap();
        let local = input.local(&zone()).unwrap().unwrap();
        assert_eq!(local, date(2026, 12, 10).at(14, 0, 0, 0));
    }

    #[test]
    fn date_range_end_includes_the_whole_day() {
        let range: TimeRange = "2026-12-01..2026-12-07".parse().unwrap();
        let end = range.end.end_inclusive(&zone()).unwrap();
        assert_eq!(end.datetime(), date(2026, 12, 8).at(0, 0, 0, 0));
        let start = range.start.start(&zone()).unwrap();
        assert_eq!(start.datetime(), date(2026, 12, 1).at(0, 0, 0, 0));
    }

    #[test]
    fn unknown_zone_is_rejected() {
        assert!(EventZone::resolve(Some("Mars/Olympus")).is_err());
    }

    #[test]
    fn instant_in_a_dst_fold_keeps_its_offset() {
        let zone = EventZone::resolve(Some("America/New_York")).unwrap();
        // 01:30 happens twice on 2026-11-01; -05:00 is the second (EST) one.
        let input: TimeInput = "2026-11-01T01:30:00-05:00".parse().unwrap();
        let expected: Timestamp = "2026-11-01T06:30:00Z".parse().unwrap();
        assert_eq!(input.start(&zone).unwrap().timestamp(), expected);
        assert_eq!(input.end_inclusive(&zone).unwrap().timestamp(), expected);
    }
}

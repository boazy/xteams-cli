//! `calendar new` and `calendar edit`.

use std::io::Read;

use eyre::{Result, eyre};
use jiff::civil::DateTime;
use jiff::tz::TimeZone;

use super::{attendees, convert_body, fetch};
use crate::api::calendar::Calendar;
use crate::auth::Authenticator;
use crate::calendar::blob::MeetingBody;
use crate::calendar::schedule::{self, EventTimes, Moment, TimeChange};
use crate::calendar::time::EventZone;
use crate::cli::{CalendarEditArgs, CalendarNewArgs, EventContentArgs, EventTimeArgs, ShowAs};
use crate::content;
use crate::error::CalendarError;
use crate::model::{AttendeeKind, CalendarEvent, DateTimeZone, EventWrite, ItemBody, Location};

const TEAMS_PROVIDER: &str = "teamsForBusiness";

pub async fn create(
    calendar: &Calendar<'_>,
    auth: &Authenticator,
    zone: &EventZone,
    args: CalendarNewArgs,
    json: bool,
    pandoc: &[String],
) -> Result<CalendarEvent> {
    let change = time_change(&args.time, Some(args.all_day));
    let times = schedule::plan(zone, None, change)?.ok_or(CalendarError::MissingStart)?;
    let mut people = attendees::resolve_all(auth, &args.attendee, AttendeeKind::Required).await?;
    people.extend(attendees::resolve_all(auth, &args.optional, AttendeeKind::Optional).await?);
    let mut event = EventWrite {
        subject: Some(args.subject),
        body: description(&args.content, pandoc)?.map(html_body),
        location: args.location.map(location),
        attendees: (!people.is_empty()).then_some(people),
        show_as: args.show_as.map(show_as),
        ..EventWrite::default()
    };
    set_times(&mut event, zone, times);
    if args.online {
        event.is_online_meeting = Some(true);
        event.online_meeting_provider = Some(TEAMS_PROVIDER);
    }
    let mut created = calendar.create(&event).await?;
    convert_body(&mut created, &output_format(&args.content, json)?, pandoc)?;
    Ok(created)
}

pub async fn edit(
    calendar: &Calendar<'_>,
    auth: &Authenticator,
    zone: &EventZone,
    args: CalendarEditArgs,
    json: bool,
    pandoc: &[String],
) -> Result<CalendarEvent> {
    let current = fetch(calendar, args.event).await?;
    let all_day = match (args.all_day, args.timed) {
        (true, _) => Some(true),
        (_, true) => Some(false),
        _ => None,
    };
    let change = time_change(&args.time, all_day);
    let mut event = EventWrite {
        subject: args.subject,
        location: args.location.map(location),
        show_as: args.show_as.map(show_as),
        ..EventWrite::default()
    };
    if let Some(times) = schedule::plan(zone, Some(event_times(&current, zone)?), change)? {
        set_times(&mut event, zone, times);
    }
    if !(args.add_attendee.is_empty()
        && args.add_optional.is_empty()
        && args.remove_attendee.is_empty())
    {
        let mut list: Vec<_> = current
            .attendees
            .iter()
            .cloned()
            .map(|mut a| {
                a.status = None;
                a
            })
            .collect();
        for who in &args.remove_attendee {
            attendees::remove(&mut list, who)?;
        }
        attendees::add(
            &mut list,
            attendees::resolve_all(auth, &args.add_attendee, AttendeeKind::Required).await?,
        );
        attendees::add(
            &mut list,
            attendees::resolve_all(auth, &args.add_optional, AttendeeKind::Optional).await?,
        );
        event.attendees = Some(list);
    }
    if args.online && !current.is_online_meeting {
        event.is_online_meeting = Some(true);
        event.online_meeting_provider = Some(TEAMS_PROVIDER);
    }
    if let Some(html) = description(&args.content, pandoc)? {
        event.body = Some(html_body(keep_join_block(&current, html)?));
    }
    if event.is_empty() {
        return Err(eyre!("nothing to change: pass at least one field to edit"));
    }
    let mut updated = calendar.update(&current.id, &event).await?;
    convert_body(&mut updated, &output_format(&args.content, json)?, pandoc)?;
    Ok(updated)
}

/// The new body for an edited description. An online meeting's join block
/// must survive (Graph disables the meeting otherwise), so only the
/// organizer's text before it is replaced; without a recognizable join block,
/// refuse rather than risk dropping it.
fn keep_join_block(current: &CalendarEvent, html: String) -> Result<String> {
    if !current.is_online_meeting {
        return Ok(html);
    }
    let existing = current
        .body
        .as_ref()
        .and_then(|b| b.content.as_deref())
        .unwrap_or("");
    let split = MeetingBody::split(existing).ok_or_else(|| {
        eyre!(
            "can't find the Teams join block in this meeting's description, so editing it \
             could disable the meeting; edit the description in Teams or Outlook instead"
        )
    })?;
    Ok(split.replace_user(&html))
}

fn time_change(time: &EventTimeArgs, all_day: Option<bool>) -> TimeChange {
    TimeChange {
        start: time.start,
        end: time.end,
        duration: time.duration,
        all_day,
    }
}

/// Write each end as Graph stores it: a wall-clock time in the event zone, or
/// an exact instant as a UTC wall-clock time with `timeZone: "UTC"`.
fn set_times(event: &mut EventWrite, zone: &EventZone, times: EventTimes) {
    let at = |moment: Moment| {
        let (local, tz) = match moment {
            Moment::Local(local) => (local, zone.name()),
            Moment::Utc(instant) => (instant.to_zoned_datetime(TimeZone::UTC).datetime(), "UTC"),
        };
        DateTimeZone {
            date_time: Some(local.to_string()),
            time_zone: Some(tz.to_owned()),
        }
    };
    event.start = Some(at(times.start));
    event.end = Some(at(times.end));
    event.is_all_day = Some(times.all_day);
}

/// The event's current times, read back in the event zone (the `Prefer`
/// header asks Graph for that zone; anything else would move the event).
fn event_times(event: &CalendarEvent, zone: &EventZone) -> Result<EventTimes> {
    let parse = |value: Option<&DateTimeZone>| -> Result<DateTime> {
        let value = value.ok_or_else(|| eyre!("event {} has no start/end", event.id))?;
        let text = value.date_time.as_deref().unwrap_or("");
        if let Some(tz) = value.time_zone.as_deref().filter(|tz| *tz != zone.name()) {
            return Err(eyre!("Graph returned times in {tz}, not {}", zone.name()));
        }
        Ok(text
            .parse()
            .map_err(|_| CalendarError::BadEventTime(text.to_owned()))?)
    };
    Ok(EventTimes {
        start: Moment::Local(parse(event.start.as_ref())?),
        end: Moment::Local(parse(event.end.as_ref())?),
        all_day: event.is_all_day,
    })
}

/// The description as HTML: `--content` (`-` reads stdin) converted per
/// `-I`/`-f`; `None` when `--content` is absent.
fn description(args: &EventContentArgs, pandoc: &[String]) -> Result<Option<String>> {
    let Some(text) = args.content.as_deref() else {
        return Ok(None);
    };
    let text = if text == "-" {
        let mut buf = String::new();
        std::io::stdin().read_to_string(&mut buf)?;
        buf
    } else {
        text.to_owned()
    };
    let format = content::resolve_input(
        args.content_input_format.clone(),
        args.content_format.clone(),
    )?;
    Ok(Some(content::to_teams_html(&text, &format, pandoc)?))
}

fn output_format(args: &EventContentArgs, json: bool) -> Result<content::ContentOutputFormat> {
    Ok(content::resolve_output(
        None,
        args.content_format.clone(),
        json,
    )?)
}

fn html_body(html: String) -> ItemBody {
    ItemBody {
        content_type: Some("html".to_owned()),
        content: Some(html),
    }
}

fn location(text: String) -> Location {
    Location {
        display_name: Some(text),
    }
}

fn show_as(value: ShowAs) -> &'static str {
    match value {
        ShowAs::Free => "free",
        ShowAs::Tentative => "tentative",
        ShowAs::Busy => "busy",
        ShowAs::Oof => "oof",
        ShowAs::WorkingElsewhere => "workingElsewhere",
    }
}

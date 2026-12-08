//! Human rendering of calendar events. Times are shown as Graph returned them:
//! wall-clock times in the event zone.

use std::fmt::Write;

use jiff::civil::Date;
use serde::Serialize;

use super::DisplayOutput;
use crate::model::{
    Attendee, AttendeeKind, CalendarAction, CalendarEvent, DateTimeZone, EmailAddress,
};

/// One event with everything `calendar get/new/edit` shows.
#[derive(Debug, Serialize)]
#[serde(transparent)]
pub struct EventDetail(pub CalendarEvent);

/// One line per event, then its id (needed by get/edit/delete/rsvp).
impl DisplayOutput for CalendarEvent {
    fn display_output(&self) -> String {
        let subject = self.subject.as_deref().unwrap_or("(no subject)");
        let mut line = format!("[{}] {subject}", when(self));
        if let Some(name) = self
            .organizer
            .as_ref()
            .and_then(|o| o.email_address.as_ref())
            .and_then(|e| e.name.as_deref())
        {
            line.push_str(&format!("  — {name}"));
        }
        if let Some(place) = place(self) {
            line.push_str(&format!("  @ {place}"));
        }
        if self.is_online_meeting {
            line.push_str("  (online)");
        }
        if let Some(response) = my_response(self) {
            line.push_str(&format!("  ({response})"));
        }
        if self.is_cancelled {
            line.push_str("  [CANCELLED]");
        }
        format!("{line}\n    {}", self.id)
    }
}

impl DisplayOutput for EventDetail {
    fn display_output(&self) -> String {
        let event = &self.0;
        let mut out = event
            .subject
            .as_deref()
            .unwrap_or("(no subject)")
            .to_owned();
        if event.is_cancelled {
            out.push_str("  [CANCELLED]");
        }
        let mut field = |label: &str, value: &str| {
            let _ = write!(out, "\n  {label:<10} {value}");
        };
        field("id:", event.id.as_str());
        field("when:", &when(event));
        if let Some(kind) = event
            .event_type
            .as_deref()
            .filter(|t| *t != "singleInstance")
        {
            match &event.series_master_id {
                Some(master) => field("recurs:", &format!("{kind} of series {master}")),
                None => field("recurs:", kind),
            }
        }
        if let Some(organizer) = event
            .organizer
            .as_ref()
            .and_then(|o| o.email_address.as_ref())
        {
            field("organizer:", &person(organizer));
        }
        if let Some(place) = place(event) {
            field("location:", place);
        }
        if let Some(url) = event.join_url() {
            field("join:", url);
        }
        if let Some(show_as) = event.show_as.as_deref() {
            field("show as:", show_as);
        }
        if let Some(response) = my_response(event) {
            field("you:", response);
        }
        if !event.attendees.is_empty() {
            out.push_str("\n  attendees:");
            for attendee in &event.attendees {
                let _ = write!(out, "\n    - {}", attendee_line(attendee));
            }
        }
        if let Some(body) = event
            .body
            .as_ref()
            .and_then(|b| b.content.as_deref())
            .map(str::trim)
            .filter(|b| !b.is_empty())
        {
            let _ = write!(out, "\n\n{body}");
        }
        out
    }
}

impl DisplayOutput for CalendarAction {
    fn display_output(&self) -> String {
        format!("{} event {}", self.action, self.id)
    }
}

fn place(event: &CalendarEvent) -> Option<&str> {
    event
        .location
        .as_ref()
        .and_then(|l| l.display_name.as_deref())
        .filter(|p| !p.is_empty())
}

/// Your response, for invitations only (an organizer has nothing to answer).
fn my_response(event: &CalendarEvent) -> Option<&'static str> {
    if event.is_organizer {
        return None;
    }
    let response = event.response_status.as_ref()?.response.as_deref()?;
    response_label(response)
}

fn response_label(response: &str) -> Option<&'static str> {
    match response {
        "accepted" => Some("accepted"),
        "tentativelyAccepted" => Some("tentative"),
        "declined" => Some("declined"),
        "notResponded" | "none" => Some("no response"),
        _ => None,
    }
}

fn person(email: &EmailAddress) -> String {
    match (email.name.as_deref(), email.address.as_deref()) {
        (Some(name), Some(address)) => format!("{name} <{address}>"),
        (Some(only), None) | (None, Some(only)) => only.to_owned(),
        (None, None) => "?".to_owned(),
    }
}

fn attendee_line(attendee: &Attendee) -> String {
    let kind = match attendee.kind {
        AttendeeKind::Required => "required",
        AttendeeKind::Optional => "optional",
        AttendeeKind::Resource => "resource",
    };
    let response = attendee
        .status
        .as_ref()
        .and_then(|s| s.response.as_deref())
        .and_then(response_label)
        .unwrap_or("no response");
    format!("{} ({kind}, {response})", person(&attendee.email_address))
}

/// `2026-12-03 08:00–08:30`, `2026-12-03 23:00 – 2026-12-04 01:00`, or for
/// all-day events `2026-12-03 (all day)` (Graph's all-day end is exclusive).
fn when(event: &CalendarEvent) -> String {
    let start = split(event.start.as_ref());
    let end = split(event.end.as_ref());
    if event.is_all_day {
        let last_day = end
            .0
            .parse::<Date>()
            .ok()
            .and_then(|d| d.yesterday().ok())
            .map(|d| d.to_string());
        return match last_day {
            Some(last) if last != start.0 => format!("{} – {last} (all day)", start.0),
            _ => format!("{} (all day)", start.0),
        };
    }
    match (start, end) {
        ((day, from), (end_day, to)) if day == end_day => format!("{day} {from}–{to}"),
        ((day, from), (end_day, to)) if !end_day.is_empty() => {
            format!("{day} {from} – {end_day} {to}")
        }
        ((day, from), _) => format!("{day} {from}"),
    }
}

/// Split Graph's `2026-12-03T08:00:00.0000000` into date and `HH:MM`.
fn split(value: Option<&DateTimeZone>) -> (&str, &str) {
    let text = value.and_then(|v| v.date_time.as_deref()).unwrap_or("");
    let date = text.get(..10).unwrap_or(text);
    let time = text.get(11..16).unwrap_or("");
    (date, time)
}

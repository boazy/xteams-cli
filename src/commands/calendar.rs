//! `calendar` commands over Microsoft Graph, using a device-code bearer token;
//! run `xteams auth login` first. Event times are entered and shown in the
//! event zone (`--timezone`, else the system zone).

mod attendees;
mod write;

use eyre::{Result, eyre};

use crate::api::calendar::{Calendar, Rsvp};
use crate::auth::{self, AuthInteraction};
use crate::calendar::blob::MeetingBody;
use crate::calendar::time::{EventZone, TimeInput};
use crate::calendar::window::Window;
use crate::cli::{CalendarVerb, EventRefArgs, ListingArgs, RsvpResponse};
use crate::content::{self, ContentOutputFormat};
use crate::model::{CalendarAction, CalendarEvent, EventId, RsvpWrite};
use crate::output::{EventDetail, render};

pub async fn dispatch(
    verb: CalendarVerb,
    timezone: Option<String>,
    json: bool,
    pandoc: &[String],
) -> Result<()> {
    let zone = EventZone::resolve(timezone.as_deref())?;
    let authenticator = auth::load_authenticator(AuthInteraction::from_json(json))?;
    let calendar = Calendar::new(&authenticator, zone.name());
    match verb {
        CalendarVerb::List(args) => {
            let window = match (args.range, args.from) {
                (Some(range), _) => Window::range(range, args.listing.reverse, &zone)?,
                (None, Some(from)) => {
                    Window::from_days(from, args.days, args.listing.reverse, &zone)?
                }
                (None, None) => return Err(eyre!("pass --from or --range")),
            };
            render(&list(&calendar, window, &args.listing).await?, json)
        }
        CalendarVerb::Upcoming(args) => {
            let window = Window::from_days(TimeInput::Now, args.days, args.listing.reverse, &zone)?;
            render(&list(&calendar, window, &args.listing).await?, json)
        }
        CalendarVerb::Get(args) => {
            let format = content::resolve_output(
                args.content.content_output_format,
                args.content.content_format,
                json,
            )?;
            let mut event = fetch(&calendar, args.event).await?;
            convert_body(&mut event, &format, pandoc)?;
            render(&EventDetail(event), json)
        }
        CalendarVerb::New(args) => {
            let event = write::create(&calendar, &authenticator, &zone, args, json, pandoc).await?;
            render(&EventDetail(event), json)
        }
        CalendarVerb::Edit(args) => {
            let event = write::edit(&calendar, &authenticator, &zone, args, json, pandoc).await?;
            render(&EventDetail(event), json)
        }
        CalendarVerb::Delete(args) => {
            let id = target_id(&calendar, args.event).await?;
            let action = match args.comment {
                Some(comment) => {
                    calendar.cancel(&id, &comment).await?;
                    "cancelled"
                }
                None => {
                    calendar.delete(&id).await?;
                    "deleted"
                }
            };
            render(&CalendarAction { action, id }, json)
        }
        CalendarVerb::Rsvp(args) => {
            let id = target_id(&calendar, args.event).await?;
            let (rsvp, action) = match args.response {
                RsvpResponse::Accept => (Rsvp::Accept, "accepted"),
                RsvpResponse::Tentative => (Rsvp::Tentative, "tentatively accepted"),
                RsvpResponse::Decline => (Rsvp::Decline, "declined"),
            };
            let body = RsvpWrite {
                comment: args.comment,
                send_response: !args.no_send,
            };
            calendar.respond(&id, rsvp, &body).await?;
            render(&CalendarAction { action, id }, json)
        }
    }
}

async fn list(
    calendar: &Calendar<'_>,
    window: Window,
    listing: &ListingArgs,
) -> Result<Vec<CalendarEvent>> {
    calendar
        .view(window.start, window.end, window.newest_first, listing.limit)
        .await
}

/// The event the reference names: the occurrence itself, or with `--series`
/// its series master.
async fn fetch(calendar: &Calendar<'_>, event: EventRefArgs) -> Result<CalendarEvent> {
    let found = calendar.get(&event.id).await?;
    if !event.series {
        return Ok(found);
    }
    let master = series_id(&found)?;
    if master == found.id {
        return Ok(found);
    }
    calendar.get(&master).await
}

/// The id to act on, resolving `--series` to the series master.
async fn target_id(calendar: &Calendar<'_>, event: EventRefArgs) -> Result<EventId> {
    if !event.series {
        return Ok(event.id);
    }
    series_id(&calendar.get(&event.id).await?)
}

fn series_id(event: &CalendarEvent) -> Result<EventId> {
    match (event.event_type.as_deref(), &event.series_master_id) {
        (Some("seriesMaster"), _) => Ok(event.id.clone()),
        (_, Some(master)) => Ok(master.clone()),
        _ => Err(eyre!(
            "event {} is not part of a recurring series",
            event.id
        )),
    }
}

/// Rewrite the event description to the output format. For online meetings
/// only the organizer's text is shown; the join link is printed on its own.
fn convert_body(
    event: &mut CalendarEvent,
    format: &ContentOutputFormat,
    pandoc: &[String],
) -> Result<()> {
    if *format == ContentOutputFormat::Keep {
        return Ok(());
    }
    let online = event.is_online_meeting;
    if let Some(body) = event.body.as_mut()
        && let Some(html) = body.content.as_deref()
    {
        let shown = if online {
            MeetingBody::split(html).map_or(html, |split| split.user_html())
        } else {
            html
        };
        body.content = Some(content::from_teams_html(shown, format, pandoc)?);
    }
    Ok(())
}

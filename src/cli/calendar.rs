//! `calendar` verbs and their options.

use clap::{ArgGroup, Subcommand};
use jiff::Span;

use super::ContentOutputArgs;
use crate::calendar::time::{TimeInput, TimeRange};
use crate::model::EventId;

macro_rules! when_forms {
    () => {
        "now, today, tomorrow, yesterday, YYYY-MM-DD, YYYY-MM-DD[T ]HH:MM[:SS] \
         (in the event time zone), or RFC 3339 with an offset"
    };
}

#[derive(Debug, Subcommand)]
pub enum CalendarVerb {
    /// List events in a window: --from WHEN [--days N], or --range START..END.
    List(CalendarListArgs),
    /// List upcoming events (same as `list --from now`).
    Upcoming(CalendarUpcomingArgs),
    /// Show one event, including attendees and its description.
    Get(CalendarGetArgs),
    /// Create an event. Invitations go out to attendees immediately.
    New(CalendarNewArgs),
    /// Edit an event. Attendees are sent an update.
    Edit(CalendarEditArgs),
    /// Delete an event. For a meeting you organize, this cancels it for attendees.
    Delete(CalendarDeleteArgs),
    /// Respond to an invitation.
    Rsvp(CalendarRsvpArgs),
}

#[derive(Debug, clap::Args)]
#[command(group(ArgGroup::new("window").required(true).args(["from", "range"])))]
pub struct CalendarListArgs {
    #[arg(long, value_name = "WHEN", help = concat!("Window start: ", when_forms!(), "."))]
    pub from: Option<TimeInput>,
    /// Days after --from (before it with --reverse).
    #[arg(short = 'd', long, default_value_t = 7, conflicts_with = "range")]
    pub days: i64,
    /// Window as START..END (same forms as --from); a date-only END includes
    /// that whole day.
    #[arg(long, value_name = "START..END")]
    pub range: Option<TimeRange>,
    #[command(flatten)]
    pub listing: ListingArgs,
}

#[derive(Debug, clap::Args)]
pub struct CalendarUpcomingArgs {
    /// Days ahead to include (days back with --reverse).
    #[arg(short = 'd', long, default_value_t = 7)]
    pub days: i64,
    #[command(flatten)]
    pub listing: ListingArgs,
}

#[derive(Debug, clap::Args)]
pub struct ListingArgs {
    /// Newest first. With --from, --days counts back in time from --from.
    #[arg(short = 'r', long)]
    pub reverse: bool,
    /// Maximum number of events.
    #[arg(short = 'n', long, default_value_t = 100)]
    pub limit: usize,
}

#[derive(Debug, clap::Args)]
pub struct EventRefArgs {
    /// Event id (from `calendar list`).
    pub id: EventId,
    /// Act on the whole recurring series this occurrence belongs to.
    #[arg(long)]
    pub series: bool,
}

#[derive(Debug, clap::Args)]
pub struct CalendarGetArgs {
    #[command(flatten)]
    pub event: EventRefArgs,
    #[command(flatten)]
    pub content: ContentOutputArgs,
}

/// Event description options. Unlike messages, an omitted `--content` means
/// no description; `--content -` reads it from stdin.
#[derive(Debug, clap::Args)]
pub struct EventContentArgs {
    /// Event description; `-` reads it from stdin.
    #[arg(long)]
    pub content: Option<String>,
    /// Input format for --content: markdown (default), plain, html, or
    /// pandoc:<fmt>.
    #[arg(
        short = 'I',
        long,
        value_name = "FORMAT",
        conflicts_with = "content_format"
    )]
    pub content_input_format: Option<String>,
    /// Set the description input format and the output format of the
    /// printed event at once (mutually exclusive with -I).
    #[arg(short = 'f', long, value_name = "FORMAT")]
    pub content_format: Option<String>,
}

#[derive(Debug, clap::Args)]
pub struct EventTimeArgs {
    #[arg(long, value_name = "WHEN", help = concat!("Start: ", when_forms!(), "."))]
    pub start: Option<TimeInput>,
    /// End (same forms as --start); for all-day events, the last day.
    #[arg(long, value_name = "WHEN", conflicts_with = "duration")]
    pub end: Option<TimeInput>,
    /// Length instead of --end, e.g. 45m, 1h30m, 2d.
    #[arg(long, value_name = "SPAN")]
    pub duration: Option<Span>,
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub enum ShowAs {
    Free,
    Tentative,
    Busy,
    Oof,
    WorkingElsewhere,
}

#[derive(Debug, clap::Args)]
pub struct CalendarNewArgs {
    /// Event title.
    #[arg(long)]
    pub subject: String,
    #[command(flatten)]
    pub time: EventTimeArgs,
    /// All-day event: --start/--end take dates.
    #[arg(long)]
    pub all_day: bool,
    /// Location text.
    #[arg(long)]
    pub location: Option<String>,
    /// Required attendee: an email, or a name resolved by people search
    /// (repeatable).
    #[arg(long, value_name = "WHO")]
    pub attendee: Vec<String>,
    /// Optional attendee (repeatable).
    #[arg(long, value_name = "WHO")]
    pub optional: Vec<String>,
    /// Make it a Teams meeting (adds a join link).
    #[arg(long)]
    pub online: bool,
    /// How the time shows on your calendar.
    #[arg(long, value_name = "STATUS")]
    pub show_as: Option<ShowAs>,
    #[command(flatten)]
    pub content: EventContentArgs,
}

#[derive(Debug, clap::Args)]
pub struct CalendarEditArgs {
    #[command(flatten)]
    pub event: EventRefArgs,
    /// New title.
    #[arg(long)]
    pub subject: Option<String>,
    #[command(flatten)]
    pub time: EventTimeArgs,
    /// Make it an all-day event.
    #[arg(long, conflicts_with = "timed")]
    pub all_day: bool,
    /// Make an all-day event a timed one (needs --start).
    #[arg(long)]
    pub timed: bool,
    /// New location text ("" clears it).
    #[arg(long)]
    pub location: Option<String>,
    /// Add a required attendee (repeatable).
    #[arg(long, value_name = "WHO")]
    pub add_attendee: Vec<String>,
    /// Add an optional attendee (repeatable).
    #[arg(long, value_name = "WHO")]
    pub add_optional: Vec<String>,
    /// Remove an attendee (repeatable).
    #[arg(long, value_name = "WHO")]
    pub remove_attendee: Vec<String>,
    /// Make it a Teams meeting. This can't be undone: Graph ignores turning it
    /// off again.
    #[arg(long)]
    pub online: bool,
    /// How the time shows on your calendar.
    #[arg(long, value_name = "STATUS")]
    pub show_as: Option<ShowAs>,
    #[command(flatten)]
    pub content: EventContentArgs,
}

#[derive(Debug, clap::Args)]
pub struct CalendarDeleteArgs {
    #[command(flatten)]
    pub event: EventRefArgs,
    /// Cancel a meeting you organize, sending attendees this message.
    #[arg(long)]
    pub comment: Option<String>,
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub enum RsvpResponse {
    Accept,
    Tentative,
    Decline,
}

#[derive(Debug, clap::Args)]
pub struct CalendarRsvpArgs {
    #[command(flatten)]
    pub event: EventRefArgs,
    /// Your answer.
    pub response: RsvpResponse,
    /// Message to the organizer.
    #[arg(long)]
    pub comment: Option<String>,
    /// Don't send the organizer a response.
    #[arg(long)]
    pub no_send: bool,
}

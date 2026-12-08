//! Microsoft Graph calendar (`/me/calendarView`, `/me/events`). Uses
//! `Authorization: Bearer` with a `graph.microsoft.com`-audience token
//! (`.default` scope; the Teams FOCI client is pre-consented for
//! `Calendars.ReadWrite`). Every request sends
//! `Prefer: outlook.timezone="<zone>", outlook.body-content-type="html",
//! IdType="ImmutableId"`, so event times read back as wall-clock times in the
//! event zone, bodies come back as HTML, and ids are stable.

use eyre::Result;
use jiff::Timestamp;
use reqwest::{Method, RequestBuilder, Response};

use super::send_ok;
use crate::auth::{Authenticator, CachedCredential};
use crate::model::{CalendarEvent, CalendarView, EventId, EventWrite, RsvpWrite};

const GRAPH: &str = "https://graph.microsoft.com";
const PAGE_SIZE: usize = 100;
/// List fields (no body: it is large and only `get` shows it).
const LIST_FIELDS: &str = "id,subject,start,end,location,isAllDay,isCancelled,isOnlineMeeting,\
    isOrganizer,type,seriesMasterId,showAs,responseStatus,organizer,onlineMeeting,webLink";

/// Answers to an invitation; each maps to its Graph action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rsvp {
    Accept,
    Tentative,
    Decline,
}

impl Rsvp {
    fn action(self) -> &'static str {
        match self {
            Self::Accept => "accept",
            Self::Tentative => "tentativelyAccept",
            Self::Decline => "decline",
        }
    }
}

pub struct Calendar<'a> {
    auth: &'a Authenticator,
    prefer: String,
}

impl<'a> Calendar<'a> {
    pub fn new(auth: &'a Authenticator, zone: &str) -> Self {
        let prefer = format!(
            "outlook.timezone=\"{zone}\", outlook.body-content-type=\"html\", IdType=\"ImmutableId\""
        );
        Self { auth, prefer }
    }

    async fn request(&self, method: Method, url: &str) -> Result<RequestBuilder> {
        Ok(self
            .auth
            .authed(GRAPH, method, url)
            .await?
            .header("Prefer", &self.prefer))
    }

    async fn send(&self, request: RequestBuilder, endpoint: &str) -> Result<Response> {
        send_ok(request, endpoint, Some(CachedCredential::access(GRAPH))).await
    }

    fn event_url(id: &EventId) -> String {
        format!("{GRAPH}/v1.0/me/events/{}", id.path_segment())
    }

    /// Events overlapping `[start, end)`, recurring series expanded into
    /// occurrences, ordered by start (newest first if asked), up to `limit`.
    pub async fn view(
        &self,
        start: Timestamp,
        end: Timestamp,
        newest_first: bool,
        limit: usize,
    ) -> Result<Vec<CalendarEvent>> {
        let order = if newest_first {
            "start/dateTime desc"
        } else {
            "start/dateTime"
        };
        let first = self
            .request(Method::GET, &format!("{GRAPH}/v1.0/me/calendarView"))
            .await?
            .query(&[
                ("startDateTime", start.to_string()),
                ("endDateTime", end.to_string()),
                ("$orderby", order.to_owned()),
                ("$select", LIST_FIELDS.to_owned()),
                ("$top", PAGE_SIZE.min(limit).to_string()),
            ]);
        let mut page: CalendarView = self
            .send(first, "GET graph calendarView")
            .await?
            .json()
            .await?;
        let mut events = Vec::new();
        loop {
            events.append(&mut page.value);
            let next = match page.next_link.take() {
                Some(next) if events.len() < limit => next,
                _ => break,
            };
            let request = self.request(Method::GET, &next).await?;
            page = self
                .send(request, "GET graph calendarView")
                .await?
                .json()
                .await?;
        }
        events.truncate(limit);
        Ok(events)
    }

    pub async fn get(&self, id: &EventId) -> Result<CalendarEvent> {
        let request = self.request(Method::GET, &Self::event_url(id)).await?;
        Ok(self.send(request, "GET graph event").await?.json().await?)
    }

    /// Create an event; Graph sends invitations to its attendees.
    pub async fn create(&self, event: &EventWrite) -> Result<CalendarEvent> {
        let url = format!("{GRAPH}/v1.0/me/events");
        let request = self.request(Method::POST, &url).await?.json(event);
        Ok(self.send(request, "POST graph event").await?.json().await?)
    }

    /// Change the named fields; Graph sends attendees an update.
    pub async fn update(&self, id: &EventId, event: &EventWrite) -> Result<CalendarEvent> {
        let request = self
            .request(Method::PATCH, &Self::event_url(id))
            .await?
            .json(event);
        Ok(self
            .send(request, "PATCH graph event")
            .await?
            .json()
            .await?)
    }

    /// Delete from your calendar. For a meeting you organize, Graph also sends
    /// attendees a cancellation.
    pub async fn delete(&self, id: &EventId) -> Result<()> {
        let request = self.request(Method::DELETE, &Self::event_url(id)).await?;
        self.send(request, "DELETE graph event").await?;
        Ok(())
    }

    /// Cancel a meeting you organize, sending attendees `comment`.
    pub async fn cancel(&self, id: &EventId, comment: &str) -> Result<()> {
        let url = format!("{}/cancel", Self::event_url(id));
        let body = serde_json::json!({ "comment": comment });
        let request = self.request(Method::POST, &url).await?.json(&body);
        self.send(request, "POST graph event cancel").await?;
        Ok(())
    }

    pub async fn respond(&self, id: &EventId, rsvp: Rsvp, body: &RsvpWrite) -> Result<()> {
        let url = format!("{}/{}", Self::event_url(id), rsvp.action());
        let request = self.request(Method::POST, &url).await?.json(body);
        self.send(request, "POST graph event response").await?;
        Ok(())
    }
}

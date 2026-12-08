//! Calendar domain logic that needs no network: the event time zone, parsing
//! user-supplied times, list windows, start/end planning for new and edited
//! events, and the Teams join block inside online-meeting bodies.

pub mod blob;
pub mod schedule;
pub mod time;
pub mod window;

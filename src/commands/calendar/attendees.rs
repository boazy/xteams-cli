//! Resolve `WHO` attendee arguments: an email is used as-is; anything else
//! goes through people search and must pick one person unambiguously (an
//! invitation reaches real people, so it never takes the first result).

use eyre::{Result, eyre};

use crate::api::substrate;
use crate::auth::Authenticator;
use crate::content::mentions::{Pick, pick_unique};
use crate::model::{Attendee, AttendeeKind, EmailAddress, Person};

const SEARCH_LIMIT: u32 = 10;

fn is_email(who: &str) -> bool {
    who.contains('@') && !who.chars().any(char::is_whitespace)
}

fn primary_email(person: &Person) -> Option<&String> {
    person.email_addresses.first()
}

pub async fn resolve(auth: &Authenticator, who: &str) -> Result<EmailAddress> {
    let who = who.trim();
    if is_email(who) {
        return Ok(EmailAddress {
            name: None,
            address: Some(who.to_owned()),
        });
    }
    let people = substrate::search_people(auth, who, SEARCH_LIMIT).await?;
    let candidates = people
        .iter()
        .filter(|p| primary_email(p).is_some())
        .collect();
    match pick_unique(who, candidates) {
        Pick::One(person) => Ok(EmailAddress {
            name: person.display_name.clone(),
            address: primary_email(person).cloned(),
        }),
        Pick::NotFound => Err(eyre!("no person matches '{who}'; pass an email address")),
        Pick::Ambiguous(many) => {
            let names = many
                .iter()
                .take(6)
                .map(|p| {
                    format!(
                        "{} <{}>",
                        p.display_name.as_deref().unwrap_or("?"),
                        primary_email(p).map_or("?", String::as_str)
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            Err(eyre!(
                "'{who}' is ambiguous; pass an email address. Candidates: {names}"
            ))
        }
    }
}

/// Resolve every `WHO` into attendees of `kind`.
pub async fn resolve_all(
    auth: &Authenticator,
    whos: &[String],
    kind: AttendeeKind,
) -> Result<Vec<Attendee>> {
    let mut attendees = Vec::with_capacity(whos.len());
    for who in whos {
        attendees.push(Attendee {
            kind,
            email_address: resolve(auth, who).await?,
            status: None,
        });
    }
    Ok(attendees)
}

/// Add attendees to `list`; one already invited keeps its entry with the new
/// kind.
pub fn add(list: &mut Vec<Attendee>, added: Vec<Attendee>) {
    for attendee in added {
        let address = attendee.email_address.address.clone().unwrap_or_default();
        match list
            .iter_mut()
            .find(|a| a.email_address.same_address(&address))
        {
            Some(existing) => existing.kind = attendee.kind,
            None => list.push(attendee),
        }
    }
}

/// Remove the attendee `who` names (email, or exact display name) from `list`.
/// Matches the current attendees only; no people search.
pub fn remove(list: &mut Vec<Attendee>, who: &str) -> Result<()> {
    let who = who.trim();
    let matches = |a: &Attendee| {
        a.email_address.same_address(who)
            || a.email_address
                .name
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case(who))
    };
    match list.iter().filter(|a| matches(a)).count() {
        1 => {
            list.retain(|a| !matches(a));
            Ok(())
        }
        0 => Err(eyre!("'{who}' is not an attendee of this event")),
        _ => Err(eyre!(
            "'{who}' matches several attendees; pass the email address"
        )),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn attendee(name: &str, address: &str, kind: AttendeeKind) -> Attendee {
        Attendee {
            kind,
            email_address: EmailAddress {
                name: Some(name.to_owned()),
                address: Some(address.to_owned()),
            },
            status: None,
        }
    }

    #[test]
    fn adding_an_existing_attendee_changes_its_kind_only() {
        let mut list = vec![attendee("Ann", "ann@x.com", AttendeeKind::Required)];
        add(
            &mut list,
            vec![attendee("Ann", "ANN@x.com", AttendeeKind::Optional)],
        );
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].kind, AttendeeKind::Optional);
    }

    #[test]
    fn remove_matches_email_or_exact_name() {
        let mut list = vec![
            attendee("Ann", "ann@x.com", AttendeeKind::Required),
            attendee("Bob", "bob@x.com", AttendeeKind::Required),
        ];
        remove(&mut list, "bob").unwrap();
        remove(&mut list, "ANN@X.COM").unwrap();
        assert!(list.is_empty());
        assert!(remove(&mut list, "carol@x.com").is_err());
    }
}

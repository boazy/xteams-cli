//! The Teams join block ("meeting blob") in an online-meeting event body.
//!
//! Graph: "Before updating the body of an event that has been set up as an
//! online meeting, … preserve the meeting blob … Inadvertently removing the
//! meeting blob from the body would disable meeting online." The blob is the
//! top-level element of `<body>` holding the first join marker (the
//! `________` rule, a `meet_invite_block` control, or a meetup-join link);
//! everything before it is the organizer's own text.

const MARKERS: [&str; 3] = [
    "______________________________",
    "meet_invite_block",
    "teams.microsoft.com/l/meetup-join",
];
const JOIN_MARKERS: [&str; 3] = [
    "meet_invite_block",
    "teams.microsoft.com/l/meetup-join",
    "teams.microsoft.com/meet/",
];
const VOID_ELEMENTS: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// An online-meeting body split around its join block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeetingBody<'a> {
    /// Everything up to and including the `<body>` tag.
    head: &'a str,
    /// The organizer's own content.
    user: &'a str,
    /// The join block and everything after it.
    tail: &'a str,
}

impl<'a> MeetingBody<'a> {
    /// Split `html`, or `None` when no join block is found.
    pub fn split(html: &'a str) -> Option<Self> {
        let lower = html.to_ascii_lowercase();
        let body_start = lower
            .find("<body")
            .and_then(|at| lower[at..].find('>').map(|end| at + end + 1))
            .unwrap_or(0);
        let marker = MARKERS
            .iter()
            .filter_map(|m| lower[body_start..].find(&m.to_ascii_lowercase()))
            .min()
            .map(|at| body_start + at)?;
        let blob_start = top_level_start(html, body_start, marker);
        let tail = &html[blob_start..];
        let tail_lower = &lower[blob_start..];
        if !JOIN_MARKERS.iter().any(|m| tail_lower.contains(m)) {
            return None;
        }
        Some(Self {
            head: &html[..body_start],
            user: &html[body_start..blob_start],
            tail,
        })
    }

    pub fn user_html(&self) -> &'a str {
        self.user
    }

    /// The body with the organizer's content replaced and the join block kept.
    pub fn replace_user(&self, html: &str) -> String {
        format!("{}{html}{}", self.head, self.tail)
    }
}

/// The start of the top-level element (child of `<body>`) enclosing `target`,
/// or `target` itself when it sits in top-level text.
fn top_level_start(html: &str, from: usize, target: usize) -> usize {
    let mut depth = 0usize;
    let mut top_start = target;
    let mut at = from;
    while let Some(offset) = html[at..target].find('<') {
        let open = at + offset;
        let rest = &html[open..];
        if rest.starts_with("<!--") {
            at = rest
                .find("-->")
                .map_or(html.len(), |end| open + end + 3)
                .min(target);
            continue;
        }
        let close = tag_end(rest)
            .map_or(target, |end| open + end + 1)
            .min(target);
        let tag = &html[open + 1..close];
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        if tag.starts_with('/') {
            depth = depth.saturating_sub(1);
        } else if !(name.is_empty()
            || tag.starts_with('!')
            || tag.trim_end_matches('>').ends_with('/')
            || VOID_ELEMENTS.contains(&name.as_str()))
        {
            if depth == 0 {
                top_start = open;
            }
            depth += 1;
        }
        at = close;
    }
    if depth == 0 { target } else { top_start }
}

/// The index of the `>` ending the tag at the start of `rest`, skipping quoted
/// attribute values.
fn tag_end(rest: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in rest.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return Some(i),
            _ => {}
        }
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    const BLOB: &str = "<div class=\"me-email-text\" style=\"font-family:'Segoe UI'\">\n\
        <div aria-hidden=\"true\">________________________________________________</div>\n\
        <div><span>Microsoft Teams meeting</span></div>\n\
        <div><a href=\"https://teams.microsoft.com/meet/1?p=x\" id=\"meet_invite_block.action.join_link\">join</a>\n\
        <img src=\"logo.png\" alt=\"a > b\"></div>\n\
        <div aria-hidden=\"true\">________________________________________________</div>\n\
        </div>\n";

    fn body(user: &str) -> String {
        format!("<html><head><meta charset=\"utf-8\"></head><body>{user}{BLOB}</body></html>")
    }

    #[test]
    fn splits_user_content_from_the_join_block() {
        let html = body("<p>Agenda</p>\n<br>\n");
        let split = MeetingBody::split(&html).unwrap();
        assert_eq!(split.user_html(), "<p>Agenda</p>\n<br>\n");
        let replaced = split.replace_user("<p>New agenda</p>");
        assert_eq!(replaced, body("<p>New agenda</p>"));
    }

    #[test]
    fn body_without_a_join_block_does_not_split() {
        assert!(MeetingBody::split("<html><body><p>Just notes</p></body></html>").is_none());
        let rule_only = "<html><body><div>______________________________</div></body></html>";
        assert!(MeetingBody::split(rule_only).is_none());
    }

    #[test]
    fn comments_in_user_text_do_not_shift_the_split() {
        let html = body("<p>Notes: <!-- <div> --> see below</p>");
        let split = MeetingBody::split(&html).unwrap();
        assert_eq!(split.user_html(), "<p>Notes: <!-- <div> --> see below</p>");
    }
}

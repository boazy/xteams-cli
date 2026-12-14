//! Refresh-grant outcome handling: classify a token-endpoint response into a grant or a
//! refusal, and apply either to the cache. Pure (no I/O; callers pass `now`), so the rule
//! "a refusal never deletes the FRT — it is recorded, not acted on" is unit-tested.
//! Only `auth logout` deletes the cache; `auth login` overwrites it.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::jwt::identity_from_jwt;
use super::oauth::{self, TokenResponse};
use super::token_cache::TokenCache;
use crate::error::OAuthError;

const DEFAULT_TTL_SECS: i64 = 3600;
/// Cap on the stored/printed AAD `error_description` (its first line, in chars).
const MAX_DESCRIPTION_CHARS: usize = 300;

/// The most recent refused refresh, persisted in the cache so later runs and
/// `auth status` can show the real reason. Holds no token material.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefreshFailure {
    /// When the refusal happened (unix seconds).
    pub at: i64,
    pub resource: String,
    /// The OAuth `error` (e.g. `invalid_grant`), or `HTTP <status>` for a non-JSON body.
    pub error: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aadsts: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suberror: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correlation_id: Option<String>,
    /// First line of `error_description`, AADSTS prefix stripped, truncated.
    #[serde(default)]
    pub description: String,
}

impl RefreshFailure {
    /// `invalid_grant (AADSTS70043)` — the OAuth error plus the AADSTS code, if any.
    pub fn short_reason(&self) -> String {
        match self.aadsts {
            Some(code) => format!("{} (AADSTS{code})", self.error),
            None => self.error.clone(),
        }
    }
}

/// `token refresh for <resource> was rejected: invalid_grant (AADSTS70043, suberror …):
/// <description> [correlation id …]; …run `xteams auth login``.
impl fmt::Display for RefreshFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "token refresh for {} was rejected: {}",
            self.resource, self.error
        )?;
        let tags: Vec<String> = self
            .aadsts
            .map(|code| format!("AADSTS{code}"))
            .into_iter()
            .chain(self.suberror.as_ref().map(|sub| format!("suberror {sub}")))
            .collect();
        if !tags.is_empty() {
            write!(f, " ({})", tags.join(", "))?;
        }
        if !self.description.is_empty() {
            write!(f, ": {}", self.description)?;
        }
        if let Some(id) = &self.correlation_id {
            write!(f, " [correlation id {id}]")?;
        }
        write!(
            f,
            "; the stored sign-in was kept — if re-sign-in is required, run `xteams auth login`"
        )
    }
}

/// Result of one refresh-grant round trip.
pub enum RefreshOutcome {
    Granted(Box<TokenResponse>),
    Refused(RefreshFailure),
}

/// Classify a refresh-grant response. Any non-200 is a refusal (with the AAD details
/// when the body parses); a 200 whose body lacks an access token is a hard error.
pub fn classify_refresh(
    status: u16,
    body: &[u8],
    resource: &str,
    now: i64,
) -> Result<RefreshOutcome, OAuthError> {
    if status == 200 {
        return Ok(RefreshOutcome::Granted(Box::new(oauth::parse_token(body)?)));
    }
    let failure = match oauth::parse_error_body(body) {
        Some(err) => {
            let raw = err.error_description.unwrap_or_default();
            RefreshFailure {
                at: now,
                resource: resource.to_owned(),
                error: err.error,
                aadsts: err.error_codes.first().copied().or_else(|| aadsts_in(&raw)),
                suberror: err.suberror,
                correlation_id: err.correlation_id,
                description: summarize(&raw),
            }
        }
        None => RefreshFailure {
            at: now,
            resource: resource.to_owned(),
            error: format!("HTTP {status}"),
            aadsts: None,
            suberror: None,
            correlation_id: None,
            description: summarize(&String::from_utf8_lossy(body)),
        },
    };
    Ok(RefreshOutcome::Refused(failure))
}

/// Apply a refresh outcome to the cache. A grant stores the access token (+ any rotated
/// FRT) and clears `last_refresh_error`; a refusal records it and leaves the FRT and
/// every other entry untouched. The caller persists the cache either way.
pub fn apply_refresh(
    cache: &mut TokenCache,
    resource: &str,
    outcome: RefreshOutcome,
    now: i64,
) -> Result<String, OAuthError> {
    match outcome {
        RefreshOutcome::Granted(response) => {
            let TokenResponse {
                access_token,
                refresh_token,
                expires_in,
            } = *response;
            if let Some(rotated) = refresh_token {
                cache.set_refresh_token(rotated);
            }
            let expires_at = now + expires_in.unwrap_or(DEFAULT_TTL_SECS);
            cache.set_access_token(resource, access_token.clone(), expires_at);
            set_identity_if_empty(cache, &access_token);
            cache.last_refresh_error = None;
            Ok(access_token)
        }
        RefreshOutcome::Refused(failure) => {
            let error = OAuthError::RefreshRejected(Box::new(failure.clone()));
            cache.last_refresh_error = Some(failure);
            Err(error)
        }
    }
}

fn set_identity_if_empty(cache: &mut TokenCache, token: &str) {
    let id = &cache.identity;
    if id.upn.is_none() && id.name.is_none() && id.tenant.is_none() {
        let decoded = identity_from_jwt(token);
        if decoded.upn.is_some() || decoded.name.is_some() || decoded.tenant.is_some() {
            cache.identity = decoded;
        }
    }
}

/// The first `AADSTS<digits>` code mentioned in `text`.
fn aadsts_in(text: &str) -> Option<u32> {
    let (_, rest) = text.split_once("AADSTS")?;
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// First non-blank line, without a leading `AADSTSnnnn:` (shown separately), capped.
fn summarize(raw: &str) -> String {
    let line = raw
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let line = match line.split_once(':') {
        Some((code, rest)) if code.starts_with("AADSTS") && aadsts_in(code).is_some() => {
            rest.trim_start()
        }
        _ => line,
    };
    if line.chars().count() <= MAX_DESCRIPTION_CHARS {
        return line.to_owned();
    }
    let mut cut: String = line.chars().take(MAX_DESCRIPTION_CHARS).collect();
    cut.push('…');
    cut
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::auth::token_cache_io;

    const RESOURCE: &str = "https://graph.microsoft.com";
    const SPACES: &str = "https://api.spaces.skype.com";
    const INVALID_GRANT: &[u8] = br#"{"error":"invalid_grant","error_description":"AADSTS70043: The refresh token has expired or is invalid due to sign-in frequency checks by conditional access.\r\nTrace ID: t-1\r\nCorrelation ID: c-1\r\nTimestamp: 2026-12-01 10:00:00Z","error_codes":[70043],"timestamp":"2026-12-01 10:00:00Z","trace_id":"t-1","correlation_id":"c-1","suberror":"bad_token"}"#;

    fn signed_in() -> TokenCache {
        let mut cache = TokenCache::new("frt-secret".to_owned());
        cache.set_access_token(SPACES, "spaces-tok".to_owned(), 5_000);
        cache
    }

    fn refused(body: &[u8], status: u16) -> RefreshFailure {
        match classify_refresh(status, body, RESOURCE, 1_000).unwrap() {
            RefreshOutcome::Refused(failure) => failure,
            RefreshOutcome::Granted(_) => panic!("expected a refusal"),
        }
    }

    #[test]
    fn classify_invalid_grant_keeps_aad_details() {
        let failure = refused(INVALID_GRANT, 400);
        assert_eq!(failure.at, 1_000);
        assert_eq!(failure.resource, RESOURCE);
        assert_eq!(failure.error, "invalid_grant");
        assert_eq!(failure.aadsts, Some(70043));
        assert_eq!(failure.suberror.as_deref(), Some("bad_token"));
        assert_eq!(failure.correlation_id.as_deref(), Some("c-1"));
        assert_eq!(
            failure.description,
            "The refresh token has expired or is invalid due to sign-in frequency checks by \
             conditional access."
        );
    }

    #[test]
    fn classify_falls_back_to_description_code_and_non_json_status() {
        let body =
            br#"{"error":"interaction_required","error_description":"AADSTS50076: MFA required"}"#;
        let failure = refused(body, 400);
        assert_eq!(failure.aadsts, Some(50076));
        assert_eq!(failure.description, "MFA required");

        let failure = refused(b"<html>Service Unavailable</html>", 503);
        assert_eq!(failure.error, "HTTP 503");
        assert_eq!(failure.aadsts, None);
        assert_eq!(failure.description, "<html>Service Unavailable</html>");
    }

    #[test]
    fn long_descriptions_are_truncated() {
        let long = "x".repeat(MAX_DESCRIPTION_CHARS * 3);
        let body = serde_json::json!({ "error": "invalid_grant", "error_description": long });
        let failure = refused(body.to_string().as_bytes(), 400);
        assert_eq!(
            failure.description.chars().count(),
            MAX_DESCRIPTION_CHARS + 1
        );
        assert!(failure.description.ends_with('…'));
    }

    #[test]
    fn refusal_keeps_frt_and_records_failure_on_disk() {
        let mut cache = signed_in();
        let outcome = classify_refresh(400, INVALID_GRANT, RESOURCE, 1_000).unwrap();
        let err = apply_refresh(&mut cache, RESOURCE, outcome, 1_000).unwrap_err();

        let message = err.to_string();
        assert!(matches!(err, OAuthError::RefreshRejected { .. }));
        assert!(message.contains(RESOURCE), "{message}");
        assert!(message.contains("AADSTS70043"), "{message}");
        assert!(message.contains("xteams auth login"), "{message}");
        assert!(
            !message.contains("frt-secret"),
            "never leak the FRT: {message}"
        );

        // Persist exactly like `token_for` does, into a throwaway dir.
        let dir = std::env::temp_dir().join(format!("xteams-refresh-{}", uuid::Uuid::new_v4()));
        token_cache_io::save_in(&dir, &cache).unwrap();
        let file = token_cache_io::file_in(&dir);
        assert!(file.exists(), "a refusal must not delete the cache file");
        let reloaded = token_cache_io::load_from(&file).unwrap().unwrap();
        assert_eq!(reloaded.refresh_token, "frt-secret");
        assert_eq!(
            reloaded.valid_access_token(SPACES, 0, 0),
            Some("spaces-tok")
        );
        let stored = reloaded.last_refresh_error.unwrap();
        assert_eq!(stored, refused(INVALID_GRANT, 400));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn grant_stores_token_rotates_frt_and_clears_failure() {
        let mut cache = signed_in();
        cache.last_refresh_error = Some(refused(INVALID_GRANT, 400));
        let body = br#"{"access_token":"graph-tok","refresh_token":"frt-2","expires_in":600}"#;
        let outcome = classify_refresh(200, body, RESOURCE, 1_000).unwrap();
        let token = apply_refresh(&mut cache, RESOURCE, outcome, 1_000).unwrap();
        assert_eq!(token, "graph-tok");
        assert_eq!(cache.refresh_token, "frt-2");
        assert_eq!(
            cache.valid_access_token(RESOURCE, 1_000, 0),
            Some("graph-tok")
        );
        assert_eq!(cache.access_tokens[RESOURCE].expires_at, 1_600);
        assert!(cache.last_refresh_error.is_none());
    }

    #[test]
    fn set_identity_only_fills_when_empty() {
        use base64::Engine as _;
        let encode = |claims: serde_json::Value| {
            let body = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(claims.to_string());
            format!("ey.{body}.sig")
        };
        let mut cache = TokenCache::new("frt".to_owned());
        set_identity_if_empty(
            &mut cache,
            &encode(serde_json::json!({ "upn": "u@c.com", "tid": "t" })),
        );
        assert_eq!(cache.identity.upn.as_deref(), Some("u@c.com"));

        // A second, different token must not overwrite an already-populated identity.
        set_identity_if_empty(
            &mut cache,
            &encode(serde_json::json!({ "upn": "other@c.com" })),
        );
        assert_eq!(cache.identity.upn.as_deref(), Some("u@c.com"));
    }
}

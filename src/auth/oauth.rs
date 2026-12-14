//! Pure OAuth 2.0 device-code + refresh-grant decision logic: response parsing and
//! poll-error classification. No I/O lives here — the network calls are in
//! `device_code.rs` and the refresh grant in `authenticator.rs` (its outcome handling
//! is in `refresh.rs`); this is the testable core consumed by both.

use serde::Deserialize;

use crate::error::OAuthError;

pub const FOCI_CLIENT: &str = "1fec8e78-bce4-4aaf-ab1b-5451cc387264";
pub const DEVICE_CODE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

pub fn token_url(tenant: &str) -> String {
    format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0/token")
}

pub fn devicecode_url(tenant: &str) -> String {
    format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0/devicecode")
}

const fn default_interval() -> u64 {
    5
}

const fn default_expiry() -> u64 {
    900
}

#[derive(Deserialize)]
pub struct DeviceCodeResponse {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    #[serde(default = "default_interval")]
    pub interval: u64,
    #[serde(default = "default_expiry")]
    pub expires_in: u64,
}

#[derive(Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: Option<i64>,
}

/// An AAD token-endpoint error body. Every field but `error` is optional on the wire.
#[derive(Debug, Deserialize)]
pub struct OAuthErrorBody {
    pub error: String,
    #[serde(default)]
    pub error_description: Option<String>,
    /// Numeric `AADSTS` codes (e.g. `[70043]`), most specific first.
    #[serde(default)]
    pub error_codes: Vec<u32>,
    /// Finer-grained reason, e.g. `bad_token`, `consent_required`, `basic_action`.
    #[serde(default)]
    pub suberror: Option<String>,
    #[serde(default)]
    pub correlation_id: Option<String>,
}

/// Next action after one device-code token poll.
pub enum PollOutcome {
    Complete(Box<TokenResponse>),
    Pending,
    SlowDown,
}

pub fn scope_for(resource: &str) -> String {
    format!("{resource}/.default offline_access")
}

pub fn parse_device_code(body: &[u8]) -> Result<DeviceCodeResponse, OAuthError> {
    serde_json::from_slice(body).map_err(|_| OAuthError::MissingField("device_code"))
}

/// Classify a device-code token-poll response into the next action or a terminal error.
pub fn classify_poll(status: u16, body: &[u8]) -> Result<PollOutcome, OAuthError> {
    if status == 200 {
        let tokens: TokenResponse =
            serde_json::from_slice(body).map_err(|_| OAuthError::MissingField("access_token"))?;
        return Ok(PollOutcome::Complete(Box::new(tokens)));
    }
    let parsed: Result<OAuthErrorBody, _> = serde_json::from_slice(body);
    let Ok(err) = parsed else {
        return Err(OAuthError::TokenEndpoint {
            status,
            error: "unparseable_error".to_owned(),
            description: String::new(),
        });
    };
    match err.error.as_str() {
        "authorization_pending" => Ok(PollOutcome::Pending),
        "slow_down" => Ok(PollOutcome::SlowDown),
        "authorization_declined" => Err(OAuthError::AuthorizationDeclined),
        "expired_token" | "code_expired" => Err(OAuthError::DeviceCodeExpired),
        other => Err(OAuthError::TokenEndpoint {
            status,
            error: other.to_owned(),
            description: err.error_description.unwrap_or_default(),
        }),
    }
}

/// Parse a refresh-grant / device-code token response body.
pub fn parse_token(body: &[u8]) -> Result<TokenResponse, OAuthError> {
    serde_json::from_slice(body).map_err(|_| OAuthError::MissingField("access_token"))
}

/// The AAD error body of a non-200 token response, if the body is parseable.
pub fn parse_error_body(body: &[u8]) -> Option<OAuthErrorBody> {
    serde_json::from_slice(body).ok()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    const PENDING: &[u8] = br#"{"error":"authorization_pending","error_description":"AADSTS70016: OAuth 2.0 device flow error. Authorization is pending."}"#;
    const TOKENS: &[u8] = br#"{"access_token":"eyJhbGciOiJnb29kIn0.body.sig","refresh_token":"0.rt","expires_in":3599,"scope":"https://chatsvcagg.teams.microsoft.com/.default","foci":"1"}"#;

    #[test]
    fn classify_poll_returns_complete_on_200() {
        let outcome = classify_poll(200, TOKENS).expect("200 body should parse");
        assert!(
            matches!(outcome, PollOutcome::Complete(_)),
            "expected PollOutcome::Complete"
        );
        if let PollOutcome::Complete(tokens) = outcome {
            assert_eq!(tokens.refresh_token.as_deref(), Some("0.rt"));
            assert_eq!(tokens.expires_in, Some(3599));
        }
    }

    #[test]
    fn classify_poll_maps_pending_and_slow_down() {
        assert!(matches!(
            classify_poll(400, PENDING),
            Ok(PollOutcome::Pending)
        ));
        let slow = br#"{"error":"slow_down"}"#;
        assert!(matches!(
            classify_poll(400, slow),
            Ok(PollOutcome::SlowDown)
        ));
    }

    #[test]
    fn classify_poll_maps_terminal_errors() {
        let declined = br#"{"error":"authorization_declined"}"#;
        assert!(matches!(
            classify_poll(400, declined),
            Err(OAuthError::AuthorizationDeclined)
        ));
        let expired = br#"{"error":"expired_token"}"#;
        assert!(matches!(
            classify_poll(400, expired),
            Err(OAuthError::DeviceCodeExpired)
        ));
        let other = br#"{"error":"invalid_grant","error_description":"bad"}"#;
        assert!(matches!(
            classify_poll(400, other),
            Err(OAuthError::TokenEndpoint { .. })
        ));
    }

    #[test]
    fn parse_device_code_reads_fields_and_defaults() {
        let body = br#"{"device_code":"dc","user_code":"ABC","verification_uri":"https://login.microsoft.com/device"}"#;
        let parsed = parse_device_code(body).expect("device code should parse");
        assert_eq!(parsed.user_code, "ABC");
        assert_eq!(parsed.interval, 5);
        assert_eq!(parsed.expires_in, 900);
    }

    #[test]
    fn scope_for_appends_default_and_offline_access() {
        assert_eq!(
            scope_for("https://substrate.office.com"),
            "https://substrate.office.com/.default offline_access"
        );
    }

    #[test]
    fn parse_error_body_reads_aad_fields_and_ignores_non_json() {
        let body = br#"{"error":"invalid_grant","error_description":"AADSTS70043: expired","error_codes":[70043],"timestamp":"2026-01-01 00:00:00Z","trace_id":"t","correlation_id":"c-1","suberror":"bad_token"}"#;
        let parsed = parse_error_body(body).unwrap();
        assert_eq!(parsed.error, "invalid_grant");
        assert_eq!(
            parsed.error_description.as_deref(),
            Some("AADSTS70043: expired")
        );
        assert_eq!(parsed.error_codes, vec![70043]);
        assert_eq!(parsed.suberror.as_deref(), Some("bad_token"));
        assert_eq!(parsed.correlation_id.as_deref(), Some("c-1"));

        let minimal = parse_error_body(br#"{"error":"invalid_grant"}"#).unwrap();
        assert!(minimal.error_codes.is_empty());
        assert!(minimal.suberror.is_none() && minimal.correlation_id.is_none());
        assert!(parse_error_body(b"<html>500</html>").is_none());
    }
}

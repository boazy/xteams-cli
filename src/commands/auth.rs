//! `auth` — account/token status, device-code sign-in, and sign-out.

use std::path::Path;

use eyre::Result;

use crate::auth::{self, AuthInteraction, Authenticator, SessionCredential};
use crate::cli::{AuthVerb, SeedTarget};
use crate::error::OAuthError;
use crate::model::{AuthAction, AuthStatus, TokenInfo};
use crate::output::render;

const DEVICE_CODE_AUDIENCES: [(&str, &str); 3] = [
    ("chatsvcagg", "https://chatsvcagg.teams.microsoft.com"),
    ("substrate", "https://substrate.office.com"),
    ("graph (calendar)", "https://graph.microsoft.com"),
];

pub async fn dispatch(verb: AuthVerb, cookies: Option<&Path>, json: bool) -> Result<()> {
    let interaction = AuthInteraction::from_json(json);
    match verb {
        AuthVerb::Status(args) => render(
            &status(cookies, args.include_tokens, interaction).await?,
            json,
        ),
        AuthVerb::Login => {
            auth::login_authenticator(interaction).await?;
            render(
                &AuthAction {
                    action: "login",
                    signed_in: true,
                },
                json,
            )
        }
        AuthVerb::Logout => {
            auth::logout()?;
            render(
                &AuthAction {
                    action: "logout",
                    signed_in: false,
                },
                json,
            )
        }
        AuthVerb::Seed { target } => match target {
            SeedTarget::M365(args) => {
                let authenticator = auth::load_authenticator(interaction)?;
                render(
                    &crate::seed::seed_m365(args.token_type, &authenticator).await?,
                    json,
                )
            }
        },
    }
}

async fn status(
    cookies: Option<&Path>,
    include_tokens: bool,
    interaction: AuthInteraction,
) -> Result<AuthStatus> {
    let (_client, session) = auth::connect(cookies, interaction).await?;
    let label = match &session.credential {
        SessionCredential::CachedSkype => "skypetoken (FRT)",
        SessionCredential::Cookie => "skypetoken (cookie)",
    };
    let mut tokens = vec![token_info(label, &session.skype_token, include_tokens)];
    let mut last_refresh_error = None;
    if let Ok(authenticator) = auth::load_authenticator(interaction) {
        append_device_code_tokens(&authenticator, include_tokens, &mut tokens).await;
        last_refresh_error = authenticator.last_refresh_error()?;
    }
    let id = session.identity;
    Ok(AuthStatus {
        user: id.upn,
        name: id.name,
        tenant: id.tenant,
        region: session.region,
        chat_service: session.chat_service,
        services: session.gtms.len(),
        tokens,
        last_refresh_error,
    })
}

/// The FRT line plus one line per device-code audience: the minted token, or the
/// reason minting it failed (a refusal keeps the FRT, so the other audiences still try).
async fn append_device_code_tokens(
    authenticator: &Authenticator,
    include_tokens: bool,
    tokens: &mut Vec<TokenInfo>,
) {
    if let Ok(refresh) = authenticator.refresh_token() {
        tokens.push(TokenInfo {
            name: "refresh (FOCI)".to_owned(),
            audience: None,
            expires_in_min: None,
            value: include_tokens.then_some(refresh),
            error: None,
        });
    }
    for (name, resource) in DEVICE_CODE_AUDIENCES {
        tokens.push(match authenticator.token_for(resource).await {
            Ok(token) => token_info(name, &token, include_tokens),
            Err(err) => TokenInfo {
                name: name.to_owned(),
                audience: Some(resource.to_owned()),
                expires_in_min: None,
                value: None,
                error: Some(failure_reason(&err)),
            },
        });
    }
}

/// One-line reason for a failed mint: the OAuth error + AADSTS code for a refusal,
/// else the error's own top-level message.
fn failure_reason(err: &eyre::Report) -> String {
    match err.downcast_ref::<OAuthError>() {
        Some(OAuthError::RefreshRejected(failure)) => {
            format!("refresh rejected: {}", failure.short_reason())
        }
        _ => err.to_string(),
    }
}

fn token_info(name: &str, token: &str, include_tokens: bool) -> TokenInfo {
    let (audience, ttl_secs) = auth::jwt_audience_and_ttl(token);
    TokenInfo {
        name: name.to_owned(),
        audience,
        expires_in_min: ttl_secs.map(|secs| secs / 60),
        value: include_tokens.then(|| token.to_owned()),
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::RefreshFailure;

    fn rejected(aadsts: Option<u32>) -> eyre::Report {
        OAuthError::RefreshRejected(Box::new(RefreshFailure {
            at: 0,
            resource: "https://graph.microsoft.com".to_owned(),
            error: "invalid_grant".to_owned(),
            aadsts,
            suberror: None,
            correlation_id: None,
            description: "long text".to_owned(),
        }))
        .into()
    }

    #[test]
    fn failure_reason_is_short_and_names_the_aadsts_code() {
        assert_eq!(
            failure_reason(&rejected(Some(70043))),
            "refresh rejected: invalid_grant (AADSTS70043)"
        );
        assert_eq!(
            failure_reason(&rejected(None)),
            "refresh rejected: invalid_grant"
        );
        let other = eyre::Report::from(OAuthError::NotLoggedIn);
        assert_eq!(failure_reason(&other), OAuthError::NotLoggedIn.to_string());
    }
}

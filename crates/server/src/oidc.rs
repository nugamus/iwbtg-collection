//! Google and Discord OIDC sign-in, browser only (#158; docs/ARCHITECTURE.md, Accounts and
//! sign-in).
//!
//! This module is the provider side of the flow: discovery, the authorization URL, the code
//! exchange and ID-token verification. The routes and the pages live in [`crate::auth`], next to
//! the password paths they share their rules with.
//!
//! The flow is authorization code + PKCE (S256) with a `state` and a `nonce`. The server keeps
//! `state_hash`/nonce/verifier in `oidc_states` and deletes the row on the first callback, so a
//! replay finds nothing before any provider call. Signing in with Google or Discord is never
//! possible from the native client; it is a website flow that ends with a name, an optional
//! password, and a session (#55).

use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;

/// A stalled provider call must not hold a blocking worker forever.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The providers this server can start a sign-in with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Google,
    Discord,
}

impl Provider {
    /// The provider named by a path segment; anything else is unknown.
    pub fn from_path(path: &str) -> Option<Self> {
        match path {
            "google" => Some(Self::Google),
            "discord" => Some(Self::Discord),
            _ => None,
        }
    }

    /// The path and database form.
    pub fn id(self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::Discord => "discord",
        }
    }

    /// The provider's `.well-known/openid-configuration` host.
    pub fn default_base(self) -> &'static str {
        match self {
            Self::Google => "https://accounts.google.com",
            Self::Discord => "https://discord.com",
        }
    }

    /// The scopes that give a stable subject and a verified email.
    pub fn scopes(self) -> &'static str {
        match self {
            Self::Google => "openid email profile",
            Self::Discord => "openid email",
        }
    }
}

/// One provider's client credentials and discovery host.
#[derive(Clone)]
pub struct ProviderConfig {
    pub client_id: String,
    pub client_secret: String,
    /// Discovery host; the tests point it at a local stub.
    pub base_url: String,
}

/// The OIDC settings; absent (or a provider with no pair) disables that provider.
#[derive(Clone, Default)]
pub struct OidcConfig {
    /// The public origin the callback is registered under, e.g. `https://iwbtg.example`.
    pub public_url: String,
    pub google: Option<ProviderConfig>,
    pub discord: Option<ProviderConfig>,
}

impl OidcConfig {
    pub fn provider(&self, provider: Provider) -> Option<&ProviderConfig> {
        match provider {
            Provider::Google => self.google.as_ref(),
            Provider::Discord => self.discord.as_ref(),
        }
    }

    /// The redirect URI registered with the provider.
    pub fn redirect_uri(&self, provider: Provider) -> String {
        format!(
            "{}/auth/oidc/{}/callback",
            self.public_url.trim_end_matches('/'),
            provider.id()
        )
    }
}

/// The provider's discovery document; only the fields the flow uses.
#[derive(Debug, Deserialize)]
pub struct Discovery {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub jwks_uri: String,
}

/// The provider's verified identity from the ID token.
#[derive(Debug)]
pub struct Identity {
    pub subject: String,
    pub email: Option<String>,
    pub email_verified: bool,
}

/// `GET {base}/.well-known/openid-configuration`. A provider outage is not the caller's fault, so
/// the routes map this to a 500; the callback maps every token failure below to a 400.
pub async fn discover(config: &ProviderConfig) -> Result<Discovery, String> {
    let url = format!(
        "{}/.well-known/openid-configuration",
        config.base_url.trim_end_matches('/')
    );
    let body = get(url).await?;
    serde_json::from_str(&body).map_err(|err| format!("discovery: {err}"))
}

/// The URL the browser is sent to: authorization code, PKCE S256, `state` and a fresh `nonce`.
pub fn authorize_url(
    endpoint: &str,
    client_id: &str,
    redirect_uri: &str,
    scope: &str,
    state: &str,
    nonce: &str,
    challenge: &str,
) -> String {
    let params = [
        ("response_type", "code"),
        ("client_id", client_id),
        ("redirect_uri", redirect_uri),
        ("scope", scope),
        ("state", state),
        ("nonce", nonce),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
    ];
    let query: Vec<String> = params
        .iter()
        .map(|(name, value)| format!("{}={}", percent_encode(name), percent_encode(value)))
        .collect();
    format!("{endpoint}?{}", query.join("&"))
}

/// The S256 challenge: base64url(SHA-256(verifier)), no padding.
pub fn code_challenge(verifier: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Exchanges the code for an ID token. The verifier is part of the request, so a code stolen from
/// the browser is useless without it.
pub async fn exchange_code(
    discovery: &Discovery,
    config: &ProviderConfig,
    code: &str,
    verifier: &str,
    redirect_uri: &str,
) -> Result<String, String> {
    let form = vec![
        ("grant_type".to_owned(), "authorization_code".to_owned()),
        ("code".to_owned(), code.to_owned()),
        ("redirect_uri".to_owned(), redirect_uri.to_owned()),
        ("client_id".to_owned(), config.client_id.clone()),
        ("client_secret".to_owned(), config.client_secret.clone()),
        ("code_verifier".to_owned(), verifier.to_owned()),
    ];
    let body = post_form(discovery.token_endpoint.clone(), form).await?;
    #[derive(Deserialize)]
    struct TokenResponse {
        id_token: String,
    }
    serde_json::from_str::<TokenResponse>(&body)
        .map(|token| token.id_token)
        .map_err(|err| format!("token response: {err}"))
}

/// Verifies the ID token against the provider's JWKS and the expected `iss`, `aud`, `exp` and
/// `nonce`, then returns the subject and email it asserts.
pub async fn verify_id_token(
    discovery: &Discovery,
    client_id: &str,
    expected_nonce: &str,
    id_token: &str,
) -> Result<Identity, String> {
    let header = jsonwebtoken::decode_header(id_token).map_err(|err| format!("ID token header: {err}"))?;
    if header.alg != jsonwebtoken::Algorithm::RS256 {
        return Err("ID token is not RS256".to_owned());
    }
    let jwks: Jwks = serde_json::from_str(&get(discovery.jwks_uri.clone()).await?)
        .map_err(|err| format!("JWKS: {err}"))?;
    let key = jwks
        .keys
        .iter()
        .find(|key| {
            key.kty == "RSA"
                && header
                    .kid
                    .as_deref()
                    .is_none_or(|kid| key.kid.as_deref() == Some(kid))
        })
        .ok_or_else(|| "no matching JWKS key".to_owned())?;
    let decoding_key = jsonwebtoken::DecodingKey::from_rsa_components(&key.n, &key.e)
        .map_err(|err| format!("JWKS key: {err}"))?;

    let mut validation = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::RS256);
    validation.set_audience(&[client_id]);
    validation.set_issuer(&[discovery.issuer.as_str()]);
    let token = jsonwebtoken::decode::<Claims>(id_token, &decoding_key, &validation)
        .map_err(|err| format!("ID token: {err}"))?;

    // The nonce binds the token to the sign-in this browser started; jsonwebtoken leaves it to us.
    if token.claims.nonce.as_deref() != Some(expected_nonce) {
        return Err("ID token nonce does not match".to_owned());
    }
    if token.claims.sub.trim().is_empty() {
        return Err("ID token has no subject".to_owned());
    }

    Ok(Identity {
        subject: token.claims.sub,
        email: token.claims.email,
        email_verified: token.claims.email_verified == Some(true),
    })
}

/// Deletes expired rows at startup, alongside the session purge.
pub async fn purge_expired(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM oidc_states WHERE expires_at <= strftime('%Y-%m-%dT%H:%M:%fZ', 'now')")
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM oidc_pending WHERE expires_at <= strftime('%Y-%m-%dT%H:%M:%fZ', 'now')")
        .execute(pool)
        .await?;
    Ok(())
}

#[derive(Debug, Deserialize)]
struct Claims {
    sub: String,
    email: Option<String>,
    email_verified: Option<bool>,
    nonce: Option<String>,
}

#[derive(Deserialize)]
struct Jwks {
    keys: Vec<Jwk>,
}

#[derive(Deserialize)]
struct Jwk {
    kty: String,
    kid: Option<String>,
    n: String,
    e: String,
}

fn percent_encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => encoded.push(byte as char),
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

fn agent() -> ureq::Agent {
    // The OS trust store, matching the healthchecks client: no bundled CA crate.
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .tls_config(tls)
        .build()
        .new_agent()
}

async fn get(url: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        agent()
            .get(url.as_str())
            .call()
            .map_err(|err| err.to_string())?
            .body_mut()
            .read_to_string()
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| format!("provider request task failed: {err}"))?
}

async fn post_form(url: String, form: Vec<(String, String)>) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        agent()
            .post(url.as_str())
            .send_form(form)
            .map_err(|err| err.to_string())?
            .body_mut()
            .read_to_string()
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| format!("provider request task failed: {err}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_authorize_url_carries_the_pkce_state_and_nonce() {
        let url = authorize_url(
            "https://provider.example/authorize",
            "client",
            "https://server.example/auth/oidc/google/callback",
            "openid email",
            "the-state",
            "the-nonce",
            "the-challenge",
        );
        assert!(url.starts_with("https://provider.example/authorize?"));
        for part in [
            "response_type=code",
            "client_id=client",
            "redirect_uri=https%3A%2F%2Fserver.example%2Fauth%2Foidc%2Fgoogle%2Fcallback",
            "scope=openid%20email",
            "state=the-state",
            "nonce=the-nonce",
            "code_challenge=the-challenge",
            "code_challenge_method=S256",
        ] {
            assert!(url.contains(part), "{part} missing from {url}");
        }
    }

    #[test]
    fn the_s256_challenge_is_base64url_without_padding() {
        // RFC 7636 appendix B.
        assert_eq!(
            code_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn only_the_two_providers_parse() {
        assert_eq!(Provider::from_path("google"), Some(Provider::Google));
        assert_eq!(Provider::from_path("discord"), Some(Provider::Discord));
        assert_eq!(Provider::from_path("github"), None);
    }
}

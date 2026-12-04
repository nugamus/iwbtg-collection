//! Password-reset email delivery (#160; docs/ARCHITECTURE.md, Accounts and sign-in).
//!
//! Delivery is configured from `SMTP_URL` (`smtp://user:pass@host:port` or `smtps://...`) and
//! `MAIL_FROM`. With either unset, [`Mailer::disabled`] sends nothing and reports an error the
//! caller logs; the reset endpoint's answer does not change. The provider choice is still #110,
//! but the URL is generic, so a local mock and any SMTP provider both work.
//!
//! `lettre` is blocking, so callers run [`Mailer::send_reset_code`] on a blocking worker. The
//! `native-tls` feature verifies against the OS trust store, matching the healthchecks client
//! and keeping the bundled-CA (CDLA) crate out of the dependency graph. The runtime image
//! already installs `ca-certificates` for that reason.

use lettre::Transport;
use lettre::message::{Mailbox, Message};
use lettre::transport::smtp::SmtpTransport;

/// An SMTP sender, or a disabled placeholder when the environment does not configure one.
#[derive(Clone)]
pub struct Mailer {
    transport: Option<SmtpTransport>,
    from: Option<Mailbox>,
    /// Where moderation notices go (`IWBTG_ADMIN_EMAILS`); empty, notices are not sent.
    admin: Vec<String>,
}

impl Mailer {
    /// Sends nothing; [`Self::send_reset_code`] returns an error the caller logs.
    pub fn disabled() -> Self {
        Self {
            transport: None,
            from: None,
            admin: Vec::new(),
        }
    }

    /// Reads `SMTP_URL`, `MAIL_FROM` and the moderation addresses in `IWBTG_ADMIN_EMAILS`
    /// (comma-separated). An invalid value disables delivery with a `WARN` instead of failing
    /// startup: the rest of the server must keep running and the reset answer stays identical.
    pub fn from_env() -> Self {
        let admin = std::env::var("IWBTG_ADMIN_EMAILS")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|address| !address.is_empty())
            .map(str::to_owned)
            .collect();
        match (std::env::var("SMTP_URL"), std::env::var("MAIL_FROM")) {
            (Ok(url), Ok(from)) => match Self::from_url(&url, &from) {
                Ok(mailer) => mailer.with_admin_addresses(admin),
                Err(error) => {
                    tracing::warn!(%error, "email delivery disabled: invalid SMTP_URL/MAIL_FROM");
                    Self::disabled().with_admin_addresses(admin)
                }
            },
            _ => Self::disabled().with_admin_addresses(admin),
        }
    }

    /// Sets the moderation notice recipients, so the tests need not touch the environment.
    pub fn with_admin_addresses(mut self, addresses: Vec<String>) -> Self {
        self.admin = addresses;
        self
    }

    /// Builds a mailer from a URL and sender address, e.g. `smtp://127.0.0.1:2525` and
    /// `noreply@example.com`. Public so the tests can point it at a local mock SMTP listener.
    pub fn from_url(url: &str, from: &str) -> Result<Self, String> {
        let transport = SmtpTransport::from_url(url)
            .map_err(|error| error.to_string())?
            .build();
        let from = from.parse::<Mailbox>().map_err(|error| error.to_string())?;
        Ok(Self {
            transport: Some(transport),
            from: Some(from),
            admin: Vec::new(),
        })
    }

    pub fn is_enabled(&self) -> bool {
        self.transport.is_some()
    }

    /// Sends the six-digit code. Blocking: call it on `spawn_blocking`.
    pub fn send_reset_code(&self, to: &str, code: &str) -> Result<(), String> {
        let (Some(transport), Some(from)) = (&self.transport, &self.from) else {
            return Err("email delivery is not configured".to_owned());
        };
        let to = to.parse::<Mailbox>().map_err(|error| error.to_string())?;
        let message = Message::builder()
            .from(from.clone())
            .to(to)
            .subject("IWBTG Collection password reset")
            .body(format!(
                "Your password reset code is {code}.\n\n\
                 It expires in 15 minutes. If you did not ask to reset your password, ignore \
                 this message.\n"
            ))
            .map_err(|error| error.to_string())?;
        transport.send(&message).map_err(|error| error.to_string())?;
        Ok(())
    }

    /// Sends one plain moderation notice to every configured admin address. Blocking: call it on
    /// `spawn_blocking`.
    pub fn send_notice(&self, subject: &str, body: &str) -> Result<(), String> {
        let (Some(transport), Some(from)) = (&self.transport, &self.from) else {
            return Err("email delivery is not configured".to_owned());
        };
        if self.admin.is_empty() {
            return Err("no admin addresses are configured".to_owned());
        }
        for address in &self.admin {
            let to = address.parse::<Mailbox>().map_err(|error| error.to_string())?;
            let message = Message::builder()
                .from(from.clone())
                .to(to)
                .subject(subject.to_owned())
                .body(body.to_owned())
                .map_err(|error| error.to_string())?;
            transport.send(&message).map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    /// Sends a NOT SAFE engine-revision report (#62). Blocking: call it on `spawn_blocking`.
    pub fn send_upgrade_report(&self, to: &str, package_id: &str, report: &str) -> Result<(), String> {
        let (Some(transport), Some(from)) = (&self.transport, &self.from) else {
            return Err("email delivery is not configured".to_owned());
        };
        let to = to.parse::<Mailbox>().map_err(|error| error.to_string())?;
        let message = Message::builder()
            .from(from.clone())
            .to(to)
            .subject(format!(
                "IWBTG Collection: {package_id} failed an engine revision check"
            ))
            .body(format!(
                "The stored verified runs for `{package_id}` no longer reproduce on the new \
                 engine revision:\n\n{report}\n\nThe game keeps its old verdict.\n"
            ))
            .map_err(|error| error.to_string())?;
        transport.send(&message).map_err(|error| error.to_string())?;
        Ok(())
    }
}

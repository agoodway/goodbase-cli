use super::Global;
use crate::{auth, connection, output, product, session};
use anyhow::{Context, Result, bail};
use clap::Args;
use goodbase_client::{Account, Client};
use std::time::Duration;

#[derive(Args)]
pub struct Login {
    /// Only print the address of the sign-in page
    #[arg(long)]
    no_browser: bool,
    /// Seconds to wait for the browser
    #[arg(long, value_name = "SECONDS", default_value_t = 300)]
    wait: u64,
}

pub async fn login(global: &Global, login: Login) -> Result<()> {
    let previous = session::load()?;
    let url = match (&global.url, &previous) {
        (Some(url), _) => auth::server_url(url)?,
        (None, Some(previous)) => previous.url.clone(),
        (None, None) => auth::server_url(product::DEFAULT_URL)?,
    };
    let mut session =
        auth::sign_in(&url, !login.no_browser, Duration::from_secs(login.wait)).await?;

    let chosen = async {
        let accounts = Client::reqwest(&url)?
            .with_static_token(&session.access_token)
            .accounts()
            .list()
            .await?;
        choose(&accounts, global.account.as_deref())
    };
    let stored = match chosen.await {
        Ok(account) => {
            session.account = account;
            let _lock = session::lock().await?;
            // Read again: another command may have renewed the old tokens.
            session::load().and_then(|old| session::save(&session).map(|()| old))
        }
        Err(error) => Err(error),
    };
    let replaced = match stored {
        Ok(replaced) => replaced,
        Err(error) => {
            // Nothing stored these tokens, so nothing could revoke them later.
            let _ = auth::revoke(&session).await;
            return Err(error);
        }
    };
    if let Some(old) = replaced
        && auth::revoke(&old).await.is_err()
    {
        eprintln!("Note: your earlier sign-in was replaced here but could not be revoked.");
    }
    if connection::api_key().is_some() {
        eprintln!(
            "Note: {} is set and is used instead of this sign-in.",
            product::API_KEY_VAR
        );
    }
    output::write(&match &session.account {
        Some(account) => format!(
            "Signed in to {url} with account {}.",
            output::clean(account)
        ),
        None => format!(
            "Signed in to {url}. Choose an account with '{} accounts use <slug>'.",
            product::BIN
        ),
    })
}

fn choose(accounts: &[Account], wanted: Option<&str>) -> Result<Option<String>> {
    match (wanted, accounts) {
        (Some(slug), _) if accounts.iter().any(|account| account.slug == slug) => {
            Ok(Some(slug.to_owned()))
        }
        (Some(slug), _) => bail!("you are not a member of an account named '{slug}'"),
        (None, [only]) => Ok(Some(only.slug.clone())),
        (None, _) => Ok(None),
    }
}

pub async fn logout() -> Result<()> {
    let session = {
        let _lock = session::lock().await?;
        let session = session::load()?;
        session::remove()?;
        session
    };
    let Some(session) = session else {
        return output::write("You are not signed in.");
    };
    auth::revoke(&session).await.with_context(|| {
        format!(
            "you are signed out on this computer, but {} may still accept the old sign-in",
            session.url
        )
    })?;
    output::write("Signed out.")
}

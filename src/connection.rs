//! Turns the options, the environment and the stored sign-in into an API client.

use crate::{
    auth, product,
    session::{self, Session},
};
use anyhow::{Context, Result, bail};
use goodbase_client::{AccountClient, ApiError, BoxFuture, Client, TokenProvider, TokenRefresher};
use std::sync::{Arc, Mutex};

pub struct Connection {
    pub client: Client,
    account: Account,
}

enum Account {
    /// An API key belongs to one account, so no account is sent.
    Bound,
    Slug(Option<String>),
}

impl Connection {
    /// The client for commands that work inside an account.
    pub fn account(&self) -> Result<AccountClient> {
        match &self.account {
            Account::Bound => Ok(self.client.for_bound_account()),
            Account::Slug(Some(slug)) => Ok(self.client.for_account(slug)),
            Account::Slug(None) => bail!(
                "choose an account with --account, or set a default with '{} accounts use <slug>'",
                product::BIN
            ),
        }
    }

    pub fn selected(&self) -> Option<&str> {
        match &self.account {
            Account::Slug(slug) => slug.as_deref(),
            Account::Bound => None,
        }
    }
}

pub fn api_key() -> Option<String> {
    std::env::var(product::API_KEY_VAR)
        .ok()
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
}

/// An API key wins over a stored sign-in, so CI never uses a person's session.
pub fn connect(url: Option<&str>, account: Option<&str>) -> Result<Connection> {
    let url = url.map(auth::server_url).transpose()?;
    if let Some(key) = api_key() {
        if account.is_some() {
            bail!(
                "{} already belongs to one account. Leave out --account and {}",
                product::API_KEY_VAR,
                product::ACCOUNT_VAR
            );
        }
        let url = match url {
            Some(url) => url,
            None => auth::server_url(product::DEFAULT_URL)?,
        };
        return Ok(Connection {
            client: Client::reqwest(url)?.with_static_token(key),
            account: Account::Bound,
        });
    }
    let session = session::load()?
        .with_context(|| format!("you are not signed in. Run '{} login'", product::BIN))?;
    if let Some(url) = url.filter(|url| *url != session.url) {
        bail!(
            "you are signed in to {}, not {url}. Run '{} login --url {url}'",
            session.url,
            product::BIN
        );
    }
    let account = account.map(str::to_owned).or(session.account.clone());
    let client = Client::reqwest(&session.url)?;
    let tokens = Arc::new(StoredTokens(Mutex::new(session)));
    Ok(Connection {
        client: client
            .with_token_provider(tokens.clone())
            .with_refresher(tokens),
        account: Account::Slug(account),
    })
}

struct StoredTokens(Mutex<Session>);

impl StoredTokens {
    fn current(&self) -> Session {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    async fn renew(&self) -> Result<Option<String>> {
        let used = self.current();
        let _lock = session::lock().await?;
        let Some(mut stored) = session::load()?.filter(|stored| stored.url == used.url) else {
            return Ok(None);
        };
        // Another command may have renewed the tokens while this one waited.
        if stored.access_token == used.access_token {
            let Some(refresh) = stored.refresh_token.clone() else {
                return Ok(None);
            };
            let Some(tokens) = auth::refresh(&stored, &refresh).await? else {
                return Ok(None);
            };
            stored.access_token = tokens.access_token;
            stored.refresh_token = tokens.refresh_token.or(Some(refresh));
            session::save(&stored)?;
        }
        let token = stored.access_token.clone();
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = stored;
        Ok(Some(token))
    }
}

impl TokenProvider for StoredTokens {
    fn access_token(&self) -> Option<String> {
        Some(self.current().access_token)
    }
}

impl TokenRefresher for StoredTokens {
    fn refresh<'a>(&'a self) -> BoxFuture<'a, Result<Option<String>, ApiError>> {
        Box::pin(async move {
            self.renew().await.map_err(|error| {
                // The client reports only "unauthorized", so say why here.
                eprintln!("Could not renew your sign-in: {error:#}");
                ApiError::Unauthorized
            })
        })
    }
}

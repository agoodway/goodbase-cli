use super::Global;
use crate::{connection, output, product, session};
use anyhow::{Context, Result, bail, ensure};
use clap::Subcommand;

#[derive(Subcommand)]
pub enum Accounts {
    /// List the accounts you can use
    List,
    /// Set the account used when a command has no --account
    Use { slug: String },
}

pub async fn whoami(global: &Global) -> Result<()> {
    let me = global.connect()?.account()?.me().show().await?;
    output::show(global.json, &me, |me| {
        let name = match (&me.user, &me.service_account) {
            (Some(user), _) => &user.email,
            (None, Some(service)) => &service.name,
            (None, None) => &me.principal_kind,
        };
        output::clean(&format!(
            "{name} in {} ({})",
            me.account.name, me.account.slug
        ))
    })
}

pub async fn run(global: &Global, command: Accounts) -> Result<()> {
    if matches!(command, Accounts::Use { .. }) && connection::api_key().is_some() {
        bail!(
            "{} already belongs to one account, so there is no default to set",
            product::API_KEY_VAR
        );
    }
    let connection = global.connect()?;
    let accounts = connection.client.accounts().list().await?;
    match command {
        Accounts::List => output::show(global.json, &accounts, |accounts| {
            let rows: Vec<_> = accounts
                .iter()
                .map(|account| {
                    let selected = connection.selected() == Some(&account.slug);
                    [
                        account.slug.clone(),
                        account.name.clone(),
                        if selected { "*" } else { "" }.to_owned(),
                    ]
                })
                .collect();
            output::table(["SLUG", "NAME", "SELECTED"], &rows)
        }),
        Accounts::Use { slug } => {
            ensure!(
                accounts.iter().any(|account| account.slug == slug),
                "you are not a member of an account named '{slug}'"
            );
            let _lock = session::lock().await?;
            let mut session = session::load()?.context("you were signed out meanwhile")?;
            session.account = Some(slug.clone());
            session::save(&session)?;
            output::write(&format!("Commands now use {slug}."))
        }
    }
}

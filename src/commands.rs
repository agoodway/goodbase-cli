//! The command tree. Add a command by adding a variant to `Command`, a module
//! under `commands/`, and an arm in `run`.

mod account;
mod files;
mod sign_in;

use crate::{
    connection::{self, Connection},
    product,
};
use anyhow::Result;
use clap::{Args, Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = product::BIN,
    version,
    about = format!("Use {} from the command line", product::NAME),
    after_help = format!(
        "In scripts and CI, set {} to a service account key instead of signing in.",
        product::API_KEY_VAR
    )
)]
pub struct Cli {
    #[command(flatten)]
    global: Global,
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct Global {
    /// Account to act on, instead of your default
    #[arg(long, global = true, value_name = "SLUG", env = product::ACCOUNT_VAR)]
    account: Option<String>,
    /// Server to use
    #[arg(long, global = true, value_name = "URL", env = product::URL_VAR)]
    url: Option<String>,
    /// Print JSON
    #[arg(long, global = true)]
    json: bool,
}

impl Global {
    fn connect(&self) -> Result<Connection> {
        connection::connect(self.url.as_deref(), self.account.as_deref())
    }
}

#[derive(Subcommand)]
enum Command {
    /// Sign in through the browser
    Login(sign_in::Login),
    /// Sign out and revoke the stored sign-in
    Logout,
    /// Show who you are signed in as
    Whoami,
    /// List your accounts or choose a default
    #[command(subcommand)]
    Accounts(account::Accounts),
    /// Work with the account's files
    #[command(subcommand)]
    Files(files::Files),
}

pub async fn run(cli: Cli) -> Result<()> {
    let global = &cli.global;
    match cli.command {
        Command::Login(login) => sign_in::login(global, login).await,
        Command::Logout => sign_in::logout().await,
        Command::Whoami => account::whoami(global).await,
        Command::Accounts(command) => account::run(global, command).await,
        Command::Files(command) => files::run(global, command).await,
    }
}

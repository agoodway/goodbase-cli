mod auth;
mod commands;
mod connection;
mod output;
mod product;
mod session;

use clap::Parser;
use goodbase_client::ApiError;
use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    let cli = commands::Cli::parse();
    match commands::run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {}", output::clean(&explain(&error)));
            ExitCode::FAILURE
        }
    }
}

fn explain(error: &anyhow::Error) -> String {
    match error.downcast_ref::<ApiError>() {
        Some(ApiError::Unauthorized) if connection::api_key().is_some() => {
            format!("the server refused the key in {}.", product::API_KEY_VAR)
        }
        Some(ApiError::Unauthorized) => {
            format!(
                "your sign-in is no longer valid. Run '{} login'.",
                product::BIN
            )
        }
        _ => format!("{error:#}"),
    }
}

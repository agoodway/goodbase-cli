//! Your product's identity. Change these values first, together with the
//! binary name in `Cargo.toml`.

pub const NAME: &str = "Starter";

/// The command customers type, from `[[bin]]` in `Cargo.toml`.
pub const BIN: &str = env!("CARGO_BIN_NAME");

/// The server customers use when they give no `--url`.
pub const DEFAULT_URL: &str = "http://localhost:4000";

/// The OAuth client registered for this CLI on your server. With `None`, every
/// sign-in registers a new client, which the server limits to a few an hour.
/// Set it before you release: see "Register the OAuth client" in the README.
pub const OAUTH_CLIENT_ID: Option<&str> = None;

pub const URL_VAR: &str = "STARTER_URL";
pub const ACCOUNT_VAR: &str = "STARTER_ACCOUNT";
pub const API_KEY_VAR: &str = "STARTER_API_KEY";
pub const CONFIG_DIR_VAR: &str = "STARTER_CONFIG_DIR";

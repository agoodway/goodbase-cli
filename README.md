# Goodbase CLI starter

A starting point for the command-line tool you give your customers. It is a Rust
program built on the [`goodbase-client`](https://crates.io/crates/goodbase-client)
SDK, and every file is yours to change.

It covers what each product needs first: browser sign-in, API keys for scripts,
switching accounts, readable and JSON output. You add commands for your product.

To run your own installation, use the
[`goodbase` admin CLI](https://github.com/agoodway/goodbase/blob/main/clients/cli/README.md)
instead. That one is for product owners and is not meant for customers.

## Try it

You need Rust, [just](https://just.systems) and a running Goodbase server.

```sh
just run login                    # opens the browser
just run accounts list
just run accounts use acme-corp
just run whoami
just run files list --json
```

`just check` runs the format check, lints and tests.

## Make it yours

1. Rename the command in `Cargo.toml` under `[[bin]]`, and in `tests/cli.rs`,
   which names it as `CARGO_BIN_EXE_starter`.
2. Set the product name, server URL and variable names in `src/product.rs`. The
   tests use the `STARTER_` variable names too.
3. Register an OAuth client and set `OAUTH_CLIENT_ID`, as described below.
4. Replace `src/commands/files.rs` with your own commands.

### Register the OAuth client

Without a client ID, each sign-in registers a new client. That is convenient in
development, but the server limits registrations to 10 an hour for one IP address
and 100 an hour in total, so customers would be turned away.

In your Goodbase repository, add a client with your own UUID to
`app/config/user_app.exs`. Keep any clients already in the list:

```elixir
config :goodbase, GoodBase.Oauth,
  spa_clients: [
    %{
      id: "9b0f5c1e-6c1e-4c55-9d53-0f6f0f1f7a11",
      name: "Example CLI",
      redirect_uris: ["http://127.0.0.1/callback"]
    }
  ]
```

Migrating a release creates the client. In development, run
`mix run -e 'GoodBase.Oauth.Provisioning.provision()'` from `app/`. Then set the
same UUID in `src/product.rs`. The server ignores the port of this address, so
the CLI can use any free one.

### Add a command

Say your product serves `GET /api/v1/widgets`. Create `src/commands/widgets.rs`:

```rust
use super::Global;
use crate::output;
use anyhow::Result;
use clap::Subcommand;
use goodbase_client::DataEnvelope;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
struct Widget {
    id: String,
    name: String,
}

#[derive(Subcommand)]
pub enum Widgets {
    /// List widgets
    List,
}

pub async fn run(global: &Global, command: Widgets) -> Result<()> {
    let account = global.connect()?.account()?;
    match command {
        Widgets::List => {
            let widgets: DataEnvelope<Vec<Widget>> = account.get_json("/api/v1/widgets").await?;
            output::show(global.json, &widgets.data, |widgets| {
                let rows: Vec<_> = widgets
                    .iter()
                    .map(|widget| [widget.id.clone(), widget.name.clone()])
                    .collect();
                output::table(["ID", "NAME"], &rows)
            })
        }
    }
}
```

Then register it in `src/commands.rs`: add `mod widgets;`, this variant to
`Command`, and `Command::Widgets(command) => widgets::run(global, command).await`
to `run`.

```rust
/// Work with widgets
#[command(subcommand)]
Widgets(widgets::Widgets),
```

`account` also has `post_json`, `patch_json`, `put_json` and `delete`. It sends the
credential and account, and renews an expired sign-in.

## How sign-in works

`login` opens the browser and waits for the answer on a free port of `127.0.0.1`,
so the browser must run on the same computer. The tokens are stored in
`session.json` in the user's config directory, readable only by that user on Linux
and macOS. They are sent only to the server that issued them.

For CI, or a computer without a browser, set `STARTER_API_KEY` to a
[service account](https://github.com/agoodway/goodbase/blob/main/docs/auth/service-accounts.md)
key. It is used instead of the stored sign-in and belongs to one account, so
`--account` is refused.

| Variable | Purpose |
| --- | --- |
| `STARTER_URL` | Server URL, as with `--url` |
| `STARTER_ACCOUNT` | Account slug, as with `--account` |
| `STARTER_API_KEY` | Service account key, instead of signing in |
| `STARTER_CONFIG_DIR` | Directory for `session.json` |

## Ship it

`just release` builds `target/release/starter` for the computer you run it on. The
template does not include installers, code signing or automatic updates.

## Use it inside your product repository

Copy the files to a directory such as `clients/customer-cli`. Do not use
`clients/cli`, which holds the admin CLI. The template has its own lockfile and
does not depend on the repository around it.

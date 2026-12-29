# Customer CLI

This is the command-line tool a product gives its customers, built on the
`goodbase-client` SDK. The product owns every file. Read `README.md` for setup and
a worked example of a new command.

- `src/product.rs`: name, default server, OAuth client and variable names.
- `src/commands.rs` and `src/commands/`: the command tree, one module per resource.
- `src/connection.rs`: picks the credential and account, and renews sign-ins.
- `src/auth.rs` and `src/session.rs`: OAuth sign-in and the stored session.
- `tests/cli.rs`: runs the binary against a server in the test process.

## Rules

- Customers run this program. Do not add superadmin routes, admin keys
  (`sk_adm_`) or Runtime commands. Those belong in the `goodbase` admin CLI.
- Get the API client from `global.connect()?.account()?`, so that the credential,
  account header and renewal are handled in one place.
- Print results with `output::show`, so every command supports `--json`. Write
  hints to standard error. Pass server text through `output::table` or
  `output::clean`.
- Never print tokens or keys, and never accept them as options, because other
  programs on the computer can read a command's options.
- Run `just check` before finishing a change.

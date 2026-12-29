//! A worked example of commands inside an account. Copy its shape for your
//! product's own resources, or delete it.

use super::Global;
use crate::output;
use anyhow::Result;
use clap::Subcommand;
use goodbase_client::FilesListParams;

#[derive(Subcommand)]
pub enum Files {
    /// List files, newest first
    List {
        /// Only files whose name contains this text
        #[arg(long)]
        name: Option<String>,
        /// How many to show
        #[arg(long, default_value_t = 20)]
        limit: u32,
        /// Continue after an earlier page's `next_after`
        #[arg(long, value_name = "CURSOR")]
        after: Option<String>,
    },
    /// Print a temporary download link
    Link { id: String },
}

pub async fn run(global: &Global, command: Files) -> Result<()> {
    let account = global.connect()?.account()?;
    match command {
        Files::List { name, limit, after } => {
            let mut params = FilesListParams::new().limit(limit);
            if let Some(name) = name {
                params = params.filename(name);
            }
            if let Some(after) = after {
                params = params.after(after);
            }
            let page = account.files().list_page(&params).await?;
            output::show(global.json, &page, |page| {
                let rows: Vec<_> = page
                    .data
                    .iter()
                    .map(|file| {
                        [
                            file.id.clone(),
                            file.byte_size.to_string(),
                            file.filename.clone(),
                        ]
                    })
                    .collect();
                output::table(["ID", "BYTES", "NAME"], &rows)
            })?;
            if let Some(after) = page.next_after.filter(|_| !global.json) {
                eprintln!(
                    "There may be more files: add --after {}",
                    output::clean(&after)
                );
            }
            Ok(())
        }
        Files::Link { id } => {
            let link = account.files().download_url(&id, None, None).await?;
            output::show(global.json, &link, |link| output::clean(&link.url))
        }
    }
}

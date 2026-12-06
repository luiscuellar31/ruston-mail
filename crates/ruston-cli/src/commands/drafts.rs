//! The `drafts` commands, which write messages without sending them.

use crate::cli::{Ctx, DraftArgs, DraftsCmd};
use crate::commands::prompt::{confirm_deletion, require_consent};
use crate::commands::read_body;
use crate::render;
use ruston_core::{Client, Result, SendOptions};

/// Lists drafts, saves a new one, rewrites one, or deletes some.
pub async fn run(ctx: &Ctx, cmd: DraftsCmd) -> Result<()> {
    if let DraftsCmd::Delete { yes, .. } = &cmd {
        // Find out whether anyone can be asked before using the network.
        require_consent(ctx, *yes)?;
    }
    let client = Client::resume(&ctx.profile).await?;
    match cmd {
        DraftsCmd::List { page, page_size } => {
            let (total, msgs) = client.list_drafts(page, page_size).await?;
            render::messages_list(ctx.output, total, &msgs);
        }
        DraftsCmd::Save(args) => {
            render::draft_saved(ctx.output, &client.save_draft(&message(args)?).await?);
        }
        DraftsCmd::Edit { id, args } => {
            client.update_draft(&id, &message(args)?).await?;
            render::action_result(ctx.output, "edit", &[id]);
        }
        DraftsCmd::Delete { ids, yes } => {
            if !yes {
                let mut doomed = Vec::with_capacity(ids.len());
                for id in &ids {
                    let draft = client.draft_metadata(id).await?;
                    let to: Vec<&str> = draft.to_list.iter().map(|r| r.address.as_str()).collect();
                    let recipients = if to.is_empty() {
                        "without recipients".to_owned()
                    } else {
                        format!("to {}", to.join(", "))
                    };
                    doomed.push(format!("\"{}\" {recipients} (id {id})", draft.subject));
                }
                if !confirm_deletion(&doomed, &format!("{} draft(s)", ids.len()))? {
                    return Ok(());
                }
            }
            client.delete_draft(&ids).await?;
            render::action_result(ctx.output, "delete", &ids);
        }
    }
    Ok(())
}

/// The message a draft command describes, with the body read from where
/// `--body` says.
fn message(args: DraftArgs) -> std::io::Result<SendOptions> {
    let body = read_body(&args.body)?;
    Ok(args.into_send_options(body))
}

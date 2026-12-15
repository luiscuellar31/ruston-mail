//! The `local-labels` commands: labels kept on this device alone, in the
//! file the desktop app reads too. Only listing a label's conversations
//! asks Proton for anything, and never with the label's name or ID.

use std::cmp::Reverse;

use crate::cli::{Ctx, LocalLabelsCmd};
use crate::render::{self, Output};
use ruston_core::local_labels::{self, Change, LocalLabel, LocalLabels, LocalLabelsFile};
use ruston_core::{Client, Error, ListOptions, Result};

/// Lists the account's labels of this device, makes, changes or deletes
/// one, gives it to conversations, or lists the ones that carry it.
pub async fn run(ctx: &Ctx, cmd: LocalLabelsCmd) -> Result<()> {
    // The labels are the signed-in account's: without its session there is
    // no telling whose file to open.
    let client = Client::resume(&ctx.profile).await?;
    let file = LocalLabelsFile::of_account(client.user_id())?;
    let done = match cmd {
        LocalLabelsCmd::Show { label, unread } => {
            let labels = file.load();
            let ids = &named(&labels, &label)?.conversations;
            let options = ListOptions {
                unread: unread.then_some(true),
                ..ListOptions::default()
            };
            let mut found = client.conversations_by_id(ids, options).await?;
            found.sort_by_key(|conversation| Reverse(conversation.time));
            render::conversations_list(ctx.output, found.len() as u32, &found);
            return Ok(());
        }
        // Reading makes no file and takes no lock.
        LocalLabelsCmd::List => change(&mut file.load(), LocalLabelsCmd::List)?,
        cmd => file.update(|labels| change(labels, cmd))??,
    };
    done.report(ctx.output);
    Ok(())
}

/// What a command did, for its report.
pub enum Done {
    Listed(Vec<LocalLabel>),
    Created(LocalLabel),
    /// The command's own name and what it named.
    Changed(&'static str, Vec<String>),
}

impl Done {
    pub fn report(&self, output: Output) {
        match self {
            Done::Listed(labels) => render::local_labels_list(output, labels),
            Done::Created(label) => render::local_label_created(output, label),
            Done::Changed(action, named) => render::action_result(output, action, named),
        }
    }
}

/// The label `reference` names, by its name or ID.
pub fn named<'a>(labels: &'a LocalLabels, reference: &str) -> Result<&'a LocalLabel> {
    labels
        .find(reference)
        .ok_or_else(|| Error::Other(format!("no label on this device is named {reference:?}")))
}

/// Does to `labels` what `cmd` says, apart from asking Proton for a
/// label's conversations. Nothing changes when any part of it is refused.
pub fn change(labels: &mut LocalLabels, cmd: LocalLabelsCmd) -> Result<Done> {
    let refused = |why: &str| Error::Other(why.to_owned());
    let mut after = labels.clone();
    let done = match cmd {
        LocalLabelsCmd::List | LocalLabelsCmd::Show { .. } => {
            Done::Listed(labels.labels().to_vec())
        }
        LocalLabelsCmd::Create { name, color } => {
            let id = local_labels::new_id()?;
            let make = Change::Make {
                id: id.clone(),
                name,
                color,
            };
            after.apply(&make).map_err(refused)?;
            Done::Created(named(&after, &id)?.clone())
        }
        LocalLabelsCmd::Update { label, name, color } => {
            let id = named(labels, &label)?.id.clone();
            let edit = Change::Edit {
                id: id.clone(),
                name,
                color,
            };
            after.apply(&edit).map_err(refused)?;
            Done::Changed("update", vec![id])
        }
        LocalLabelsCmd::Delete { labels: references } => {
            let mut ids = Vec::new();
            for reference in &references {
                let id = named(labels, reference)?.id.clone();
                let _ = after.apply(&Change::Delete { id: id.clone() });
                ids.push(id);
            }
            Done::Changed("delete", ids)
        }
        LocalLabelsCmd::Add { label, ids } => set(labels, &mut after, &label, ids, true)?,
        LocalLabelsCmd::Rm { label, ids } => set(labels, &mut after, &label, ids, false)?,
    };
    *labels = after;
    Ok(done)
}

/// Gives the conversations `ids` the label `reference` names, or takes it
/// from them.
fn set(
    labels: &LocalLabels,
    after: &mut LocalLabels,
    reference: &str,
    ids: Vec<String>,
    on: bool,
) -> Result<Done> {
    let give = Change::Set {
        id: named(labels, reference)?.id.clone(),
        conversations: ids.clone(),
        on,
    };
    let _ = after.apply(&give);
    Ok(Done::Changed(if on { "add" } else { "rm" }, ids))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEAL: [u8; 3] = [0x1d, 0xa5, 0x83];

    fn create(labels: &mut LocalLabels, name: &str) -> Result<LocalLabel> {
        let cmd = LocalLabelsCmd::Create {
            name: name.to_owned(),
            color: TEAL,
        };
        match change(labels, cmd)? {
            Done::Created(label) => Ok(label),
            _ => panic!("not created"),
        }
    }

    #[test]
    fn labels_are_made_changed_given_and_deleted_by_name_or_id() {
        let mut labels = LocalLabels::default();
        let bills = create(&mut labels, "Bills").unwrap();
        let trips = create(&mut labels, "Trips").unwrap();
        assert_eq!((bills.name.as_str(), bills.color), ("Bills", TEAL));

        // Given by name in any case, taken away by ID.
        let ids = vec!["c1".to_owned(), "c2".to_owned()];
        let add = LocalLabelsCmd::Add {
            label: "bills".into(),
            ids: ids.clone(),
        };
        assert!(matches!(
            change(&mut labels, add).unwrap(),
            Done::Changed("add", named) if named == ids
        ));
        let rm = LocalLabelsCmd::Rm {
            label: bills.id.clone(),
            ids: vec!["c1".into()],
        };
        change(&mut labels, rm).unwrap();
        assert_eq!(labels.conversations(&bills.id), ["c2"]);

        let update = LocalLabelsCmd::Update {
            label: "Trips".into(),
            name: Some("Holidays".into()),
            color: None,
        };
        assert!(matches!(
            change(&mut labels, update).unwrap(),
            Done::Changed("update", named) if named == [trips.id.clone()]
        ));
        let Done::Listed(listed) = change(&mut labels, LocalLabelsCmd::List).unwrap() else {
            panic!("not listed");
        };
        let names: Vec<&str> = listed.iter().map(|label| label.name.as_str()).collect();
        assert_eq!(names, ["Bills", "Holidays"]);

        let delete = LocalLabelsCmd::Delete {
            labels: vec!["Holidays".into(), bills.id],
        };
        change(&mut labels, delete).unwrap();
        assert!(labels.labels().is_empty());
    }

    #[test]
    fn a_refusal_says_why_and_changes_nothing() {
        let mut labels = LocalLabels::default();
        create(&mut labels, "Bills").unwrap();
        let before = labels.clone();

        let taken = create(&mut labels, "bills").unwrap_err();
        assert_eq!(taken.to_string(), local_labels::NAME_TAKEN);
        // One label that is not there keeps the others from being deleted.
        let delete = LocalLabelsCmd::Delete {
            labels: vec!["Bills".into(), "Receipts".into()],
        };
        let missing = change(&mut labels, delete).err().unwrap();
        assert_eq!(
            missing.to_string(),
            "no label on this device is named \"Receipts\""
        );
        let add = LocalLabelsCmd::Add {
            label: "Receipts".into(),
            ids: vec!["c1".into()],
        };
        assert!(change(&mut labels, add).is_err());
        assert_eq!(labels, before);
    }
}

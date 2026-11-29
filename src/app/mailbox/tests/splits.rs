//! Conversations split into their messages, and the rows that stand for them.

use super::*;

/// The first inbox page with its last row, p49, split into two messages:
/// the inbox then shows one row more than a page.
fn inspected_last_inbox() -> (Mailbox, Vec<ConversationSummary>) {
    let (mut mailbox, first) = open();
    mailbox.finish_page(first.id, full_page(0, 120));
    let members = vec![
        split_message("m49-a", page_time(49)),
        split_message("m49-b", page_time(60)),
    ];
    mailbox.split_conversation(&Folder::INBOX, "p49", members.clone());
    (mailbox, members)
}

#[test]
fn a_conversation_split_under_a_filter_lists_only_the_messages_it_shows() {
    let message = |id: &str, unread: bool, time: i64| ConversationSummary {
        unread,
        ..split_message(id, time)
    };
    let thread = ConversationSummary {
        unread: true,
        message_count: 3,
        ..dated("thread", 300)
    };
    let (mut mailbox, first) = open();
    mailbox.finish_page(first.id, page_of(vec![thread.clone(), unread("b")], 2));
    let only_unread = mailbox.show_only(ListFilter::Unread, 3).unwrap();
    mailbox.finish_page(only_unread.id, page_of(vec![thread, unread("b")], 2));

    // Three notices of one conversation, only the newest unread.
    mailbox.split_conversation(
        &Folder::INBOX,
        "thread",
        vec![
            message("newest", true, 300),
            message("older", false, 200),
            message("oldest", false, 100),
        ],
    );
    assert_eq!(ids(&mailbox), ["newest", "b"]);

    // With none of them unread here, the conversation stays whole.
    let (mut mailbox, first) = open();
    let other = ConversationSummary {
        unread: true,
        ..dated("other", 300)
    };
    mailbox.finish_page(first.id, page_of(vec![other.clone()], 1));
    let only_unread = mailbox.show_only(ListFilter::Unread, 3).unwrap();
    mailbox.finish_page(only_unread.id, page_of(vec![other], 1));
    mailbox.split_conversation(
        &Folder::INBOX,
        "other",
        vec![message("x", false, 300), message("y", false, 200)],
    );
    assert_eq!(ids(&mailbox), ["other"]);
    assert!(!mailbox.worth_inspecting("other"));
}

#[test]
fn load_more_and_read_completion_refresh_preserve_split_reader() {
    let (mut mailbox, first) = open();
    mailbox.finish_page(first.id, full_page(0, 120));
    let split = vec![
        ConversationSummary {
            unread: true,
            ..split_message("m40-a", page_time(40))
        },
        split_message("m40-b", page_time(50)),
    ];
    mailbox.split_conversation(&Folder::INBOX, "p40", split.clone());
    load_detail(&mut mailbox, "m40-a", detail("m40-a", &["m40-a"]), 9);
    mailbox.toggle_message("m40-a");
    let reader = mailbox.reader_state().clone();
    let read = mailbox.start_mark_read(10).unwrap();
    let next = mailbox.load_more(11).unwrap();

    mailbox.finish_mark_read(&read, Ok(()));
    mailbox.finish_page(next.id, full_page(PAGE_SIZE, 120));
    assert!(mailbox.needs_revalidation());
    let refresh = mailbox.refresh(12).unwrap();
    mailbox.finish_page(refresh.id, full_page(0, 120));

    assert_eq!(mailbox.reader_state(), &reader);
    assert_eq!(mailbox.selected_conversation(), Some("m40-a"));
    assert!(mailbox.selected_summary().is_some());
    assert!(mailbox.reader_cacheable());
    mailbox.split_conversation(&Folder::INBOX, "p40", split);
    assert!(mailbox.selected_summary().is_some());
    assert_eq!(mailbox.reader_state(), &reader);
}

#[test]
fn split_rows_are_searchable_and_leave_counts_alone() {
    let (mut mailbox, request) = open();
    let counts: MailboxCounts = [(sys(MailFolder::Inbox), 2)].into_iter().collect();
    mailbox.finish_counts(OPENING_COUNTS, Ok(counts.clone()));
    mailbox.finish_page(
        request.id,
        page_of(vec![message_row("m1"), message_row("m2"), summary("c1")], 2),
    );

    mailbox.set_search_query("bank".into());

    let visible: Vec<_> = mailbox
        .visible_conversations()
        .map(|row| row.id.as_str())
        .collect();
    assert_eq!(visible, ["m1", "m2"]);
    assert_eq!(mailbox.counts(), Some(&counts));
}

#[test]
fn split_conversation_replaces_conversation_with_message_rows_and_updates_visible() {
    let (mut mailbox, request) = open();
    mailbox.finish_page(
        request.id,
        Ok(ConversationPage {
            conversations: vec![dated("c1", 50), dated("c2", 20)],
            total: 2,
            inspect_candidates: vec!["c1".into()],
        }),
    );

    assert_eq!(visible_ids(&mailbox), ["c1", "c2"]);

    let split_rows = vec![split_message("m1", 60), split_message("m2", 40)];

    mailbox.split_conversation(&Folder::INBOX, "c1", split_rows);

    assert_eq!(visible_ids(&mailbox), ["m1", "m2", "c2"]);
    assert_eq!(mailbox.visible_count(), 3);
}

#[test]
fn work_asked_under_a_folder_s_old_name_still_lands_there() {
    let invoices = Folder::custom("kZ9", "Invoices");
    let mut mailbox = loaded_inbox(&["a"], 1);
    let request = mailbox.select_folder(invoices.clone(), 2).unwrap();
    mailbox.finish_page(
        request.id,
        Ok(ConversationPage {
            conversations: vec![dated("c1", 50), dated("c2", 20)],
            total: 2,
            inspect_candidates: vec!["c1".into()],
        }),
    );
    mailbox.rename_folder(Folder::custom("kZ9", "Facturas"));

    // Proton knows the folder by its id, so a split asked for under the
    // old name is still this folder's.
    assert!(mailbox.shows(&invoices));
    mailbox.split_conversation(&invoices, "c1", vec![split_message("m1", 60)]);
    assert_eq!(visible_ids(&mailbox), ["m1", "c2"]);
    // Another folder is not this one.
    assert!(!mailbox.shows(&Folder::custom("wN2", "Facturas")));
}

#[test]
fn split_conversation_ignores_nonexistent_or_empty() {
    let (mut mailbox, request) = open();
    mailbox.finish_page(request.id, page(&["c1"], 1));

    mailbox.split_conversation(&Folder::INBOX, "c1", Vec::new());
    assert_eq!(visible_ids(&mailbox), ["c1"]);

    mailbox.split_conversation(&Folder::INBOX, "nonexistent", vec![summary("m1")]);
    assert_eq!(visible_ids(&mailbox), ["c1"]);
}

#[test]
fn split_conversation_updates_cached_listing_when_folder_not_active() {
    let (mut mailbox, request) = open();
    mailbox.finish_page(request.id, page(&["c1"], 1));

    // Navigating to Sent keeps the Inbox loaded behind it
    let sent_request = mailbox.select_folder(sys(MailFolder::Sent), 2).unwrap();
    mailbox.finish_page(sent_request.id, page(&["s1"], 1));
    assert_eq!(visible_ids(&mailbox), ["s1"]);

    // Background inspection finishes for Inbox while Sent is active
    let split_rows = vec![split_message("m1", 60), split_message("m2", 40)];
    mailbox.split_conversation(&Folder::INBOX, "c1", split_rows);

    // Sent is still visible and unaffected
    assert_eq!(visible_ids(&mailbox), ["s1"]);

    // Navigating back to Inbox restores cached listing with split rows already applied!
    mailbox.select_folder(sys(MailFolder::Inbox), 3);
    assert_eq!(visible_ids(&mailbox), ["m1", "m2"]);
}

#[test]
fn cached_split_rows_are_not_added_again_by_the_next_page() {
    let mut mailbox = loaded_inbox(&["c1", "c2"], 120);
    let sent = mailbox.select_folder(sys(MailFolder::Sent), 3).unwrap();
    mailbox.finish_page(sent.id, page(&["sent"], 1));
    mailbox.split_conversation(&Folder::INBOX, "c1", vec![dated("m1", 50), dated("m2", 40)]);

    assert_eq!(mailbox.select_folder(Folder::INBOX, 4), None);
    let next = mailbox.load_more(5).unwrap();
    mailbox.finish_page(next.id, page(&["m1", "c3"], 120));

    assert_eq!(ids(&mailbox), ["m1", "m2", "c2", "c3"]);
}

#[test]
fn repeated_refresh_reuses_split_rows_and_reinspection_updates_without_duplicates() {
    let (mut mailbox, split) = inspected_last_inbox();
    let original = visible_ids(&mailbox)
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    for request in 10..14 {
        let refresh = mailbox.refresh(request).unwrap();
        mailbox.finish_page(refresh.id, full_page(0, 120));
        assert_eq!(visible_ids(&mailbox), original);
        assert!(mailbox.has_inspection_target("p49"));
        let mut updated = split.clone();
        updated[1].subject = Some(format!("fresh {request}"));
        mailbox.split_conversation(&Folder::INBOX, "p49", updated);
        assert_eq!(visible_ids(&mailbox), original);
        assert_eq!(mailbox.visible_count(), PAGE_SIZE as usize + 1);
        assert!(mailbox.indexes_its_rows());
        assert_eq!(
            mailbox.row("m49-b").unwrap().subject.as_deref(),
            Some(format!("fresh {request}").as_str())
        );
    }
}

#[test]
fn changed_conversation_invalidates_its_split_members_even_below_the_page_boundary() {
    let (mut mailbox, _) = inspected_last_inbox();
    let refresh = mailbox.refresh(10).unwrap();
    let mut changed = full_page(0, 120).unwrap();
    changed.conversations.last_mut().unwrap().message_count += 1;
    mailbox.finish_page(refresh.id, Ok(changed));
    assert_eq!(mailbox.visible_count(), PAGE_SIZE as usize);
    assert!(mailbox.has_row("p49"));
    assert!(!mailbox.has_row("m49-a"));
    assert!(!mailbox.has_row("m49-b"));
    assert!(mailbox.split_parents().is_empty());
    assert!(mailbox.split_members().is_empty());
}

#[test]
fn refreshed_read_and_star_flags_keep_grouping_until_fresh_inspection_updates_members() {
    let (mut mailbox, mut split) = inspected_last_inbox();
    let refresh = mailbox.refresh(10).unwrap();
    let mut page = full_page(0, 120).unwrap();
    let last = page.conversations.last_mut().unwrap();
    last.unread = true;
    last.starred = true;
    mailbox.finish_page(refresh.id, Ok(page));
    assert_eq!(mailbox.visible_count(), PAGE_SIZE as usize + 1);
    assert!(!mailbox.has_row("p49"));
    let source = mailbox.split_source("p49").unwrap();
    assert!(source.unread && source.starred);
    split[1].unread = true;
    split[1].starred = true;
    mailbox.split_conversation(&Folder::INBOX, "p49", split);
    assert!(mailbox.row("m49-b").unwrap().unread);
    assert!(mailbox.row("m49-b").unwrap().starred);
    assert_eq!(mailbox.visible_count(), PAGE_SIZE as usize + 1);
    assert!(mailbox.indexes_its_rows());
}

#[test]
fn a_label_given_to_a_split_message_keeps_its_thread_split() {
    let (mut mailbox, mut split) = inspected_last_inbox();
    let label = MailAction::SetLabel {
        label: Folder::label("work", "Work"),
        on: true,
    };
    let sent = mailbox
        .start_action_on("m49-b".into(), SummaryKind::Message, label, 10)
        .and_then(|start| start.send)
        .unwrap();
    assert_eq!(mailbox.row("m49-b").unwrap().labels, ["work"]);
    let _ = mailbox.finish_action(&sent, Ok(()));

    // Proton now lists the conversation with the label its message was
    // given, beside the folder it is in.
    let refresh = mailbox.refresh(11).unwrap();
    let mut page = full_page(0, 120).unwrap();
    page.conversations.last_mut().unwrap().labels = vec!["0".into(), "work".into()];
    mailbox.finish_page(refresh.id, Ok(page));
    assert!(!mailbox.has_row("p49"), "the thread came back whole");
    assert_eq!(mailbox.row("m49-b").unwrap().labels, ["work"]);
    assert!(mailbox.row("m49-a").unwrap().labels.is_empty());
    assert_eq!(mailbox.visible_count(), PAGE_SIZE as usize + 1);

    // The next inspection brings each message's own labels.
    split[1].labels = vec!["0".into(), "work".into()];
    mailbox.split_conversation(&Folder::INBOX, "p49", split);
    assert_eq!(mailbox.row("m49-b").unwrap().labels, ["0", "work"]);
    assert!(mailbox.indexes_its_rows());
}

#[test]
fn overlapping_pages_keep_verified_groups_and_deduplicate_new_rows() {
    let (mut mailbox, _) = inspected_last_inbox();
    let next = mailbox.load_more(10).unwrap();
    let mut page = full_page(PAGE_SIZE, 120).unwrap();
    page.conversations.insert(0, dated("p49", page_time(49)));
    page.conversations.push(dated("p50", page_time(50)));
    mailbox.finish_page(next.id, Ok(page));
    assert_eq!(mailbox.visible_count(), 2 * PAGE_SIZE as usize + 1);
    assert!(mailbox.indexes_its_rows());
    assert!(!mailbox.has_row("p49"));
    assert!(mailbox.has_row("m49-b"));
}

#[test]
fn split_refresh_decisions_follow_cached_folders_and_are_pruned_with_their_rows() {
    let (mut mailbox, _) = inspected_last_inbox();
    let sent = mailbox.select_folder(sys(MailFolder::Sent), 10).unwrap();
    mailbox.finish_page(sent.id, page(&["sent"], 1));
    assert!(mailbox.split_parents().is_empty());
    assert_eq!(mailbox.select_folder(Folder::INBOX, 11), None);
    let refresh = mailbox.refresh(12).unwrap();
    mailbox.finish_page(refresh.id, full_page(0, 120));
    assert!(mailbox.has_row("m49-b"));
    assert_eq!(mailbox.split_parents(), ["p49"]);
    let refresh = mailbox.refresh(13).unwrap();
    mailbox.finish_page(refresh.id, page(&[], 0));
    assert!(mailbox.split_parents().is_empty());
    assert!(mailbox.split_members().is_empty());
}

#[test]
fn deeper_split_conversations_keep_all_members_by_parent_time() {
    let (mut mailbox, first) = open();
    mailbox.finish_page(first.id, full_page(0, 120));
    let next = mailbox.load_more(10).unwrap();
    mailbox.finish_page(next.id, full_page(PAGE_SIZE, 120));
    mailbox.split_conversation(
        &Folder::INBOX,
        "p60",
        vec![
            split_message("m60-a", page_time(60)),
            split_message("m60-b", page_time(200)),
        ],
    );
    let refresh = mailbox.refresh(11).unwrap();
    mailbox.finish_page(refresh.id, full_page(0, 120));
    assert!(mailbox.has_row("m60-a") && mailbox.has_row("m60-b"));
    assert!(mailbox.has_inspection_target("p60"));
    assert_eq!(mailbox.visible_count(), 2 * PAGE_SIZE as usize + 1);
}

#[test]
fn inspection_replaces_old_members_and_duplicate_input_with_fresh_metadata() {
    let mut mailbox = loaded_inbox(&["c1", "m2", "other"], 3);
    let mut fresh = split_message("m2", 50);
    fresh.subject = Some("fresh metadata".into());
    mailbox.split_conversation(
        &Folder::INBOX,
        "c1",
        vec![split_message("m1", 60), fresh.clone(), fresh],
    );
    assert_eq!(ids(&mailbox), ["m1", "m2", "other"]);
    assert_eq!(
        mailbox.row("m2").unwrap().subject.as_deref(),
        Some("fresh metadata")
    );
    mailbox.split_conversation(&Folder::INBOX, "c1", vec![split_message("m3", 70)]);
    assert_eq!(ids(&mailbox), ["m3", "other"]);
    assert_eq!(mailbox.split_members(), [("m3", "c1")]);
}

#[test]
fn a_locally_removed_member_cannot_be_restored_from_a_cached_group() {
    let mut mailbox = loaded_inbox(&["c1"], 1);
    mailbox.split_conversation(
        &Folder::INBOX,
        "c1",
        vec![split_message("m1", 60), split_message("m2", 50)],
    );
    mailbox.remove_row("m1");
    let refresh = mailbox.refresh(10).unwrap();
    mailbox.finish_page(refresh.id, page(&["c1"], 1));
    assert_eq!(ids(&mailbox), ["c1"]);
    assert!(mailbox.split_parents().is_empty());
}

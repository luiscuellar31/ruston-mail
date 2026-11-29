//! The open folder's list: its first page, more pages, refreshes and counts.

use super::*;

/// Confirms moving each of `rows` to Archive, from the open Inbox.
fn archive_confirmed(mailbox: &mut Mailbox, rows: &[&str], first_request: u64) {
    for (request, row) in (first_request..).zip(rows) {
        let moved = mailbox
            .start_action_on(
                (*row).into(),
                SummaryKind::Conversation,
                MailAction::MoveTo(sys(MailFolder::Archive)),
                request,
            )
            .and_then(|start| start.send)
            .unwrap();
        let _ = mailbox.finish_action(&moved, Ok(()));
    }
}

#[test]
fn a_failure_remembers_what_it_asked_for() {
    let mut mailbox = loaded_inbox(&["a"], 100);
    let refresh = mailbox.refresh(3).unwrap();
    mailbox.finish_page(refresh.id, Err(MailboxError::Connection));
    assert_eq!(
        mailbox.status(),
        ListStatus::Failed(MailboxError::Connection, ListAttempt::Folder)
    );

    let mut mailbox = loaded_inbox(&["a"], 100);
    let more = mailbox.load_more(3).unwrap();
    mailbox.finish_page(more.id, Err(MailboxError::Service));
    assert_eq!(
        mailbox.status(),
        ListStatus::Failed(MailboxError::Service, ListAttempt::More)
    );

    let mut mailbox = searchable_mailbox();
    mailbox.set_search_query("rust".into());
    let search = mailbox.start_search(3).unwrap();
    mailbox.finish_search(&search, Err(MailboxError::Connection));
    assert_eq!(
        mailbox.status(),
        ListStatus::Failed(MailboxError::Connection, ListAttempt::Search)
    );
}

#[test]
fn refreshing_keeps_the_pages_already_loaded() {
    let (mut mailbox, request) = open();
    mailbox.finish_page(request.id, full_page(0, 120));
    let more = mailbox.load_more(5).unwrap();
    mailbox.finish_page(more.id, full_page(PAGE_SIZE, 120));
    assert_eq!(mailbox.conversations().len(), 2 * PAGE_SIZE as usize);

    let refresh = mailbox.refresh(6).unwrap();
    mailbox.finish_page(refresh.id, full_page(0, 120));

    // Both pages survive, so refreshing does not send the user back to
    // the first fifty rows.
    assert_eq!(mailbox.conversations().len(), 2 * PAGE_SIZE as usize);
    assert_eq!(mailbox.loaded_conversation_limit(), 2 * PAGE_SIZE);
    assert!(mailbox.has_more());

    let more = mailbox.load_more(7).unwrap();
    mailbox.finish_page(
        more.id,
        dated_page(&[("p99", page_time(99)), ("p100", page_time(100))], 120),
    );
    assert_eq!(mailbox.conversations().len(), 2 * PAGE_SIZE as usize + 1);
    assert_eq!(mailbox.conversations().last().unwrap().id, "p100");

    // A short reload means the folder itself is short now.
    let refresh = mailbox.refresh(8).unwrap();
    mailbox.finish_page(refresh.id, dated_page(&[("p0", page_time(0))], 1));
    assert_eq!(visible_ids(&mailbox), ["p0"]);
}

#[test]
fn a_lost_counts_response_never_blocks_later_refreshes() {
    let mut mailbox = loaded_inbox(&["a"], 1);
    let counts =
        |unread: u32| -> MailboxCounts { [(sys(MailFolder::Inbox), unread)].into_iter().collect() };

    // The response for the first request never arrives.
    assert_eq!(mailbox.refresh_counts(3), 3);
    assert_eq!(mailbox.refresh_counts(4), 4);

    // Arriving late, it is ignored in favour of the newest request.
    assert_eq!(mailbox.finish_counts(3, Ok(counts(7))), None);
    assert!(mailbox.counts().is_none());

    assert_eq!(mailbox.finish_counts(4, Ok(counts(2))), None);
    assert_eq!(
        mailbox.counts().unwrap().unread(&sys(MailFolder::Inbox)),
        Some(2)
    );
}

#[test]
fn opening_loads_first_inbox_page_with_unknown_counts() {
    let (mailbox, request) = open();

    assert_eq!(
        request,
        PageRequest {
            id: 1,
            folder: Folder::INBOX,
            filter: ListFilter::All,
            order: ListOrder::NewestFirst,
            page: 0,
            page_size: PAGE_SIZE,
        }
    );
    assert_eq!(mailbox.status(), ListStatus::Loading(1));
    assert_eq!(mailbox.counts(), None);
    assert!(mailbox.reader().is_none());
}

#[test]
fn a_loaded_first_page_lists_its_rows() {
    let mailbox = loaded_inbox(&["a", "b"], 2);

    assert_eq!(mailbox.status(), ListStatus::Loaded);
    assert_eq!(ids(&mailbox), ["a", "b"]);
    assert!(!mailbox.has_more());
}

#[test]
fn a_failed_first_page_reports_the_folder_failure() {
    let (mut mailbox, request) = open();

    let error = mailbox.finish_page(request.id, Err(MailboxError::Connection));

    assert_eq!(error, Some(MailboxError::Connection));
    assert_eq!(
        mailbox.status(),
        ListStatus::Failed(MailboxError::Connection, ListAttempt::Folder)
    );
    assert!(mailbox.conversations().is_empty());
}

#[test]
fn load_more_appends_without_duplicates() {
    let mut mailbox = loaded_inbox(&["a", "b"], 120);
    assert!(mailbox.has_more());

    let request = mailbox.load_more(3).unwrap();
    assert_eq!(request.page, 1);
    assert_eq!(mailbox.status(), ListStatus::LoadingMore(3));
    assert_eq!(ids(&mailbox), ["a", "b"]);

    mailbox.finish_page(request.id, page(&["b", "c"], 120));

    assert_eq!(ids(&mailbox), ["a", "b", "c"]);
    assert!(mailbox.has_more());
    assert_eq!(mailbox.load_more(4).unwrap().page, 2);
}

#[test]
fn load_more_preserves_the_open_reader_on_success_and_failure() {
    for (case, result) in [
        ("a page", page(&["c"], 3)),
        ("a failure", Err(MailboxError::Connection)),
    ] {
        let mut mailbox = loaded_inbox(&["a", "b"], 120);
        load_detail(&mut mailbox, "b", detail("b", &["b1", "b2"]), 9);
        mailbox.toggle_message("b1");
        mailbox.toggle_quote("b2", 0);
        let reader = mailbox.reader_state().clone();

        let request = mailbox.load_more(10).unwrap();
        assert_eq!(mailbox.reader_state(), &reader, "{case}");
        mailbox.finish_page(request.id, result);
        assert_eq!(mailbox.reader_state(), &reader, "{case}");
    }
}

#[test]
fn page_size_controls_whether_more_pages_exist() {
    let (mut mailbox, request) = open_with_page_size(2);
    mailbox.finish_page(request.id, page(&["a", "b"], 3));
    assert!(mailbox.has_more());

    let request = mailbox.load_more(3).unwrap();
    assert_eq!(request.page_size, 2);
    mailbox.finish_page(request.id, page(&["c"], 3));

    assert!(!mailbox.has_more());
}

#[test]
fn duplicate_load_more_is_prevented() {
    let mut mailbox = loaded_inbox(&["a"], 120);

    assert!(mailbox.load_more(3).is_some());
    assert_eq!(mailbox.load_more(4), None);
    assert_eq!(mailbox.refresh(5), None);
    assert_eq!(mailbox.status(), ListStatus::LoadingMore(3));
}

#[test]
fn load_more_requires_another_page() {
    let mut mailbox = loaded_inbox(&["a"], 1);

    assert_eq!(mailbox.load_more(3), None);
}

#[test]
fn failed_load_more_keeps_loaded_conversations() {
    let mut mailbox = loaded_inbox(&["a"], 120);
    let request = mailbox.load_more(3).unwrap();

    mailbox.finish_page(request.id, Err(MailboxError::Connection));

    assert_eq!(ids(&mailbox), ["a"]);
    assert_eq!(mailbox.load_more(4).unwrap().page, 1);
}

#[test]
fn refresh_replaces_list_only_after_success() {
    let mut mailbox = loaded_inbox(&["a", "b"], 2);
    mailbox.start_conversation_load("b".into(), 9);

    let request = mailbox.refresh(3).unwrap();
    assert_eq!(request.page, 0);
    assert_eq!(mailbox.status(), ListStatus::Refreshing(3));
    assert_eq!(ids(&mailbox), ["a", "b"]);

    mailbox.finish_page(request.id, page(&["c", "b"], 2));

    assert_eq!(ids(&mailbox), ["c", "b"]);
    assert_eq!(mailbox.selected_conversation(), Some("b"));
}

#[test]
fn refresh_keeps_reader_when_row_is_absent_from_the_page() {
    let mut mailbox = loaded_inbox(&["a", "b"], 2);
    load_detail(&mut mailbox, "b", detail("b", &["b1"]), 9);
    let reader = mailbox.reader_state().clone();

    let request = mailbox.refresh(3).unwrap();
    mailbox.finish_page(request.id, page(&["a"], 1));

    assert_eq!(mailbox.reader_state(), &reader);
    assert!(!mailbox.reader_cacheable());

    // Typing keeps it too; folder navigation closes it.
    mailbox.set_search_query("no match".into());
    assert_eq!(mailbox.selected_conversation(), Some("b"));
    mailbox.set_search_query(String::new());
    assert_eq!(mailbox.selected_conversation(), Some("b"));
    load_detail(&mut mailbox, "a", detail("a", &["a1"]), 10);
    mailbox.select_folder(sys(MailFolder::Sent), 11);
    assert_eq!(mailbox.selected_conversation(), None);
}

#[test]
fn failed_refresh_keeps_previous_list() {
    let mut mailbox = loaded_inbox(&["a"], 1);
    let request = mailbox.refresh(3).unwrap();

    mailbox.finish_page(request.id, Err(MailboxError::Service));

    assert_eq!(ids(&mailbox), ["a"]);
    assert_eq!(
        mailbox.status(),
        ListStatus::Failed(MailboxError::Service, ListAttempt::Folder)
    );
}

#[test]
fn the_awaited_counts_apply_once() {
    let (mut mailbox, _) = open();

    // `open` left its counts request in flight; its response is the one that
    // counts.
    let counts: MailboxCounts = [(sys(MailFolder::Inbox), 4)].into_iter().collect();
    mailbox.finish_counts(OPENING_COUNTS, Ok(counts));
    assert_eq!(
        mailbox.counts().unwrap().unread(&sys(MailFolder::Inbox)),
        Some(4)
    );
    assert_eq!(
        mailbox.counts().unwrap().unread(&sys(MailFolder::Sent)),
        None
    );

    assert_eq!(
        mailbox.finish_counts(OPENING_COUNTS, Ok(MailboxCounts::default())),
        None
    );
    assert_eq!(
        mailbox.counts().unwrap().unread(&sys(MailFolder::Inbox)),
        Some(4)
    );
    assert_eq!(mailbox.refresh_counts(3), 3);
}

#[test]
fn an_empty_page_offers_no_next_one_whatever_the_total_says() {
    let (mut mailbox, request) = open();
    mailbox.finish_page(request.id, page_of(Vec::new(), 120));
    assert!(!mailbox.has_more(), "the folder ran out before its total");

    let mut mailbox = loaded_inbox(&["a"], 120);
    mailbox.set_search_query("invoice".into());
    let search = mailbox.start_search(3).unwrap();
    assert_eq!(
        mailbox.finish_search(&search, page_of(Vec::new(), 40)),
        None
    );
    assert!(
        !mailbox.has_more(),
        "the results ran out before their total"
    );
}

#[test]
fn loading_more_after_moves_out_does_not_skip_the_rows_that_moved_up() {
    let (mut mailbox, first) = open();
    mailbox.finish_page(first.id, full_page(0, 120));
    archive_confirmed(&mut mailbox, &["p10", "p20", "p30"], 3);

    // Proton's first page now reaches three rows further, to p52.
    let more = mailbox.load_more(10).unwrap();
    assert_eq!(more.page, 0);
    let rows = (0..53)
        .filter(|number| ![10, 20, 30].contains(number))
        .map(|number| dated(&format!("p{number}"), page_time(number)))
        .collect();
    mailbox.finish_page(more.id, page_of(rows, 117));
    let ids = visible_ids(&mailbox);
    assert_eq!(ids.len(), PAGE_SIZE as usize);
    assert_eq!(&ids[47..], ["p50", "p51", "p52"]);

    // The next page follows the one just loaded.
    assert_eq!(mailbox.load_more(11).unwrap().page, 1);
}

#[test]
fn a_move_of_a_row_only_a_search_found_leaves_the_pages_as_they_were() {
    let (mut mailbox, first) = open();
    mailbox.finish_page(first.id, full_page(0, 120));
    mailbox.set_search_query("invoice".into());
    let search = mailbox.start_search(3).unwrap();
    mailbox.finish_search(&search, page(&["found"], 1));
    archive_confirmed(&mut mailbox, &["found"], 4);

    // The loaded pages never held it, so Proton's later pages did not move.
    mailbox.set_search_query(String::new());
    assert_eq!(mailbox.load_more(6).unwrap().page, 1);
}

#[test]
fn moves_that_did_not_leave_keep_load_more_on_the_next_page() {
    let (mut mailbox, first) = open();
    mailbox.finish_page(first.id, full_page(0, 120));
    let refused = mailbox
        .start_action_on(
            "p10".into(),
            SummaryKind::Conversation,
            MailAction::MoveTo(sys(MailFolder::Archive)),
            3,
        )
        .and_then(|start| start.send)
        .unwrap();
    let _ = mailbox.finish_action(&refused, Err(MailboxError::Service));
    archive_confirmed(&mut mailbox, &["p20"], 4);
    let undo = mailbox.take_undo().unwrap();
    let back = mailbox
        .start_move_back(undo.rows.into_iter().next().unwrap(), 5)
        .and_then(|start| start.send)
        .unwrap();
    let _ = mailbox.finish_action(&back, Ok(()));

    // One move was refused and the other taken back: nothing left the pages.
    assert_eq!(mailbox.load_more(6).unwrap().page, 1);
}

#[test]
fn the_unread_filter_lists_only_unread_mail_and_gives_the_whole_list_back() {
    let mut mailbox = loaded_inbox(&["a", "b"], 2);

    let request = mailbox
        .show_only(ListFilter::Unread, 3)
        .expect("a first page of unread conversations");
    assert_eq!((request.filter, request.page), (ListFilter::Unread, 0));
    assert_eq!(mailbox.status(), ListStatus::Loading(3));
    mailbox.finish_page(request.id, page_of(vec![unread("b")], 1));
    assert_eq!(ids(&mailbox), ["b"]);
    assert_eq!(mailbox.show_only(ListFilter::Unread, 4), None);

    // Without the filter, the whole list is back at once.
    assert_eq!(mailbox.show_only(ListFilter::All, 5), None);
    assert_eq!(mailbox.status(), ListStatus::Loaded);
    assert_eq!(ids(&mailbox), ["a", "b"]);
}

#[test]
fn the_oldest_first_order_asks_proton_again_and_gives_the_kept_list_back() {
    let mut mailbox = loaded_inbox(&["a", "b"], 2);

    let request = mailbox
        .sort_by(ListOrder::OldestFirst, 3)
        .expect("a first page, oldest first");
    assert_eq!(
        (request.filter, request.order, request.page),
        (ListFilter::All, ListOrder::OldestFirst, 0)
    );
    assert_eq!(mailbox.status(), ListStatus::Loading(3));
    mailbox.finish_page(request.id, dated_page(&[("old", 10), ("new", 90)], 2));
    assert_eq!(ids(&mailbox), ["old", "new"]);
    assert_eq!(mailbox.sort_by(ListOrder::OldestFirst, 4), None);

    // A filter chosen now keeps the order, and the other way round.
    let read = mailbox.show_only(ListFilter::Read, 5).unwrap();
    assert_eq!(
        (read.filter, read.order),
        (ListFilter::Read, ListOrder::OldestFirst)
    );
    mailbox.finish_page(read.id, dated_page(&[("old", 10)], 1));
    let all = mailbox.show_only(ListFilter::All, 6).unwrap();
    assert_eq!(all.order, ListOrder::OldestFirst);
    mailbox.finish_page(all.id, dated_page(&[("old", 10), ("new", 90)], 2));

    // Newest first again, the list kept from before is back at once.
    assert_eq!(mailbox.sort_by(ListOrder::NewestFirst, 7), None);
    assert_eq!(mailbox.status(), ListStatus::Loaded);
    assert_eq!(ids(&mailbox), ["a", "b"]);
}

#[test]
fn another_folder_opens_with_all_its_mail() {
    let mut mailbox = loaded_inbox(&["a", "b"], 2);
    let request = mailbox.show_only(ListFilter::Unread, 3).unwrap();
    mailbox.finish_page(request.id, page_of(vec![unread("b")], 1));
    let request = mailbox.sort_by(ListOrder::OldestFirst, 30).unwrap();
    mailbox.finish_page(request.id, page_of(vec![unread("b")], 1));

    let archive = mailbox
        .select_folder(sys(MailFolder::Archive), 4)
        .expect("the Archive's first page");
    assert_eq!(archive.filter, ListFilter::All);
    assert_eq!(archive.order, ListOrder::NewestFirst);
    assert_eq!(mailbox.filter(), ListFilter::All);
    assert_eq!(mailbox.order(), ListOrder::NewestFirst);

    // The Inbox comes back as it was listed whole, not as the filter left it.
    assert_eq!(mailbox.select_folder(Folder::INBOX, 5), None);
    assert_eq!(ids(&mailbox), ["a", "b"]);
}

#[test]
fn mail_read_under_the_unread_filter_stays_and_later_pages_follow_proton() {
    let (mut mailbox, request) = open();
    mailbox.finish_page(request.id, full_page(0, 120));
    let request = mailbox.show_only(ListFilter::Unread, 3).unwrap();
    let mut first = full_page(0, 120).unwrap();
    for row in &mut first.conversations {
        row.unread = true;
    }
    mailbox.finish_page(request.id, Ok(first));

    let read = mailbox
        .start_action_on(
            "p3".into(),
            SummaryKind::Conversation,
            MailAction::SetUnread(false),
            4,
        )
        .and_then(|start| start.send)
        .unwrap();
    let _ = mailbox.finish_action(&read, Ok(()));

    // Read, it stays until the list is loaded again.
    let row = mailbox
        .conversations()
        .iter()
        .find(|row| row.id == "p3")
        .expect("p3 is still listed");
    assert!(!row.unread);
    // Proton no longer lists it among the unread, so p50 is now on its first
    // page: asking for the second would skip it.
    let more = mailbox.load_more(5).unwrap();
    assert_eq!((more.filter, more.page), (ListFilter::Unread, 0));
}

#[test]
fn the_conversation_open_keeps_its_row_through_a_refresh_that_no_longer_lists_it() {
    let unread = |id: &str, time: i64| ConversationSummary {
        unread: true,
        ..dated(id, time)
    };
    let (mut mailbox, first) = open();
    mailbox.finish_page(first.id, page_of(vec![unread("a", 20), unread("b", 10)], 2));
    let only_unread = mailbox.show_only(ListFilter::Unread, 3).unwrap();
    mailbox.finish_page(
        only_unread.id,
        page_of(vec![unread("a", 20), unread("b", 10)], 2),
    );
    // Opened, it is marked read, as Settings have it by default.
    load_detail(&mut mailbox, "a", detail("a", &["a1"]), 4);
    let read = mailbox.start_mark_read(5).unwrap();
    assert!(mailbox.finish_mark_read(&read, Ok(())).read_confirmed);

    // The refresh that comes within a minute lists it no more.
    let refresh = mailbox.refresh(6).unwrap();
    mailbox.finish_page(refresh.id, page_of(vec![unread("b", 10)], 1));
    assert_eq!(mailbox.selected_conversation(), Some("a"));
    assert_eq!(mailbox.rows_acted_on(), ["a"]);
    assert_eq!(ids(&mailbox), ["a", "b"]);
    // Nor through the next one.
    let refresh = mailbox.refresh(7).unwrap();
    mailbox.finish_page(refresh.id, page_of(vec![unread("b", 10)], 1));
    assert_eq!(ids(&mailbox), ["a", "b"]);

    // Once another is open, the next refresh lists what Proton does.
    load_detail(&mut mailbox, "b", detail("b", &["b1"]), 8);
    let refresh = mailbox.refresh(9).unwrap();
    mailbox.finish_page(refresh.id, page_of(vec![unread("b", 10)], 1));
    assert_eq!(ids(&mailbox), ["b"]);
}

#[test]
fn mail_made_unread_under_the_read_filter_stays_and_later_pages_follow_proton() {
    // The first page of what `filter` shows, then `p3` made unread or read
    // in turn: the page asked for next.
    let next_page_after = |filter, changes: &[bool]| {
        let (mut mailbox, request) = open();
        mailbox.finish_page(request.id, full_page(0, 120));
        let request = mailbox.show_only(filter, 3).unwrap();
        mailbox.finish_page(request.id, full_page(0, 120));
        for (unread, id) in changes.iter().zip(4..) {
            let sent = mailbox
                .start_action_on(
                    "p3".into(),
                    SummaryKind::Conversation,
                    MailAction::SetUnread(*unread),
                    id,
                )
                .and_then(|start| start.send)
                .unwrap();
            let _ = mailbox.finish_action(&sent, Ok(()));
        }
        // It stays until the list is loaded again.
        assert!(mailbox.conversations().iter().any(|row| row.id == "p3"));
        mailbox.load_more(20).unwrap().page
    };

    // Unread, Proton no longer lists it among the read, so p50 is now on its
    // first page: asking for the second would skip it.
    assert_eq!(next_page_after(ListFilter::Read, &[true]), 0);
    // Read again, it is back among them, and the pages are as they were.
    assert_eq!(next_page_after(ListFilter::Read, &[true, false]), 1);
    // A filter that does not look at what is read moves nothing.
    assert_eq!(next_page_after(ListFilter::WithFiles, &[true]), 1);
}

#[test]
fn an_empty_list_loaded_before_stays_as_it_is_while_it_loads_again() {
    let (mut mailbox, first) = open();
    mailbox.finish_page(first.id, page_of(vec![summary("a")], 1));
    // Its one conversation is archived, and Undo offers it back.
    let archived = mailbox
        .start_action_on(
            "a".into(),
            SummaryKind::Conversation,
            MailAction::MoveTo(sys(MailFolder::Archive)),
            3,
        )
        .and_then(|start| start.send)
        .unwrap();
    let _ = mailbox.finish_action(&archived, Ok(()));
    assert_eq!(mailbox.visible_count(), 0);
    assert!(mailbox.undo().is_some());

    let refresh = mailbox.refresh(4).unwrap();
    assert_eq!(mailbox.status(), ListStatus::Refreshing(refresh.id));
    assert!(mailbox.takes_actions());
    assert!(mailbox.undo().is_some());

    // One that never loaded shows that it is loading.
    let (mut mailbox, first) = open();
    let failed = mailbox.finish_page(first.id, Err(MailboxError::Connection));
    assert!(failed.is_some());
    let retry = mailbox.refresh(5).unwrap();
    assert_eq!(mailbox.status(), ListStatus::Loading(retry.id));
}

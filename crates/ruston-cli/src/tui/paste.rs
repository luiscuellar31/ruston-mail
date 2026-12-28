//! Keys read together. A terminal that marks pastes sends one whole; one
//! that does not, as Windows' console, sends a key for each character, all
//! at once, while keys typed come one at a time and a held key repeats one.
//! So three or more keys that type, not all the same, read together were
//! pasted: they come as one paste, which never answers a question or acts
//! as a single key. A slow connection also brings keys typed one by one all
//! at once, so where keys type, those that edit keep their place among
//! pastes of the text between them.

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use futures::{Stream, StreamExt};
use std::io;
use std::task::Poll;

/// The most events read together, so a long paste comes in a few.
const MOST_AT_ONCE: usize = 4096;

/// `first`, and the events that came with it, as they are to be handled
/// where keys are `typing` text or, otherwise, each act on their own.
pub(super) async fn read_together(
    first: Event,
    events: &mut (impl Stream<Item = io::Result<Event>> + Unpin),
    typing: bool,
) -> io::Result<Vec<Event>> {
    let mut burst = vec![first];
    while burst.len() < MOST_AT_ONCE {
        // Asked once, with this task's own waker: crossterm's stream keeps
        // the waker it is first handed while nothing has come, so a
        // throwaway one would leave the interface asleep.
        let next = std::future::poll_fn(|cx| Poll::Ready(events.poll_next_unpin(cx))).await;
        match next {
            Poll::Ready(Some(event)) => burst.push(event?),
            Poll::Ready(None) | Poll::Pending => break,
        }
    }
    Ok(pasted(burst, typing))
}

/// `burst` with each run of text made a paste, however short, when it holds
/// keys that were pasted; otherwise as it came. Its other keys, in their
/// place, stay only where keys are `typing`: elsewhere each would act.
fn pasted(burst: Vec<Event>, typing: bool) -> Vec<Event> {
    let mut chars = burst.iter().filter_map(pressed).filter_map(character);
    let first = chars.next();
    let rest: Vec<char> = chars.collect();
    if rest.len() < 2 || rest.iter().all(|c| Some(*c) == first) {
        return burst;
    }
    let mut events = Vec::new();
    let mut text = String::new();
    for event in burst {
        if let Some(c) = pressed(&event).and_then(typed) {
            text.push(c);
        } else if !matches!(event, Event::Key(_)) || (typing && pressed(&event).is_some()) {
            if !text.is_empty() {
                events.push(Event::Paste(std::mem::take(&mut text)));
            }
            events.push(event);
        }
    }
    if !text.is_empty() {
        events.push(Event::Paste(text));
    }
    events
}

/// The key `event` presses, if it is one that does.
fn pressed(event: &Event) -> Option<&KeyEvent> {
    match event {
        Event::Key(key) if key.kind != KeyEventKind::Release => Some(key),
        _ => None,
    }
}

/// What `key` types, if it types something: none does with Ctrl, but for
/// what AltGr types, which Windows reports with Alt too, and the line feed,
/// which comes as Ctrl+J where a terminal pastes it.
fn typed(key: &KeyEvent) -> Option<char> {
    if key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::ALT) {
        return (key.code == KeyCode::Char('j')).then_some('\n');
    }
    character(key)
}

/// The character of `key`, whatever is held with it.
fn character(key: &KeyEvent) -> Option<char> {
    match key.code {
        KeyCode::Char(c) => Some(c),
        KeyCode::Enter => Some('\n'),
        KeyCode::Tab => Some('\t'),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEvent, KeyEventState, KeyModifiers};

    /// `code` pressed, then let go, as Windows' console reports a key.
    fn stroke(code: KeyCode) -> [Event; 2] {
        let key = |kind| {
            Event::Key(KeyEvent {
                code,
                modifiers: KeyModifiers::NONE,
                kind,
                state: KeyEventState::NONE,
            })
        };
        [key(KeyEventKind::Press), key(KeyEventKind::Release)]
    }

    fn typed_text(text: &str) -> Vec<Event> {
        text.chars()
            .flat_map(|c| match c {
                '\n' => stroke(KeyCode::Enter),
                c => stroke(KeyCode::Char(c)),
            })
            .collect()
    }

    #[test]
    fn keys_that_come_one_at_a_time_or_held_stay_keys() {
        for burst in [
            typed_text("a"),
            // Two keys during a slow frame, and a held key's repeats.
            typed_text("jk"),
            typed_text("jjjj"),
        ] {
            assert_eq!(pasted(burst.clone(), true), burst);
        }
    }

    #[test]
    fn keys_that_come_together_were_pasted() {
        // What would empty Trash, typed key by key.
        assert_eq!(
            pasted(typed_text(":empty\ny"), false),
            [Event::Paste(":empty\ny".into())]
        );
        let mut burst = typed_text("Hi all");
        burst.push(Event::Resize(80, 24));
        assert_eq!(
            pasted(burst, false),
            [Event::Paste("Hi all".into()), Event::Resize(80, 24)]
        );
    }

    /// `c` pressed with Ctrl held.
    fn ctrl(c: char) -> Event {
        Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))
    }

    #[test]
    fn keys_that_edit_keep_their_place_among_the_text_that_came_with_them() {
        let burst = || {
            let mut burst = typed_text("teh");
            burst.extend(stroke(KeyCode::Backspace));
            burst.extend(stroke(KeyCode::Backspace));
            burst.extend(typed_text("he ok"));
            burst.push(ctrl('s'));
            burst.extend(typed_text("y"));
            burst
        };
        let [backspace, _] = stroke(KeyCode::Backspace);
        // The last, alone, is a paste too, so it answers no question.
        assert_eq!(
            pasted(burst(), true),
            [
                Event::Paste("teh".into()),
                backspace.clone(),
                backspace,
                Event::Paste("he ok".into()),
                ctrl('s'),
                Event::Paste("y".into()),
            ]
        );
        // Where each key acts, none of them does.
        assert!(
            pasted(burst(), false)
                .iter()
                .all(|event| matches!(event, Event::Paste(_)))
        );
    }

    #[test]
    fn what_a_paste_holds_beside_its_letters_neither_acts_nor_gets_lost() {
        // A line feed as a terminal that marks no pastes sends it.
        let mut lines = typed_text("a");
        lines.push(ctrl('j'));
        lines.extend(typed_text("b"));
        assert_eq!(pasted(lines, true), [Event::Paste("a\nb".into())]);
        // Ctrl+H would ask to delete for good, and the next key say yes.
        let mut control = vec![ctrl('h')];
        control.extend(typed_text("y "));
        assert_eq!(pasted(control, false), [Event::Paste("y ".into())]);
        // AltGr, as Windows reports it.
        let mut address = typed_text("me");
        address.push(Event::Key(KeyEvent::new(
            KeyCode::Char('@'),
            KeyModifiers::CONTROL | KeyModifiers::ALT,
        )));
        assert_eq!(pasted(address, true), [Event::Paste("me@".into())]);
    }

    #[tokio::test]
    async fn what_came_with_a_key_is_read_with_it_and_no_more() {
        // Then nothing more comes: what is read stops there, not waiting.
        let mut later = futures::stream::iter(typed_text("ello").into_iter().map(Ok))
            .chain(futures::stream::pending());
        let [first, _] = stroke(KeyCode::Char('h'));
        assert_eq!(
            read_together(first, &mut later, false).await.unwrap(),
            [Event::Paste("hello".into())]
        );

        let mut failing =
            futures::stream::iter([Ok(Event::FocusGained), Err(io::Error::other("closed"))]);
        let [first, _] = stroke(KeyCode::Char('h'));
        assert!(read_together(first, &mut failing, false).await.is_err());
    }

    /// Like crossterm's stream: while nothing has come, it keeps the first
    /// waker it is handed, and wakes only that one when something does.
    #[derive(Default)]
    struct FirstWakerOnly(Option<std::task::Waker>);

    impl Stream for FirstWakerOnly {
        type Item = io::Result<Event>;

        fn poll_next(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> Poll<Option<Self::Item>> {
            if self.0.is_none() {
                self.0 = Some(cx.waker().clone());
            }
            Poll::Pending
        }
    }

    #[tokio::test]
    async fn looking_for_more_leaves_the_interface_wakeable() {
        let mut events = FirstWakerOnly::default();
        let [first, _] = stroke(KeyCode::Char('h'));
        read_together(first, &mut events, false).await.unwrap();

        let ours = std::future::poll_fn(|cx| Poll::Ready(cx.waker().clone())).await;
        let kept = events.0.expect("the stream was asked");
        assert!(kept.will_wake(&ours), "the next key would wake no one");
    }
}

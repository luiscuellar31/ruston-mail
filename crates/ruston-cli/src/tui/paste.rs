//! Keys read together. A terminal that marks pastes sends one whole; one
//! that does not, as Windows' console, sends a key for each character, all
//! at once, while keys typed come one at a time and a held key repeats one.
//! So three or more keys that type, not all the same, read together were
//! pasted: they come as one paste, which never answers a question or acts
//! as a single key.

use crossterm::event::{Event, KeyCode, KeyEventKind};
use futures::{Stream, StreamExt};
use std::io;
use std::task::Poll;

/// The most events read together, so a long paste comes in a few.
const MOST_AT_ONCE: usize = 4096;

/// `first`, and the events that came with it, as they are to be handled.
pub(super) async fn read_together(
    first: Event,
    events: &mut (impl Stream<Item = io::Result<Event>> + Unpin),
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
    Ok(pasted(burst))
}

/// `burst` with its keys made one paste when they were pasted, the other
/// events after it; otherwise as it came.
fn pasted(burst: Vec<Event>) -> Vec<Event> {
    let typed: String = burst.iter().filter_map(typed).collect();
    let mut chars = typed.chars();
    let first = chars.next();
    if typed.chars().count() < 3 || chars.all(|c| Some(c) == first) {
        return burst;
    }
    let others = burst
        .into_iter()
        .filter(|event| !matches!(event, Event::Key(_)));
    std::iter::once(Event::Paste(typed)).chain(others).collect()
}

/// What a key event types when pressed, if it types something.
fn typed(event: &Event) -> Option<char> {
    let Event::Key(key) = event else {
        return None;
    };
    if key.kind == KeyEventKind::Release {
        return None;
    }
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
            assert_eq!(pasted(burst.clone()), burst);
        }
    }

    #[test]
    fn keys_that_come_together_were_pasted() {
        // What would empty Trash, typed key by key.
        assert_eq!(
            pasted(typed_text(":empty\ny")),
            [Event::Paste(":empty\ny".into())]
        );
        let mut burst = typed_text("Hi all");
        burst.push(Event::Resize(80, 24));
        assert_eq!(
            pasted(burst),
            [Event::Paste("Hi all".into()), Event::Resize(80, 24)]
        );
    }

    #[tokio::test]
    async fn what_came_with_a_key_is_read_with_it_and_no_more() {
        // Then nothing more comes: what is read stops there, not waiting.
        let mut later = futures::stream::iter(typed_text("ello").into_iter().map(Ok))
            .chain(futures::stream::pending());
        let [first, _] = stroke(KeyCode::Char('h'));
        assert_eq!(
            read_together(first, &mut later).await.unwrap(),
            [Event::Paste("hello".into())]
        );

        let mut failing =
            futures::stream::iter([Ok(Event::FocusGained), Err(io::Error::other("closed"))]);
        let [first, _] = stroke(KeyCode::Char('h'));
        assert!(read_together(first, &mut failing).await.is_err());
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
        read_together(first, &mut events).await.unwrap();

        let ours = std::future::poll_fn(|cx| Poll::Ready(cx.waker().clone())).await;
        let kept = events.0.expect("the stream was asked");
        assert!(kept.will_wake(&ours), "the next key would wake no one");
    }
}

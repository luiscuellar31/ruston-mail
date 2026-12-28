//! The message being written in the terminal interface: the address it goes
//! from, its fields and its text, which of them the keys type in, and
//! whether it is on its way. It lives in memory, never on disk, until it is
//! sent or saved in Proton's Drafts, where a draft opens from to go on
//! writing it.

use super::editor::Editor;
use super::reading::Answerable;
use crate::mailbox::{Outgoing, OutgoingKind};
use crate::terminal::screen_line;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ruston_core::mail::recipients::{Domains, recipients};
use ruston_core::{DraftContent, Quote, RecipientProtection};
use std::cell::Cell;
use std::path::{Path, PathBuf};

/// What the editor says when Proton may have sent the message or may not:
/// sending it again could deliver it twice.
pub(crate) const UNCONFIRMED: &str =
    "Could not confirm whether Proton sent this message. Check Sent before trying again.";

/// The fields of a message, in the order Tab goes through them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    To,
    Cc,
    Bcc,
    Subject,
    Body,
}

impl Field {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::To => "To",
            Self::Cc => "Cc",
            Self::Bcc => "Bcc",
            Self::Subject => "Subject",
            Self::Body => "",
        }
    }
}

/// A new message's fields, in the order Tab goes through them.
const NEW_FIELDS: [Field; 5] = [
    Field::To,
    Field::Cc,
    Field::Bcc,
    Field::Subject,
    Field::Body,
];

/// An answer's: core writes its subject.
const ANSWER_FIELDS: [Field; 4] = [Field::To, Field::Cc, Field::Bcc, Field::Body];

/// How a message is answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnswerKind {
    /// To whoever the message asks replies to go to.
    Reply,
    /// To them, and copied to everyone else it went to.
    ReplyAll,
    /// Passed on, with its files, to recipients typed.
    Forward,
}

/// How far along the message is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sending {
    /// Being written.
    Writing,
    /// Handed over: nothing changes it until Proton answers.
    InFlight,
    /// Proton may have sent it or may not. It is still here to be sent
    /// again, and says so until it goes.
    Unconfirmed,
}

/// What Proton would do for one recipient of the message about to go, as
/// far as is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Checked {
    /// Asked, not answered yet.
    Checking,
    Known(RecipientProtection),
    /// The lookup failed, so nothing is claimed either way.
    Unknown,
}

/// What a key asks of the interface beyond the message itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Asked {
    Nothing,
    Close,
    Send,
    /// To check the file the path typed names, and attach it.
    Attach(String),
    /// To find the names the path typed may go on as.
    Complete(String),
}

/// The files listed over the message while Ctrl+A has them open: the path
/// typed to attach one, a file chosen to take away, the names the path may
/// go on as, and what went wrong.
#[derive(Debug, Default)]
pub(crate) struct Files {
    pub(crate) path: Editor,
    /// Which of the files listed is chosen, or none while a path is typed.
    pub(crate) chosen: Option<usize>,
    /// The names the path may go on as, once Tab found several.
    pub(crate) matches: Vec<String>,
    pub(crate) notice: Option<String>,
}

/// A file the message carries, as the attachments list it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    /// Its name, safe to draw.
    pub(crate) name: String,
    pub(crate) size: u64,
    /// Whether it is the original's, which a forward carries.
    pub(crate) original: bool,
    /// Whether it does not go with the message: a forward leaves it out,
    /// or the draft opened is to lose it.
    pub(crate) left_out: bool,
    /// Whether the draft opened holds it in Proton already.
    pub(crate) saved: bool,
}

/// A file the draft opened holds in Proton.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Held {
    /// Its attachment ID, which takes it off the draft.
    pub(crate) id: String,
    /// Its name, safe to draw.
    pub(crate) name: String,
    pub(crate) size: u64,
    /// Whether it joined the draft since it opened here: discarding the
    /// changes takes it off again.
    pub(crate) added: bool,
    /// Whether it is to be taken off the draft, before the message is
    /// saved or sent.
    pub(crate) leaving: bool,
}

/// The draft in Proton a message was opened from, to go on writing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reopened {
    pub(crate) id: String,
    /// The files it holds in Proton.
    pub(crate) files: Vec<Held>,
    /// How many of its files were taken off it since it opened here: they
    /// are gone, whatever becomes of the other changes.
    pub(crate) removed: usize,
    /// Whether what it says was handed over since it opened here: Proton
    /// may hold it so, even after a save or a send that failed.
    pub(crate) rewritten: bool,
    /// What it says as Proton holds it, which is written back as it is
    /// while the text stays as it opened.
    kept: String,
    /// Whether that is HTML, whose formatting the text typed here loses.
    pub(crate) html: bool,
}

impl Reopened {
    /// The IDs of the files that joined it since it opened here, which
    /// discarding the changes takes off it again.
    pub(crate) fn added(&self) -> Vec<String> {
        let added = self.files.iter().filter(|file| file.added);
        added.map(|file| file.id.clone()).collect()
    }
}

/// A message being written.
#[derive(Debug)]
pub(crate) struct Compose {
    /// The address it goes from, as core picks it.
    pub(crate) from: String,
    /// What it answers, and whether the original goes under its text.
    pub(crate) kind: OutgoingKind,
    /// The message it answers, as the editor names it.
    pub(crate) answering: Option<Answerable>,
    /// The draft in Proton it was opened from, if it was: it is then a
    /// plain message with its own subject, since what it answers and the
    /// original quoted are in the draft already.
    pub(crate) draft: Option<Reopened>,
    /// What To and Cc opened with: for a reply, whom core would answer.
    /// Leaving them as they were is not writing.
    opened_to: String,
    opened_cc: String,
    /// What Bcc, the subject and the text opened with, likewise: nothing
    /// but for a draft opened from Proton.
    opened_bcc: String,
    opened_subject: String,
    opened_body: String,
    /// Files of this computer it carries, with their sizes.
    pub(crate) attached: Vec<(PathBuf, u64)>,
    /// The files it carries, while listed over it.
    pub(crate) files: Option<Files>,
    pub(crate) to: Editor,
    pub(crate) cc: Editor,
    pub(crate) bcc: Editor,
    pub(crate) subject: Editor,
    pub(crate) body: Editor,
    /// The field the keys type in.
    pub(crate) focus: Field,
    pub(crate) sending: Sending,
    /// Whether it is being saved in Drafts: nothing changes it until Proton
    /// answers.
    pub(crate) saving: bool,
    /// What went wrong, for the editor's foot until the next key.
    pub(crate) notice: Option<String>,
    /// The first of the text's rows on screen. The view moves it to keep
    /// the cursor in sight, as only it knows how many rows fit.
    pub(crate) top: Cell<usize>,
    /// The text's width and height when last drawn, for Up, Down and a
    /// page, which move by the rows it wraps to.
    pub(crate) body_width: Cell<u16>,
    pub(crate) body_rows: Cell<u16>,
}

impl Compose {
    /// A new message from `from`, its keys typing in To.
    pub(crate) fn new(from: String) -> Self {
        Self {
            from,
            kind: OutgoingKind::New,
            answering: None,
            draft: None,
            opened_to: String::new(),
            opened_cc: String::new(),
            opened_bcc: String::new(),
            opened_subject: String::new(),
            opened_body: String::new(),
            attached: Vec::new(),
            files: None,
            to: Editor::default(),
            cc: Editor::default(),
            bcc: Editor::default(),
            subject: Editor::default(),
            body: Editor::default(),
            focus: Field::To,
            sending: Sending::Writing,
            saving: false,
            notice: None,
            top: Cell::new(0),
            body_width: Cell::new(0),
            body_rows: Cell::new(0),
        }
    }

    /// An answer to `answering`, as `how` says: a reply addressed as core
    /// would address it, its keys typing in the text, or a forward typing in
    /// To. It goes from the address the original reached, or `from`, with
    /// the original under its text when the original opened.
    pub(crate) fn answer(from: String, how: AnswerKind, answering: Answerable) -> Self {
        let message_id = answering.message_id.clone();
        let quote = Quote::Original;
        let (kind, to, cc) = match how {
            AnswerKind::Reply => (
                OutgoingKind::Reply {
                    message_id,
                    everyone: false,
                    quote,
                },
                answering.to.join(", "),
                String::new(),
            ),
            AnswerKind::ReplyAll => (
                OutgoingKind::Reply {
                    message_id,
                    everyone: true,
                    quote,
                },
                answering.to.join(", "),
                answering.cc.join(", "),
            ),
            AnswerKind::Forward => (
                OutgoingKind::Forward {
                    message_id,
                    quote,
                    leave_out: Vec::new(),
                },
                String::new(),
                String::new(),
            ),
        };
        let mut compose = Self::new(answering.from.clone().unwrap_or(from));
        compose.to = Editor::with(&to);
        compose.cc = Editor::with(&cc);
        compose.opened_to = to;
        compose.opened_cc = cc;
        compose.kind = kind;
        compose.focus = if how == AnswerKind::Forward {
            Field::To
        } else {
            Field::Body
        };
        compose.answering = Some(answering);
        compose
    }

    /// The draft `id` as Proton holds it, `content`, opened to go on writing
    /// it: a plain message with its own subject and recipients, its keys
    /// typing at the top of its text. It goes from the address it was
    /// written from, or `from` when the account has that one no more. A tab
    /// shows as spaces, as one pasted does.
    pub(crate) fn reopened(from: String, id: String, content: DraftContent) -> Self {
        let mut compose = Self::new(content.from.unwrap_or(from));
        compose.to = Editor::with(&content.to.join(", "));
        compose.cc = Editor::with(&content.cc.join(", "));
        compose.bcc = Editor::with(&content.bcc.join(", "));
        compose.subject = Editor::with(&content.subject);
        compose.body = Editor::with(&content.text.replace('\t', "    "));
        compose.body.home(true);
        // As the fields hold them, which leaves out what typing would not take.
        compose.opened_to = compose.to.text();
        compose.opened_cc = compose.cc.text();
        compose.opened_bcc = compose.bcc.text();
        compose.opened_subject = compose.subject.text();
        compose.opened_body = compose.body.text();
        compose.focus = Field::Body;
        let html = content.html.is_some();
        compose.draft = Some(Reopened {
            id,
            files: content
                .attachments
                .iter()
                .map(|file| Held {
                    id: file.id.clone(),
                    name: screen_line(&file.name),
                    size: file.size,
                    added: false,
                    leaving: false,
                })
                .collect(),
            removed: 0,
            rewritten: false,
            kept: content.html.unwrap_or(content.text),
            html,
        });
        compose
    }

    /// The fields of one line, above the text: a subject only for a new
    /// message, since core writes an answer's.
    pub(crate) fn headers(&self) -> &'static [Field] {
        let fields: &'static [Field] = if self.kind == OutgoingKind::New {
            &NEW_FIELDS
        } else {
            &ANSWER_FIELDS
        };
        &fields[..fields.len() - 1]
    }

    /// The field `by` places from the focused one, in the order Tab goes
    /// through them; past either end, round to the other with `round`, or
    /// else stopping there.
    fn field_after(&self, by: isize, round: bool) -> Field {
        let fields: &[Field] = if self.kind == OutgoingKind::New {
            &NEW_FIELDS
        } else {
            &ANSWER_FIELDS
        };
        let last = isize::try_from(fields.len() - 1).unwrap_or(0);
        let at = fields
            .iter()
            .position(|field| *field == self.focus)
            .and_then(|at| isize::try_from(at).ok())
            .unwrap_or(0);
        let next = if round {
            (at + by).rem_euclid(last + 1)
        } else {
            (at + by).clamp(0, last)
        };
        fields[usize::try_from(next).unwrap_or(0)]
    }

    /// Puts the original under an answer's text, or leaves it out; only an
    /// original that opened can go.
    fn toggle_quote(&mut self) {
        let opened = self.answering.as_ref().is_some_and(|answer| answer.opened);
        if let (true, OutgoingKind::Reply { quote, .. } | OutgoingKind::Forward { quote, .. }) =
            (opened, &mut self.kind)
        {
            *quote = match quote {
                Quote::Original => Quote::Omitted,
                Quote::Omitted => Quote::Original,
            };
        }
    }

    /// The files it carries: those attached, then a forward's of the
    /// original, saying which the forward leaves out, then those the draft
    /// opened holds in Proton already, saying which it is to lose.
    pub(crate) fn listed(&self) -> Vec<Listed> {
        let attached = self.attached.iter().map(|(path, size)| Listed {
            name: file_name(path),
            size: *size,
            original: false,
            left_out: false,
            saved: false,
        });
        let (forwarded, leave_out) = match (&self.kind, &self.answering) {
            (OutgoingKind::Forward { leave_out, .. }, Some(answering)) => {
                (answering.files.as_slice(), leave_out.as_slice())
            }
            _ => (&[][..], &[][..]),
        };
        let originals = forwarded.iter().map(|file| Listed {
            name: file.name.clone(),
            size: file.size,
            original: true,
            left_out: leave_out.contains(&file.id),
            saved: false,
        });
        let saved = self.draft.iter().flat_map(|draft| &draft.files);
        let saved = saved.map(|file| Listed {
            name: file.name.clone(),
            size: file.size,
            original: false,
            left_out: file.leaving,
            saved: true,
        });
        attached.chain(originals).chain(saved).collect()
    }

    /// Takes away the file listed at `index`: an attached one goes, and a
    /// forward's of the original is left out, or put back. One the draft
    /// opened holds in Proton is marked to be taken off it once the message
    /// is saved or sent, or kept after all.
    fn take_away(&mut self, index: usize) {
        if index < self.attached.len() {
            self.attached.remove(index);
            return;
        }
        // A draft opened is a plain message, with no original's files.
        if let Some(draft) = self.draft.as_mut() {
            if let Some(file) = draft.files.get_mut(index - self.attached.len()) {
                file.leaving = !file.leaving;
            }
            return;
        }
        let Some(id) = self
            .answering
            .as_ref()
            .and_then(|answering| answering.files.get(index - self.attached.len()))
            .map(|file| file.id.clone())
        else {
            return;
        };
        if let OutgoingKind::Forward { leave_out, .. } = &mut self.kind {
            match leave_out.iter().position(|left| *left == id) {
                Some(at) => {
                    leave_out.remove(at);
                }
                None => leave_out.push(id),
            }
        }
    }

    /// What a key does while the files are listed over the message: it
    /// types the path of one to attach, Tab completes it and Enter attaches
    /// it; Up and Down choose a file listed, which Delete takes away, or
    /// marks to leave the draft opened; Esc puts the list away.
    fn files_key(&mut self, key: &KeyEvent, ctrl: bool) -> Asked {
        let listed = self.listed().len();
        let Some(files) = self.files.as_mut() else {
            return Asked::Nothing;
        };
        let mut take_away = None;
        match key.code {
            KeyCode::Esc => {
                self.files = None;
                return Asked::Nothing;
            }
            KeyCode::Tab => {
                files.chosen = None;
                return Asked::Complete(files.path.text());
            }
            KeyCode::Enter if files.chosen.is_none() && !files.path.is_blank() => {
                return Asked::Attach(files.path.text());
            }
            KeyCode::Up => {
                files.chosen = match files.chosen {
                    None => listed.checked_sub(1),
                    Some(at) => Some(at.saturating_sub(1)),
                };
            }
            KeyCode::Down => {
                files.chosen = files
                    .chosen
                    .and_then(|at| (at + 1 < listed).then_some(at + 1));
            }
            KeyCode::Delete | KeyCode::Backspace if files.chosen.is_some() => {
                take_away = files.chosen;
            }
            KeyCode::Backspace => files.path.backspace(),
            KeyCode::Delete => files.path.delete(),
            KeyCode::Left => files.path.left(),
            KeyCode::Right => files.path.right(),
            KeyCode::Home => files.path.home(false),
            KeyCode::End => files.path.end(false),
            KeyCode::Char(c) if !ctrl => {
                files.chosen = None;
                files.matches.clear();
                files.path.insert(c);
            }
            _ => return Asked::Nothing,
        }
        files.notice = None;
        if let Some(at) = take_away {
            self.take_away(at);
            let left = self.listed().len();
            if let Some(files) = self.files.as_mut() {
                files.chosen = (left > 0).then(|| at.min(left - 1));
            }
        }
        Asked::Nothing
    }

    /// Lists `path`, `size` bytes, among the files the message carries,
    /// once checked, or says what keeps it from going.
    pub(crate) fn attached(&mut self, checked: Result<(PathBuf, u64), String>) {
        let Some(files) = self.files.as_mut() else {
            return;
        };
        match checked {
            Ok((path, size)) => {
                *files = Files::default();
                if !self.attached.iter().any(|(listed, _)| *listed == path) {
                    self.attached.push((path, size));
                }
            }
            Err(why) => files.notice = Some(why),
        }
    }

    /// Goes on with the path `typed` as the names `matches` say: to the one
    /// that fits, or as far as several share, listing them. A path typed on
    /// meanwhile is left as it is.
    pub(crate) fn completed(&mut self, typed: &str, matches: Vec<String>) {
        let Some(files) = self
            .files
            .as_mut()
            .filter(|files| files.path.text() == typed)
        else {
            return;
        };
        match matches.as_slice() {
            [] => files.notice = Some("No file or folder there begins so.".to_owned()),
            [only] => {
                files.path = Editor::with(only);
                files.matches.clear();
            }
            several => {
                // Where the file system ignores case, names alike but for it
                // begin alike for less than was typed: that stays.
                let shared = shared_start(several);
                if shared.chars().count() >= typed.chars().count() {
                    files.path = Editor::with(&shared);
                }
                files.matches = several.to_vec();
            }
        }
    }

    pub(crate) fn field(&self, field: Field) -> &Editor {
        match field {
            Field::To => &self.to,
            Field::Cc => &self.cc,
            Field::Bcc => &self.bcc,
            Field::Subject => &self.subject,
            Field::Body => &self.body,
        }
    }

    fn field_mut(&mut self, field: Field) -> &mut Editor {
        match field {
            Field::To => &mut self.to,
            Field::Cc => &mut self.cc,
            Field::Bcc => &mut self.bcc,
            Field::Subject => &mut self.subject,
            Field::Body => &mut self.body,
        }
    }

    /// Lists the first of the files attached among those the draft opened
    /// holds, once Proton has it there as the attachment `id`, so that it is
    /// uploaded only once.
    pub(crate) fn file_saved(&mut self, id: String) {
        if let (Some(draft), false) = (self.draft.as_mut(), self.attached.is_empty()) {
            let (path, size) = self.attached.remove(0);
            draft.files.push(Held {
                id,
                name: file_name(&path),
                size,
                added: true,
                leaving: false,
            });
        }
    }

    /// The draft opened and the ID of the first of its files to be taken
    /// off it, while one is left to.
    pub(crate) fn file_to_remove(&self) -> Option<(&str, &str)> {
        let draft = self.draft.as_ref()?;
        let file = draft.files.iter().find(|file| file.leaving)?;
        Some((&draft.id, &file.id))
    }

    /// Lists that file no more, once Proton has taken it off the draft, so
    /// that it is removed only once.
    pub(crate) fn file_removed(&mut self) {
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        if let Some(at) = draft.files.iter().position(|file| file.leaving) {
            draft.files.remove(at);
            draft.removed += 1;
        }
    }

    /// Whether it is handed over, to be sent or saved: nothing changes it
    /// until Proton answers.
    fn handed_over(&self) -> bool {
        self.saving || self.sending == Sending::InFlight
    }

    /// What the editor's foot says in place of the keys: that the message
    /// is being saved or is on its way, what went wrong, or that a send may
    /// have gone, which it says until the message goes.
    pub(crate) fn said(&self) -> Option<&str> {
        if self.saving {
            return Some("Saving in Drafts…");
        }
        match (&self.notice, self.sending) {
            (_, Sending::InFlight) => Some("Sending…"),
            (Some(notice), _) => Some(notice),
            (None, Sending::Unconfirmed) => Some(UNCONFIRMED),
            (None, Sending::Writing) => None,
        }
    }

    /// Whether nothing was written, so closing it loses nothing: a reply
    /// still addressed as it opened is untouched, and so is a draft that
    /// says what it said when it opened, with no file to lose and none
    /// taken since, unless Proton may hold it otherwise.
    pub(crate) fn untouched(&self) -> bool {
        let changed = |draft: &Reopened| {
            draft.rewritten || draft.files.iter().any(|file| file.added || file.leaving)
        };
        self.attached.is_empty()
            && !self.draft.as_ref().is_some_and(changed)
            && [
                (&self.to, &self.opened_to),
                (&self.cc, &self.opened_cc),
                (&self.bcc, &self.opened_bcc),
                (&self.subject, &self.opened_subject),
                (&self.body, &self.opened_body),
            ]
            .iter()
            .all(|(editor, opened)| editor.text().trim() == opened.trim())
    }

    /// What `key` does: types in the focused field or moves through the
    /// message, or asks for it to be closed or sent. Esc and Ctrl+C close
    /// it; Ctrl+Enter, Proton Mail's key, sends it, and so does Ctrl+S,
    /// since many terminals send Ctrl+Enter as Enter alone and some as
    /// Ctrl+J. Ctrl+Q puts the original under an answer or leaves it out.
    /// Ctrl+A, as Proton Mail's Ctrl+Shift+A, which many terminals cannot
    /// tell from it, lists the files it carries, to attach more. Nothing
    /// changes it while it is on its way, or being saved.
    pub(crate) fn key(&mut self, key: &KeyEvent) -> Asked {
        if self.handed_over() {
            return Asked::Nothing;
        }
        // Windows reports what AltGr types as Ctrl with Alt.
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL)
            && !key.modifiers.contains(KeyModifiers::ALT);
        if self.files.is_some() {
            return self.files_key(key, ctrl);
        }
        match key.code {
            KeyCode::Char('a' | 'A') if ctrl => {
                self.files = Some(Files::default());
                return Asked::Nothing;
            }
            KeyCode::Esc => return Asked::Close,
            KeyCode::Char('c') if ctrl => return Asked::Close,
            KeyCode::Enter if ctrl => return Asked::Send,
            KeyCode::Char('s' | 'j') if ctrl => return Asked::Send,
            _ => {}
        }
        let width = usize::from(self.body_width.get()).max(1);
        let page = isize::try_from(self.body_rows.get()).map_or(1, |rows| rows.max(1));
        let focus = self.focus;
        match key.code {
            KeyCode::Tab => self.focus = self.field_after(1, true),
            KeyCode::BackTab => self.focus = self.field_after(-1, true),
            KeyCode::Enter if focus == Field::Body => self.body.break_line(),
            KeyCode::Enter => self.focus = self.field_after(1, false),
            KeyCode::Up if focus == Field::Body => {
                if !self.body.vertical(width, -1) {
                    self.focus = self.field_after(-1, false);
                }
            }
            KeyCode::Up => self.focus = self.field_after(-1, false),
            KeyCode::Down if focus == Field::Body => {
                self.body.vertical(width, 1);
            }
            KeyCode::Down => self.focus = self.field_after(1, false),
            KeyCode::Char('q') if ctrl => self.toggle_quote(),
            KeyCode::PageUp if focus == Field::Body => {
                self.body.vertical(width, -page);
            }
            KeyCode::PageDown if focus == Field::Body => {
                self.body.vertical(width, page);
            }
            KeyCode::Home => self.field_mut(focus).home(ctrl),
            KeyCode::End => self.field_mut(focus).end(ctrl),
            KeyCode::Left => self.field_mut(focus).left(),
            KeyCode::Right => self.field_mut(focus).right(),
            KeyCode::Backspace => self.field_mut(focus).backspace(),
            KeyCode::Delete => self.field_mut(focus).delete(),
            KeyCode::Char(c) if !ctrl => self.field_mut(focus).insert(c),
            _ => return Asked::Nothing,
        }
        // What went wrong is done with once the message changes.
        self.notice = None;
        Asked::Nothing
    }

    /// Types `text`, pasted whole, as the focused field takes it: in the
    /// text, its lines stay lines; in a field of one line, they are joined,
    /// with commas between addresses and spaces in the subject; in the path
    /// of a file to attach, they go. Tabs become spaces.
    pub(crate) fn paste(&mut self, text: &str) {
        if self.handed_over() {
            return;
        }
        let text = text
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\t', "    ");
        if let Some(files) = self.files.as_mut() {
            files.chosen = None;
            files.matches.clear();
            files.notice = None;
            for c in text.chars().filter(|c| *c != '\n') {
                files.path.insert(c);
            }
            return;
        }
        let focus = self.focus;
        let between = match focus {
            Field::To | Field::Cc | Field::Bcc => Some(", "),
            Field::Subject => Some(" "),
            Field::Body => None,
        };
        let editor = self.field_mut(focus);
        for (index, line) in text.split('\n').enumerate() {
            if index > 0 {
                match between {
                    Some(joint) => joint.chars().for_each(|c| editor.insert(c)),
                    None => editor.break_line(),
                }
            }
            line.chars().for_each(|c| editor.insert(c));
        }
        self.notice = None;
    }

    /// The message to send, or why it cannot go yet: as [`Self::written`]
    /// reads it, with someone to go to.
    pub(crate) fn ready(&self) -> Result<Outgoing, String> {
        let outgoing = self.written()?;
        if outgoing.to.is_empty() && outgoing.cc.is_empty() && outgoing.bcc.is_empty() {
            return Err("Add someone to send this to.".to_owned());
        }
        Ok(outgoing)
    }

    /// The message as written, which Drafts takes with nobody to go to yet,
    /// or why it cannot be read: each recipient field read with the rules
    /// the desktop reads them with, taking domains in ASCII only, as the
    /// desktop does unless told otherwise. A draft opened from Proton says
    /// what Proton holds, its HTML if it was written so, while its text
    /// stays as it opened, and else the text typed.
    pub(crate) fn written(&self) -> Result<Outgoing, String> {
        let read = |editor: &Editor| recipients(&editor.text(), Domains::Ascii);
        let (to, cc, bcc) = (read(&self.to), read(&self.cc), read(&self.bcc));
        let rejected: Vec<String> = to
            .rejected
            .into_iter()
            .chain(cc.rejected)
            .chain(bcc.rejected)
            .collect();
        if !rejected.is_empty() {
            let pieces = rejected.join(", ");
            // When a domain's script is all that is wrong, say how to type it.
            let script_only = rejected.iter().all(|piece| {
                recipients(piece, Domains::International)
                    .rejected
                    .is_empty()
            });
            return Err(if script_only {
                format!(
                    "Domains in another script are not accepted: {pieces}. Type the domain in its xn-- form."
                )
            } else {
                format!("This does not look like an address: {pieces}")
            });
        }
        let text = self.body.text();
        let kept = self.draft.as_ref().filter(|_| text == self.opened_body);
        Ok(Outgoing {
            kind: self.kind.clone(),
            to: to.accepted,
            cc: cc.accepted,
            bcc: bcc.accepted,
            subject: self.subject.text().trim().to_owned(),
            html: kept.is_some_and(|draft| draft.html),
            body: kept.map_or(text, |draft| draft.kept.clone()),
            attachments: self.attached.iter().map(|(path, _)| path.clone()).collect(),
            draft: self.draft.as_ref().map(|draft| draft.id.clone()),
        })
    }
}

/// The name of the file at `path`, safe to draw.
fn file_name(path: &Path) -> String {
    let name = path
        .file_name()
        .map_or_else(|| path.to_string_lossy(), |name| name.to_string_lossy());
    screen_line(&name)
}

/// How far all of `words` begin alike, in whole characters.
fn shared_start(words: &[String]) -> String {
    let Some((first, rest)) = words.split_first() else {
        return String::new();
    };
    let mut end = first.len();
    for word in rest {
        end = first
            .char_indices()
            .zip(word.chars())
            .find(|((_, a), b)| a != b)
            .map_or(end.min(word.len()), |((at, _), _)| at.min(end));
    }
    first[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::super::reading::ReadingAttachment;
    use super::*;

    fn press(compose: &mut Compose, code: KeyCode) -> Asked {
        compose.key(&KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn ctrl(compose: &mut Compose, code: KeyCode) -> Asked {
        compose.key(&KeyEvent::new(code, KeyModifiers::CONTROL))
    }

    fn write(compose: &mut Compose, text: &str) {
        for c in text.chars() {
            press(compose, KeyCode::Char(c));
        }
    }

    #[test]
    fn keys_type_in_the_focused_field_and_move_between_fields() {
        let mut compose = Compose::new("me@example.test".into());
        // As the view leaves it after drawing.
        compose.body_width.set(40);
        assert!(compose.untouched());
        write(&mut compose, "alex@example.test");
        press(&mut compose, KeyCode::Tab);
        assert_eq!(compose.focus, Field::Cc);
        // Enter in a field goes to the next one; Down and Up as well.
        press(&mut compose, KeyCode::Enter);
        press(&mut compose, KeyCode::Down);
        assert_eq!(compose.focus, Field::Subject);
        write(&mut compose, "Plans");
        press(&mut compose, KeyCode::Enter);
        assert_eq!(compose.focus, Field::Body);
        // In the text, Enter breaks the line, and Up from its first row
        // goes back to the subject.
        write(&mut compose, "Hi,");
        press(&mut compose, KeyCode::Enter);
        write(&mut compose, "see you.");
        assert_eq!(compose.body.text(), "Hi,\nsee you.");
        press(&mut compose, KeyCode::Up);
        assert_eq!(compose.focus, Field::Body);
        press(&mut compose, KeyCode::Up);
        assert_eq!(compose.focus, Field::Subject);
        press(&mut compose, KeyCode::BackTab);
        press(&mut compose, KeyCode::BackTab);
        press(&mut compose, KeyCode::BackTab);
        assert_eq!(compose.focus, Field::To);
        press(&mut compose, KeyCode::Up);
        assert_eq!(compose.focus, Field::To);
        assert_eq!(compose.to.text(), "alex@example.test");
        assert!(!compose.untouched());
        // Keys that are the interface's elsewhere just type here.
        write(&mut compose, "q");
        assert_eq!(compose.to.text(), "alex@example.testq");
    }

    #[test]
    fn esc_and_ctrl_c_close_and_ctrl_enter_ctrl_s_and_ctrl_j_send() {
        let mut compose = Compose::new(String::new());
        assert_eq!(press(&mut compose, KeyCode::Esc), Asked::Close);
        assert_eq!(ctrl(&mut compose, KeyCode::Char('c')), Asked::Close);
        assert_eq!(ctrl(&mut compose, KeyCode::Enter), Asked::Send);
        assert_eq!(ctrl(&mut compose, KeyCode::Char('s')), Asked::Send);
        assert_eq!(ctrl(&mut compose, KeyCode::Char('j')), Asked::Send);
        // AltGr types, as Windows reports it with Ctrl and Alt.
        let altgr = KeyEvent::new(
            KeyCode::Char('@'),
            KeyModifiers::CONTROL | KeyModifiers::ALT,
        );
        assert_eq!(compose.key(&altgr), Asked::Nothing);
        assert_eq!(compose.to.text(), "@");
        // While it is on its way, nothing changes it.
        compose.sending = Sending::InFlight;
        assert_eq!(press(&mut compose, KeyCode::Esc), Asked::Nothing);
        write(&mut compose, "x");
        assert_eq!(compose.to.text(), "@");
    }

    #[test]
    fn a_message_goes_only_to_addresses_it_can_read() {
        let mut compose = Compose::new(String::new());
        assert_eq!(compose.ready(), Err("Add someone to send this to.".into()));
        write(&mut compose, "alex@example.test, not-an-address");
        assert_eq!(
            compose.ready(),
            Err("This does not look like an address: not-an-address".into())
        );
        compose.to = Editor::default();
        compose.focus = Field::To;
        write(&mut compose, "ana@m\u{fc}nchen.de");
        assert_eq!(
            compose.ready(),
            Err(
                "Domains in another script are not accepted: ana@m\u{fc}nchen.de. Type the domain in its xn-- form."
                    .into()
            )
        );
        compose.to = Editor::default();
        write(&mut compose, "ana@xn--mnchen-3ya.de; Alex@Example.test");
        compose.focus = Field::Bcc;
        write(&mut compose, "alex@example.test");
        compose.focus = Field::Subject;
        write(&mut compose, "  Plans  ");
        compose.focus = Field::Body;
        write(&mut compose, "Hi");
        let outgoing = compose.ready().unwrap();
        assert_eq!(
            outgoing,
            Outgoing {
                kind: OutgoingKind::New,
                to: vec!["ana@xn--mnchen-3ya.de".into(), "Alex@Example.test".into()],
                cc: Vec::new(),
                bcc: vec!["alex@example.test".into()],
                subject: "Plans".into(),
                body: "Hi".into(),
                attachments: Vec::new(),
                draft: None,
                html: false,
            }
        );
        // The same person in two fields is looked up once.
        assert_eq!(
            outgoing.recipients(),
            ["ana@xn--mnchen-3ya.de", "Alex@Example.test"]
        );
    }

    fn answering() -> Answerable {
        Answerable {
            message_id: "m1".into(),
            from: Some("alias@example.test".into()),
            subject: "Plans".into(),
            sender: "Alex Reed".into(),
            to: vec!["alex@example.test".into()],
            cc: vec!["sam@example.test".into()],
            redirected_from: None,
            opened: true,
            files: vec![ReadingAttachment {
                message_id: "m1".into(),
                id: "a1".into(),
                name: "plan.pdf".into(),
                size: 24_576,
                inline: false,
            }],
        }
    }

    #[test]
    fn an_answer_opens_addressed_as_core_would_and_asks_no_subject() {
        let reply = Compose::answer("me@example.test".into(), AnswerKind::Reply, answering());
        assert_eq!(reply.from, "alias@example.test");
        assert_eq!(reply.to.text(), "alex@example.test");
        assert!(reply.cc.is_blank());
        assert_eq!(reply.focus, Field::Body);
        assert_eq!(reply.headers(), [Field::To, Field::Cc, Field::Bcc]);
        assert!(reply.untouched());

        let mut all = Compose::answer("me@example.test".into(), AnswerKind::ReplyAll, answering());
        assert_eq!(all.cc.text(), "sam@example.test");
        // Tab goes round the fields without a subject.
        let mut order = Vec::new();
        for _ in 0..4 {
            press(&mut all, KeyCode::Tab);
            order.push(all.focus);
        }
        assert_eq!(order, [Field::To, Field::Cc, Field::Bcc, Field::Body]);
        // Ctrl+Q leaves the original out, and puts it back.
        ctrl(&mut all, KeyCode::Char('q'));
        assert_eq!(all.kind.quote(), Quote::Omitted);
        ctrl(&mut all, KeyCode::Char('q'));
        assert_eq!(all.kind.quote(), Quote::Original);
        write(&mut all, "Count me in.");
        assert!(!all.untouched());
        let outgoing = all.ready().unwrap();
        assert_eq!(
            outgoing.kind,
            OutgoingKind::Reply {
                message_id: "m1".into(),
                everyone: true,
                quote: Quote::Original,
            }
        );
        assert_eq!(outgoing.subject, "");

        let forward = Compose::answer("me@example.test".into(), AnswerKind::Forward, answering());
        assert!(forward.to.is_blank() && forward.cc.is_blank());
        assert_eq!(forward.focus, Field::To);
        // An original that did not open has nothing to quote.
        let unopened = Answerable {
            opened: false,
            ..answering()
        };
        let mut reply = Compose::answer("me@example.test".into(), AnswerKind::Reply, unopened);
        ctrl(&mut reply, KeyCode::Char('q'));
        assert_eq!(reply.kind.quote(), Quote::Original);
    }

    #[test]
    fn completing_never_takes_away_what_was_typed() {
        let mut compose = Compose::new("me@example.test".into());
        ctrl(&mut compose, KeyCode::Char('a'));
        write(&mut compose, r"docs\pl");
        // As Windows lists them for "pl", whatever their case.
        let matches = vec![r"docs\Plans.txt".to_owned(), r"docs\plan.pdf".to_owned()];
        compose.completed(r"docs\pl", matches);
        let files = compose.files.as_ref().unwrap();
        assert_eq!(files.path.text(), r"docs\pl");
        assert_eq!(files.matches.len(), 2);
    }

    #[test]
    fn ctrl_a_lists_the_files_to_attach_more_or_take_one_away() {
        let mut compose =
            Compose::answer("me@example.test".into(), AnswerKind::Forward, answering());
        assert_eq!(ctrl(&mut compose, KeyCode::Char('a')), Asked::Nothing);
        assert!(compose.files.is_some());
        // Keys type the path; Tab asks to complete it, Enter to attach it.
        write(&mut compose, "~/re");
        assert_eq!(
            press(&mut compose, KeyCode::Tab),
            Asked::Complete("~/re".into())
        );
        compose.completed("~/re", vec!["~/report.pdf".into(), "~/reports/".into()]);
        let files = compose.files.as_ref().unwrap();
        assert_eq!(files.path.text(), "~/report");
        assert_eq!(files.matches.len(), 2);
        // Completions for a path typed on since come too late.
        write(&mut compose, ".");
        compose.completed("~/report", vec!["~/report.pdf".into()]);
        assert_eq!(compose.files.as_ref().unwrap().path.text(), "~/report.");
        compose.completed("~/report.", vec!["~/report.pdf".into()]);
        assert_eq!(compose.files.as_ref().unwrap().path.text(), "~/report.pdf");
        assert_eq!(
            press(&mut compose, KeyCode::Enter),
            Asked::Attach("~/report.pdf".into())
        );
        compose.attached(Err("Cannot attach ~/report.pdf: gone".into()));
        assert_eq!(
            compose.files.as_ref().unwrap().notice.as_deref(),
            Some("Cannot attach ~/report.pdf: gone")
        );
        compose.attached(Ok((PathBuf::from("/home/me/report.pdf"), 1_536)));
        assert!(compose.files.as_ref().unwrap().path.is_blank());
        assert!(!compose.untouched());
        let listed = compose.listed();
        assert_eq!(
            listed
                .iter()
                .map(|file| (file.name.as_str(), file.original, file.left_out))
                .collect::<Vec<_>>(),
            [("report.pdf", false, false), ("plan.pdf", true, false)]
        );
        // Up chooses the last file; Delete leaves the original's out, then
        // puts it back; on an attached one, it takes it away.
        press(&mut compose, KeyCode::Up);
        assert_eq!(compose.files.as_ref().unwrap().chosen, Some(1));
        press(&mut compose, KeyCode::Delete);
        assert!(compose.listed()[1].left_out);
        press(&mut compose, KeyCode::Up);
        press(&mut compose, KeyCode::Delete);
        assert_eq!(compose.listed().len(), 1);
        assert_eq!(compose.files.as_ref().unwrap().chosen, Some(0));
        // Typing goes back to the path; Esc puts the list away.
        write(&mut compose, "x");
        assert_eq!(compose.files.as_ref().unwrap().chosen, None);
        press(&mut compose, KeyCode::Esc);
        assert!(compose.files.is_none());
        compose.to = Editor::with("sam@example.test");
        let outgoing = compose.ready().unwrap();
        assert!(outgoing.attachments.is_empty());
        assert_eq!(
            outgoing.kind,
            OutgoingKind::Forward {
                message_id: "m1".into(),
                quote: Quote::Original,
                leave_out: vec!["a1".into()],
            }
        );
    }

    #[test]
    fn a_paste_keeps_its_lines_in_the_text_and_joins_them_in_a_field() {
        let mut compose = Compose::new(String::new());
        compose.paste("alex@example.test\r\nsam@example.test\n");
        assert_eq!(compose.to.text(), "alex@example.test, sam@example.test, ");
        compose.focus = Field::Subject;
        compose.paste("Plans\nfor May");
        assert_eq!(compose.subject.text(), "Plans for May");
        compose.focus = Field::Body;
        compose.paste("Hi,\r\n\tsee you\rthere\u{1b}[2J.");
        assert_eq!(compose.body.text(), "Hi,\n    see you\nthere[2J.");
        // The path of a file to attach is one line.
        ctrl(&mut compose, KeyCode::Char('a'));
        compose.paste("~/notes\n.txt");
        assert_eq!(compose.files.as_ref().unwrap().path.text(), "~/notes.txt");
        // On its way, nothing changes it.
        compose.files = None;
        compose.sending = Sending::InFlight;
        compose.paste("more");
        assert_eq!(compose.body.text(), "Hi,\n    see you\nthere[2J.");
    }

    /// A draft as Proton holds it: a reply with the original quoted under
    /// its text, and a file.
    fn draft() -> DraftContent {
        DraftContent {
            from: Some("alias@example.test".into()),
            to: vec!["alex@example.test".into()],
            cc: vec!["sam@example.test".into()],
            subject: "Re: Plans".into(),
            text: "Count me in.\n\n> When\tand where?".into(),
            attachments: vec![ruston_core::Attachment {
                id: "a1".into(),
                name: "plan\u{1b}[2J.pdf".into(),
                size: 24_576,
                ..ruston_core::Attachment::default()
            }],
            ..DraftContent::default()
        }
    }

    #[test]
    fn a_draft_opens_as_a_plain_message_untouched_until_it_changes() {
        let mut compose = Compose::reopened("me@example.test".into(), "d1".into(), draft());
        assert_eq!(compose.from, "alias@example.test");
        assert_eq!(compose.kind, OutgoingKind::New);
        assert!(compose.answering.is_none());
        assert_eq!(compose.to.text(), "alex@example.test");
        assert_eq!(compose.cc.text(), "sam@example.test");
        assert_eq!(compose.subject.text(), "Re: Plans");
        // It has its own subject, and a tab shows as spaces.
        assert_eq!(
            compose.headers(),
            [Field::To, Field::Cc, Field::Bcc, Field::Subject]
        );
        assert_eq!(compose.body.text(), "Count me in.\n\n> When    and where?");
        assert!(compose.untouched());
        // Ctrl+Q has no original to leave out: it is in the text already.
        ctrl(&mut compose, KeyCode::Char('q'));
        assert_eq!(compose.kind, OutgoingKind::New);
        // Left as it opened, it says what Proton holds, tab and all, and is
        // written over the same draft with nobody else to go to needed.
        let outgoing = compose.written().unwrap();
        assert_eq!(outgoing.draft.as_deref(), Some("d1"));
        assert_eq!(outgoing.body, "Count me in.\n\n> When\tand where?");
        assert!(!outgoing.html);
        // The keys type at the top of its text, above what it quotes.
        assert_eq!(compose.focus, Field::Body);
        write(&mut compose, "Yes! ");
        assert_eq!(
            compose.body.text(),
            "Yes! Count me in.\n\n> When    and where?"
        );
        assert!(!compose.untouched());
        assert_eq!(
            compose.written().unwrap().body,
            "Yes! Count me in.\n\n> When    and where?"
        );
        // A draft the account's address is gone from goes from the primary.
        let orphan = DraftContent {
            from: None,
            ..draft()
        };
        let compose = Compose::reopened("me@example.test".into(), "d1".into(), orphan);
        assert_eq!(compose.from, "me@example.test");
    }

    #[test]
    fn a_draft_written_as_html_keeps_its_html_until_its_text_changes() {
        let content = DraftContent {
            text: "Count me in.".into(),
            html: Some("<p>Count <b>me</b> in.</p>".into()),
            ..draft()
        };
        let mut compose = Compose::reopened("me@example.test".into(), "d1".into(), content);
        assert!(compose.draft.as_ref().unwrap().html);
        // Another subject leaves the text as it opened: the HTML goes back.
        compose.focus = Field::Subject;
        write(&mut compose, " for May");
        let outgoing = compose.written().unwrap();
        assert_eq!(outgoing.subject, "Re: Plans for May");
        assert_eq!(outgoing.body, "<p>Count <b>me</b> in.</p>");
        assert!(outgoing.html);
        // Once the text changes, what is typed is what it says.
        compose.focus = Field::Body;
        write(&mut compose, "!");
        let outgoing = compose.written().unwrap();
        assert_eq!(outgoing.body, "!Count me in.");
        assert!(!outgoing.html);
        // Typed back as it was, it is the draft's HTML again.
        press(&mut compose, KeyCode::Backspace);
        assert!(compose.written().unwrap().html);
    }

    #[test]
    fn the_files_a_draft_holds_are_listed_and_delete_marks_one_to_leave_it() {
        let mut compose = Compose::reopened("me@example.test".into(), "d1".into(), draft());
        ctrl(&mut compose, KeyCode::Char('a'));
        compose.attached(Ok((PathBuf::from("/home/me/notes.txt"), 12)));
        compose.attached(Ok((PathBuf::from("/home/me/more.txt"), 7)));
        let names = |compose: &Compose| -> Vec<(String, bool, bool)> {
            let listed = compose.listed().into_iter();
            listed
                .map(|file| (file.name, file.saved, file.left_out))
                .collect()
        };
        assert_eq!(
            names(&compose),
            [
                ("notes.txt".to_owned(), false, false),
                ("more.txt".to_owned(), false, false),
                ("plan[2J.pdf".to_owned(), true, false),
            ]
        );
        assert_eq!(compose.file_to_remove(), None);
        // Delete on the one the draft holds marks it to leave the draft,
        // which lists it still, and Delete again keeps it after all.
        press(&mut compose, KeyCode::Up);
        assert_eq!(compose.files.as_ref().unwrap().chosen, Some(2));
        press(&mut compose, KeyCode::Delete);
        assert_eq!(names(&compose)[2], ("plan[2J.pdf".to_owned(), true, true));
        assert_eq!(compose.files.as_ref().unwrap().chosen, Some(2));
        assert_eq!(compose.files.as_ref().unwrap().notice, None);
        assert_eq!(compose.file_to_remove(), Some(("d1", "a1")));
        press(&mut compose, KeyCode::Delete);
        assert_eq!(compose.file_to_remove(), None);
        // Only the files attached here are uploaded, and each is the
        // draft's own, under the ID Proton gave it, once it is there.
        let attachments = |compose: &Compose| compose.written().unwrap().attachments;
        assert_eq!(attachments(&compose).len(), 2);
        compose.file_saved("a2".into());
        assert_eq!(attachments(&compose), [PathBuf::from("/home/me/more.txt")]);
        assert_eq!(
            names(&compose),
            [
                ("more.txt".to_owned(), false, false),
                ("plan[2J.pdf".to_owned(), true, false),
                ("notes.txt".to_owned(), true, false),
            ]
        );
        // Only that one joined the draft here, for a discard to take back.
        assert_eq!(compose.draft.as_ref().unwrap().added(), ["a2"]);
        // A message that is no draft yet keeps its files to itself.
        let mut new = Compose::new(String::new());
        new.attached = vec![(PathBuf::from("notes.txt"), 12)];
        new.file_saved("a1".into());
        assert_eq!(new.attached.len(), 1);
        assert_eq!(new.file_to_remove(), None);
    }

    #[test]
    fn a_draft_with_a_file_to_lose_or_one_taken_since_is_changed() {
        let two = DraftContent {
            attachments: ["a1", "a2"]
                .map(|id| ruston_core::Attachment {
                    id: id.into(),
                    name: format!("{id}.pdf"),
                    size: 12,
                    ..ruston_core::Attachment::default()
                })
                .to_vec(),
            ..draft()
        };
        let mut compose = Compose::reopened("me@example.test".into(), "d1".into(), two);
        assert!(compose.untouched());
        // Both marked: closing would ask, and neither goes with the message.
        ctrl(&mut compose, KeyCode::Char('a'));
        press(&mut compose, KeyCode::Up);
        press(&mut compose, KeyCode::Delete);
        press(&mut compose, KeyCode::Up);
        press(&mut compose, KeyCode::Delete);
        assert!(!compose.untouched());
        assert!(compose.listed().iter().all(|file| file.left_out));
        // Each leaves the list as Proton takes it off, the first first, so
        // that trying again asks for none twice.
        assert_eq!(compose.file_to_remove(), Some(("d1", "a1")));
        compose.file_removed();
        assert_eq!(compose.file_to_remove(), Some(("d1", "a2")));
        compose.file_removed();
        assert_eq!(compose.file_to_remove(), None);
        compose.file_removed();
        let draft = compose.draft.as_ref().unwrap();
        assert!(draft.files.is_empty());
        assert_eq!(draft.removed, 2);
        // Nothing is left to write, and nothing was added to take back.
        assert!(compose.untouched());
        assert!(draft.added().is_empty());
        // A file the draft took here keeps it changed until it is saved.
        compose.attached = vec![(PathBuf::from("/home/me/notes.txt"), 12)];
        compose.file_saved("a3".into());
        assert!(compose.attached.is_empty());
        assert!(!compose.untouched());
    }

    #[test]
    fn a_message_is_saved_with_nobody_to_go_to_but_not_with_a_bad_address() {
        let mut compose = Compose::new(String::new());
        compose.focus = Field::Body;
        write(&mut compose, "Hi");
        assert_eq!(compose.ready(), Err("Add someone to send this to.".into()));
        let outgoing = compose.written().unwrap();
        assert!(outgoing.recipients().is_empty());
        assert_eq!((outgoing.body.as_str(), outgoing.draft), ("Hi", None));
        compose.focus = Field::To;
        write(&mut compose, "not-an-address");
        assert_eq!(
            compose.written(),
            Err("This does not look like an address: not-an-address".into())
        );
        // While it is being saved, nothing changes it, and the foot says so.
        compose.saving = true;
        write(&mut compose, "x");
        compose.paste("more");
        assert_eq!(press(&mut compose, KeyCode::Esc), Asked::Nothing);
        assert_eq!(compose.to.text(), "not-an-address");
        assert_eq!(compose.said(), Some("Saving in Drafts…"));
    }

    #[test]
    fn typing_clears_what_went_wrong_but_not_an_unconfirmed_send() {
        let mut compose = Compose::new(String::new());
        assert_eq!(compose.said(), None);
        compose.notice = Some("Add someone to send this to.".into());
        assert_eq!(compose.said(), Some("Add someone to send this to."));
        write(&mut compose, "a");
        assert_eq!(compose.said(), None);
        // A send that may have gone is said again once what went wrong
        // since is done with.
        compose.sending = Sending::Unconfirmed;
        assert_eq!(compose.said(), Some(UNCONFIRMED));
        compose.notice = Some("Add someone to send this to.".into());
        write(&mut compose, "b");
        assert_eq!(compose.said(), Some(UNCONFIRMED));
        compose.sending = Sending::InFlight;
        assert_eq!(compose.said(), Some("Sending…"));
    }
}

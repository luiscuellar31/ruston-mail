//! The terminal interface: folders, conversations and a reader in one screen,
//! drawn with ratatui over crossterm. Its state and keys live in `app`, how
//! it looks in `view`; this module owns the terminal, the session and the
//! event loop, and runs the work `app` hands out.

mod app;
mod command;
mod compose;
mod editor;
mod paste;
mod reading;
mod view;

use crate::cli::{Ctx, LoginArgs, TuiArgs};
use crate::commands;
use crate::mailbox::{Change, Mailbox, SendFailure};
use crate::terminal;
use app::{App, Effect, Message};
use clap::{Args, FromArgMatches};
use crossterm::event::EventStream;
use futures::{FutureExt, StreamExt};
use reading::Reading;
use ruston_core::mail::send::validate_attachments;
use ruston_core::{Client, Conversation, Error, Result};
use std::io::{self, IsTerminal};
use std::mem::ManuallyDrop;
use std::panic::AssertUnwindSafe;
use std::path::{MAIN_SEPARATOR_STR, PathBuf, is_separator};
use std::sync::Arc;
use std::thread::ThreadId;
use std::time::Duration;
use tokio::sync::mpsc::{self, UnboundedSender};
use tokio::task::{AbortHandle, JoinHandle};

/// How long quitting waits at most for what is still on its way.
const QUIT_WAIT: Duration = Duration::from_secs(3);

/// How long the interface may take to end once a signal asks it to: what
/// quitting waits, and a little to put the terminal back.
const END_WAIT: Duration = QUIT_WAIT.saturating_add(Duration::from_secs(1));

/// Whether standard input and output are both a terminal, as the interface
/// needs: it reads keys from one and draws over the other.
pub(crate) fn has_terminal() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

/// Opens the interface and runs it until it is closed. Signing in, when no
/// session is saved, happens first, as text. The terminal is put back as it
/// was however the interface ends: a panic of its loop does so too, before
/// it is reported.
pub(crate) async fn run(ctx: &Ctx, args: &TuiArgs) -> Result<()> {
    let mailbox = if ctx.demo {
        Mailbox::demo()
    } else {
        Mailbox::Proton(Arc::new(signed_in(ctx).await?))
    };
    let mut app = App::new(mailbox.account());
    app.marks_read = !args.keep_unread;
    app.sender = mailbox.sender();
    let theme = view::Theme::from_env();
    // It listens from before the interface opens: a signal that came before
    // it did would reach only the loop it is there to end.
    let end = tokio::spawn(end_if_stuck(EndSignals::listen()?));
    // Never dropped: see `restore`, which does what its drop would.
    let mut terminal = ManuallyDrop::new(ratatui::try_init()?);
    report_panics_of(std::thread::current().id());
    mark_pastes(true);
    capture_mouse(true);
    crate::interrupt::interface_open(true);
    let mut tasks = Tasks::default();
    let result = run_loop(&mut terminal, &mut app, &theme, &mailbox, &mut tasks).await;
    // Whether it was quit or failed, as reading a terminal that closed does.
    if tasks.busy() {
        app.notice = Some("Finishing what is on its way…".to_owned());
        // A terminal that has closed draws nothing; what is on its way still
        // finishes.
        let _ = terminal.draw(|frame| view::draw(frame, &app, &theme));
    }
    tasks.finish(&mailbox, QUIT_WAIT).await;
    restore();
    end.abort();
    crate::interrupt::interface_open(false);
    // Back to the default hook, which reports any panic as usual.
    drop(std::panic::take_hook());
    result
}

/// Puts the terminal back as it was, as far as it still answers. Ratatui's
/// own `restore`, and its `Terminal` when dropped, report a failure on
/// standard error, which panics where that is a terminal that closed.
fn restore() {
    capture_mouse(false);
    mark_pastes(false);
    let _ = ratatui::try_restore();
    let _ = crossterm::execute!(io::stdout(), crossterm::cursor::Show);
}

/// Reports only the panics of the interface's loop, on `loop_thread`, once
/// the terminal is put back. A task that panics answers with a message instead, and the
/// interface goes on with its screen, which a report would draw over.
fn report_panics_of(loop_thread: ThreadId) {
    // The one `ratatui::try_init` installs, whose place `restore` takes.
    drop(std::panic::take_hook());
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if std::thread::current().id() == loop_thread {
            restore();
            report(info);
        }
    }));
}

/// Asks the terminal to report the mouse's clicks and wheel, or to stop.
/// While it reports them, most terminals select text only with a key held
/// as it is dragged, such as Shift.
fn capture_mouse(on: bool) {
    use crossterm::event::{DisableMouseCapture, EnableMouseCapture};
    let _ = if on {
        crossterm::execute!(io::stdout(), EnableMouseCapture)
    } else {
        crossterm::execute!(io::stdout(), DisableMouseCapture)
    };
}

/// Asks the terminal to mark what is pasted, or to stop, so a paste comes
/// whole, as one event, rather than as a key for each character: on Unix,
/// crossterm's reader stops after the first kilobyte of keys that come at
/// once, until another key comes, while a marked paste it reads to its end.
/// Windows reads keys from the console, which marks no pastes, so nothing is
/// asked there. Where nothing marks them, [`paste::read_together`] makes a
/// paste of the keys that come all at once.
#[cfg(unix)]
fn mark_pastes(on: bool) {
    use crossterm::event::{DisableBracketedPaste, EnableBracketedPaste};
    let _ = if on {
        crossterm::execute!(io::stdout(), EnableBracketedPaste)
    } else {
        crossterm::execute!(io::stdout(), DisableBracketedPaste)
    };
}

#[cfg(not(unix))]
fn mark_pastes(_on: bool) {}

/// The profile's saved session, after signing in as `ruston-cli login` does
/// when there is none.
async fn signed_in(ctx: &Ctx) -> Result<Client> {
    match Client::resume(&ctx.profile).await {
        Err(Error::Unauthorized) => {
            terminal::eprintln!("No session is saved for this profile: sign in first.");
            commands::auth::login(ctx, login_options()?).await?;
            Client::resume(&ctx.profile).await
        }
        resumed => resumed,
    }
}

/// What `ruston-cli login` takes when given no options: the secrets that
/// may be in the environment, and nothing else.
fn login_options() -> Result<LoginArgs> {
    let matches = LoginArgs::augment_args(clap::Command::new("login"))
        .try_get_matches_from(["login"])
        .map_err(|error| Error::Other(error.to_string()))?;
    LoginArgs::from_arg_matches(&matches).map_err(|error| Error::Other(error.to_string()))
}

/// Draws, then waits for a key or for an answer to work handed out, until
/// the person quits or the terminal stops sending events. A resize needs no
/// message: the next draw fits the new size. Any other event that asks for
/// nothing, such as a key let go of, changes nothing, so the screen is not
/// drawn again for it. The mouse moving asks for nothing, so it never
/// reaches the loop, which would draw again for every cell it crosses.
async fn run_loop(
    terminal: &mut ratatui::DefaultTerminal,
    app: &mut App,
    theme: &view::Theme,
    mailbox: &Mailbox,
    tasks: &mut Tasks,
) -> Result<()> {
    let (sender, mut answers) = mpsc::unbounded_channel();
    let mut events = EventStream::new().filter(|event| std::future::ready(!moves(event)));
    let mut ending = EndSignals::listen()?;
    for effect in app.start() {
        tasks.run(effect, mailbox, &sender);
    }
    let mut changed = true;
    while !app.quit {
        if changed {
            terminal.draw(|frame| view::draw(frame, app, theme))?;
        }
        let read = tokio::select! {
            event = events.next() => match event {
                Some(event) => paste::read_together(event?, &mut events, app.typing()).await?,
                None => break,
            },
            Some(answer) = answers.recv() => {
                changed = true;
                for effect in app.update(answer) {
                    tasks.run(effect, mailbox, &sender);
                }
                continue;
            }
            () = ending.next() => break,
        };
        changed = false;
        // One at a time: what a key does depends on what the last one did.
        for event in read {
            if app.quit {
                break;
            }
            if suspends(&event) {
                suspend(terminal)?;
                changed = true;
                continue;
            }
            changed |= matches!(event, crossterm::event::Event::Resize(..));
            if let Some(message) = app.message_for(&event) {
                changed = true;
                for effect in app.update(message) {
                    tasks.run(effect, mailbox, &sender);
                }
            }
        }
    }
    Ok(())
}

/// The signals that ask a program to end, as `kill` or `timeout` send them
/// or a terminal that closes does. Ctrl+C typed in the interface comes as a
/// key, and an interrupt sent from outside as one of these. The interface
/// ends on them as when it is quit: what is on its way finishes and the
/// terminal is put back, where their default would leave it in raw mode, on
/// the alternate screen and reporting the mouse.
#[cfg(unix)]
struct EndSignals {
    terminate: tokio::signal::unix::Signal,
    hang_up: tokio::signal::unix::Signal,
    interrupt: tokio::signal::unix::Signal,
}

#[cfg(unix)]
impl EndSignals {
    fn listen() -> io::Result<Self> {
        use tokio::signal::unix::{SignalKind, signal};
        Ok(Self {
            terminate: signal(SignalKind::terminate())?,
            hang_up: signal(SignalKind::hangup())?,
            interrupt: signal(SignalKind::interrupt())?,
        })
    }

    /// Waits for any of them.
    async fn next(&mut self) {
        tokio::select! {
            _ = self.terminate.recv() => {}
            _ = self.hang_up.recv() => {}
            _ = self.interrupt.recv() => {}
        }
    }
}

/// Windows ends a console program on its own events, not on these signals.
#[cfg(not(unix))]
struct EndSignals;

#[cfg(not(unix))]
impl EndSignals {
    fn listen() -> io::Result<Self> {
        Ok(Self)
    }

    async fn next(&mut self) {
        std::future::pending().await
    }
}

/// Ends the program if a signal asks the interface to end and its loop does
/// not. Reading a terminal as it closes, crossterm may go on without end, on
/// the loop's own thread, where nothing can stop it. What was on its way,
/// on other threads, has had by then as long to finish as quitting gives it.
async fn end_if_stuck(mut ending: EndSignals) {
    ending.next().await;
    tokio::time::sleep(END_WAIT).await;
    std::process::exit(0);
}

/// Whether `event` is the mouse moving, with a button held or none.
fn moves(event: &io::Result<crossterm::event::Event>) -> bool {
    use crossterm::event::{Event, MouseEventKind};
    matches!(event, Ok(Event::Mouse(mouse))
        if matches!(mouse.kind, MouseEventKind::Moved | MouseEventKind::Drag(_)))
}

/// Where an attachment is saved: the Downloads folder the system names, as
/// the desktop saves into, or else `~/Downloads` when there is one, or else
/// the current folder, as `ruston-cli attachments download` saves into.
fn downloads_folder() -> io::Result<std::path::PathBuf> {
    let user = directories::UserDirs::new();
    if let Some(folder) = user.as_ref().and_then(|dirs| dirs.download_dir()) {
        return Ok(folder.to_path_buf());
    }
    if let Some(folder) = user.map(|dirs| dirs.home_dir().join("Downloads"))
        && folder.is_dir()
    {
        return Ok(folder);
    }
    std::env::current_dir()
}

/// The path `typed` names: under the home folder when it starts with `~`,
/// as a shell has it.
fn typed_path(typed: &str) -> PathBuf {
    let typed = typed.trim();
    let home = || directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
    match typed.strip_prefix('~') {
        Some("") => home().unwrap_or_else(|| PathBuf::from(typed)),
        Some(rest) if rest.starts_with(is_separator) => {
            home().map_or_else(|| PathBuf::from(typed), |home| home.join(&rest[1..]))
        }
        _ => PathBuf::from(typed),
    }
}

/// The file the path `typed` names, with its size, once core finds it can
/// go with a message beside the files `attached`, as it checks them before
/// sending; or what keeps it from going. The file system is asked on the
/// blocking pool, since a share that stopped answering would hold up the
/// interface.
async fn attachable(
    typed: &str,
    attached: Vec<PathBuf>,
) -> std::result::Result<(PathBuf, u64), String> {
    let path = typed_path(typed);
    let mut all = attached;
    all.push(path.clone());
    validate_attachments(&all)
        .await
        .map_err(|error| refused(&error))?;
    let read = path.clone();
    match tokio::task::spawn_blocking(move || std::fs::metadata(read).map(|file| file.len())).await
    {
        Ok(Ok(size)) => Ok((path, size)),
        Ok(Err(error)) => Err(format!("Cannot attach {}: {error}", path.display())),
        Err(error) => Err(error.to_string()),
    }
}

/// What the attachments say when core refuses a file.
fn refused(error: &Error) -> String {
    const MIB: usize = 1024 * 1024;
    match error {
        Error::AttachmentUnavailable { path, source } => {
            format!("Cannot attach {}: {source}", path.display())
        }
        Error::AttachmentTooLarge { limit } => {
            format!("Each file can be at most {} MiB.", limit / MIB)
        }
        Error::AttachmentBatchTooLarge { limit } => {
            format!("The files can come to at most {} MiB.", limit / MIB)
        }
        other => other.to_string(),
    }
}

/// Why a message was not saved in Drafts. An answer that never came leaves
/// it unknown whether Proton saved it, and saving again could leave two.
fn unsaved(error: &Error) -> String {
    match error {
        Error::Http(http) if http.is_timeout() => {
            "Proton did not answer in time. Check Drafts before saving it again.".to_owned()
        }
        other => other.to_string(),
    }
}

/// The paths `typed`, a path being typed, may go on as: each name in its
/// folder that begins as its last part does, whatever its case where the
/// file system ignores case, a folder's ending in a separator. Names that
/// begin with a dot come only when that part does. At most a hundred, in
/// order.
fn completions(typed: &str) -> Vec<String> {
    let split = typed.rfind(is_separator).map_or(0, |at| at + 1);
    let (folder, start) = typed.split_at(split);
    let read = if folder.is_empty() {
        PathBuf::from(".")
    } else {
        typed_path(folder)
    };
    let Ok(entries) = std::fs::read_dir(read) else {
        return Vec::new();
    };
    let begins = |name: &str| {
        if cfg!(windows) {
            name.to_lowercase().starts_with(&start.to_lowercase())
        } else {
            name.starts_with(start)
        }
    };
    let mut matches: Vec<String> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().into_string().ok()?;
            let hidden = name.starts_with('.') && !start.starts_with('.');
            (!hidden && begins(&name)).then(|| {
                let mark = if entry.path().is_dir() {
                    MAIN_SEPARATOR_STR
                } else {
                    ""
                };
                format!("{folder}{name}{mark}")
            })
        })
        .collect();
    matches.sort();
    matches.truncate(100);
    matches
}

/// Opens `url` in the default browser, as signing in opens a challenge,
/// with nothing to read from the terminal the interface holds, and waits for
/// the opener on a thread of its own, so it leaves nothing behind.
fn open_link(url: &str) -> io::Result<()> {
    let mut opener = crate::hv::browser_command(url)?
        .stdin(std::process::Stdio::null())
        .spawn()?;
    std::thread::spawn(move || opener.wait());
    Ok(())
}

/// Whether `event` is Ctrl+Z, which suspends the interface where the shell
/// has job control, as it suspends any program there. In raw mode the
/// terminal sends it as a key instead of stopping the process.
#[cfg(unix)]
fn suspends(event: &crossterm::event::Event) -> bool {
    use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};
    matches!(event, Event::Key(key) if key.kind != KeyEventKind::Release
        && key.code == KeyCode::Char('z')
        && key.modifiers.contains(KeyModifiers::CONTROL))
}

/// Windows has no job control, so Ctrl+Z stays a key.
#[cfg(not(unix))]
fn suspends(_event: &crossterm::event::Event) -> bool {
    false
}

/// Puts the terminal back as the shell had it and stops the process, as
/// Ctrl+Z does to any program. Once the shell resumes it, it takes the
/// terminal again through a new `Terminal`, which draws everything anew:
/// clearing the old one would ask the terminal where its cursor is, an
/// answer the event stream's reader can hold up until the next key.
#[cfg(unix)]
fn suspend(terminal: &mut ratatui::DefaultTerminal) -> Result<()> {
    use crossterm::terminal::{Clear, ClearType, EnterAlternateScreen};
    terminal.show_cursor()?;
    capture_mouse(false);
    mark_pastes(false);
    ratatui::try_restore()?;
    signal_hook::low_level::raise(signal_hook::consts::SIGTSTP)?;
    crossterm::terminal::enable_raw_mode()?;
    crossterm::execute!(io::stdout(), EnterAlternateScreen, Clear(ClearType::All))?;
    mark_pastes(true);
    capture_mouse(true);
    *terminal = ratatui::Terminal::new(ratatui::backend::CrosstermBackend::new(io::stdout()))?;
    Ok(())
}

/// Nothing suspends where `suspends` never says so.
#[cfg(not(unix))]
fn suspend(_terminal: &mut ratatui::DefaultTerminal) -> Result<()> {
    Ok(())
}

/// The task still running each kind of effect, if any.
#[derive(Default)]
struct Tasks {
    places: Option<AbortHandle>,
    list: Option<AbortHandle>,
    conversation: Option<AbortHandle>,
    /// A draft being opened to go on writing it.
    draft: Option<AbortHandle>,
    protection: Option<AbortHandle>,
    /// A file being checked or a path being completed for the editor.
    files: Option<AbortHandle>,
    /// The changes and links on their way, which quitting waits for.
    writes: Vec<JoinHandle<()>>,
}

impl Tasks {
    /// Runs `effect` as [`spawn`] does. A read aborts the task still running
    /// one of its kind, whose answer would come too late or be overtaken;
    /// that is safe, and a token refresh that one of them starts finishes on
    /// a task of its own. A change to a conversation, emptying a folder,
    /// sending a message, saving a draft, or adding a file to one or taking
    /// one off it changes the account, and opening a link starts a browser,
    /// so each always runs to its end: stopped halfway, nobody would know
    /// whether it happened.
    fn run(&mut self, effect: Effect, mailbox: &Mailbox, answers: &UnboundedSender<Message>) {
        let running = match effect {
            Effect::Places => &mut self.places,
            Effect::Conversations { .. } | Effect::Search { .. } | Effect::LocalSearch { .. } => {
                &mut self.list
            }
            Effect::Conversation { .. } => &mut self.conversation,
            Effect::Draft { .. } => &mut self.draft,
            Effect::Protection { .. } => &mut self.protection,
            Effect::Attach { .. } | Effect::Complete { .. } => &mut self.files,
            Effect::MarkRead { .. }
            | Effect::Change { .. }
            | Effect::Empty { .. }
            | Effect::Send(_)
            | Effect::SaveDraft(_)
            | Effect::RemoveFromDraft { .. }
            | Effect::AttachToDraft { .. }
            | Effect::DiscardAdded { .. }
            | Effect::OpenLink { .. }
            | Effect::SaveAttachment { .. } => {
                self.writes.retain(|write| !write.is_finished());
                self.writes.push(spawn(effect, mailbox, answers));
                return;
            }
        };
        let task = spawn(effect, mailbox, answers).abort_handle();
        if let Some(before) = running.replace(task) {
            before.abort();
        }
    }

    /// Whether a change or a link is still on its way.
    fn busy(&self) -> bool {
        self.writes.iter().any(|write| !write.is_finished())
    }

    /// Waits, for at most `limit`, for the changes still on their way, then
    /// for a token refresh under way, which ending the program would cut
    /// short: a change half made, or the session lost.
    async fn finish(self, mailbox: &Mailbox, limit: Duration) {
        let finished = async {
            futures::future::join_all(self.writes).await;
            mailbox.settle().await;
        };
        let _ = tokio::time::timeout(limit, finished).await;
    }
}

/// Runs `effect` in a task of its own, which sends its answer back as a
/// message. Quitting waits a little for those that change the account, and
/// for no other.
fn spawn(effect: Effect, mailbox: &Mailbox, answers: &UnboundedSender<Message>) -> JoinHandle<()> {
    let (mailbox, answers) = (mailbox.clone(), answers.clone());
    let stopped = stopped(&effect);
    tokio::spawn(async move {
        let answer = guarded(answer(effect, &mailbox), stopped).await;
        let _ = answers.send(answer);
    })
}

/// What makes the message that answers `effect` should a bug stop it, out
/// of what went wrong. The message being written waits for the answer to a
/// step of its sending or saving, so it gets that one, and can go on: what
/// was on its way may have reached Proton all the same.
fn stopped(effect: &Effect) -> fn(String) -> Message {
    match effect {
        Effect::Send(_) => |_| Message::Sent(Err(SendFailure::Unconfirmed)),
        Effect::SaveDraft(_) => |why| {
            Message::Saved(Err(format!(
                "something went wrong: {why}. Check Drafts before saving it again."
            )))
        },
        Effect::RemoveFromDraft { .. } => |why| Message::RemovedFromDraft(Err(why)),
        Effect::AttachToDraft { .. } => |why| Message::AttachedToDraft(Err(why)),
        _ => Message::Failed,
    }
}

/// The message `work` answers with, or, should it panic, the one `stopped`
/// makes of what went wrong: a bug then stops one task, not the interface.
async fn guarded(work: impl Future<Output = Message>, stopped: fn(String) -> Message) -> Message {
    AssertUnwindSafe(work)
        .catch_unwind()
        .await
        .unwrap_or_else(|panic| {
            let said = panic
                .downcast_ref::<&str>()
                .map(|text| (*text).to_owned())
                .or_else(|| panic.downcast_ref::<String>().cloned());
            stopped(said.unwrap_or_else(|| "a task stopped".to_owned()))
        })
}

/// What `effect` comes to once done, as the message that answers it.
async fn answer(effect: Effect, mailbox: &Mailbox) -> Message {
    match effect {
        Effect::Places => {
            Message::PlacesLoaded(mailbox.places().await.map_err(|error| error.to_string()))
        }
        Effect::Conversations {
            request,
            place,
            page,
            pages,
        } => Message::ConversationsLoaded {
            request,
            page,
            result: pages_together(page, pages, |page| mailbox.conversations(&place, page))
                .await
                .map_err(|error| error.to_string()),
        },
        Effect::Search {
            request,
            opts,
            page,
            pages,
        } => Message::ConversationsLoaded {
            request,
            page,
            result: pages_together(page, pages, |page| mailbox.search(&opts, page))
                .await
                .map_err(|error| error.to_string()),
        },
        Effect::LocalSearch { request, opts } => Message::ConversationsLoaded {
            request,
            page: 0,
            result: mailbox
                .search_local(&opts)
                .await
                .map_err(|error| error.to_string()),
        },
        Effect::MarkRead { id, place } => {
            let result = mailbox
                .change(std::slice::from_ref(&id), &place, &Change::Read(true))
                .await;
            Message::MarkedRead {
                id,
                result: result.map_err(|error| error.to_string()),
            }
        }
        Effect::Change { ids, place, change } => {
            let result = mailbox.change(&ids, &place, &change).await;
            Message::Changed {
                change,
                ids,
                place,
                result: result.map_err(|error| error.to_string()),
            }
        }
        Effect::Protection { request, addresses } => Message::Protected {
            request,
            checks: mailbox.protection(&addresses).await,
        },
        Effect::Send(outgoing) => Message::Sent(mailbox.send(&outgoing).await),
        Effect::SaveDraft(outgoing) => Message::Saved(
            mailbox
                .save(&outgoing)
                .await
                .map_err(|error| unsaved(&error)),
        ),
        Effect::RemoveFromDraft { id, attachment } => Message::RemovedFromDraft(
            mailbox
                .remove_from_draft(&id, &[attachment])
                .await
                .map_err(|error| error.to_string()),
        ),
        Effect::AttachToDraft { id, file } => Message::AttachedToDraft(
            mailbox
                .attach_to_draft(&id, &file)
                .await
                .map_err(|error| refused(&error)),
        ),
        Effect::DiscardAdded {
            id,
            attachments,
            left,
        } => Message::AddedDiscarded {
            left,
            result: mailbox
                .remove_from_draft(&id, &attachments)
                .await
                .map_err(|error| error.to_string()),
        },
        Effect::Draft { request, id } => {
            let result = mailbox.draft(&id).await;
            Message::DraftOpened {
                request,
                id,
                result: result.map_err(|error| error.to_string()),
            }
        }
        Effect::Attach {
            request,
            typed,
            attached,
        } => Message::Attached {
            request,
            result: attachable(&typed, attached).await,
        },
        Effect::Complete { request, typed } => {
            let looked = typed.clone();
            let matches = tokio::task::spawn_blocking(move || completions(&looked))
                .await
                .unwrap_or_default();
            Message::Completions {
                request,
                typed,
                matches,
            }
        }
        Effect::Empty { place, name } => Message::Emptied {
            name,
            result: mailbox
                .empty(&place)
                .await
                .map_err(|error| error.to_string()),
        },
        Effect::OpenLink { url } => {
            Message::LinkOpened(open_link(&url).map_err(|error| error.to_string()))
        }
        Effect::SaveAttachment {
            message_id,
            attachment_id,
            name,
        } => {
            let result = match downloads_folder() {
                Ok(folder) => mailbox
                    .save_attachment(&message_id, &attachment_id, &folder)
                    .await
                    .map(|path| path.display().to_string())
                    .map_err(|error| error.to_string()),
                Err(error) => Err(error.to_string()),
            };
            Message::AttachmentSaved { name, result }
        }
        // The reading is made here, off the loop: a large HTML body
        // takes a while to turn into text.
        Effect::Conversation { request, id } => Message::ConversationLoaded {
            request,
            result: mailbox
                .conversation(&id)
                .await
                .map(|(conversation, messages)| {
                    Reading::new(&conversation, &messages, &mailbox.own_addresses())
                })
                .map_err(|error| error.to_string()),
        },
    }
}

/// Page `first` and the `count - 1` after it, as `page` gives each, as one
/// page: their conversations in order, each once although mail coming in
/// meanwhile pushes some onto the next page, with how many there are in all
/// as the last one said. It asks for no page past the end.
async fn pages_together<F, Asked>(
    first: u32,
    count: u32,
    mut page: F,
) -> Result<(u32, Vec<Conversation>)>
where
    F: FnMut(u32) -> Asked,
    Asked: Future<Output = Result<(u32, Vec<Conversation>)>>,
{
    let (mut total, mut listed) = page(first).await?;
    for next in first.saturating_add(1)..first.saturating_add(count) {
        if listed.len() >= usize::try_from(total).unwrap_or(usize::MAX) {
            break;
        }
        let (now, more) = page(next).await?;
        total = now;
        if more.is_empty() {
            break;
        }
        for conversation in more {
            if listed.iter().all(|known| known.id != conversation.id) {
                listed.push(conversation);
            }
        }
    }
    Ok((total, listed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn an_interrupt_sent_from_outside_ends_the_interface_as_kill_does() {
        // `kill -INT` or `timeout -s INT`, not Ctrl+C typed in the interface:
        // its default would end the program with the terminal still raw.
        let mut ending = EndSignals::listen().unwrap();
        signal_hook::low_level::raise(signal_hook::consts::SIGINT).unwrap();
        assert!(
            tokio::time::timeout(Duration::from_secs(5), ending.next())
                .await
                .is_ok(),
            "the interface went on"
        );
    }

    #[tokio::test]
    async fn pages_asked_together_list_each_conversation_once_and_stop_at_the_end() {
        let conversation = |n: usize| Conversation {
            id: format!("c{n}"),
            ..Conversation::default()
        };
        // Two conversations came in after the first page was read, so the
        // second starts with the last two of the first.
        let asked = std::cell::RefCell::new(Vec::new());
        let (total, listed) = pages_together(0, 3, |page| {
            asked.borrow_mut().push(page);
            let rows: Vec<Conversation> = match page {
                0 => (0..50).map(conversation).collect(),
                1 => (48..98).map(conversation).collect(),
                _ => (98..100).map(conversation).collect(),
            };
            async move { Ok((if page == 0 { 98 } else { 100 }, rows)) }
        })
        .await
        .unwrap();
        assert_eq!(total, 100);
        let ids: Vec<String> = (0..100).map(|n| format!("c{n}")).collect();
        assert_eq!(listed.iter().map(|c| c.id.clone()).collect::<Vec<_>>(), ids);
        assert_eq!(*asked.borrow(), [0, 1, 2]);

        // A list that ends on the first page asks for no other.
        asked.borrow_mut().clear();
        let (total, listed) = pages_together(0, 4, |page| {
            asked.borrow_mut().push(page);
            async move { Ok((3, (0..3).map(conversation).collect())) }
        })
        .await
        .unwrap();
        assert_eq!((total, listed.len()), (3, 3));
        assert_eq!(*asked.borrow(), [0]);

        // One page asked fails them all.
        let failed = pages_together(0, 2, |page| async move {
            if page == 0 {
                Ok((100, (0..50).map(conversation).collect()))
            } else {
                Err(Error::Other("offline".into()))
            }
        })
        .await;
        assert!(failed.is_err());
    }

    #[tokio::test]
    async fn a_new_effect_aborts_the_task_still_running_one_of_its_kind() {
        let (sender, mut answers) = mpsc::unbounded_channel();
        let mut tasks = Tasks::default();
        let mailbox = Mailbox::demo();
        // The test's runtime runs none of them until it waits.
        for request in [1, 2] {
            let id = "no-such-conversation".to_owned();
            tasks.run(Effect::Conversation { request, id }, &mailbox, &sender);
        }
        tasks.run(Effect::Places, &mailbox, &sender);
        drop(sender);
        let mut seen = Vec::new();
        while let Some(answer) = answers.recv().await {
            seen.push(match answer {
                Message::ConversationLoaded { request, .. } => format!("conversation {request}"),
                Message::PlacesLoaded(_) => "places".to_owned(),
                other => panic!("{other:?}"),
            });
        }
        seen.sort();
        assert_eq!(seen, ["conversation 2", "places"]);
    }

    fn outgoing() -> crate::mailbox::Outgoing {
        crate::mailbox::Outgoing {
            kind: crate::mailbox::OutgoingKind::New,
            to: vec!["sam@proton.me".into()],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: "Plans".into(),
            body: "See you there.".into(),
            attachments: Vec::new(),
            draft: None,
            html: false,
        }
    }

    async fn panics(text: &str) -> Message {
        panic!("{text}")
    }

    #[tokio::test]
    async fn a_task_that_panics_answers_with_what_went_wrong() {
        let answer = guarded(panics("the renderer broke"), Message::Failed).await;
        assert!(
            matches!(&answer, Message::Failed(said) if said == "the renderer broke"),
            "{answer:?}"
        );
        let answer = guarded(async { Message::Quit }, Message::Failed).await;
        assert!(matches!(answer, Message::Quit), "{answer:?}");
    }

    #[tokio::test]
    async fn a_message_whose_task_panics_gets_the_answer_it_waits_for() {
        let outgoing = outgoing();
        let steps = [
            Effect::Send(outgoing.clone()),
            Effect::SaveDraft(outgoing),
            Effect::RemoveFromDraft {
                id: "d1".into(),
                attachment: "a1".into(),
            },
            Effect::AttachToDraft {
                id: "d1".into(),
                file: "notes.txt".into(),
            },
        ];
        let mut answers = Vec::new();
        for step in &steps {
            answers.push(guarded(panics("it broke"), stopped(step)).await);
        }
        // Sent or saved, it may have been all the same.
        assert!(
            matches!(
                &answers[..],
                [
                    Message::Sent(Err(SendFailure::Unconfirmed)),
                    Message::Saved(Err(saved)),
                    Message::RemovedFromDraft(Err(removed)),
                    Message::AttachedToDraft(Err(attached)),
                ] if saved.contains("Check Drafts") && removed == "it broke" && attached == "it broke"
            ),
            "{answers:?}"
        );
    }

    #[tokio::test]
    async fn quitting_waits_a_while_for_the_changes_on_their_way() {
        let (sender, mut answers) = mpsc::unbounded_channel();
        let mut tasks = Tasks::default();
        let mailbox = Mailbox::demo();
        let change = Effect::Change {
            ids: vec!["conv-demo-01".into()],
            place: "0".into(),
            change: Change::Star(false),
        };
        tasks.run(change, &mailbox, &sender);
        // The test's runtime has not run it yet.
        assert!(tasks.busy());
        assert!(answers.try_recv().is_err());
        tasks.finish(&mailbox, Duration::from_secs(5)).await;
        assert!(matches!(
            answers.try_recv(),
            Ok(Message::Changed { result: Ok(()), .. })
        ));

        // One that never ends holds quitting up only so long.
        let mut stuck = Tasks::default();
        stuck
            .writes
            .push(tokio::spawn(std::future::pending::<()>()));
        let started = std::time::Instant::now();
        stuck.finish(&mailbox, Duration::from_millis(100)).await;
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[tokio::test]
    async fn a_file_to_attach_is_checked_as_core_checks_it_before_sending() {
        let folder = std::env::temp_dir().join(format!(
            "ruston-tui-attach-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(folder.join("notes")).unwrap();
        std::fs::write(folder.join("plan.pdf"), b"plan").unwrap();
        std::fs::write(folder.join("Plans.txt"), b"plans").unwrap();
        std::fs::write(folder.join(".hidden"), b"").unwrap();
        let typed = |name: &str| format!("{}{MAIN_SEPARATOR_STR}{name}", folder.display());

        let (path, size) = attachable(&typed("plan.pdf"), Vec::new()).await.unwrap();
        assert_eq!((path, size), (folder.join("plan.pdf"), 4));
        let missing = attachable(&typed("gone.pdf"), Vec::new())
            .await
            .unwrap_err();
        assert!(missing.starts_with("Cannot attach "), "{missing}");
        let folder_refused = attachable(&typed("notes"), Vec::new()).await.unwrap_err();
        assert!(folder_refused.contains("regular file"), "{folder_refused}");

        // A folder ends in a separator; dotted names come only when asked.
        assert_eq!(
            completions(&typed("n")),
            [format!("{}{MAIN_SEPARATOR_STR}", typed("notes"))]
        );
        assert!(
            completions(&typed(""))
                .iter()
                .all(|name| !name.contains(".hidden"))
        );
        assert_eq!(completions(&typed(".h")), [typed(".hidden")]);
        let plans = completions(&typed("pl"));
        if cfg!(windows) {
            assert_eq!(plans, [typed("Plans.txt"), typed("plan.pdf")]);
        } else {
            assert_eq!(plans, [typed("plan.pdf")]);
        }
        assert!(completions(&typed("zz")).is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_tilde_names_the_home_folder() {
        let home = directories::BaseDirs::new()
            .unwrap()
            .home_dir()
            .to_path_buf();
        assert_eq!(typed_path("~"), home);
        assert_eq!(typed_path(" ~/notes.txt "), home.join("notes.txt"));
        assert_eq!(typed_path("plain.txt"), PathBuf::from("plain.txt"));
        assert_eq!(typed_path("~other"), PathBuf::from("~other"));
    }

    #[tokio::test]
    async fn quitting_waits_for_a_message_on_its_way() {
        let (sender, mut answers) = mpsc::unbounded_channel();
        let mut tasks = Tasks::default();
        let mailbox = Mailbox::demo();
        let outgoing = outgoing();
        tasks.run(Effect::Send(outgoing.clone()), &mailbox, &sender);
        assert!(tasks.busy());
        tasks.finish(&mailbox, Duration::from_secs(5)).await;
        assert!(matches!(answers.try_recv(), Ok(Message::Sent(Ok(())))));
        // And for one being saved in Drafts.
        let mut tasks = Tasks::default();
        tasks.run(Effect::SaveDraft(outgoing), &mailbox, &sender);
        assert!(tasks.busy());
        tasks.finish(&mailbox, Duration::from_secs(5)).await;
        assert!(matches!(answers.try_recv(), Ok(Message::Saved(Ok(())))));
    }

    #[tokio::test]
    async fn quitting_waits_for_files_being_taken_off_a_draft() {
        let (sender, mut answers) = mpsc::unbounded_channel();
        let mailbox = Mailbox::demo();
        // Runs `effect` as the interface would, then quits.
        let run = async |effect: Effect| {
            let mut tasks = Tasks::default();
            tasks.run(effect, &mailbox, &sender);
            assert!(tasks.busy());
            tasks.finish(&mailbox, Duration::from_secs(5)).await;
        };
        // The draft among the demo's fixtures, with two files added.
        let id = "msg-demo-08";
        let file =
            std::env::temp_dir().join(format!("ruston-tui-take-off-{}.txt", std::process::id()));
        std::fs::write(&file, b"twelve bytes").unwrap();
        let mut added = Vec::new();
        for _ in 0..2 {
            run(Effect::AttachToDraft {
                id: id.into(),
                file: file.clone(),
            })
            .await;
            let Ok(Message::AttachedToDraft(Ok(attachment))) = answers.try_recv() else {
                panic!("the draft did not take the file");
            };
            added.push(attachment);
        }
        std::fs::remove_file(file).unwrap();
        // One marked to leave it, before the draft is saved or sent.
        let remove = Effect::RemoveFromDraft {
            id: id.into(),
            attachment: added[0].clone(),
        };
        run(remove.clone()).await;
        assert!(matches!(
            answers.try_recv(),
            Ok(Message::RemovedFromDraft(Ok(())))
        ));
        // Asked for again, it is refused: the draft holds it no more.
        run(remove).await;
        assert!(matches!(
            answers.try_recv(),
            Ok(Message::RemovedFromDraft(Err(_)))
        ));
        // The other, as when the changes to the draft are discarded.
        run(Effect::DiscardAdded {
            id: id.into(),
            attachments: vec![added[1].clone()],
            left: "It stays.".into(),
        })
        .await;
        assert!(matches!(
            answers.try_recv(),
            Ok(Message::AddedDiscarded {
                left,
                result: Ok(())
            }) if left == "It stays."
        ));
        assert!(mailbox.draft(id).await.unwrap().attachments.is_empty());
    }

    #[tokio::test]
    async fn changes_run_to_their_end_however_often_they_are_asked() {
        let (sender, mut answers) = mpsc::unbounded_channel();
        let mut tasks = Tasks::default();
        let mailbox = Mailbox::demo();
        for id in ["a", "b"] {
            let effect = Effect::MarkRead {
                id: id.into(),
                place: "0".into(),
            };
            tasks.run(effect, &mailbox, &sender);
        }
        for star in [true, false] {
            let effect = Effect::Change {
                ids: vec!["c".into()],
                place: "0".into(),
                change: Change::Star(star),
            };
            tasks.run(effect, &mailbox, &sender);
        }
        drop(sender);
        let mut done = Vec::new();
        while let Some(answer) = answers.recv().await {
            match answer {
                Message::MarkedRead { id, result } => {
                    assert!(result.is_ok());
                    done.push(id);
                }
                Message::Changed { change, result, .. } => {
                    assert!(result.is_ok());
                    done.push(format!("{change:?}"));
                }
                other => panic!("{other:?}"),
            }
        }
        done.sort();
        assert_eq!(done, ["Star(false)", "Star(true)", "a", "b"]);
    }

    /// Does `effects`, as the loop would, and what their answers ask for,
    /// until nothing is left to do.
    async fn run_all(app: &mut App, mut effects: Vec<Effect>, mailbox: &Mailbox) {
        while let Some(effect) = effects.pop() {
            let answered = answer(effect, mailbox).await;
            effects.extend(app.update(answered));
        }
    }

    /// The IDs of the conversations `mailbox` lists in the place `id`.
    async fn listed(mailbox: &Mailbox, id: &str) -> Vec<String> {
        let (_, page) = mailbox.conversations(id, 0).await.unwrap();
        page.into_iter()
            .map(|conversation| conversation.id)
            .collect()
    }

    #[tokio::test]
    async fn shift_z_takes_the_last_move_back_in_the_demo() {
        use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
        use ruston_core::model::enums::label_ids;
        let mailbox = Mailbox::demo();
        let mut app = App::new(mailbox.account());
        let start = app.start();
        run_all(&mut app, start, &mailbox).await;
        app.update(Message::NextPane);
        let moved = app.conversations[0].id.clone();
        let archived = app.update(Message::Archive);
        run_all(&mut app, archived, &mailbox).await;
        assert!(!listed(&mailbox, label_ids::INBOX).await.contains(&moved));

        let shift_z = Event::Key(KeyEvent::new(KeyCode::Char('Z'), KeyModifiers::SHIFT));
        let undone = app
            .message_for(&shift_z)
            .map_or_else(Vec::new, |message| app.update(message));
        run_all(&mut app, undone, &mailbox).await;
        assert!(listed(&mailbox, label_ids::INBOX).await.contains(&moved));
        assert!(!listed(&mailbox, label_ids::ARCHIVE).await.contains(&moved));
        // Listed again where it was.
        assert!(app.conversations.iter().any(|c| c.id == moved));
    }

    #[test]
    fn the_mouse_moving_never_reaches_the_loop() {
        use crossterm::event::{Event, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
        let mouse = |kind| {
            Ok(Event::Mouse(MouseEvent {
                kind,
                column: 3,
                row: 4,
                modifiers: KeyModifiers::NONE,
            }))
        };
        assert!(moves(&mouse(MouseEventKind::Moved)));
        assert!(moves(&mouse(MouseEventKind::Drag(MouseButton::Left))));
        assert!(!moves(&mouse(MouseEventKind::Down(MouseButton::Left))));
        assert!(!moves(&mouse(MouseEventKind::ScrollDown)));
        assert!(!moves(&Ok(Event::Resize(80, 24))));
    }

    #[tokio::test]
    async fn a_conversation_read_in_the_demo_opens_again_with_its_messages_read() {
        let mailbox = Mailbox::demo();
        let mut app = App::new(mailbox.account());
        let start = app.start();
        run_all(&mut app, start, &mailbox).await;
        app.update(Message::NextPane);
        // Its first message is not read yet, so it stays open, and opening
        // the conversation marks it read.
        let opened = app.update(Message::Open);
        run_all(&mut app, opened, &mailbox).await;
        let reading = app.reading.as_ref().unwrap();
        assert!(reading.messages.len() > 1 && !reading.folds(0));
        app.update(Message::Left);
        let opened = app.update(Message::Open);
        run_all(&mut app, opened, &mailbox).await;
        assert!(app.reading.as_ref().unwrap().folds(0));
    }

    #[cfg(unix)]
    #[test]
    fn ctrl_z_suspends_the_interface_and_asks_nothing_of_it() {
        use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
        let ctrl_z = Event::Key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL));
        assert!(suspends(&ctrl_z));
        assert!(Message::from_event(&ctrl_z).is_none());
        let z = Event::Key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE));
        assert!(!suspends(&z));
    }

    #[test]
    fn signing_in_first_takes_what_login_takes_without_options() {
        let options = login_options().unwrap();
        assert_eq!(options.api_url, None);
        // A CAPTCHA is solved on Proton's verification page, as by default.
        assert!(!options.captcha_manual);
    }
}

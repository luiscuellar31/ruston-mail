mod auto_refresh;
mod close;
mod compose;
mod dialogs;
mod fonts;
mod graphics;
mod identity;
#[cfg(any(target_os = "linux", test))]
mod launcher;
mod login;
#[cfg(target_os = "macos")]
mod macos;
mod mailbox;
mod notifications;
#[cfg(any(target_os = "linux", test))]
mod portal;
mod reader;
#[cfg(feature = "readme-screenshots")]
mod readme_screenshots;
mod settings;
#[cfg(target_os = "windows")]
mod taskbar;
#[cfg(test)]
mod test_support;
mod theme;
mod widgets;
mod window_place;

use eframe::egui;

use crate::app::{App, AuthState, Effects, Key, KeyPress, Message, UiEffect};
use crate::mail::Folder;
use crate::runtime::Runtime;
use crate::settings::{Appearance, ComposePlacement, MIN_WINDOW_SIZE, Settings, Window};
use auto_refresh::AutoRefresh;

/// Debounces settings writes while a window or divider is dragged.
const SETTINGS_QUIET: f32 = 0.75;
/// How long a layout reset waits for the window to take its default size
/// before it puts the panes back anyway.
const LAYOUT_RESET_WAIT: f64 = 2.0;

/// A state the window was asked for and has yet to reach. The sizes it
/// passes through meanwhile are not remembered, and once it is there, or
/// [`LAYOUT_RESET_WAIT`] has passed, the panes take their shares of the size
/// it ends at.
#[derive(Debug, Clone, Copy, PartialEq)]
enum WindowWait {
    /// For the default size, which a layout reset asked for at this time.
    DefaultSize(f64),
    /// To show for the first time, after its first frame is drawn: it is
    /// then that some systems take the state it was left in.
    FirstShow,
    /// To be maximized as it was left, since this time.
    Maximized(f64),
}

#[derive(Default)]
pub(super) struct UiState {
    /// Password reveal is local to the current sign-in interaction.
    show_password: bool,
    focus_search: bool,
    scroll_reader_top: bool,
    /// Set when another conversation opens: once its messages show, the
    /// reader brings the first unread one, or the newest, into view.
    land_reader: bool,
    reveal_conversation: Option<String>,
    conversation_scroll: Option<mailbox::ConversationScroll>,
    compact_view: mailbox::CompactView,
    list_room: mailbox::ListRoom,
    bottom_notice: Option<mailbox::TimedNotice>,
    notification_status: notifications::Status,
}

pub(crate) fn main_viewport(settings: &Settings) -> egui::ViewportBuilder {
    window_frame(
        identity::viewport()
            .with_inner_size([settings.window.width, settings.window.height])
            .with_min_inner_size(MIN_WINDOW_SIZE),
    )
}

/// The main window's frame: on macOS, the app draws under a title bar it
/// hides, keeping only the window's buttons.
#[cfg(target_os = "macos")]
fn window_frame(viewport: egui::ViewportBuilder) -> egui::ViewportBuilder {
    viewport
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false)
}

/// Other systems keep their own title bar.
#[cfg(not(target_os = "macos"))]
fn window_frame(viewport: egui::ViewportBuilder) -> egui::ViewportBuilder {
    viewport
}

pub fn run(demo: bool, activation: crate::launch::Instance) -> eframe::Result {
    identity::set_process_app_id()?;

    // The app takes the activation once its window draws. A renderer that
    // fails before then leaves it for the next one.
    let activation = std::cell::Cell::new(Some(activation));
    let settings = Settings::load(demo);
    let renderer = graphics::preferred_renderer(settings.graphics);
    let result = open(demo, &activation, settings.clone(), renderer);
    if let Some((renderer, why)) = graphics::next_renderer(&result)
        && let Some(instance) = activation.take()
    {
        eprintln!("Ruston Mail: {why}");
        activation.set(Some(instance));
        return open(demo, &activation, settings, renderer);
    }
    result
}

fn open(
    demo: bool,
    activation: &std::cell::Cell<Option<crate::launch::Instance>>,
    settings: Settings,
    renderer: eframe::Renderer,
) -> eframe::Result {
    let options = graphics::native_options(main_viewport(&settings), renderer, settings.graphics);

    eframe::run_native(
        "Ruston Mail",
        options,
        Box::new(move |creation| {
            let mut desktop = DesktopApp::new(creation, demo, settings);
            if let Some(activation) = activation.take() {
                activation.attach(&creation.egui_ctx);
                desktop.activation = Some(activation);
            }
            Ok(Box::new(desktop))
        }),
    )
}

struct DesktopApp {
    app: App,
    runtime: Runtime,
    ui: UiState,
    /// Whether the process started as the demo. It stays so after Exit demo,
    /// while `app.is_demo()` follows the backend that is open.
    demo_process: bool,
    title: String,
    unread_badge: Option<u32>,
    auto_refresh: AutoRefresh,
    /// When to ask GitHub whether a newer release is out.
    update_schedule: crate::releases::Schedule,
    /// Set while the root window asks whether to discard a written message,
    /// and what discarding it makes way for.
    pending_discard: Option<close::Leaving>,
    /// What waits for the written message to reach Drafts: leaving this way
    /// goes ahead once it is saved, and is called off if it cannot be.
    saving_to_leave: Option<close::Leaving>,
    /// The change of account asked for while a confirmation or a wait holds
    /// it: switching to another, or adding one.
    pending_account: Option<Message>,
    window_close_approved: bool,
    /// Holds a close or a sign-out asked for while changes were still on
    /// their way to Proton, or while a sign-out was under way.
    deferred_leave: close::DeferredLeave,
    /// Revision and time used to debounce settings writes.
    settings_seen: u64,
    settings_seen_at: f64,
    /// When this window opened, which [`Self::clock`] counts from.
    opened: std::time::Instant,
    /// Last window size dispatched, avoiding busy-loop repainting when window size is unchanged.
    last_window_size: Option<Window>,
    /// Waits for the window to be as asked before resetting egui's cached pane widths.
    window_wait: Option<WindowWait>,
    /// Whether the window's first frame is drawn, after which eframe shows it.
    first_frame_drawn: bool,
    /// The main window: the parent of native dialogs, retained until each
    /// completes, including portal export, the window whose place is
    /// remembered, and on Windows the taskbar button with the unread count.
    main_window: Option<std::sync::Arc<winit::window::Window>>,
    /// Native dialog completion, including cancellation, releases this slot.
    file_dialog_open: bool,
    notifications: notifications::Notifications,
    activation: Option<crate::launch::Instance>,
    focus_after_activation: bool,
    /// The draft the editors last showed, so their memory can go with it.
    shown_draft: Option<crate::app::ComposeId>,
    /// Edit menu commands for the composer's own window, which only macOS
    /// sends. They reach its text as input on the window's next pass.
    composer_edits: Vec<egui::Event>,
    /// Keep each window's title bar in the app's theme on Windows.
    root_title_bar: theme::TitleBar,
    composer_title_bar: theme::TitleBar,
    #[cfg(target_os = "macos")]
    native_menu: Option<macos::Menu>,
    #[cfg(target_os = "macos")]
    secure_input: macos::SecureInput,
    /// Takes the README's screenshots when the script asks for them.
    #[cfg(feature = "readme-screenshots")]
    readme_screenshots: Option<readme_screenshots::Session>,
}

/// What the screen drawn in one pass asks of the shell.
#[derive(Default)]
struct ScreenPass {
    messages: Vec<Message>,
    /// The step the zoom keys of the composer's own window ask for.
    composer_zoom: Option<settings::ZoomStep>,
    /// Files dropped where the draft is.
    dropped: Vec<std::path::PathBuf>,
}

/// The answers given in one pass to the prompts then open.
struct PromptAnswers {
    discard: Option<Message>,
    wait: Option<close::WaitDecision>,
}

impl DesktopApp {
    fn new(creation: &eframe::CreationContext<'_>, demo: bool, settings: Settings) -> Self {
        let mut app = Self::with_context(&creation.egui_ctx, demo, settings);
        app.main_window = creation.winit_window().cloned();
        if let Some(window) = &app.main_window {
            let saved = app.app.settings().window;
            window_place::restore(window, saved);
            // The first frame is drawn at the size to come back to, so a
            // window left maximized is still on its way there.
            if saved.maximized || window_place::waits_to_show(window) {
                app.window_wait = Some(WindowWait::FirstShow);
            }
        }
        app.install_native_menu(&creation.egui_ctx);
        app
    }

    /// Puts the app's commands in macOS's menu bar.
    #[cfg(target_os = "macos")]
    fn install_native_menu(&mut self, context: &egui::Context) {
        self.native_menu = macos::Menu::install(context);
    }

    /// Other systems have no menu bar of the app's own.
    #[cfg(not(target_os = "macos"))]
    fn install_native_menu(&mut self, _context: &egui::Context) {}

    fn with_context(context: &egui::Context, demo: bool, settings: Settings) -> Self {
        theme::install(context);
        apply_appearance(context, &settings);
        fonts::apply(context, fonts::Typeface::chosen(settings.system_font));
        let runtime = Runtime::new().expect("failed to start background runtime");
        runtime.attach(context);
        let (app, effects) = App::boot(demo, settings);
        let mut desktop = Self {
            app,
            runtime,
            ui: UiState::default(),
            demo_process: demo,
            title: String::new(),
            unread_badge: None,
            auto_refresh: AutoRefresh::default(),
            update_schedule: crate::releases::Schedule::default(),
            pending_discard: None,
            saving_to_leave: None,
            pending_account: None,
            window_close_approved: false,
            deferred_leave: close::DeferredLeave::default(),
            settings_seen: 0,
            settings_seen_at: 0.0,
            opened: std::time::Instant::now(),
            last_window_size: None,
            window_wait: None,
            first_frame_drawn: false,
            main_window: None,
            file_dialog_open: false,
            notifications: notifications::Notifications::default(),
            activation: None,
            focus_after_activation: false,
            shown_draft: None,
            composer_edits: Vec::new(),
            root_title_bar: theme::TitleBar::default(),
            composer_title_bar: theme::TitleBar::default(),
            #[cfg(target_os = "macos")]
            native_menu: None,
            #[cfg(target_os = "macos")]
            secure_input: macos::SecureInput::default(),
            #[cfg(feature = "readme-screenshots")]
            readme_screenshots: readme_screenshots::Session::from_env(demo),
        };
        desktop.execute(effects, context);
        desktop
    }

    /// Once a draft is sent, discarded or left behind by signing out, drops
    /// its editors' undo history, which still holds what was typed.
    fn forget_finished_draft(&mut self, context: &egui::Context) {
        let current = self.app.compose().map(crate::app::Compose::id);
        if self.shown_draft != current {
            if let Some(finished) = self.shown_draft {
                compose::forget_draft(context, finished);
            }
            self.shown_draft = current;
        }
    }

    fn dispatch(&mut self, message: Message, context: &egui::Context) {
        if matches!(
            &message,
            Message::AddComposeAttachments(_, _) | Message::AttachmentDestinationChosen(_, _)
        ) {
            self.file_dialog_open = false;
        }
        if self.file_dialog_open
            && matches!(
                &message,
                Message::PickComposeAttachments | Message::SaveAttachmentAs { .. }
            )
        {
            return;
        }
        let changing_account = matches!(message, Message::SwitchAccount(_) | Message::AddAccount);
        if matches!(message, Message::Logout) || changing_account {
            let leaving = if changing_account {
                close::Leaving::Account
            } else {
                self.sign_out_leaving()
            };
            // Signing out discards a written message only once the user says so.
            if self
                .app
                .compose()
                .is_some_and(|draft| !draft.in_flight() && !draft.is_untouched())
            {
                if changing_account {
                    self.pending_account = Some(message);
                }
                self.ask_or_save(leaving, context);
                context.request_repaint();
                return;
            }
            // Signing out, or leaving for another account, drops what has
            // not reached Proton yet, so it waits.
            if self
                .deferred_leave
                .defer(leaving, self.holding(leaving).is_some())
            {
                if changing_account {
                    self.pending_account = Some(message);
                }
                context.request_repaint();
                return;
            }
        }
        // Drawn with the pane widths of a window still on its way: a reset's
        // click, or the first frame of a window left maximized.
        if self.window_wait.is_some() && matches!(message, Message::PanelsResized(_)) {
            return;
        }

        let now = self.clock();
        let submitted_or_cancelled = matches!(&message, Message::Submit | Message::CancelChallenge);
        if matches!(&message, Message::RefreshMailbox) {
            self.auto_refresh.postpone(now);
        }
        let page = match &message {
            Message::ConversationsLoaded(request, result) if self.app.accepts_page(*request) => {
                Some((*request, result.is_ok()))
            }
            _ => None,
        };
        let compact_destination = match &message {
            Message::SelectFolder(_) => Some(mailbox::CompactView::Mail),
            Message::SelectConversation(_) => Some(mailbox::CompactView::Reader),
            Message::KeyPressed(press) if press.opens_conversation() => {
                Some(mailbox::CompactView::Reader)
            }
            _ => None,
        };
        let was_composing = self.app.compose().is_some();
        let effects = self.app.update(message);
        if let Some(view) = compact_destination {
            self.ui.compact_view = view;
        }
        if self.app.settings().compose_placement == ComposePlacement::ReadingPane
            && self.app.compose().is_some()
            && !was_composing
        {
            self.ui.compact_view = mailbox::CompactView::Reader;
        }
        if self.app.mailbox().is_none() {
            self.ui.conversation_scroll = None;
            self.ui.compact_view = mailbox::CompactView::default();
            mailbox::forget_fields(context);
            settings::forget_signature(context);
        }
        if submitted_or_cancelled
            || !matches!(
                self.app.auth_state(),
                AuthState::SignedOut | AuthState::NeedsMailboxPassword
            )
        {
            self.ui.show_password = false;
        }
        if submitted_or_cancelled || self.app.auth_state().is_authenticated() {
            login::forget_focus(context);
        }
        self.update_notifications(context);
        self.execute(effects, context);
        if let Some((request, succeeded)) = page {
            self.auto_refresh.page_finished(request, succeeded, now);
        }
        self.auto_refresh
            .cancel_superseded(|request| self.app.accepts_page(request), now);
    }

    fn request_window_close(&mut self, context: &egui::Context) {
        if self.window_close_approved {
            return;
        }
        // A send or a native file dialog keeps the window open without asking
        // anything more.
        let sending = self
            .app
            .compose()
            .is_some_and(crate::app::Compose::in_flight);
        if sending || self.file_dialog_open {
            Self::cancel_root_close(context);
            return;
        }
        // A written draft is discarded only once asked, and so is one kept
        // for its account to sign in again.
        if self
            .app
            .compose()
            .is_some_and(|draft| !draft.is_untouched())
            || self.app.has_parked_draft()
        {
            Self::cancel_root_close(context);
            self.ask_or_save(close::Leaving::Window, context);
            Self::bring_main_window_forward(context);
            return;
        }
        if self.deferred_leave.defer(
            close::Leaving::Window,
            self.holding(close::Leaving::Window).is_some(),
        ) {
            // Changes still on their way to Proton would be lost, and a
            // sign-out cut short could leave the session saved; the window
            // closes once they are done.
            Self::cancel_root_close(context);
            context.request_repaint();
            return;
        }
        self.window_close_approved = true;
        context.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
    }

    /// A written message stands in the way of `leaving`: it is saved in
    /// Drafts first when Settings ask for that, and asked about otherwise.
    fn ask_or_save(&mut self, leaving: close::Leaving, context: &egui::Context) {
        let saves = self.app.saves_on_close()
            && self
                .app
                .compose()
                .is_some_and(crate::app::Compose::can_save);
        if saves {
            self.save_to_leave(leaving, context);
        } else {
            self.pending_discard = Some(leaving);
        }
    }

    /// Saves the written message in Drafts, for `leaving` to go ahead once
    /// Proton has it.
    fn save_to_leave(&mut self, leaving: close::Leaving, context: &egui::Context) {
        self.saving_to_leave = Some(leaving);
        self.dispatch(Message::SaveDraft, context);
    }

    /// Goes ahead with what waited for the written message to be saved,
    /// once it is in Drafts; a message that could not be saved stays open,
    /// saying why, and nothing is left.
    fn leave_once_saved(&mut self, context: &egui::Context) {
        let Some(leaving) = self.saving_to_leave else {
            return;
        };
        match self.app.compose() {
            Some(draft) if draft.in_flight() => {}
            Some(_) => {
                self.saving_to_leave = None;
                self.pending_account = None;
            }
            None => {
                self.saving_to_leave = None;
                self.leave(leaving, context);
            }
        }
    }

    /// Keeps the main window open after a close was asked for.
    fn cancel_root_close(context: &egui::Context) {
        context.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::CancelClose);
    }

    /// Brings `viewport` back from the Dock or taskbar and gives it the keys.
    fn bring_forward(context: &egui::Context, viewport: egui::ViewportId) {
        context.send_viewport_cmd_to(viewport, egui::ViewportCommand::Minimized(false));
        context.send_viewport_cmd_to(viewport, egui::ViewportCommand::Focus);
    }

    /// Shows the main window, so the question it now asks is seen.
    fn bring_main_window_forward(context: &egui::Context) {
        Self::bring_forward(context, egui::ViewportId::ROOT);
        context.request_repaint();
    }

    /// Whether something owns the window until it is answered: a
    /// confirmation, or a native file dialog, whose result is what releases
    /// its slot. Shortcuts, menus, dropped files and activations wait for it.
    fn prompt_open(&self) -> bool {
        self.pending_discard.is_some() || self.file_dialog_open
    }

    /// What signing out leaves: the demo mailbox, or the account.
    fn sign_out_leaving(&self) -> close::Leaving {
        if self.app.is_demo() {
            close::Leaving::Demo
        } else {
            close::Leaving::SignOut
        }
    }

    fn check_window_close(&mut self, context: &egui::Context) {
        // eframe also calls logic while minimized, so cancellation belongs here.
        if context.input(|input| input.viewport().close_requested()) {
            self.request_window_close(context);
        }
        self.leave_once_saved(context);
        // A close or a sign-out that waited goes ahead once nothing holds it.
        if let Some(leaving) = self.deferred_leave.waiting()
            && self.holding(leaving).is_none()
        {
            self.deferred_leave.cancel();
            self.leave(leaving, context);
        }
    }

    /// What leaving now would cut short: a sign-out under way, for a close,
    /// whose local cleanup could stop half done and leave the session saved;
    /// or changes still on their way to Proton.
    fn holding(&self, leaving: close::Leaving) -> Option<close::Holding> {
        if leaving == close::Leaving::Window
            && matches!(self.app.auth_state(), AuthState::SigningOut)
        {
            return Some(close::Holding::SigningOut);
        }
        let unsent = self.app.unsent_changes();
        (unsent > 0).then_some(close::Holding::Changes(unsent))
    }

    /// Goes ahead with `leaving`, through the same checks as when it was
    /// first asked for.
    fn leave(&mut self, leaving: close::Leaving, context: &egui::Context) {
        match leaving {
            close::Leaving::Window => self.request_window_close(context),
            close::Leaving::SignOut | close::Leaving::Demo => {
                self.dispatch(Message::Logout, context);
            }
            close::Leaving::Account => {
                if let Some(message) = self.pending_account.take() {
                    self.dispatch(message, context);
                }
            }
        }
    }

    fn resolve_discard(&mut self, decision: Message, context: &egui::Context) {
        let leaving = self.pending_discard.take();
        let discard = matches!(decision, Message::DiscardCompose);
        if let (Message::SaveDraft, Some(leaving)) = (&decision, leaving) {
            self.save_to_leave(leaving, context);
            context.request_repaint();
            return;
        }
        if !discard {
            self.pending_account = None;
        }
        self.dispatch(decision, context);
        // App refuses to discard an in-flight send, so leaving checks again.
        if discard && let Some(leaving) = leaving {
            self.leave(leaving, context);
        }
        context.request_repaint();
    }

    #[cfg(target_os = "macos")]
    fn native_action(&mut self, action: macos::Action, context: &egui::Context) {
        match action {
            macos::Action::Quit => self.request_window_close(context),
            macos::Action::Settings
                if self.app.auth_state().is_authenticated() && !self.prompt_open() =>
            {
                self.dispatch(Message::ShowSettings(true), context);
                Self::bring_forward(context, egui::ViewportId::ROOT);
            }
            macos::Action::NewMessage
                if self.app.auth_state().is_authenticated() && !self.prompt_open() =>
            {
                self.dispatch(Message::OpenCompose, context);
                context.send_viewport_cmd_to(
                    egui::ViewportId::ROOT,
                    egui::ViewportCommand::Minimized(false),
                );
                // A new message comes forward in the draft's own window.
                let destination = if self.app.compose().is_some()
                    && self.app.settings().compose_placement == ComposePlacement::Window
                {
                    compose::viewport_id()
                } else {
                    egui::ViewportId::ROOT
                };
                Self::bring_forward(context, destination);
            }
            macos::Action::Zoom(step) => self.step_zoom(step, context),
            macos::Action::ToggleSidebar
                if self.app.auth_state().is_authenticated() && !self.prompt_open() =>
            {
                let folded = self.app.settings().sidebar_folded;
                self.dispatch(Message::FoldSidebar(!folded), context);
            }
            macos::Action::Edit(edit) => {
                let events = edit.events();
                if self.composer_window_focused(context) {
                    self.composer_edits.extend(events);
                } else {
                    // This runs in the main window's pass, before its widgets
                    // read their input.
                    context.input_mut(|input| input.events.extend(events));
                }
            }
            _ => {}
        }
    }

    fn execute(&mut self, effects: Effects, context: &egui::Context) {
        let effects = self.runtime.execute(effects);
        let visual = effects.iter().any(UiEffect::is_visual);
        for effect in effects {
            match effect {
                UiEffect::CopyText(text) => context.copy_text(text),
                UiEffect::FocusSearch => {
                    self.ui.focus_search = true;
                    self.ui.compact_view = mailbox::CompactView::Mail;
                }
                UiEffect::ScrollReaderTop => {
                    self.ui.scroll_reader_top = true;
                    self.ui.land_reader = true;
                    self.ui.compact_view = mailbox::CompactView::Reader;
                }
                UiEffect::RevealConversation(id) => self.ui.reveal_conversation = Some(id),
                UiEffect::ResetLayout => {
                    let window = self.app.settings().window;
                    let zoom = context.zoom_factor();
                    context.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                        window.width / zoom,
                        window.height / zoom,
                    )));
                    self.window_wait =
                        Some(WindowWait::DefaultSize(context.input(|input| input.time)));
                    context.request_repaint_after(std::time::Duration::from_secs_f64(
                        LAYOUT_RESET_WAIT,
                    ));
                }
                UiEffect::NotifyNewMail { sender, subject } => {
                    self.notifications
                        .show(&sender, &subject, &self.runtime, context);
                }
                UiEffect::RaiseComposer => Self::bring_forward(context, compose::viewport_id()),
                UiEffect::PickComposeAttachments(id) => {
                    let parent = self.claim_file_dialog();
                    let owner = if self.app.settings().compose_placement == ComposePlacement::Window
                    {
                        dialogs::DialogOwner::ActiveWindow
                    } else {
                        dialogs::DialogOwner::Root
                    };
                    let task = dialogs::open(parent.as_ref(), owner, |dialog| {
                        dialog.set_title("Attach files").pick_files()
                    });
                    self.runtime.spawn_message(async move {
                        let _keep_parent_alive = parent;
                        let files = task.await;
                        let paths: Vec<std::path::PathBuf> = files
                            .unwrap_or_default()
                            .into_iter()
                            .map(|f| f.path().to_path_buf())
                            .collect();
                        Some(Message::AddComposeAttachments(id, paths))
                    });
                }
                UiEffect::PickAttachmentDestination {
                    request,
                    suggested_name,
                } => {
                    let parent = self.claim_file_dialog();
                    let task =
                        dialogs::open(parent.as_ref(), dialogs::DialogOwner::Root, |dialog| {
                            dialog
                                .set_title("Save attachment as (choose a new filename)")
                                .set_file_name(suggested_name)
                                .save_file()
                        });
                    self.runtime.spawn_message(async move {
                        let _keep_parent_alive = parent;
                        let destination = task.await.map(|file| file.path().to_path_buf());
                        Some(Message::AttachmentDestinationChosen(request, destination))
                    });
                }
            }
        }
        if visual {
            context.request_repaint();
        }
    }

    /// Takes the one place a file dialog has, and returns the main window it
    /// opens over, which the dialog's task holds until the dialog closes.
    fn claim_file_dialog(&mut self) -> Option<std::sync::Arc<winit::window::Window>> {
        self.file_dialog_open = true;
        self.main_window.clone()
    }

    fn drain_runtime(&mut self, context: &egui::Context) {
        let messages: Vec<_> = self.runtime.drain().collect();
        for message in messages {
            self.dispatch(message, context);
        }
    }

    /// Asks again for the state the window was left in, now that it has
    /// shown, where the system takes it only then, and waits for a window
    /// left maximized to be so.
    fn restore_shown_window(&mut self, context: &egui::Context) {
        if self.window_wait != Some(WindowWait::FirstShow) || !self.first_frame_drawn {
            return;
        }
        let saved = self.app.settings().window;
        if let Some(window) = self.main_window.as_deref()
            && window_place::waits_to_show(window)
        {
            window_place::restore(window, saved);
        }
        self.window_wait = saved.maximized.then(|| {
            context.request_repaint_after(std::time::Duration::from_secs_f64(LAYOUT_RESET_WAIT));
            WindowWait::Maximized(context.input(|input| input.time))
        });
    }

    fn remember_window_size(&mut self, context: &egui::Context) {
        let (size, maximized, passing) = context.input(|input| {
            let viewport = input.viewport();
            (
                viewport.inner_rect.map(|rect| rect.size()),
                // Zoom only makes a Mac window larger, and that frame comes
                // back as it is, as it does for other Mac apps. winit does not
                // report the zoom it restores as maximized, either.
                viewport.maximized == Some(true) && !cfg!(target_os = "macos"),
                viewport.fullscreen == Some(true) || viewport.minimized == Some(true),
            )
        });
        // Full screen and the Dock or taskbar are passing states: the window
        // to come back to is the one already remembered, and a wait can only
        // run out of time.
        let Some(size) = size.filter(|_| !passing) else {
            self.settle_window_wait(None, context);
            return;
        };
        let saved = self.app.settings().window;
        // Store unscaled points so zoom does not change the remembered window.
        let unscaled = size * context.zoom_factor();
        let current = if maximized {
            // Restoring it returns to the normal size and place, which stay.
            Window {
                maximized: true,
                ..saved
            }
        } else {
            Window {
                width: unscaled.x,
                height: unscaled.y,
                maximized: false,
                position: self
                    .main_window
                    .as_deref()
                    .and_then(window_place::position)
                    .or(saved.position),
            }
        };
        // The sizes a window passes through on its way to the one asked for
        // are not remembered.
        if self.settle_window_wait(Some((&current, unscaled)), context) {
            return;
        }
        if self.last_window_size == Some(current) {
            return;
        }
        self.last_window_size = Some(current);
        self.dispatch(Message::WindowResized(current), context);
    }

    /// Ends the wait for the window once it is as asked or the wait has
    /// been long enough, and gives the panes their shares of the size it has
    /// now. Returns whether the wait goes on. `current` is the window to
    /// remember and its size now, both in unscaled points, or `None` while it
    /// is full screen or minimized.
    fn settle_window_wait(
        &mut self,
        current: Option<(&Window, egui::Vec2)>,
        context: &egui::Context,
    ) -> bool {
        let same = |a: egui::Vec2, b: egui::Vec2| (a - b).abs().max_elem() <= 1.0;
        let (reached, since) = match self.window_wait {
            None => return false,
            Some(WindowWait::FirstShow) => return true,
            Some(WindowWait::DefaultSize(since)) => {
                let target = Window::default();
                let reached = current.is_some_and(|(window, _)| {
                    same(
                        egui::vec2(window.width, window.height),
                        egui::vec2(target.width, target.height),
                    )
                });
                (reached, since)
            }
            // Under X11 a window says it is maximized before it has grown.
            Some(WindowWait::Maximized(since)) => {
                let reached = current.is_some_and(|(window, size)| {
                    window.maximized && !same(size, egui::vec2(window.width, window.height))
                });
                (reached, since)
            }
        };
        let timed_out = context.input(|input| input.time) - since >= LAYOUT_RESET_WAIT;
        if !reached && !timed_out {
            return true;
        }
        self.window_wait = None;
        self.last_window_size = None;
        mailbox::reset_panel_sizes(context);
        false
    }

    /// Command with plus, equals, minus or zero steps the zoom on every
    /// screen, as Settings would. On macOS the View menu takes all but equals.
    fn zoom_shortcuts(&mut self, context: &egui::Context) {
        if let Some(step) = zoom_keys(context) {
            self.step_zoom(step, context);
        }
    }

    /// Files dropped on the window that shows the draft join it, unless a
    /// file dialog or a confirmation owns the window: a dialog's own result
    /// is what releases its slot.
    fn attach_dropped(&mut self, paths: Vec<std::path::PathBuf>, context: &egui::Context) {
        if paths.is_empty() || self.prompt_open() {
            return;
        }
        if let Some(draft) = self.app.compose().map(crate::app::Compose::id) {
            self.dispatch(Message::AddComposeAttachments(draft, paths), context);
        }
    }

    /// Moves the zoom one offered step.
    fn step_zoom(&mut self, step: settings::ZoomStep, context: &egui::Context) {
        let zoom = settings::zoom_step(self.app.settings().zoom, step);
        if (zoom - self.app.settings().zoom).abs() > f32::EPSILON {
            self.dispatch(Message::SetZoom(zoom), context);
        }
    }

    fn keyboard_shortcuts(&mut self, context: &egui::Context) {
        if !self.app.auth_state().is_authenticated()
            || self.prompt_open()
            || self.deferred_leave.waiting().is_some()
        {
            return;
        }

        let focus = KeyFocus {
            wants_keys: context.egui_wants_keyboard_input(),
            typing: context.text_edit_focused(),
            menu_open: egui::Popup::is_any_open(context),
        };
        let presses = context.input(|input| key_presses(input, focus));

        // j or k past a focused row or button moves the list on, so that
        // widget lets focus go instead of keeping its ring behind.
        let letter = presses
            .iter()
            .any(|press| matches!(press.key, Key::Character('j' | 'k')));
        if focus.wants_keys && letter {
            context.memory_mut(|memory| {
                if let Some(focused) = memory.focused() {
                    memory.surrender_focus(focused);
                }
            });
        }
        for press in presses {
            self.dispatch(Message::KeyPressed(press), context);
        }
    }

    fn app_has_focus(&self, context: &egui::Context) -> bool {
        context.input_for(egui::ViewportId::ROOT, has_keyboard)
            || self.composer_window_focused(context)
    }

    fn composer_window_focused(&self, context: &egui::Context) -> bool {
        self.app.settings().compose_placement == ComposePlacement::Window
            && self.app.compose().is_some()
            && context.input_for(compose::viewport_id(), has_keyboard)
    }

    /// Seconds since this window opened, by the system's clock. egui's own
    /// time stands still while the window is minimized or covered, when no
    /// pass is drawn, and mail goes on being checked and settings written
    /// then.
    fn clock(&self) -> f64 {
        self.opened.elapsed().as_secs_f64()
    }

    fn refresh_automatically(&mut self, now: f64, context: &egui::Context) {
        let focused = self.app_has_focus(context);
        let active = self.app.auth_state().is_authenticated()
            && self.app.mailbox().is_some()
            && !self.app.is_demo();
        let available = self.app.auto_refresh_available();

        if self.auto_refresh.should_start(
            now,
            auto_refresh::Conditions {
                focused,
                active,
                available,
            },
        ) {
            self.dispatch(Message::AutoRefreshMailbox, context);
            let request = self
                .app
                .mailbox()
                .and_then(|mailbox| match mailbox.status() {
                    crate::app::ListStatus::Loading(request)
                    | crate::app::ListStatus::Refreshing(request) => Some(request),
                    _ => None,
                });
            if let Some(request) = request {
                self.auto_refresh.started(request);
            } else {
                self.auto_refresh.postpone(now);
            }
        }

        if let Some(wait) = self
            .auto_refresh
            .repaint_after(now, self.app.auto_refresh_available())
        {
            context.request_repaint_after(wait);
        }
    }

    /// Asks whether a newer release is out as the window opens with checking
    /// on, as checking is turned on, and a day after each check.
    fn check_for_updates(&mut self, now: f64, context: &egui::Context) {
        let on = self.app.settings().check_for_updates;
        if self.update_schedule.due(now, on) {
            self.dispatch(Message::CheckForUpdates, context);
        }
    }

    /// Applies UI zoom without changing the remembered window size.
    fn apply_zoom(&self, context: &egui::Context) {
        let zoom = self.app.settings().zoom;
        if (context.zoom_factor() - zoom).abs() > f32::EPSILON {
            context.set_zoom_factor(zoom);
        }
    }

    /// Writes settled settings and schedules the frame that performs it.
    fn save_settled_settings(&mut self, now: f64, context: &egui::Context) {
        let revision = self.app.settings_revision();
        if revision != self.settings_seen {
            self.settings_seen = revision;
            self.settings_seen_at = now;
        }
        if !self.app.settings_unsaved() {
            return;
        }
        if now - self.settings_seen_at >= f64::from(SETTINGS_QUIET) {
            let write = self.app.save_settings();
            self.execute(write, context);
        } else {
            context.request_repaint_after(std::time::Duration::from_secs_f32(SETTINGS_QUIET));
        }
    }

    fn update_title(&mut self, context: &egui::Context) {
        let title = window_title(&self.app, self.demo_process);
        if title != self.title {
            self.title.clone_from(&title);
            context.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }

    /// Keeps macOS's secure keyboard entry on while a password field in the
    /// main window takes the keys.
    #[cfg(target_os = "macos")]
    fn keep_secure_input(&mut self, context: &egui::Context) {
        self.secure_input.follow(context);
    }

    /// Other systems have no secure keyboard entry to keep.
    #[cfg(not(target_os = "macos"))]
    fn keep_secure_input(&mut self, _context: &egui::Context) {}

    /// Follows macOS's side of the window on each pass: secure keyboard
    /// entry, the title bar's buttons, and the menu bar's commands and
    /// states.
    #[cfg(target_os = "macos")]
    fn follow_native_chrome(&mut self, context: &egui::Context, frame: &eframe::Frame) {
        self.secure_input.follow_focus(context);
        macos::update_window_chrome(context, frame);
        let actions = self
            .native_menu
            .as_ref()
            .map(macos::Menu::drain)
            .unwrap_or_default();
        for action in actions {
            self.native_action(action, context);
        }
        if let Some(menu) = &self.native_menu {
            menu.adopt_windows();
            menu.set_enabled(self.app.auth_state().is_authenticated() && !self.prompt_open());
            menu.set_sidebar_folded(self.app.settings().sidebar_folded);
        }
    }

    /// Other systems draw the window's chrome themselves, with no menu bar of
    /// the app's own.
    #[cfg(not(target_os = "macos"))]
    fn follow_native_chrome(&mut self, _context: &egui::Context, _frame: &eframe::Frame) {}

    fn update_unread_badge(&mut self) {
        let badge = unread_badge_count(&self.app);
        if badge != self.unread_badge
            && set_unread_badge(self.main_window.as_deref(), badge) == BadgeUpdate::Settled
        {
            self.unread_badge = badge;
        }
    }

    fn update_notifications(&mut self, context: &egui::Context) {
        let enabled = self.app.auth_state().is_authenticated()
            && self.app.settings().desktop_notifications
            && !self.app.is_demo();
        self.notifications.set_enabled(enabled, context);
        self.ui.notification_status = self.notifications.status();
    }

    fn receive_activation(&mut self, context: &egui::Context) {
        let events = self
            .activation
            .as_ref()
            .map(crate::launch::Instance::drain)
            .unwrap_or_default();
        if !events.is_empty() {
            self.focus_after_activation = true;
            // OS focus policy may decline activation (especially on Wayland).
            context.send_viewport_cmd_to(
                egui::ViewportId::ROOT,
                egui::ViewportCommand::Minimized(false),
            );
        }
        for event in events {
            match event {
                crate::launch::Event::Activate => {}
                crate::launch::Event::Mailto(request) => {
                    self.dispatch(Message::ReceiveMailto(request), context)
                }
                crate::launch::Event::Rejected => self.dispatch(Message::MailtoRejected, context),
            }
        }
        self.open_waiting_mailto(context);
    }

    fn open_waiting_mailto(&mut self, context: &egui::Context) {
        if self.activation_blocked() || !self.app.can_open_pending_mailto() {
            return;
        }
        self.dispatch(Message::OpenPendingMailto, context);
        if self.app.compose().is_some() {
            self.focus_after_activation = true;
            context.request_repaint();
        }
    }

    fn focus_activated_composer(&mut self, context: &egui::Context) {
        if !self.focus_after_activation || self.activation_blocked() {
            return;
        }
        let separate = self.app.compose().is_some()
            && !self.app.showing_settings()
            && self.app.settings().compose_placement == ComposePlacement::Window;
        let target = if separate {
            compose::viewport_id()
        } else {
            egui::ViewportId::ROOT
        };
        if separate && !context.input(|input| input.raw.viewports.contains_key(&target)) {
            return;
        }
        Self::bring_forward(context, target);
        ask_for_attention(context, target);
        self.focus_after_activation = false;
    }

    fn activation_blocked(&self) -> bool {
        self.window_close_approved || self.prompt_open()
    }

    /// Draws the screen the sign-in state calls for, and the composer's own
    /// window, gathering what they ask for in this pass.
    fn draw_screen(&mut self, ui: &mut egui::Ui, context: &egui::Context) -> ScreenPass {
        let mut pass = ScreenPass::default();
        email_link_notice(ui, &self.app, &mut pass.messages);
        match self.app.auth_state() {
            AuthState::CheckingSession if self.app.opening_saved_session() => {
                mailbox::show_opening(ui, &self.app);
            }
            AuthState::CheckingSession => status_view(ui, "Opening Ruston Mail…"),
            AuthState::SignedOut
            | AuthState::SigningIn(_)
            | AuthState::NeedsTotp
            | AuthState::NeedsMailboxPassword
            | AuthState::NeedsHumanVerification { .. } => {
                login::show(
                    ui,
                    &mut self.app,
                    &mut self.ui.show_password,
                    &mut pass.messages,
                );
            }
            AuthState::Authenticated { .. } => {
                if self.app.mailbox().is_some() {
                    mailbox::show(ui, &self.app, &mut self.ui, &mut pass.messages);
                } else {
                    status_view(ui, "Opening mailbox…");
                }

                if self.app.settings().compose_placement == ComposePlacement::Window
                    && let Some(writing) = self.app.compose()
                {
                    let window = compose::show_window(
                        context,
                        writing,
                        self.pending_discard.is_some(),
                        std::mem::take(&mut self.composer_edits),
                        &mut self.composer_title_bar,
                    );
                    pass.messages.extend(window.messages);
                    pass.composer_zoom = window.zoom;
                    pass.dropped = window.dropped;
                } else if self.app.compose().is_some() && !self.app.showing_settings() {
                    // The draft is in this window's reading pane.
                    pass.dropped = dropped_paths(context);
                }
            }
            AuthState::SigningOut => {
                if self.app.mailbox().is_some() {
                    mailbox::show(ui, &self.app, &mut self.ui, &mut pass.messages);
                } else {
                    status_view(ui, "Signing out…");
                }
            }
        }
        pass
    }

    /// Draws the prompts open now and reads their answers.
    fn ask_prompts(&self, context: &egui::Context) -> PromptAnswers {
        PromptAnswers {
            discard: self.pending_discard.and_then(|leaving| {
                let written = self.app.compose();
                close::confirm_discard(
                    context,
                    leaving,
                    written.is_some_and(crate::app::Compose::can_save),
                    written.is_some_and(crate::app::Compose::has_own_draft),
                )
            }),
            wait: self.deferred_leave.waiting().and_then(|leaving| {
                let holding = self.holding(leaving)?;
                close::confirm_wait(context, leaving, holding)
            }),
        }
    }

    fn apply_prompt_answers(&mut self, answers: PromptAnswers, context: &egui::Context) {
        if let Some(decision) = answers.discard {
            self.resolve_discard(decision, context);
        }
        match answers.wait {
            Some(close::WaitDecision::Stay) => {
                self.deferred_leave.cancel();
                self.pending_account = None;
            }
            // Asking again while it waits goes ahead at once.
            Some(close::WaitDecision::GoNow) => {
                if let Some(leaving) = self.deferred_leave.waiting() {
                    self.leave(leaving, context);
                }
            }
            None => {}
        }
    }
}

impl eframe::App for DesktopApp {
    fn logic(&mut self, context: &egui::Context, frame: &mut eframe::Frame) {
        self.runtime.attach(context);
        apply_appearance(context, self.app.settings());
        theme::reduce_motion(context, system_reduces_motion(context));
        self.root_title_bar.keep(context);
        self.apply_zoom(context);
        theme::set_text_scale(context, self.app.settings().text_scale);
        fonts::apply(
            context,
            fonts::Typeface::chosen(self.app.settings().system_font),
        );
        self.drain_runtime(context);
        self.follow_native_chrome(context, frame);
        self.check_window_close(context);
        self.receive_activation(context);
        self.focus_activated_composer(context);
        self.update_notifications(context);
        self.restore_shown_window(context);
        self.remember_window_size(context);
        self.zoom_shortcuts(context);
        self.keyboard_shortcuts(context);
        self.forget_finished_draft(context);
        let now = self.clock();
        self.refresh_automatically(now, context);
        self.check_for_updates(now, context);
        self.save_settled_settings(now, context);
        self.update_title(context);
        self.update_unread_badge();
        #[cfg(feature = "readme-screenshots")]
        if let Some(session) = self.readme_screenshots.as_mut() {
            for message in session.frame(context, frame, &self.app) {
                self.dispatch(message, context);
            }
        }
    }

    /// While the README's screenshots are taken, the mouse and keys reach
    /// nothing.
    #[cfg(feature = "readme-screenshots")]
    fn raw_input_hook(&mut self, _context: &egui::Context, raw_input: &mut egui::RawInput) {
        if self.readme_screenshots.is_some() {
            readme_screenshots::ignore_input(raw_input);
        }
    }

    /// Closing is the one moment the settings must reach the file whether or
    /// not they have settled.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.notifications.stop();
        self.app.save_settings_before_quitting();
        set_unread_badge(self.main_window.as_deref(), None);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.first_frame_drawn = true;
        if self.window_close_approved {
            return;
        }
        let context = ui.ctx().clone();
        reader::forget_textures(&context, self.app.inline_images());
        let mut pass = self.draw_screen(ui, &context);
        if let Some(link) = self.app.pending_link() {
            pass.messages.extend(reader::link_dialog(&context, link));
        }
        if let Some(deletion) = self.app.pending_deletion() {
            pass.messages
                .extend(reader::deletion_dialog(&context, deletion));
        }
        if let Some(sender) = self.app.pending_unsubscribe() {
            pass.messages
                .extend(reader::unsubscribe_dialog(&context, sender));
        }
        if let Some(dialog) = self.app.place_dialog() {
            mailbox::place_dialog(&context, dialog, &mut pass.messages);
        }
        // The discard confirmation owns the decision even if input for the
        // same frame was already queued in a pane or the child composer.
        if self.pending_discard.is_some() {
            pass.messages.clear();
        }
        // No test drives this pass, so mind its order: the prompts are
        // answered before the messages are dispatched, and act after them.
        let answers = self.ask_prompts(&context);
        theme::paint_focus_ring(&context);
        self.keep_secure_input(&context);
        if let Some(step) = pass.composer_zoom {
            self.step_zoom(step, &context);
        }
        self.attach_dropped(pass.dropped, &context);
        let has_messages = !pass.messages.is_empty();
        for message in pass.messages {
            self.dispatch(message, &context);
        }
        self.apply_prompt_answers(answers, &context);
        if has_messages {
            context.request_repaint();
        }
    }
}

/// The local files dropped on the window being drawn in this pass. Wayland
/// delivers none: winit does not support dropping files there.
fn dropped_paths(context: &egui::Context) -> Vec<std::path::PathBuf> {
    context.input(|input| {
        input
            .raw
            .dropped_files
            .iter()
            .map(|file| file.path().to_path_buf())
            .collect()
    })
}

/// Takes the zoom keys pressed in the window being drawn, the mailbox's or
/// the composer's, and returns the step they ask for.
fn zoom_keys(context: &egui::Context) -> Option<settings::ZoomStep> {
    use egui::gui_zoom::kb_shortcuts;
    context.input_mut(|input| {
        if ctrl_alt_types(input.modifiers) {
            None
        } else if input.consume_shortcut(&kb_shortcuts::ZOOM_RESET) {
            Some(settings::ZoomStep::Reset)
        } else if input.consume_shortcut(&kb_shortcuts::ZOOM_IN)
            || input.consume_shortcut(&kb_shortcuts::ZOOM_IN_SECONDARY)
        {
            Some(settings::ZoomStep::In)
        } else if input.consume_shortcut(&kb_shortcuts::ZOOM_OUT) {
            Some(settings::ZoomStep::Out)
        } else {
            None
        }
    })
}

/// What holds the keyboard in the mailbox window, which decides the keys the
/// mailbox's shortcuts get.
#[derive(Clone, Copy)]
struct KeyFocus {
    /// A widget takes keys: a text field, or a focused button or row.
    wants_keys: bool,
    /// A text field takes them. Letters only matter to one: a focused button
    /// or row leaves j and k to the list.
    typing: bool,
    /// A menu or list is open, which takes Escape for itself, closing later
    /// in the pass, so what is behind it does not close as well.
    menu_open: bool,
}

/// The shortcuts Command and a key ask for, in the order they are read.
const COMMAND_KEYS: [(egui::Key, Key); 5] = [
    (egui::Key::R, Key::Character('r')),
    (egui::Key::F, Key::Character('f')),
    (egui::Key::Comma, Key::Character(',')),
    (egui::Key::N, Key::Character('n')),
    (egui::Key::Enter, Key::Enter),
];

/// The mailbox shortcuts this pass's keys press, given what holds the
/// keyboard.
fn key_presses(input: &egui::InputState, focus: KeyFocus) -> Vec<KeyPress> {
    let command = input.modifiers.command && !ctrl_alt_types(input.modifiers);
    let plain = !command && !input.modifiers.alt && !input.modifiers.shift;
    // Shift and an arrow choose rows along the list.
    let shift_only = !command && !input.modifiers.alt && input.modifiers.shift;
    let mut presses: Vec<KeyPress> = COMMAND_KEYS
        .iter()
        .filter(|(pressed, _)| command && input.key_pressed(*pressed))
        .map(|&(_, key)| KeyPress::with_command(key))
        .collect();
    // Outside a text field, which takes them for its text, Command and A
    // choose every conversation and Command and Z take back a move. Read from
    // the key's own event: the macOS Edit menu sends it when its item is
    // clicked, with no key held.
    for (edit, letter) in [(egui::Key::A, 'a'), (egui::Key::Z, 'z')] {
        let asked = input.events.iter().any(|event| {
            matches!(event, egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } if *key == edit && modifiers.command && !modifiers.alt && !modifiers.shift)
        });
        if asked && !focus.typing {
            presses.push(KeyPress::with_command(Key::Character(letter)));
        }
    }
    if !focus.menu_open && input.key_pressed(egui::Key::Escape) {
        presses.push(KeyPress::plain(Key::Escape));
    }
    // F9 shows or hides the side pane, as GNOME's guidelines, KDE and
    // Thunderbird have it; it types nothing, so a text field leaves it. On
    // macOS the View menu's Control-Command-S does it instead.
    if cfg!(not(target_os = "macos"))
        && !focus.menu_open
        && input.modifiers.is_none()
        && input.key_pressed(egui::Key::F9)
    {
        presses.push(KeyPress::plain(Key::F9));
    }
    // A focused widget keeps the arrows and Enter: egui moves focus with the
    // arrows and presses a focused button with Enter. Delete waits too, as a
    // focused row need not be the selected one.
    let unclaimed = |key: egui::Key| !focus.wants_keys && input.key_pressed(key);
    if plain && unclaimed(egui::Key::ArrowDown) {
        presses.push(KeyPress::plain(Key::ArrowDown));
    } else if plain && unclaimed(egui::Key::ArrowUp) {
        presses.push(KeyPress::plain(Key::ArrowUp));
    } else if plain && unclaimed(egui::Key::Enter) {
        presses.push(KeyPress::plain(Key::Enter));
    } else if plain && unclaimed(egui::Key::Delete) {
        presses.push(KeyPress::plain(Key::Delete));
    } else if shift_only && unclaimed(egui::Key::ArrowDown) {
        presses.push(KeyPress::with_shift(Key::ArrowDown));
    } else if shift_only && unclaimed(egui::Key::ArrowUp) {
        presses.push(KeyPress::with_shift(Key::ArrowUp));
    } else if !command && !input.modifiers.alt && !focus.typing && !focus.menu_open {
        // What was typed, so that a symbol is its own key on every layout;
        // Shift counts with a letter alone.
        let typed = input.events.iter().find_map(|event| match event {
            egui::Event::Text(text) => text.chars().next(),
            _ => None,
        });
        presses.extend(typed.map(|typed| KeyPress {
            shift: typed.is_alphabetic() && input.modifiers.shift,
            ..KeyPress::plain(Key::Character(typed.to_ascii_lowercase()))
        }));
    } else if !focus.wants_keys && command && !input.modifiers.alt && !input.modifiers.shift {
        if input.key_pressed(egui::Key::Backspace) {
            presses.push(KeyPress::with_command(Key::Backspace));
        } else if input.key_pressed(egui::Key::Delete) {
            presses.push(KeyPress::with_command(Key::Delete));
        }
    }
    presses
}

/// On Windows Ctrl+Alt types what AltGr types, as "ń" with N on a Polish
/// layout, so it takes no Ctrl shortcut there.
fn ctrl_alt_types(modifiers: egui::Modifiers) -> bool {
    cfg!(target_os = "windows") && modifiers.command && modifiers.alt
}

fn apply_appearance(context: &egui::Context, settings: &Settings) {
    if settings.follow_system_appearance {
        // Where winit tells no system mode, as on Linux, the look the
        // desktop prefers comes before the scheme last chosen.
        let fallback = desktop_appearance(context).unwrap_or(settings.appearance);
        theme::follow_system(context, fallback);
    } else {
        theme::apply(context, settings.appearance);
    }
}

/// The look a Linux desktop prefers, which its settings portal tells and a
/// thread of its own follows; winit tells none there.
#[cfg(target_os = "linux")]
fn desktop_appearance(context: &egui::Context) -> Option<Appearance> {
    portal::color_scheme(context)
}

/// winit tells the system's own mode on the other systems.
#[cfg(not(target_os = "linux"))]
fn desktop_appearance(_context: &egui::Context) -> Option<Appearance> {
    None
}

/// Asks Linux to mark `target` for attention when an activation may not
/// have brought it forward: Wayland lets a window take the focus only when
/// its compositor agrees.
#[cfg(target_os = "linux")]
fn ask_for_attention(context: &egui::Context, target: egui::ViewportId) {
    context.send_viewport_cmd_to(
        target,
        egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational),
    );
}

/// Bringing the window forward is enough here.
#[cfg(not(target_os = "linux"))]
fn ask_for_attention(_context: &egui::Context, _target: egui::ViewportId) {}

/// Whether a window has the keyboard. A minimized one never has: it draws
/// no pass, and egui goes on saying what the last pass said.
fn has_keyboard(input: &egui::InputState) -> bool {
    input.focused && input.viewport().minimized != Some(true)
}

/// Whether Windows' "Animation effects" are off, under Accessibility ›
/// Visual effects. Read on every pass, which costs one call, so a change
/// shows on the next frame.
#[cfg(target_os = "windows")]
fn system_reduces_motion(_context: &egui::Context) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut animated: windows_sys::core::BOOL = 1;
    // SAFETY: this action writes one BOOL through the pointer.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut animated as *mut windows_sys::core::BOOL).cast(),
            0,
        )
    };
    read != 0 && animated == 0
}

/// Whether macOS's "Reduce motion" is on, under Accessibility › Display.
/// Read on every pass, as Windows' is, so a change shows on the next frame.
#[cfg(target_os = "macos")]
fn system_reduces_motion(_context: &egui::Context) -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

/// Whether a Linux desktop asks for less motion, which its settings portal
/// tells and a thread of its own follows.
#[cfg(target_os = "linux")]
fn system_reduces_motion(context: &egui::Context) -> bool {
    portal::reduces_motion(context)
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn system_reduces_motion(_context: &egui::Context) -> bool {
    false
}

fn status_view(root: &mut egui::Ui, message: &str) {
    egui::CentralPanel::default().show(root, |ui| {
        theme::centered_group(ui, |ui| {
            ui.heading(
                egui::RichText::new("Ruston Mail")
                    .size(theme::text_size(ui, theme::DISPLAY_SIZE))
                    .strong(),
            );
            ui.add_space(16.0);
            ui.label(message);
            ui.add_space(12.0);
            theme::spinner(ui);
        });
    });
}

fn email_link_notice(root: &mut egui::Ui, app: &App, messages: &mut Vec<Message>) {
    let count = app.pending_mailto_count();
    if count == 0 && app.mailto_error().is_none() {
        return;
    }
    let reason = if !app.auth_state().is_authenticated() {
        "Sign in to write the message."
    } else if app.compose().is_some() {
        "Finish or close your current draft to open it."
    } else {
        "Close Settings or the open dialog to continue."
    };
    let notice = if count == 1 {
        format!("An email link is waiting. {reason}")
    } else {
        format!("{count} email links are waiting. {reason}")
    };
    egui::Panel::top("pending-email-links")
        .frame(theme::top_panel_frame(
            theme::colors(root).panel,
            theme::titlebar_inset(root.ctx()),
        ))
        .show(root, |ui| {
            if let Some(error) = app.mailto_error() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(error.message());
                    if ui.button("Dismiss").clicked() {
                        messages.push(Message::DismissMailtoError);
                    }
                });
            }
            if count > 0 {
                ui.horizontal_wrapped(|ui| {
                    ui.label(notice);
                    if ui.button("Dismiss link").clicked() {
                        messages.push(Message::DismissPendingMailto);
                    }
                });
            }
        });
}

fn window_title(app: &App, demo: bool) -> String {
    title_label(inbox_unread(app), demo)
}

/// The Inbox's unread count, once the mailbox has its counts.
fn inbox_unread(app: &App) -> Option<u32> {
    app.mailbox()
        .and_then(|mailbox| mailbox.counts()?.unread(&Folder::INBOX))
}

fn title_label(unread: Option<u32>, demo: bool) -> String {
    let name = if demo {
        "Ruston Mail (demo)"
    } else {
        "Ruston Mail"
    };
    match unread.filter(|unread| *unread > 0) {
        Some(unread) => format!("{name} ({unread})"),
        None => name.to_owned(),
    }
}

pub(crate) fn unread_badge_count(app: &App) -> Option<u32> {
    if !app.settings().show_unread_badge {
        return None;
    }
    inbox_unread(app).filter(|&count| count > 0)
}

/// What became of a change to the unread badge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BadgeUpdate {
    /// Shown or taken away, or given up on where trying again would not
    /// help: the badge is not asked for again until the count changes.
    Settled,
    /// The window cannot show it yet, so the next pass tries again. Only
    /// Windows has such a window: one with no taskbar button yet.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    RetryLater,
}

/// Shows the unread count on the Dock icon, on Windows the taskbar button,
/// and on Linux the dock or panel icon.
#[cfg(target_os = "macos")]
fn set_unread_badge(_window: Option<&winit::window::Window>, count: Option<u32>) -> BadgeUpdate {
    macos::show_unread(count);
    BadgeUpdate::Settled
}

#[cfg(target_os = "windows")]
fn set_unread_badge(window: Option<&winit::window::Window>, count: Option<u32>) -> BadgeUpdate {
    window.map_or(BadgeUpdate::Settled, |window| {
        taskbar::show_unread(window, count)
    })
}

#[cfg(target_os = "linux")]
fn set_unread_badge(_window: Option<&winit::window::Window>, count: Option<u32>) -> BadgeUpdate {
    launcher::show_unread(count);
    BadgeUpdate::Settled
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn set_unread_badge(_window: Option<&winit::window::Window>, _count: Option<u32>) -> BadgeUpdate {
    BadgeUpdate::Settled
}

#[cfg(test)]
mod tests;

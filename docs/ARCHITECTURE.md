# Architecture

This is a map of the repository: start here when you need to locate a feature
or understand which package owns it. For build commands, see
[Development](DEVELOPMENT.md); for contribution and documentation rules, see
[Contributing](../CONTRIBUTING.md).

## Workspace at a glance

The root [Cargo workspace](../Cargo.toml) has three packages. Its default
member is the desktop package, so `cargo run` starts the desktop client.

| Package | Entry point | Responsibility |
| --- | --- | --- |
| [`ruston-mail`](../src/main.rs) | `src/main.rs` (`ruston`) | Native desktop client: UI, application state, and a mailbox adapter. |
| [`ruston-cli`](../crates/ruston-cli/src/main.rs) | `crates/ruston-cli/src/main.rs` (`ruston-cli`) | Terminal commands, prompts, and text or JSON output. |
| [`ruston-core`](../crates/ruston-core/src/lib.rs) | `crates/ruston-core/src/lib.rs` | Shared Proton client: authentication, mail operations, cryptography, transport, sessions, and local cache. |

Both frontends depend on `ruston-core`; neither depends on the other. Proton
requests go through the core library. The desktop's `src/mail/` is an adapter
for its own mailbox model, while `crates/ruston-core/src/mail/` implements the
SDK's high-level mail operations.

```text
desktop: UI -> App -> Runtime -> MailBackend -> ruston-core -> Proton API
CLI:     parser -> dispatch -> command handler -> ruston-core -> Proton API
```

## Desktop boundaries

- [`src/main.rs`](../src/main.rs) validates desktop URI arguments before starting
  the UI. [`src/launch.rs`](../src/launch.rs) holds a per-user OS file lock and
  forwards bounded `mailto:` requests to the existing instance over an
  authenticated connection: on Linux and macOS a Unix socket inside the private
  activation directory, which no other user can enter, and on Windows, or where
  the socket's path is longer than the system allows, IPv4 loopback. Its worker
  waits in `accept` and serves one connection at a time, which has 200 ms to
  present the token, compared in constant time, and a total deadline, so idle
  connections cannot use up a later launch's retries. It wakes egui through a
  bounded channel; shutdown wakes it and joins it before releasing the lock,
  then removes the record and the socket. A worker nothing can wake, its
  socket removed while the window was open, is left to end with the process. The private activation directory contains only the
  lock, the socket and a port/token/process-ID record, whose port is 0 for the
  socket, never email contents. Windows keeps it in the
  local application data, which does not roam with the profile. The record lives only as
  long as the process, so it is not flushed to disk; if it cannot be written,
  the window still opens, a warning goes to standard error, and later launches
  cannot hand it their links. A stale record that cannot be removed still stops
  startup, so no link reaches a reused port. A launch that finds the lock held
  but no instance to connect to keeps trying both for three seconds: an
  instance that is closing has removed its record, and once its lock comes
  free the new launch takes over with its links.
  Demo activation uses a separate directory. Windows secondary launches grant
  foreground rights to the primary when Windows permits it.
  [`launch/macos.rs`](../src/launch/macos.rs) registers a retained `GURL` Apple
  Event target before the event loop starts, without replacing winit's delegate.
  Linux's `.desktop` file passes `%u`; Windows exposes a selectable per-user
  handler through [`register-mailto.ps1`](../packaging/windows/register-mailto.ps1),
  which [`unregister-mailto.ps1`](../packaging/windows/unregister-mailto.ps1)
  removes.
- On Windows the desktop is a window app with no console of its own
  (`windows_subsystem` in [`src/main.rs`](../src/main.rs)), so standard error
  reaches nobody unless the caller hands it down. [`src/diagnostics.rs`](../src/diagnostics.rs)
  shows a failure to start, or to hand a link to the open window, and a panic
  that ends the process in a message box. With `RUSTON_DEBUG_HTTP` it attaches
  to the console of the terminal Ruston was started from, unless standard
  error already goes to a file or pipe, and ignores that console's Ctrl+C.
- [`src/mailto.rs`](../src/mailto.rs) accepts only recipient, subject, and plain
  text body defaults. It decodes UTF-8 escapes once, preserves literal `+`,
  rejects control/header injection and ambiguous duplicate fields, and ignores
  unsupported headers/attachments. Recipients pass the composer's address
  check with ASCII domains only, whatever Settings allow for typed ones.
  URLs are limited to 16 KiB and 100 distinct recipients, since each address a
  link fills in is looked up while the draft is written. Its request fields are private, so requests are
  constructed only by this parser.
  Each external ingress (arguments, TCP, or Apple Events) validates once;
  process-local `Activate`, `Mailto(Request)`, and `Rejected` events carry the
  outcome to the shell. A mailto link that does not parse becomes `Rejected`
  at every ingress, so the window still opens or comes forward and says so;
  any other argument stops the launch. Argument URIs are retained only until
  startup/forwarding; the wire protocol still sends the original URI and
  validates it in the receiving process. A link over the size limit is
  forwarded as `mailto:%`, which every version refuses to open, because a
  receiver drops a longer frame without answering. `App` queues the parsed
  request without decoding again.
  [`app/mailto.rs`](../src/app/mailto.rs) owns up to 16 pending requests in memory,
  retaining them during sign-in. A closed session clears them. Internal links
  use this same queue after the existing link-confirmation policy. The link
  confirmation is a dialog the root window draws over everything, from
  `reader::link_dialog`, so it stays visible whatever the reader shows, and
  `Esc` answers it before Settings or a draft.
  The shell opens one request only when authenticated and no draft, Settings,
  link confirmation, native file dialog, or closing decision owns the UI. It
  shares its dialog/closing guard between opening and focusing; `App` owns
  the common authentication, draft, Settings, link-prompt, and queue readiness
  predicate, also checked when it consumes a request. Opening a request never
  replaces even an untouched draft or sends automatically. The pending
  banner offers dismissal; normal draft close/send completion allows the next
  request to open. Linux also requests native user attention, since Wayland
  ignores ordinary focus requests. Activation remains subject to compositor policy.
- [`src/ui/`](../src/ui/) draws widgets with `eframe` and `egui`, gathers user
  actions, dispatches `Message`s, and applies effects that require the UI thread.
- [`ui/graphics.rs`](../src/ui/graphics.rs) picks the renderer: the system's
  own API through wgpu, Metal on macOS and DirectX 12 on Windows, on the GPU
  that uses the least power, or on WARP, Windows' software renderer, without
  one; OpenGL (glow) on Linux. On the other two, `settings::Graphics` can ask
  for the fastest GPU or for OpenGL from the next start on, and
  `RUSTON_RENDERER=opengl` for OpenGL whatever it says. wgpu opens a DirectX 12 device on every GPU to list
  them, and egui-wgpu kept them all open, so a discrete GPU never slept:
  [`vendor/egui-wgpu`](../vendor/egui-wgpu/) is egui's own with the change that
  lets go of those not drawn with
  ([egui#8784](https://github.com/emilk/egui/pull/8784)), until a release has
  it. If Metal or DirectX 12 fails before the app is
  created, `ui::run` opens the window again with OpenGL, and the other way
  round if OpenGL was asked for. Metal presents at
  the display's rate, where OpenGL on macOS drew frames the display never
  showed, and a draft's own window no longer costs a change of OpenGL context
  every pass. The activation
  instance waits in a `Cell` until the app takes it, so the retry keeps the
  single-instance lock and link hand-off. For OpenGL on macOS, glutin asks for
  renderers that may sit offline and the bundle's
  [`Info.plist`](../assets/macos/Info.plist) sets
  `NSSupportsAutomaticGraphicsSwitching`, as Apple requires both, so a Mac with
  two GPUs can keep Ruston on the integrated one.
- The Inbox unread count goes on the Dock tile on macOS, through
  [`ui/macos.rs`](../src/ui/macos.rs), and, through
  [`ui/taskbar.rs`](../src/ui/taskbar.rs), over the Windows taskbar button as
  an overlay icon: a red disc with the count, up to "99+", drawn in Segoe UI
  with GDI, and the count as its description. On Linux,
  [`ui/launcher.rs`](../src/ui/launcher.rs) sends it as Unity's
  `com.canonical.Unity.LauncherEntry` `Update` signal for the desktop entry,
  which Ubuntu's dock, Dash to Dock and KDE's task manager read, from a thread
  of its own so the interface never waits for the session bus. The shell sets
  it once the window is visible and again when the count or the Settings
  option changes.
- [`ui/identity.rs`](../src/ui/identity.rs) supplies the shared logo and app ID
  to the mailbox and composer viewports. It sets the Windows process identity
  before native windows are created. The ID matches the existing macOS bundle
  and the Linux desktop filename; session and preference paths keep their
  separate storage identifiers.
- [`ui/window_place.rs`](../src/ui/window_place.rs) reads the main window's
  place from winit and puts it back before the window first shows, only when
  its top edge lands on a connected screen, then maximizes it if it was. Under
  X11 it does both again once the window has shown: a window manager puts a
  window where it likes as it first shows, and ignores a request to maximize
  one not shown yet. Places are points on macOS and pixels elsewhere; Wayland
  gives none. `ui/mod.rs` remembers the normal size and place, but nothing
  while the window is full screen or minimized, and on Windows and Linux keeps
  the normal size while it is maximized. A window left maximized draws its
  first frame at the normal size: until it is maximized again, or two seconds
  have passed, nothing of that smaller window is remembered, and the panes
  then take their shares of the larger one. On macOS, zoom is remembered as
  the larger frame it is.
- [`ui/readme_screenshots.rs`](../src/ui/readme_screenshots.rs), built only
  with the `readme-screenshots` feature that no release turns on, takes the
  README's screenshots for
  [`packaging/readme-screenshots.sh`](../packaging/readme-screenshots.sh). In
  the demo, `logic` moves it a frame at a time: it opens the booking
  newsletter, then Settings and a message being written, and saves each dark
  and then light with macOS's `screencapture`, off the interface thread,
  keeping only each PNG's picture and color chunks.
  `raw_input_hook` keeps the mouse and keys away meanwhile.
- On macOS, [`ui/macos.rs`](../src/ui/macos.rs) measures the root window's
  traffic lights with eframe's `WindowChromeMetrics` on each logic pass.
  [`ui/theme.rs`](../src/ui/theme.rs) converts native points to egui points
  using application zoom and removes the inset in fullscreen. The previous
  28 native points remain a fallback when no handle/metrics are available.
  The same module extends winit's existing menus with Settings and New Message,
  queues actions for the desktop shell, and routes the existing menu Quit
  command through the root close guard. It names winit's About, Hide and Quit
  items after the bundle and adds File › Close Window, Edit, View and Window
  menus. Their items use AppKit's standard actions with no target, so the key
  window answers them: a window's own close guards, a native file dialog's text
  fields, or, at the end of each winit window's responder chain, the menu's
  target. That target turns Cut, Copy, Paste and Select All into the egui input
  their keys would have produced, for the main window in its `logic` pass and
  for the separate composer in that window's next pass. Undo and Redo stop at
  the window, whose own undo history is empty, so their keys still reach egui's
  text fields. View's Actual Size, Zoom In and Zoom Out queue zoom steps, which
  the shell applies like `Cmd`/`Ctrl` with `0`, `+`, `=` or `-` on every
  platform, pressed in the mailbox or the separate composer, whose window
  hands the step back to the shell: one of Settings' scale levels, saved at
  once and copied into an open Settings draft. egui's own keyboard zoom is off, since the shell
  reapplies the saved zoom every pass. It retains
  selector targets, validates authentication/modal availability, and restores
  owned menu and responder changes on drop; it does not replace winit's
  application or window delegates. Its `SecureInput` keeps the system's
  secure keyboard entry on while a password field, as egui reports it to the
  system, has the keys in the focused main window. The `logic` pass turns it
  off once the window loses focus, since eframe skips drawing a covered
  window; each turn on is paired with a turn off, the last when the shell is
  dropped.
- [`ui/mod.rs`](../src/ui/mod.rs) handles root close requests in `logic`,
  including minimized windows. An in-flight send or native file dialog blocks
  closing. Unapplied preferences use the existing Settings exit decisions
  before proceeding to the draft check. [`ui/close.rs`](../src/ui/close.rs)
  asks what becomes of a written message in either composer placement, saved
  in Drafts first or discarded, and requests explicit discard
  of one parked for its account's next sign-in;
  repeated close requests never approve it. Discard/cancel reuse App messages,
  and closing rechecks current send/draft state. Signing out or leaving the
  demo asks through the same confirmation, then signs out once the message is
  discarded. A close or a sign-out with nothing else to ask about waits while
  `App::unsent_changes` counts mailbox actions or automatic reads Proton has
  not confirmed, and a close also while a sign-out is under way, whose local
  cleanup runs on a blocking worker that quitting would stop:
  `close::DeferredLeave` holds it, the window says why, and it goes ahead once
  they are done, or at once on **Close now** or **Sign out now** or a second
  request.
  `App` itself refuses to sign out over a written message or an
  in-flight send; during a send the sidebar's sign-out button is disabled. The
  separate composer is disabled during a root confirmation. macOS menu Quit/Cmd+Q uses this same
  path; direct OS termination (including Dock Quit) bypasses these guards.
- [`ui/dialogs.rs`](../src/ui/dialogs.rs) associates rfd file dialogs with native
  windows. The shell retains the root winit window until a dialog finishes and
  admits only one file dialog at a time. macOS and Windows use the active native
  window for a separate composer; Linux uses the root because eframe's public
  API exposes no native handle for an immediate child viewport. Dialog creation
  stays on the UI thread; results return through the runtime. Cancelled compose
  pickers return an empty result to release the dialog slot, while draft IDs
  still prevent results from modifying a closed or replaced composer. Files
  dropped on the window that shows the draft, the reading pane's or the
  composer's own, which hands them back like its zoom keys, join it through the
  same message, but only while no file dialog or confirmation is open, so a
  drop never releases a dialog's slot. winit delivers no drops on Wayland.
  The shell's `prompt_open` names that state, a confirmation or a file dialog
  owning the window, and the keyboard shortcuts, the macOS menu, dropped files
  and activations all wait for it: the send key in the main window cannot send
  a draft whose own window is still choosing files.
  `key_presses` reports what was pressed and `app/keys.rs` alone says what a
  key means: the arrows and the Command or Ctrl keys, and Proton Mail's single
  keys, which the terminal interface takes too. A single key is read from the
  text typed, so a symbol is the same key on every keyboard layout, and only
  while no text field has the keyboard and no menu is open; `App::handle_key`
  drops it while `Settings::single_key_shortcuts`, Settings › Keyboard's switch,
  is off. A single-line
  field, the search's or one of the composer's, takes the keyboard back on
  the Enter that egui gives it up on, so letters typed after it stay text.
  The search field, the one that names a folder or a label and the
  signature's in Settings are each one editor for every session, so the shell
  drops their memory, whose undo history holds what was typed, whenever no
  mailbox is open; each draft's fields are editors of its own.
- [`src/app/`](../src/app/) owns application state and decisions. `App::update`
  consumes messages and returns `Effects`; [`effect.rs`](../src/app/effect.rs)
  defines the work requested by the state machine. Its dispatch only names
  the method each message goes to, beside the one that asked for it, in the
  module of its part of the state: the list, its pages, a search, the
  folders and the counts in [`listing.rs`](../src/app/listing.rs), a folder
  or a label being made, changed or deleted in
  [`folders.rs`](../src/app/folders.rs), saving an
  attachment in [`attachments.rs`](../src/app/attachments.rs), a link waiting
  to open in [`links.rs`](../src/app/links.rs), leaving a mailing list in
  [`unsubscribe.rs`](../src/app/unsubscribe.rs), and inspections and new mail
  in their own.
- [`app/inspection.rs`](../src/app/inspection.rs) bounds best-effort conversation
  inspection to 50 distinct candidate IDs including at most four running tasks.
  A conversation an inspection left as one is remembered as it was listed
  then, with the folder's grouping, and is not asked about again while a
  refresh lists it the same.
  Waiting IDs retain no backend or task; completion admits the next candidate.
  Only accepted page responses enqueue work, including already displayed splits;
  targets removed before admission are skipped. Folder changes, server search,
  another filter or order, accepted refreshes, and sign-out cancel running
  futures and clear waiting IDs; dropping the owner does too. A split lists
  only the messages the list's filter shows (`ListFilter::shows`), since Proton
  lists a conversation under Unread for one unread message; with none of them,
  the conversation is kept whole.
  Completion must match its session, folder, and unique running request before
  applying results or releasing a slot. Each inspection is registered under
  the request ID `App` hands out for it, asked for only when
  `Inspections::can_start` says one will start. A confirmed local read or organizing
  mutation advances the mailbox's inspection revision. Older inspection data
  cannot overwrite that mutation, but completion still releases its slot and
  admits queued work. Cancelled responses cannot affect a later visit to the
  same folder. The Proton adapter's 15-second deadline covers
  both semaphore admission and the metadata request. Overflow, timeout, and
  non-authentication failures preserve Proton's grouping.
- [`app/mailbox.rs`](../src/app/mailbox.rs) owns folder and search pagination.
  Loaded folders keep their rows, ID index, page cursor, and inspected grouping
  decisions together when cached, for the eight folders left most recently;
  reopening one that was let go loads it again. Older pages append in date order, while
  overlapping dates are merged. Each split retains its server conversation
  metadata and member IDs, with a reverse message-to-conversation index. Refresh
  reuses the displayed members when that conversation's metadata is unchanged
  apart from read/star flags and labels, its folder's included, which the next
  inspection brings for each member. Deeper split rows are classified by their parent's
  time and identity, so an older member cannot survive as an unrelated page row.
  Changed conversations invalidate their old members before using the new server
  row. Inspection replaces all prior members together, with fresh metadata and
  unique IDs, and can update an already displayed split without collapsing it.
  A thread split while it is open has no row of its own, so marking it read
  goes by the split's record: the thread is read while any member is unread,
  in the folder that lists its members, and a confirmed read clears them all.
  Grouping records are pruned with their loaded rows; no disk storage is added.
  Ordinary appended pages do not rebuild or scan the grouping index; refresh
  uses an ID-to-row index to move existing metadata into the new listing.
  Proton pages a folder by position, so each row a confirmed action takes out
  of the loaded pages moves its later pages up by one: **Load more** asks for
  the page that holds the first row not loaded, and the rows it repeats are
  dropped as already listed. A row that comes back, as with Undo, counts again.
  The Filter menu asks Proton for only some of a folder's conversations
  (`ListFilter`: unread, read, or with attachments) or for another order
  (`ListOrder`: oldest first), which core sends as `Unread`, `Attachments` and
  `Desc`; Proton filters, sorts and pages, and nothing is sorted here beyond
  keeping the loaded pages in that order. The listing of all of them, newest
  first, waits in the cache meanwhile, so going back to it shows it at once,
  and no other listing is ever cached. Whatever keeps rows in order (merging a
  page, refreshing, listing a row again by its date) compares
  `ListOrder::rank` of their dates, higher for the row that goes first, so
  one code path serves both orders. A row read under the unread filter, or
  made unread under the read one, stays until the list loads again, but counts
  as gone from Proton's pages the same way; the one open in the reader is
  listed again after each first page while it is open, so the reader's
  toolbar and the keys, which act on the open row, still find it. Another folder opens unfiltered,
  newest first. The demo, which lists from a snapshot after each change, keeps
  the rows already listed the same way.
  Page responses preserve the open reader, including expansion and quote state.
  A server search submitted while a folder page loads waits for that page, so
  the search does not turn the folder response into a stale one. A failed list
  request records what it asked for (`ListAttempt`: the folder, a next page or
  a search), so the list's Try again sends the same request again. Clearing
  the search clears only the search's own failure; a folder that failed to
  load keeps saying so. When a search's first page fails because Proton
  cannot be reached and the person turned on searching this device, the app
  asks `MailBackend::search_local` instead, which reads the index that
  `ruston-cli index` built through core's `search_local_read_only`, never
  writing it; its
  answer, applied under the same request, marks the results as this device's,
  and with no index, or one that cannot be read, the search fails as Proton's
  did and says why.
  A refreshed listing can regroup a message or omit its row without proving
  deletion; the reader remains visible and loses its cache stamp if its row is
  absent. Typing in the search field keeps the reader open the same way, even
  when its row no longer matches; a move of that hidden row opens nothing in its
  place. Server results, folder changes, and organizing actions retain their
  existing selection behavior. Reader scroll resets only when opening another row.
  Readers left behind stay in a memory-only cache of eight, each with the
  stamp of its row (kind, time, message count), and reopen from it while the
  row still has that stamp. A label put on a row or taken off it, confirmed or
  in the demo, reaches the reader of that row, open or kept, since its Labels
  menu offers to add or remove each by what it holds. Once the open conversation shows, from the network
  or that cache, `App` preloads into the cache the row a move out of the view
  would open in its place: the one below, or the one above at the end of the
  list. It keeps the stamp its row had when asked for, so a row changed since
  loads afresh; one preload runs at a time, a newer one or the reader's next
  load stops it, and nothing marks a preloaded conversation read until it opens.
  [`ui/mailbox.rs`](../src/ui/mailbox.rs) keeps two visible row IDs, their parent
  conversation, indices, and the scroll offset for the current folder, filter,
  order and search.
  Appends with unchanged
  indices take a constant-time check. When a merge, refresh, or inspection moves
  those rows, the next frame restores the exact message or its conversation's
  visible representative at the previous screen position, using egui's scroll
  state. A message anchor survives a temporary grouped parent. A list at offset
  zero stays at the top during startup and inspection. A new mailbox view resets
  native scroll and animation state left by a previous session, and another
  folder, filter, order or search opens at the top of its list rather than at
  the offset the last one was left at. Explicit reveal
  requests take precedence, and sign-out clears the anchors. No complete listing snapshot or
  persistent scroll data is added.
  The reader's buttons sit on one row over the conversation
  (`reader::toolbar_row`): its actions joined in one group of icons
  (`widgets::segmented`), then Reply, Reply all and Forward for its newest
  message, which a reader too narrow for both moves to a row of their own; in a
  thread, each open message ends with its own. They act on the rows chosen
  (`Message::ApplyAction`); a row's
  context menu names its row (`Message::ApplyRowAction`) and offers the same
  moves and flags, built by `reader::moves` and `reader::flags`, with the
  toolbar's Move to… list and, for one row, its label list
  (`reader::destination_list`, `reader::label_list`) in menus beside it. Both reach
  `App::apply_to_rows`, which acts through the demo service or
  `Mailbox::start_actions_on`, so a row acted on from its menu is never opened
  or read automatically. A row dragged onto a place of the sidebar, or onto an
  icon of the folded one, moves the same way
  ([`ui/mailbox/dragging.rs`](../src/ui/mailbox/dragging.rs)): egui's drag
  payload carries the row, whether the rows chosen with it go too, and
  `reader::move_targets`, the places its menu's moves offer, which alone
  outline themselves and take the drop as that menu's message. With a touch
  screen, rows sense no drag, so a drag still scrolls the list. The mailbox also keeps the rows chosen together with
  Command or Shift (`ToggleSelected`, `SelectThrough`, and Shift with an arrow
  through `Mailbox::extend_selection`), with the row a Shift range starts from
  and its far end. Two or more close the reader, which shows how many and
  their moves and flags, and `Mailbox::rows_acted_on` names them, in list
  order, instead of the open row; the menu of a row among them acts on all.
  A change that leaves one row opens it, opening a row or `Esc` lets go of the
  rest, and rows the list no longer shows drop out of the choice; Command and
  A choose every row listed (`Mailbox::select_all`). Each row chosen keeps an
  action of its own in the queue below, but those started together go to
  Proton in one request of up to 50 (`Mailbox::request_group`), when they are
  the same action on rows of one kind read in one folder and none waits for an
  automatic read; Proton's answer settles each in turn, and a refused request
  takes all of them back and reloads the list. A move of several offers one
  undo for all of them, from which a refused row drops. A message header's
  context menu copies its sender's or its recipients' addresses through
  `Message::CopyAddresses`, which `App` joins with commas for the clipboard.
  In Trash or Spam, and never in search results (`Mailbox::deletes_for_good`),
  the reader's toolbar, a row's menu and the menu of rows chosen together
  offer `MailAction::DeleteForever`, and the list's header empties the folder
  (`Message::EmptyFolder`). Neither starts before the person confirms it:
  [`app/deletion.rs`](../src/app/deletion.rs) keeps the question
  (`Deletion`), which the window shows as a dialog, `Esc` and a change of
  folder drop, and only `Message::ConfirmDeletion` acts on. The rows then go
  through the same queue as a move out of the view, with no undo; Proton's
  service deletes a conversation only from the folder it is read in, refusing
  a row with none, which All mail would stand for, and empties only Trash or
  Spam (`Emptying` says it is on its way, or why Proton refused it).
  A message says how to leave the mailing list it came from
  (`Message::unsubscribe` in core, which reads the raw `UnsubscribeMethods` so
  that a shape it does not know never keeps mail from opening), and its card
  offers it. [`app/unsubscribe.rs`](../src/app/unsubscribe.rs) takes each way:
  `Unsubscribe::OneClick` waits for `Message::ConfirmUnsubscribe`, then
  `Client::unsubscribe` asks Proton and marks the message, and the open and
  kept readers show it as `Unsubscribe::Done`; a `Page` becomes the pending
  link, asked about whatever Settings say; a `Mail` passes the checks of an
  email link (`mailto::Request::new`) and fills a draft the person sends.
  Mail can also go on its own: an account that chose so in Settings › General
  (`Accounts::delete_after`, a `DeleteAfter` of a day, a week or 30 days) has
  [`app/auto_delete.rs`](../src/app/auto_delete.rs) check its Trash and Spam
  as the mailbox refreshes itself, at most once an hour. A check reads the
  last one, which [`auto_delete.rs`](../src/auto_delete.rs) keeps in a file
  beside the settings, and acts only once a whole period has passed since: it
  lists every message in Trash and Spam (`MailBackend::trash_and_spam`),
  deletes for good those the last check found too (`auto_delete::found_again`,
  then `MailBackend::delete_messages`), and keeps what it found, less what
  went, for the next. So the first check after turning it on only notes what
  is there, and nothing goes sooner than a whole period after a check first
  found it. Turning it on asks first, as `Deletion::Automatic`; turning it off,
  or the session ending, clears the flag `Checks` holds for the check under
  way, which then neither deletes nor keeps anything. A check that deleted
  something, or failed to, says so in a `Notice`, and Trash and Spam are
  listed again. The demo process and settings held in memory keep no account
  files (`Settings::account_files_folder`), so they are never checked. While
  it is on, the list of Trash or Spam, never search results, says how long
  mail stays there, with a link to Settings › General.
  An action shows as soon as it is asked for. A move out of the view takes the
  row away, offers its undo and names the row to open in its place. Starred and
  labels list mail wherever it sits, so a move to another folder keeps the row
  there and the mailbox remembers where it went, for the reader's buttons and a
  later undo; Spam and Trash still take it out. One notice at the foot of the
  list carries the undo offer or, with none, `App`'s `Notice` of a message sent,
  a file saved or a newer release. With Settings shown it sits at the foot of
  their page, above Back to mail, and its words wrap rather than run
  past the list, the page or the window. Words that fit on one line share it
  with the notice's button, both centered on a line as high as the button;
  longer words wrap and put the button below them.
  [`ui/mailbox.rs`](../src/ui/mailbox.rs) times it by `Settings::notice_seconds`,
  5 unless Settings → General changes it and kept between 3 and 10, starts
  its time again while the pointer rests on it, then sends `DismissUndo` or
  `DismissNotice`, which drop it only if it is still current. The undo offer keeps each row as
  it was listed, so `Mailbox::start_move_back` lists it again at once, where its
  date puts it, even from a page a reload would not read; a refused move back
  takes it away again. When a confirmed move belongs in the view but its row is
  not listed, `App` reloads the list. A read or
  star flag changes on every copy of the row, and the flag it replaced is kept
  by request. One action is on its way to Proton at a time: actions asked for
  meanwhile wait in order in the mailbox, so a move back follows its move, and
  each completion returns the next request to `App`, which creates the
  asynchronous effect only then. A refused action puts back the flag it
  replaced, unless a later action changes the same flag, and drops its undo
  offer; a row a refused move took out of the view comes back with the list,
  which `App` reloads. A confirmation applies its flag again, over a confirmed
  automatic read, and takes out again a row that a search brought back while
  its move was on the way. Actions start while a refresh leaves the rows on
  screen, as it does once the list has loaded, even with no rows (so a
  refresh of an emptied list neither draws skeletons nor stops its Undo),
  but not while a folder first loads, a search's answer is on its way
  or Load more asks Proton by position (`Mailbox::takes_actions`). Proton may
  have read a folder's first page before applying the actions still on their
  way or those confirmed since the page was asked for, an automatic read among
  them, so the page shows them again in order: a move out keeps its row out, a move that keeps its row here
  keeps it listed as it was, and a flag stays changed. A page of search
  results shows them again the same way, those confirmed since the search was
  asked for included, so a row moved out of the view stays out of them.
  Actions asked for in another folder change nothing there.
  The mailbox state machine also orders read mutations by row. An explicit
  read/unread action accepted during an automatic read waits at the head of
  that line until the read succeeds. A failed or timed-out predecessor fails it
  visibly instead of sending it with uncertain remote ordering, and the action
  behind it is still sent. Automatic reads cannot start while an explicit read
  mutation on the same row is pending or waiting. Stale or duplicate
  completions never release a queued request. Successful automatic reads still
  update local state, so a later explicit failure does not hide an already
  confirmed read, and reload the folder counts even when the person has moved
  to another folder meanwhile.
- `App` asks for the account's folders and labels when a mailbox opens; the
  Proton adapter requests the two lists at the same time. A list
  that arrives renames the open custom folder or, once it is gone, falls back
  to Inbox. A failed request changes neither the open nor the remembered
  folder, and the next refresh asks for the list again. Work under way keeps
  the folder as it was named when it started, so `Mailbox::shows` compares
  folders by their stable key, Proton's ID for a custom one: an action, a
  read or an inspection that answers after a rename still lands in the folder,
  and an inspection's answer frees its place before anything else is checked.
- [`src/runtime.rs`](../src/runtime.rs) runs asynchronous effects off the UI
  thread and sends their results back as messages. UI drawing does not wait for
  network operations.
- [`src/mail/`](../src/mail/) translates between the desktop mailbox model and
  either [`ProtonMailService`](../src/mail/proton.rs), backed by `ruston-core`, or
  the local [`DemoMailbox`](../src/mail/demo.rs). Its
  [`model.rs`](../src/mail/model.rs) defines the types the desktop uses. The
  demo account has a folder and three labels of its own, with mail in them, so
  moving and labeling work there as with an account. The
  demo answers its fictional mail with core's `reply_recipients`, given the
  flags Proton would set (received, sent, or a draft never sent), so a reply
  goes where it would with an account; its tests find conversations by what
  they are, not by their place among the fixtures. Its account has two
  addresses, so the composer's choice of sender shows, and a message sent from
  the second is kept as sent from it.
  Actions on a conversation row use Proton's conversation endpoints, one
  request each: a move, a star or a custom label applies to every message in
  the conversation, as in Proton's web client. A sign-in has two minutes of
  its own time: `PromptTime` sets aside how long its CAPTCHA, code and mailbox
  password prompts wait for the person, and running out is a timeout of its
  own, not a failed connection. The mailbox password of a two-password account
  is a prompt of the same sign-in, through core's `LoginPrompts`, so the
  password and code are not entered or checked twice. The adapter tells the
  sign-in failures apart by core's error kinds, not by their text: a mailbox
  password needed, a security key the account requires, user keys that do not
  open, and a session saved for another API address each have their own.
  Resuming the saved
  session at startup has the same two minutes. A failure that may pass, such
  as no network, Proton being busy or down by core's `ApiError` rule, or
  locked password storage, keeps the session saved, and `App` offers the sign-in screen's **Try again**,
  which resumes it again; only the check the startup screen waits for is
  applied. Before the first frame, `App::boot` asks core's
  `Client::has_saved_session`, which looks only for the session's metadata
  file, never the keychain. With one, the startup screen is the mailbox's
  columns as skeletons, at their stored widths, from
  [`src/ui/mailbox.rs`](../src/ui/mailbox.rs)'s `show_opening`; without
  one, it is the plain waiting screen, so whoever has to sign in sees no
  mailbox flash by first. The skeletons stand where the mailbox will: the
  sidebar's first row as tall as its own, or, folded, a mark on each of the
  strip's icons in the strip's own rows (`rail_slot`), the list's head (its title and
  Refresh, the search field and Unread, the line under them) from the same
  heights the list lays out with, and in one column the buttons between the
  panes, laid out unseen as the mailbox's own, so nothing moves when the
  mailbox replaces them.
- [`src/settings.rs`](../src/settings.rs) stores desktop preferences, a demo
  process in a file of its own, and moves a file it cannot read aside before
  saving defaults in its place. A first run, with no file yet, starts from
  `Settings::first_run`: it follows the system's light or dark mode, and text
  keeps the bundled fonts until Settings chooses the system's;
  `Settings::default()`, which the rest of the code and the tests build on,
  keeps Dark and the bundled fonts, and a field a saved file lacks reads as
  off. `App` writes settled settings off the
  interface's thread, one write at a time, and counts a write only once it
  succeeds: one that fails is tried again with the next change and on
  quitting, not on every frame. The write on quitting waits for one still
  running, and the file keeps the newest revision written, so a write that
  finishes late never undoes a newer one. `Settings::account_files_folder`
  names the folder beside them for each account's own files, such as its
  last automatic-deletion check, only for the settings a real account uses;
  [`src/downloads.rs`](../src/downloads.rs) writes downloaded attachments.
  Incoming attachment saves have a session and unique request ID. **Save as**
  chooses a destination before downloading; cancellation starts no download,
  and stale or duplicate choices/completions cannot change a later save. A
  save that lands becomes `App`'s `Notice::Saved`, and a failed one is kept
  with its attachment's ID, so the files listed after a message's body
  ([`ui/reader/attachments.rs`](../src/ui/reader/attachments.rs), a chip each,
  with an icon for the kind its name's extension says) mark its chip and say
  why under them. Both
  save actions use the backend's signature checks before starting filesystem
  work on a blocking worker. Downloads use sanitized sender names with numeric
  collision suffixes; explicit destinations use the user's exact absolute path.
  Both write through core, with exclusive creation, and never replace existing
  files or follow a final-component symlink. [`src/file_manager.rs`](../src/file_manager.rs)
  reveals saved files: Finder on macOS, FileManager1.ShowItems with an encoded
  file URI on Linux, and on Windows the shell's `SHOpenFolderAndSelectItems`,
  called on a blocking worker in a single-threaded COM apartment, which takes
  the path whole where Explorer's command line splits it at commas. Linux
  bounds connection and reply to three seconds and falls back to opening the
  containing folder with `xdg-open`. Finder's `open -R` and that `xdg-open`
  are waited for like the browser opener below.
  The widgets the views share, icon buttons, groups of joined icon buttons
  and the menus a button opens, the check box,
  text fields, buttons with their emphasis and confirmations, are in
  [`ui/widgets.rs`](../src/ui/widgets.rs), which takes its colours, sizes and
  icons from the theme.
  The appearance preference is applied by [`ui/theme.rs`](../src/ui/theme.rs)
  to egui visuals and custom-painted widget colors; egui gives each window's
  title bar the same theme when it changes. Following the system sets egui's
  `ThemePreference::System`, which tracks the theme winit reports, with the
  stored scheme as its fallback; settings keep that choice in a field of its
  own, so an older version still reads a scheme it knows. winit 0.30 reports
  no system theme on Linux, where the look the desktop's settings portal says
  it prefers is the fallback, ahead of the stored scheme. There `theme::TitleBar`
  tells each window the theme it is drawn in, in place of egui, which would ask
  for the system's: winit makes that a dark frame on X11, and Wayland's frame
  reads the desktop's look only when asked.
  With Windows' Animation effects off, or macOS's Reduce motion on
  (`NSWorkspace`'s `accessibilityDisplayShouldReduceMotion`), each read on
  every pass, `theme` sets egui's animation time to zero and scrolls without
  gliding, so loading pulses keep the still picture of an unfocused window.
  On Linux [`ui/portal.rs`](../src/ui/portal.rs) asks the desktop's settings
  portal on a thread of its own and follows its changes, asking for a pass
  after each: `color-scheme`, and `reduced-motion` where the portal has that
  setting, GNOME's `enable-animations` where it does not yet. Only its first
  call waits for the portal, at most 100 ms, so the first frame already has
  the desktop's look. winit gives a Windows title bar the Windows theme again
  whenever Windows announces a changed setting, so
  `theme::TitleBar` repeats egui's request for the main and composer windows
  when the Windows theme changes or the window comes back to the front. A
  change announced while the window keeps focus shows until then. The shell
  stores the preference for the next run and applies
  [`ui/fonts.rs`](../src/ui/fonts.rs)'s font policy.
  The text size is `Settings::text_scale`, one of `TEXT_SCALES`; a loaded
  value takes the nearest, so text is only drawn at sizes the layout was made
  for. The shell hands it to `theme::set_text_scale` on every pass, which
  scales egui's own text styles and keeps the scale for `theme::text_scale`
  and `theme::text_size`. Every size of the type scale goes through them, and
  so does every length made to hold text: a conversation row's height, the
  step the virtualized list places and scrolls rows by, its time column, the
  sidebar's rows, compact buttons, and the lines of a message header with the
  signature mark that stands in them. An icon button is as tall as a button
  of words, so a toolbar keeps one height. Other icons, padding, panes and
  corner radii keep their size, which only the zoom changes. The reader stamps
  remembered block heights with the body text's height, so a new size lays
  the blocks out again.
  Bundled typography stays primary by default. It has one weight, so the
  sidebar's chosen place is drawn twice, a physical pixel apart, to read as
  bold (`fonts::single_weight`); the system's face is drawn once. The optional
  system UI face is San Francisco/Helvetica Neue on macOS, Segoe UI/Arial on
  Windows, or Fontconfig's sans-serif family on Linux (with known local
  alternatives).
  Installed language fonts are appended to both families; the monospace
  primary and all existing sizes remain unchanged. Missing/invalid fonts are
  skipped. A character none of them has, emoji included, egui finds among
  the system's fonts through eframe's `system_fonts`, and draws color glyphs
  in color. egui's bundled fonts carry no emoji or symbols, so the star and
  the paperclip the interface draws are an icon and a painted wire, not text. Reads are capped at 32 MiB per file and 48 MiB total for fallbacks;
  at most 32 collection faces are examined for a normal, regular-weight face.
  Accepted bytes are cached for the process lifetime, and egui shares them
  with each context and scale instead of copying them. Linux Fontconfig
  discovery has a one-second timeout and bounded output. Installed fonts load
  on a background thread, once per process, so reading them (about 23 MB on
  macOS) never delays the first window: the bundled fonts apply at once, and
  the installed ones are applied on the frame after they finish loading. Tests
  load them in place for a consistent font set. Switching the optional
  preference reinstalls fonts only when the mode changes, on the next egui pass.
  No fonts are downloaded or included from the OS in the application bundle.
  The signed-out screen offers the same appearance choice directly through
  `App::update`; password visibility stays only in transient UI state. The
  desktop dispatch clears it on submit, cancellation, or a move away from a
  password step.
- [`app/layout.rs`](../src/app/layout.rs) owns the minimum widths for usable
  columns, 200 points for the sidebar and the list and 410 for the reader,
  room for its toolbar on one line, the label menu and the replies included,
  at the usual text size,
  and chooses compact presentation when they cannot fit beside the sidebar as
  it is: below 812 available egui points, or, folded, the strip's width and
  612. Dragging a divider stops at the same minimums, but a reader with nothing
  to read, act on or write in keeps 120 alone, so narrowing the window does not
  squeeze the list for it. A conversation opened then takes its 410 from the
  list, which goes back to its width once the reader is empty again
  (`mailbox::ListRoom`).
  [`ui/mailbox.rs`](../src/ui/mailbox.rs) then shows a single pane with Folders,
  Mail, and Reader/Message navigation; Mail repeats over the list why the last
  action failed, which columns show under the reader's buttons. The local
  selection lives in `UiState`;
  `DesktopApp` follows accepted folder selections, opened conversations, search
  focus, and new drafts without adding persistent navigation state. Compact
  rendering never sends `PanelsResized`, so returning to columns preserves the
  saved ratios and egui's remembered divider widths. Explicit UI identities
  keep list and reader scroll/expansion state when their parent pane changes.
  Search controls reserve one horizontal row in both layouts, as tall as the
  search field, whose height is known before the buttons beside it are laid
  out: they take it, and Unread takes Refresh's width while the field keeps at
  least 160 points, so the two stand as a column, leaving the
  remaining height for visible, selectable conversations. Centered controls
  must not allocate the list's full remaining height. The line under them
  that says what a search covers is kept, empty, while nothing is typed, and
  is shortened rather than wrapped, so typing never moves the list.
  The sidebar scrolls its folders and labels independently, reserving the
  account, Settings, and sign-out actions at the bottom. Folded
  (`Settings::sidebar_folded`), it is a panel of its own, a fixed strip of
  icons, so the sidebar's panel keeps its width for when it unfolds:
  `layout::widths_beside_rail` gives the list its share of the rest, and while
  folded only that share is saved, never the sidebar's. Each of the strip's
  buttons is a square in its middle, in a row as tall as the place it stands
  for in the unfolded sidebar (`rail_slot`), so folding moves no icon up or
  down. One column ignores
  the fold. The button that folds it is placed by hand in a child `Ui`, which
  takes no room the panel would grow to fit, beside a title row as tall as the
  button, whose top a shorter row would leave for the scroll area to cut off;
  it ends where the places under it do (`row_end_button`), as the buttons
  that make a folder and a label do beside their headings. The View menu's Control-Command-S
  folds it on macOS, and `F9` elsewhere, read by `key_presses` as a mailbox
  shortcut that Settings, shown beside the sidebar, lets through.
  The Proton adapter
  lists the account's folders in tree order, each before its subfolders and
  in Proton's order among siblings, and sends with them an `OwnPlaces` map of
  `PlaceLook`s: a folder's depth, from its `ParentID`, and a label's color.
  `App` keeps those looks apart from the `Folder`s, whose equality and saved
  form stay the place alone, and the sidebar indents and colors by them. Each
  `ConversationSummary` carries the label IDs Proton lists it with, and a row
  marks those of the account's labels with a dot in their colors; a label
  Proton confirms is added to or taken from the rows at once.
  A folder or a label is made from the button on its heading, which shows
  without any place under it for that; a folder also from **New folder…** at
  the end of a Move to menu, for the rows that menu acts on (`NewFolderFor`),
  and from **New folder inside…** in a folder's menu, down to the third level
  Proton takes (`FOLDER_LEVELS`). That menu (`place_menu`), which a right
  click on a place of the account's own opens in the sidebar and the button
  beside its name opens over its list, also renames a folder, renames or
  recolors a label, and deletes either.
  [`app/folders.rs`](../src/app/folders.rs) keeps the one being made, changed
  or deleted (`PlaceDialog`, with its `PlaceTask`), the window shows it as a
  dialog, and shortcuts wait while it is open. A label's color is one of
  `LABEL_COLORS`, the only ones Proton takes. `MailBackend::create_place`,
  `edit_place` and `delete_place` ask Proton; when it answers, the sidebar
  shows the change at once (a new folder after those of its kind, or after
  what its parent holds; a deleted one gone with the folders inside it, as
  Proton deletes them), the open folder takes its new name or gives way to
  the Inbox (`reconcile_open_folder`), the list of folders is asked for again,
  and the rows a folder was made for move into it as any move does. A refusal
  Proton words itself, such as a name already taken or one folder more than
  the plan allows, is shown as Proton sends it (`FolderError::Refused`) and
  keeps the dialog; an answer that never came also asks for the list again,
  since the change may have been made.
  A third heading, **On this device**, lists the labels kept for the account
  on this device alone, which Proton never hears of. Core keeps them
  ([`local_labels.rs`](../crates/ruston-core/src/local_labels.rs): names,
  colors and the conversations that carry each) in a file named after the
  account's ID, not its profile, in a `local-labels` folder beside the saved
  sessions, so signing out leaves them and only that account's session reads
  them again. Each is a place of kind `CustomKind::Local`, listed after
  Proton's and put back there whenever Proton's are loaded again
  (`show_local_labels` in
  [`app/local_labels.rs`](../src/app/local_labels.rs)), so the sidebar, the
  dialog and the Labels menus treat it as they do a label, while the app, not
  the backend, answers for it: `confirm_place` makes, changes and deletes it,
  a `SetLabel` with one marks the row's conversation (`set_local_label`; a
  message's own row stands for its conversation), and the rows and the reader
  read what a conversation carries from the labels in memory as they draw
  (`with_local_labels`), leaving the mailbox's rows as Proton sent them.
  Opening one asks Proton for the conversations it holds by their IDs in All
  mail (`MailBackend::list_by_id`, core's `conversations_by_id`, 50 a
  request), sorted and paged in memory; its rows are not split into messages
  and it has no unread count. The adapter reads such a place as All mail
  (`label_id`) and refuses to make one, so its ID is never sent. The file is
  read when the mailbox opens. Each change (`local_labels::Change`) is made
  in memory at once and queued for the file, which takes the queue off the UI
  thread under the file's lock, on top of what it holds then
  (`LocalLabelsFile::update`): the CLI's `local-labels` commands
  ([`commands/local_labels.rs`](../crates/ruston-cli/src/commands/local_labels.rs))
  change the same file the same way, so neither undoes the other, and the app
  shows what the CLI changed when the account next opens. A new label's ID
  is random (`new_id`), so both can make one at once. The demo keeps its
  folders and labels as they are changed, with its mail, for the session. That block asks for
  one more frame only while its measured height is new, so a window too short
  for it does not redraw on every frame;
  [`ui/compose.rs`](../src/ui/compose.rs) scrolls the editor in both placements.
  Closing a written draft asks with the shared confirmation over the window
  the draft is in, so the form under the question does not move. Why a send
  failed shows right under Send's row; what still stops a send shows under
  the fields it is about.
  eframe 0.38 connects AccessKit only to the main window, so screen readers
  find nothing in the composer's own window; Settings says so beside the
  placement, whose default is the reading pane.
- With a mailbox open, [`ui/mailbox.rs`](../src/ui/mailbox.rs) replaces the
  conversation list and reader with
  [`ui/settings.rs`](../src/ui/settings.rs) when `App` shows Settings. Settings
  shows one section at a time, the `SettingsSection` `App` keeps for the
  session and `Message::ShowSettingsSection` changes. In the three-pane layout
  the sidebar lists the sections in place of New message and the folders,
  under a way back to the mailbox, as Proton's web client does, its rows drawn
  as the folders' are (`place_button`); folded, the strip lists their icons,
  and compact presentation, which gives Settings the full content width, lists
  them as a row above the page. Each section's page scrolls on its own.
  A choice applies as it is made: each frame the page's controls edit a copy
  of the settings, and `preference_changes` turns what they changed in it into
  the `Message`s that set it, so nothing waits to be applied and leaving
  Settings asks nothing. Resetting the layout
  immediately restores the default window and pane sizes in `App`; the UI
  requests the window resize and clears egui's cached pane widths once it settles.
  Choices most people can leave alone, recipient encryption lookups and
  international domain names, share an Advanced section before Keyboard.
  Settings ends with an About section containing the existing logo, package version,
  technology and author credits, license, a Source code button and a
  Third-party notices button. Source code dispatches `OpenSourceCode` through
  `App`, which opens the package repository using the existing background
  browser effect. Third-party notices dispatches `OpenThirdPartyNotices`, and
  `App` hands the same effect the `THIRD_PARTY_NOTICES.txt` that
  [`licenses.rs`](../src/licenses.rs) found at boot from the running
  executable: beside it, in `../Resources` or in `../share/doc/ruston-mail`,
  the places every package puts it (see
  [Local state and tests](#local-state-and-tests)). Every system tries all
  three, so each layout is tested on any of them. The file opens in the
  system's default app for its type; a build run from Cargo has none, and the
  card leaves that button out. The card's Check for updates box is off by
  default. While it is on, `DesktopApp` sends `CheckForUpdates` as the window
  opens or the box is applied, and a day after each check by the window's
  clock, which [`releases::Schedule`](../src/releases.rs) keeps. `App`
  ([`app/updates.rs`](../src/app/updates.rs)) runs
  `releases::latest_release`, which asks GitHub's API for the latest
  published release with a reqwest client of its own: the system's proxies and
  core's TLS, a `ruston-mail` user agent, no cookies, no redirects, and at most
  1 MiB of reply, of which only `tag_name` is read, as `MAJOR.MINOR.PATCH`. A
  newer number becomes `UpdateStatus::Available` and, the first time it is
  found, `Notice::UpdateAvailable` at the foot of the mailbox; a failed check
  keeps the last answer. Their Download button sends `OpenReleasePage`, whose
  address is built from the package repository, never taken from the reply.
  Turning the box off forgets the status and leaves answers still on their way
  unread. The browser effect, like the CLI's
  human-verification page in [`hv.rs`](../crates/ruston-cli/src/hv.rs), hands
  the address or file to the system's opener without a shell, which both
  take from core's [`browser::opener`](../crates/ruston-core/src/browser.rs):
  `open`, `xdg-open`, or on Windows `rundll32 url.dll,FileProtocolHandler`
  from System32, never a `rundll32` that Windows would first look for beside
  the executable. The
  desktop waits for the opener on a blocking worker with
  [`runtime::run_to_exit`](../src/runtime.rs), so on macOS and Linux it does
  not stay behind as a zombie process. Both
  apps take that page from core's `HvChallenge::verification_url`, which keeps
  the host a challenge names only when it is one of Proton's own over https,
  and ask `HvChallenge::offers_captcha` whether a CAPTCHA answers it. Both have
  the CAPTCHA solved on that page and retry with the challenge's own token once
  the person confirms; the CLI's `--captcha-manual` opens the API's captcha
  page instead and takes the token it hands back on a loopback listener.

For example, opening a conversation starts in
[`ui/mailbox.rs`](../src/ui/mailbox.rs). The action reaches
[`App::update`](../src/app/mod.rs), which requests a load through `MailBackend`.
The runtime executes it, `ruston-core` reads and decrypts the messages, and a
result message updates [`app/reader.rs`](../src/app/reader.rs). Only the newest
load is kept: opening another conversation, changing folders or ending the
session aborts the one in flight, and the reader ignores its answer. Each
message keeps Proton's unread flag, so its first unread message, or else the
newest, opens and is scrolled into view once, on the pass after the
conversation opens, never on a refresh. The reader keeps each message's first
40 words for its folded header; they are read from `RichBody::plain_lines`
only as far as the words go, so a long body costs the interface thread no
more than a short one when a conversation arrives. Only the
answer the reader waits for marks a conversation read, so a late one cannot
mark the conversation on screen. A conversation chosen while a draft fills the
reading pane folds the draft (`Compose::folded`) into a strip over the reader,
so it shows and is read as usual; `Message::ContinueWriting`, or asking for
another message, unfolds it. Nothing is marked while a draft covers the
reader, as when a conversation arrives after the draft was unfolded again:
once a message uncovers it, `App::update` marks the conversation opened behind
the draft, if it is still the open one. Core's
[`html/rich.rs`](../crates/ruston-core/src/html/rich.rs) converts sanitized
HTML into the rich-body model both apps draw, which the desktop adapter keeps
as `MessageBody::Rich`. Before it builds a tree, the sanitizer counts what the
tree would cost, a step for each element open around each tag and for each
element above the last `<b>` or `<font>` left open at each run of text (the
parser walks down to it to check it is still open, and a line break ends a
run), and how many
nodes the tree would hold (elements with their attributes, and comments, which
keep the text on either side apart), running html5ever's tree builder
over a tree that keeps nothing, and keeps a body over either limit
(`MAX_TREE_WORK`, `MAX_TREE_SIZE`) as its text alone: elements opened tens of
thousands deep would take seconds to parse, and the parser gives each block a
copy of every `<b>` or `<font>` left open before it, so fifty kilobytes can
make millions of elements. Before any of that,
[`html/attributes.rs`](../crates/ruston-core/src/html/attributes.rs) ends a
tag at 256 attributes: the tokenizer compares each with all those before it
and hands nothing over until the tag ends, so no count of its tokens could
stop it. The sanitizer keeps, of styles, only `display` and
`visibility`, and the `hidden` attribute, so `html::hides` can tell text the
sender hid: the model keeps it, marked on its spans and blocks, and an
element of the same name within the hidden one does not end it. It also keeps
`font-weight`, `font-style`, `text-decoration` and `text-align`: the parser
follows them, `center` elements and the `align` of a paragraph, a heading, a
cell or a row, through a bounded stack of styled elements, as a browser lets them apply within, and records them on each run's
`SenderStyle` and each block's `centered`, apart from what tags did. As
WebKit and Blink do, a table set across the page (`width="100%"`; the
sanitizer keeps a table's `width` for this) drops the centering a
`center` element, an `align` or `-webkit-center` gives what holds it, while a
style's `text-align: center` still reaches its cells.
Margins, padding and borders it rewrites first, in
[`html/spacing.rs`](../crates/ruston-core/src/html/spacing.rs), through
ammonia's `attribute_filter`, which runs before its property filter. Read
with the CSS parser ammonia uses (`cssparser`, at ammonia's version), so a
comment or an escape hides nothing from it, every declaration of them the
sender wrote is dropped, and in their place come `margin-top` and
`margin-bottom` of `0` or `1em`, where the sender gave a block room or none,
and `border-top` and `border-bottom` of `1px solid`, where a line runs across
a block with none down its sides. Nothing else of them comes through, so a
quoted reply cannot be overlaid. The parser reads that room, with
`spacing::around`, so raw HTML reads as sanitized HTML does, on top of what a
browser gives each block: a paragraph, a heading, a list, a quote and
preformatted text have room above and below, a `div` and its kin none. A
paragraph that follows another with no room between them is `joined`; rows
and cells keep the room of paragraphs, a blank line (`<br>` alone, or a block
of `&nbsp;`) leaves some, and two lines that only a bare block's default
leaves tight must both be short (80 characters), so a newsletter whose margins
came from a stylesheet keeps its paragraphs apart. The reader draws a joined
paragraph right under the one before it (`room_after` takes back egui's item
spacing), and the CLI writes it on the next line. A line a border draws
across a block becomes a `BlockKind::Rule` above or below it: a cell's above
its row only when the cell starts the row, and under the row once it ends; a
table's before it, so a table of data keeps that line while its own grid
goes. There are never two in a row, none before anything, and one a border
drew under the last block goes. A table that holds no data, of one row whose
two to four cells hold their text in blocks of their own (not running on
from one cell into the next), each of at most four visible paragraphs and
120 characters, with no table, picture, heading or list within, becomes a
`BlockKind::Columns`: each cell its blocks, which keep how closely they
follow one another. The reader sets them side by side with egui's `columns`
where each gets 150 points, else one under the other; plain text and the CLI
write them one after the other. The
reader counts them unless **Use the sender's text styles** is off
(`Reading::sender_text_styles`), centering a line that fits on one, and each
line a line break ends on its own; the CLI
always writes them as Markdown markers. The same stack notes an element with a
background of its own, `background-color` or a cell's `bgcolor`, white aside:
when it ends having held nothing but one link of at most 60 characters, the
link's runs are marked `button`, and the reader draws them as one button that
still goes through the link prompt, under the same setting. Any other link is
underlined at rest, not only on hover as egui's `Link` is, so it stands out
from the text by more than its colour. A table is read as the paragraphs of
its rows, as before, while its cells are kept apart; at its end, one that
holds data replaces those paragraphs with a `BlockKind::Table`: no table within
it, no image, list, heading or other block, no text outside a cell, cells of at
most 120 characters, two rows and two columns or more, and rows of one width,
counting `colspan`, unless a row of headings names the columns. The reader
draws it as a grid that scrolls sideways, or as lines when **Show tables of
data in columns** is off (`Reading::data_tables`); the CLI as columns between
pipes, measured in terminal cells. An image that names a part of its own
message (`cid:`, which the sanitizer keeps, as it keeps no other scheme but a
link's) carries that part's `Content-ID`, which core reads from an
attachment's headers. An image inside a link keeps that link's target
(`BlockKind::Image::link`), through the same filter as a text link's, so the
reader draws its description, or the picture, as that link, with the same
hover, prompt and menu (`follow_link`), and the CLI writes it as a Markdown
link. When the reader reaches one, it sends
`Message::LoadInlineImage`; `App` ([`app/pictures.rs`](../src/app/pictures.rs))
checks it is a part of the open conversation within the size limit, downloads
it as it does an attachment to save, and decodes it on a blocking worker with
[`pictures.rs`](../src/pictures.rs), which takes only PNG, JPEG, GIF and WebP,
by the file's own bytes, refuses one too large before decoding it, makes a
wide one smaller, and multiplies its colors by their alpha, as a texture takes
them, so making the texture on the interface's thread only copies them. A
message asks for all its pictures as it opens, so they take
turns, two fetched and decoded at once, and none starts after the first that
does not fit. The pictures of the open conversation live in `App`, at most
96 MiB decoded, and go with it; the reader keeps one texture for each and lets
go of those `App` no longer has. Both keep them by message and then by
attachment, as a saving file's row names its message too: a PGP/MIME body
names its parts by their place in it, so two messages may each have a
`mime-1`. The terminal shows none. The reader
leaves it out, or draws it in grey with **Show text the sender hid**
(`Reading::show_hidden_text`); the CLI, plain text and the search index always
leave it out. A preformatted block has no runs to set text apart, so what the
sender hid within one is left out even then; one hidden whole is a hidden block. It appends visible text in runs instead
of comparing styles and link targets for every character. Styled spans share
each normalized target as `Arc<str>`, keeping the body safe to send between
workers and the UI. When equal adjacent anchors merge, the stored span adopts
the current shared target so later runs compare the same allocation. The reader
creates an owned URL string when dispatching a link click. It draws at most four
levels of quotes and indents lists at most eight levels deep, as the CLI does;
deeper content keeps the last indent, so text never leaves the column. A long
message costs what is near the screen, not all it holds: `block_in_sight`
remembers the height each block took, with the width, scale and Settings it
depended on, and a block more than a screen away only leaves that room. A
table of data is one block, so `TableLayouts` keeps the same for its rows:
laid out whole once, it remembers each row's height and each column's width,
and after that only the rows near the screen are, with the columns as wide
as the whole table made them, the first and last rows always. A screen
reader, which reads what is out of sight too, keyboard focus outside a
text field, which moves among links, and a text selection, which egui keeps
only while it sees both its ends, have everything laid out as before. The
reader's selectable text goes through `selectable_label`, which draws it as
egui's `Label` does but, out of sight while text is selected, still hands it
to egui's `LabelSelectionState` clipped to nothing: it keeps the end of the
selection it holds and its part of a copy, paints nothing, and never takes
the dragged end. While that text is dragged, the wheel scrolls the reader as
egui's scroll areas do during a drag, and `text_selection_scroll` scrolls it
toward a pointer held at or past its top or bottom edge.

The adapter maps the entire core `FullMessage` into `MailMessage`, preserving
the body's `Verdict` through both conversation and individual message reads.
The reader shows body signature status beside the sender's address, including
collapsed cards, where the address follows the sender's display name and the
name is truncated first: a closed lock only for verified signatures, an open lock for
unsigned or unverified bodies, and a danger-colored warning for invalid
signatures. Core counts a signature that none of the sender's keys made as
invalid, not unverified, which it keeps for a sender with no keys to check.
Hover text and accessibility labels explain the verdict. The sender's domain
does not determine the icon. This verdict applies to the body alone, not its
attachments. A message core could not decrypt keeps its headers and reply
recipients with an `Unreadable` body: the reader shows a notice in place of the
text, and the header says the message could not be decrypted.
Loading and loaded readers share the scroll container, bounded column, heading,
and toolbar layout: the heading and toolbar stay in `reader::reader_head`, over
`reader::reader_scroll`, whose messages alone scroll. Loading uses the listing's subject and message count and
disables actions; unknown message fields remain skeletons. Skeletons and the
ring of the waiting screens (opening, signing out) pulse on one clock in
[`ui/theme.rs`](../src/ui/theme.rs): with focus they ask for a frame every
50 ms, and without focus they hold still and ask for none. A pulse changes too
little in 50 ms to jump, where a turning arc stepped 18° a frame. The first skeleton
card follows the initial expansion preference and reserves the real header,
sender icon inset, and reply area before its body markers. The scroll reset for
a new selection is applied during loading rather than waiting for the response.
The Labels button is a fixed-size tag icon, filled while the conversation
carries a label, so nothing reflows when the detail arrives with its labels.
Body lengths and attachment lists remain content-dependent.

Desktop new-mail detection is owned by
[`app/notifications.rs`](../src/app/notifications.rs), independently of unread
counts and the visible folder. A metadata-only adapter request reads the latest
20 Inbox messages; it neither decrypts bodies nor starts thread inspection.
The first successful snapshot after sign-in or enabling notifications is silent.
Later unread message IDs at or beyond the observed timestamp watermark can
produce one notification per check. A bounded set of IDs at that watermark
handles equal timestamps; it is process-local and not a complete event log.
Older/backdated or already-read mail and arrivals outside that recent page may
be omitted. Detection admits one request at a time, checks session plus request
ID on completion, and clears on disable/sign-out. Failed requests retain the
previous reference and release their slot; session expiry closes the mailbox.

[`ui/auto_refresh.rs`](../src/ui/auto_refresh.rs) schedules 60-second foreground
and 180-second background polls with one pending page request and backoff up to
300 seconds. It is timed by the window's own clock (`DesktopApp::clock`), not
egui's, which stands still while the window is minimized or covered and no
pass is drawn; egui requests the timed wake-ups that run `logic` then. Under
Wayland winit cannot tell that a window is minimized or hidden, and its redraw
waits for a frame the compositor does not ask for; eframe runs `logic` alone
once that frame is 250 ms late, so the polls go on there too (seen with a
probe build on headless Weston). A
minimized window counts as away (`has_keyboard`): egui keeps the focus its last
pass saw, so it would still poll as in front. Busy mailbox
or send operations defer polling. Returning after 30 seconds can refresh early
if a recent success or failure backoff does not prevent it. Only accepted page
responses update timing; stale successes cannot reset backoff. Navigation releases
superseded scheduler requests even if their old response never arrives. No poller or
service survives the open desktop process or authenticated session.

[`ui/notifications.rs`](../src/ui/notifications.rs) owns native delivery and the
permission/service status shown in Settings. Revocable activation flags and
separate status allocations keep queued native work and callbacks from becoming
valid again in a later activation. Linux sends bounded D-Bus Notify requests
with the desktop identity and escaped body text, each replacing the one before
through the ID the server returned; when notifications stop for an account, a
thread of its own sends `CloseNotification` for the one on screen, and one that
arrives after they stopped is closed as it arrives. Windows uses WinRT toasts,
literal XML text nodes, an AUMID-bearing per-user Start menu shortcut, and an
in-memory activation callback to restore/focus the running mailbox. The toast
on screen is kept with that callback, and the process's multithreaded
apartment stays up from the first toast on, so a click still reaches the
callback after the worker that showed the toast has returned. Every toast
carries one tag, so a new one replaces the last, and when notifications stop
for an account the history Windows keeps for the app ID is cleared on a thread
of its own; a toast that went out as they stopped is hidden and the history
cleared again. Windows reports no notification setting for the app until its
first toast shows, so only a reported setting denies one. COM and file
operations stay on a blocking worker. macOS uses UserNotifications authorization
only with the matching `.app` bundle; it rereads authorization for each arrival
and submits local notifications through completion blocks, under one
identifier, so a new one replaces the last, and when notifications stop for an
account it removes what it delivered from Notification Center; one whose
delivery completes after they stopped is removed again. With the first
authorization request it sets the notification center's delegate, which
answers a click by restoring and focusing the mailbox window, as on Windows;
the center holds it weakly, so it stays for the life of the process. Native errors
update status without interrupting mail operations. Already delivered OS
notifications are outside pending-work cancellation. Demo mode never requests OS authorization
or delivers notifications.

Sending follows the same return path: [`ui/compose.rs`](../src/ui/compose.rs)
collects input; [`app/compose.rs`](../src/app/compose.rs) manages the draft in
memory; [`mail/outgoing.rs`](../src/mail/outgoing.rs) validates outgoing data;
[`mail/proton.rs`](../src/mail/proton.rs) calls
[`ruston-core`'s send operation](../crates/ruston-core/src/mail/send.rs), whose
attachments, recipients, replies and packages each have a module under
`mail/send/`. The
result returns to the app as a message. A reply opens with To, and Cc for
Reply all, filled in as core would address it; whatever the fields then hold
is sent, as for a new message or a forward. A draft keeps the account's
addresses mail can go out from, in Proton's order, and the one it goes out
from: an answer starts with the address the original reached, found by the
message's `address_id` as the terminal interface finds it, and a new message,
or an answer to an address that can no longer send, leaves the choice to core,
which sends from the first. Core writes the draft under the display name the
address's settings give it, as Proton's own apps do, read with the account's
addresses when the session opens and kept in the client; without one, the
draft names none. Each address's signature comes the same way (core's
`AddressSettings`), and `Client::signature` gives it as plain text through
`html::to_text`, a line under the last, without the blank line that would
part the blocks Proton's editor writes for its lines. One draft is open at a time: asking
for a new message, a reply or a forward while one is open leaves it as it is,
marks it so the composer says why, and, in its own window, returns
`UiEffect::RaiseComposer`, which the shell turns into un-minimizing and
focusing that window. A draft opens with the signature the open account
chose (`Accounts::sign_with`, Settings › Writing, none by default): its own
text (`Accounts::signature`), or Proton's for the address it goes out from,
which `ProtonMailService` reads once a session and `MailBackend::signature`
gives. It goes below an empty line, after an email link's text when one opened
it, and the draft keeps what it opened with as `Compose::opened_body`: a body
left that way, or emptied, is not writing, so closing it asks nothing, and its
editor starts above the signature. Choosing another sender swaps the
signature while the body still ends with the old one.

A draft never crosses into another account's session. When Proton ends the
session (`AuthError::SessionExpired`, a refused send included),
`App::close_mailbox` parks a written or sending draft in memory with the
account's ID from core's `Client::user_id`; a send that was on its way comes
back as unconfirmed. `App::open_mailbox` gives it back, under a new draft ID,
only when the same account signs in again, and asks again about recipients
whose lookup the ended session left unanswered. Another account's sign-in
drops it, the sign-in screen says whose sign-in brings it back, and closing
the window asks before discarding it. Nothing of it is written to disk.

What else a session gathers, the account's folders, a link or an email request
waiting, the notice at the foot, an attachment being saved and the mail
already announced, is `App`'s `SessionState`, which `close_mailbox` replaces
with an empty one, so nothing kept there can reach the next account.

The composer's protection notice takes the same path. When a recipient field
loses focus, or a reply opens with the recipients of a conversation Proton
already holds, [`app/compose.rs`](../src/app/compose.rs) asks the backend
about addresses it has not looked up for this draft; a `mailto:` draft's,
which come from outside, wait for a field to lose focus;
[`mail/proton.rs`](../src/mail/proton.rs) calls core's `recipient_protection`,
which classifies the key lookup the way sending picks a package. It looks up
four addresses at a time, in their order, and the whole batch shares one
request deadline; an address still waiting when it runs out reads as a failed
lookup. Only the first `PROTECTION_LOOKUP_LIMIT` addresses (100, from core's
`mail/send/recipients.rs`) are asked about, and the notice counts the rest in one line
as not checked; the terminal interface's question before sending applies the
same limit. Answers carry
the session epoch and draft ID, and an address removed meanwhile is ignored.
The `check_recipient_protection` preference in
[`settings.rs`](../src/settings.rs) turns the lookup off; turning it off also
forgets the open draft's answers, so no notice remains.

Core [`mail/recipients.rs`](../crates/ruston-core/src/mail/recipients.rs)
reads recipient fields, for every frontend, under a `Domains` rule; the
desktop's takes ASCII domains only, unless the
`accept_international_domains` preference is on. Then a domain in another
script is converted to its IDNA `xn--` form with `url::Host::parse`, after
refusing percent escapes and results that are not domain names. The address is
looked up and sent in that form, and each typed domain is kept beside it for
the composer's warning. The draft holds the rule from Settings when it opens
and follows a change at once, forgetting lookups for addresses that change
form. Email links always use the ASCII rule. The draft reads its recipient
fields when one of them or the rule changes and keeps the result, so the checks
the window repeats on every frame neither parse addresses nor copy the body or
attachments; only Send builds the outgoing message. Duplicates are found with
hash sets, so a long recipient list reads in one pass. Adding attachments
reads their sizes on Tokio's blocking pool, and the draft keeps them for the
composer to show: asking the file system on the interface thread would wait
on a network share that stopped answering.

Core [`mail/send/attachments.rs`](../crates/ruston-core/src/mail/send/attachments.rs) owns outgoing file
validation, shared by the desktop backend and all SDK/CLI send paths. New local
attachments must be regular readable files, at most 32 MiB each and 128 MiB in
total. Core validates sizes before creating a draft, then checks each opened
handle and the actual bytes read against the remaining budget. A bounded read
includes only one overflow byte, so a growing file cannot bypass the limit.
Inherited forwarded attachments remain on Proton and are outside this local
file budget; their session keys are recovered from the draft's key packets and
wrapped for every recipient like new uploads, and a draft attachment without a
key packet stops the send. Reading, encryption, and multipart construction run together on a
blocking worker. Each upload has a random boundary, and a line break in a text
part, such as the file's name, refuses it. Plaintext is zeroized and dropped before constructing multipart;
the encrypted intermediate is dropped before network upload. A process-wide
semaphore admits at most two preparations or uploads across clients and sends.
The worker owns its permit, and a prepared upload retains it until completion
or cancellation, so detached blocking work cannot escape admission limits.
Started filesystem or crypto work can continue after its caller is cancelled;
it cannot resume the cancelled send pipeline or start its upload.
Desktop Proton sends rely on that core preflight inside the existing send
deadline, rather than checking files outside the timeout. The local demo backend
uses the same validator before accepting a fictional send.

After that preflight and before the draft, core asks Proton for every
recipient's keys, four lookups at a time and kept in the recipients' order, so
a recipient Proton refuses ends the send before a draft exists or a file is
uploaded.

Each password-protected (encrypted-outside) recipient gets its own SRP verifier,
token, and body and attachment keys wrapped with the message password. Each of
those takes a costly key derivation, so a recipient's entry is built on the
blocking pool, one recipient at a time. The password and its hint travel as
`SendOptions::password` (`MessagePassword`, wiped when dropped and never
printed), so a new message, a reply, a forward and a saved draft being sent
all take one; `Client::send_eo` only fills it in. The composer keeps what is
typed in `Compose::password`, hidden from `Debug`, hands it to the app as
`Message::ComposePassword` in a zeroizing string, and gives its field no undo
history. With one set, `Compose::protection_notice` reports the recipients
without a key as opening the message with it (`ProtectionNotice::Password`)
instead of warning about them. `Compose::expires_in`, one of `EXPIRATIONS`,
reaches core as `SendOptions::expires_in`; `Compose::expiration_notice` names
the checked recipients it will not hold for: those sent PGP mail, and those
without a key when no password covers them.

How each copy goes out is decided once, from the recipient's keys, by the same
`RecipientKey::pick` that `recipient_protection` reports: end-to-end to a key
Proton vouches for, PGP/Inline to a published one, and otherwise behind the
message password or unencrypted. `build_packages` then turns those decisions,
password entries already built, into the send request's packages without
asking the network for anything, so tests can check every package directly.

If the final send request has no reliable success or explicit rejection, core
[`mail/send.rs`](../crates/ruston-core/src/mail/send.rs) returns an unconfirmed
outcome and does not try to delete the draft. The desktop leaves the
composer open and asks the sender to check Sent before trying again; the CLI
reports the draft ID with the error. A desktop send timeout is also shown as
unconfirmed because it may happen at any stage of the send pipeline. That
deadline adds core's 180-second transfer deadline for every new attachment, so
a stalled upload ends with core's definite error, which removes the draft,
instead of an unknown outcome.

The desktop keeps drafts in Proton and nowhere else. `Message::SaveDraft`
(the composer's button, the close question and the window's) sets
`Sending::Saving` where a send sets `Sending::InFlight`, and both go through
`App::advance`, which asks Proton for one thing at a time (`Compose::working`)
and is called again by each answer. A message Proton holds no draft of is sent
whole, as before. Saved, it first becomes a draft with no files:
`ProtonMailService::save_draft` calls core's `save_draft`, or
`save_reply_draft` and `save_forward_draft` for an answer, without the
password and the expiration, which core refuses on a draft, and gives the
draft's ID (`Message::DraftWritten`), kept as `Compose::draft` (`SavedDraft`,
`made_here`). For a forward, the files Proton copied to it are then read back
with `open_draft` (`Message::DraftFilesRead`), and the composer lists them as
the draft's own. From there a message with a draft follows the same steps
whether it was made here or opened from Drafts: the files marked to leave it
go, one call to core's `remove_draft_attachments` each
(`Message::DraftFilesRemoved`); its new files join it, one call to
`attach_to_draft` each (`Message::DraftFilesAttached` carries the ID Proton
gave each), and `Compose::files_joined` moves them to the draft's own, so a
retry removes none twice and uploads none twice; then `update_draft` writes
what it says, or `send_draft` sends it. A draft whose sender was changed
(`SavedDraft::sender_changed`) is also written before its new files join it,
since they are encrypted to the address it is written from, and core refuses
to change that address once it has any. A change to the files that Proton does
not confirm, because it failed, its answer was lost or the session ended
first, leaves them to be read again (`SavedDraft::files_unread`) before the
next step, or before discarding: `SavedDraft::files_read` is done with a file
already gone, and takes off the copy an unconfirmed upload left, which goes up
again if it is still attached. A draft made here from an answer is
written again through core's `reply_content` or `forward_content`, which
quote the original as the first save did. `Compose::edits` counts changes and
`Compose::saved_edits` is the count Proton's draft was last written at, which
is how `Compose::is_untouched` tells whether closing would lose anything.
`App::saved_as_written` closes a message saved to be closed with
`Notice::DraftSaved`, which says when a password or an expiration was
dropped. A failure stays in the composer as `Sending::SaveFailed`, worded by
`SendError::save_message`, and a timeout is unconfirmed, as for a send.

With `Settings::save_drafts_on_close`, off by default, `App::close_compose`
saves a written message instead of asking, unless a piece of an address would
be dropped; the shell's `ask_or_save` does the same for the window, a sign-out
or a change of account. Either way, and after **Save draft and close** in the
window's question, `leave_once_saved` goes ahead once the composer has
closed, or calls the leaving off when the save failed. Nothing is saved while
a message is written.

`App::discard_compose` deletes the draft a message was saved as from here
(`delete_draft`), and for a draft opened from Drafts takes off the files that
joined it since it was last written whole (`SavedDraft::added`); files only
marked to leave it stay. `Message::DraftDiscarded` answers, `App::unsent_changes`
counts it meanwhile so that leaving waits for it, and
`Notice::DraftLeftBehind` says when Proton kept what should have gone. A
message has a draft made here while it is still open only after a save that
made the draft and then failed at a later step.

`Message::EditDraft`, from the reader's **Edit draft** on a message whose
`MailMessage::is_draft` is set (the Drafts labels), asks
`MailBackend::open_draft` for core's `draft_content` and opens it as
`Compose::draft`: its ID, its files with their attachment IDs, and its HTML.
Such a draft is written as a plain message whatever it answered, since its
quote is already in its text; unlike a new message's, a failed send leaves it
in Drafts. A draft whose body is HTML shows as text: `Outgoing::saved_html`
sends the HTML back untouched while the text is as it opened, and
`Compose::has_formatting` makes the composer say that changing it sends what
is shown. Once a draft from Drafts is saved or sent, `App::mail_changed` also
closes the reader, which showed it as it was. The demo keeps drafts with its
messages (`DemoMailbox`), rewriting a continued one in place, deleting a
discarded one, and making up the IDs of the files a draft takes, which it
does not keep.

## CLI and core boundaries

- [`cli.rs`](../crates/ruston-cli/src/cli.rs) defines commands and global
  options; what only a sign-in uses is `LoginArgs`, the options of `login`, so
  `Ctx` carries just the profile, JSON output and demo mode. [`main.rs`](../crates/ruston-cli/src/main.rs) hands each command to
  the demo or to `commands::run`, which routes it to its handler in
  [`commands/`](../crates/ruston-cli/src/commands/). A command that takes a
  folder or label hands it to core's `Client::folder_id` first, which takes a
  system folder or an ID as it is and otherwise asks Proton for the account's
  folders and labels, to find one by its path or name with
  `organize::folder_id_among`; the demo applies that rule to its own labels.
  `messages list --cached` reads offline and resolves only what core does
  without asking.
- [`interrupt.rs`](../crates/ruston-cli/src/interrupt.rs) handles Ctrl+C in
  every command, and in the terminal interface until it opens, while it signs
  in or resumes the session; once open, the interface reads it as a key, and
  an interrupt sent from outside is the interface's to end on. The
  demo, which has no session, leaves it at its default. Ctrl+C waits through core's
  `Client::settle_session` for any token refresh of the profile to be saved,
  saying so after a quarter of a second, and then ends the program as its
  default would: by SIGINT on Unix, with `STATUS_CONTROL_C_EXIT` on Windows.
  A second Ctrl+C ends it at once.
- [`tui.rs`](../crates/ruston-cli/src/tui.rs) is the terminal interface that
  `ruston-cli tui`, or no command in a terminal, opens; away from a terminal,
  `main.rs` treats either as a usage error. It resumes the profile's session
  before taking over the screen, signing in first as `login` does when none
  is saved, and opens one [`Mailbox`](../crates/ruston-cli/src/mailbox.rs)
  for the whole session: the account behind an `Arc<Client>`, or the demo,
  whose listing and reading `demo.rs` shares with its own `conversations list`
  and `conversations read`, through a `DemoSession` that keeps the changes
  the interface makes until it closes and works out its counts from its
  conversations. It owns
  the terminal: raw mode, the alternate screen and the mouse's reporting,
  put back however the interface ends, a panic of its loop included, as far
  as the terminal still answers (`tui::restore`, since ratatui's own panics
  where standard error is a terminal that closed), or while Ctrl+Z suspends
  it where the shell has job control; on Unix,
  SIGTERM, SIGHUP and a SIGINT sent from outside, as `kill -INT` or
  `timeout -s INT` send it, end it as quitting does, rather than as their
  default, which would leave all of that on, and a task on another thread
  ends the program a second after quitting would have, should the loop be
  held up, as crossterm holds it reading a terminal that closed. It also owns
  an async loop over crossterm's event stream, less the mouse moving, which
  asks for nothing and would cost a draw for every cell it crosses, and the answers
  of the tasks it runs. It draws again only after a message, a new size or
  a resume: any other event asks for nothing and changes nothing. The
  reader scrolls by `usize` rows and hands the widget only the lines that
  show, so a conversation of any length can be read to its end. A task that
  panics answers
  with a message the status bar shows, and its panic is not reported, so the
  interface keeps its screen; one that sends or saves the message being
  written, which waits for its answer, answers as that step does when it
  fails (`stopped`), so the message can be changed again. Quitting, or failing, waits up to three seconds
  for the changes still on their way and then, through `Client::settle`, for a token
  refresh under way, so neither is cut short. It starts no logging, which
  would draw over it. [`tui/app.rs`](../crates/ruston-cli/src/tui/app.rs)
  holds the state and what each key or answer does, without a terminal; what
  must load comes back from `update` as an effect, which `tui.rs` runs in a
  task. A read aborts the one still running a read of the same kind, which is
  safe: a token refresh that one of them starts finishes on a task of its own.
  Writes, from marking read to emptying a folder, always run to their end.
  Each list or
  conversation request is numbered so an answer for an earlier one, sent
  before its task was aborted, is dropped. A list loads a
  page at a time: moving past its last row, once its first page has come, asks
  for the next under the same number, and the page is added below without the
  conversations already listed. Keys count on press only, since Windows also
  reports releases. `Message::from_key` maps Proton Mail's shortcuts, as its
  open-source web client lists them, wherever Proton has one for the action,
  the desktop's Ctrl+R, Ctrl+F and Delete, and keys Proton leaves free for
  what only a terminal needs; after `g`, the next key names a folder to go to.
  A click or a turn of the wheel finds what it points at where the view last
  drew the panes: a click gives a pane the keys and selects a row of its
  list, or opens it when it was selected there already, or opens a message
  folded into a line in the reader, and the wheel scrolls the list under it,
  which stays there until its selection moves, and past its last row loads
  the next page as Down does, or scrolls the reader, or the list of keys
  over the panes. While a message is being written, a question
  waits or the command line is open, the mouse asks for nothing.
  [`tui/reading.rs`](../crates/ruston-cli/src/tui/reading.rs) turns
  an opened conversation into the reader's lines, each message's headers,
  verdict and body as `conversations read` shows it, inside the task that
  loads it, since a large HTML body takes a while. It also notes where each
  body quotes another message, in lines that start with `>`, which the view
  folds into a line each, as the desktop does, until `z` shows them, the view
  bringing back to the reader's top the line of the text that was there; where
  each message's lines are, with a line that stands for it folded, saying
  when it came, its sender and verdict, and its first words: the view folds,
  until `e` shows them, those the desktop's rule folds, which opens only the
  newest and those not read yet, a run of them without the separators
  between, and Enter folds or opens the one at the reader's top; which
  message a conversation opens at, as the desktop's reader lands on its
  first not read yet, else its newest; and
  gathers the web addresses the bodies link to, each read by `url` so it is
  listed as it would open, a host in another script in ASCII. `b` lists them
  over the panes; one opens only after a yes to a question that takes every
  key, `y` alone saying yes, through the browser opener
  `hv.rs` uses, with no terminal input to read and its opener waited for on a
  thread of its own. It also lists each opened message's attachments, inline
  ones aside, under its headers; `v` lists them over the panes and Enter has
  `Mailbox::save_attachment` download one, which core refuses to release when
  its signature does not verify, and save it on the blocking pool with core's
  `save_under_free_name`, never over a file or through a link, into the
  Downloads folder `directories` names, `~/Downloads`, or the current folder.
  Once the reader shows an unread conversation, the state
  asks for it to be marked read, as the desktop does, unless
  `tui --keep-unread` says not to; once Proton confirms it, the row shows it
  read and each place it was unread in counts one fewer. The quick actions
  (star, read or unread, archive, Trash, Spam, labels) act on the
  conversations marked with Space or `x`, from the list, or else on its selection or
  the conversation the reader shows, through `Mailbox::change`, one request
  for all, and then load the list and the counts again, which Proton owns, as
  the desktop does. The list loads as far down as it was, its pages asked
  together and taken as one, so the selection stays on its conversation
  rather than on a row in its place. The reader names the labels the conversation bears from
  its row in that list, so they follow each change, and Tab after `:unlabel`
  offers only those. When a change took the conversation the reader shows out
  of the place listed, the reader puts it away; the answer names the
  conversations changed, since a list loaded again cannot tell, and the
  place they were listed in. A move out of
  that place, while it is listed still and is a folder mail lives in, is
  what `Z` and `:undo` take back, as the desktop's Undo does, with a move
  to it; another change, or another place listed, lets it go. Under a label,
  Starred, All mail or a search, a conversation's folder is not known, so
  none is offered. Deleting forever, with Ctrl+Backspace or `:delete`, and
  `:empty` work only in Trash and Spam, as `messages empty` does, and `Mailbox`
  refuses them anywhere else; each first asks a question over the panes,
  naming what it deletes, which takes every key until one answers it: `y`
  alone says yes.
  [`tui/compose.rs`](../crates/ruston-cli/src/tui/compose.rs) holds a message
  being written, in memory until it is sent or saved in Proton's Drafts,
  and, for a draft opened from Proton (`Compose::reopened`), its ID, the
  files it holds there, each with its attachment ID, whether it joined the
  draft in this sitting and whether it is marked to leave it, and its body
  as Proton holds it; and
  [`tui/editor.rs`](../crates/ruston-cli/src/tui/editor.rs) the text of each
  of its fields: lines, a cursor kept between grapheme clusters with
  `unicode-segmentation`, and the rows the lines wrap to in the columns
  `unicode-width` gives, which the view draws and the cursor moves through,
  so both agree. While a message is open it takes the whole screen and every
  key. Sending reads the recipient fields with core's `mail::recipients`,
  taking ASCII domains only, then asks a question that
  `Mailbox::protection` fills in with core's `recipient_protection`, four
  lookups at a time; the lookup is a read, numbered so an answer for an
  earlier question is dropped, and a newer one aborts it. Only `y` hands the
  message to `Mailbox::send`, which sends it as plain text from the primary
  address through core's `send`: a write, never aborted. Core's
  `SendUnconfirmed` keeps the message open, saying to check Sent before
  sending it again. Once a message goes, the folders and the list load
  again, and the status bar says it was sent once they have. The reading
  also notes what an answer to the open conversation answers: its last
  message that is not a draft, addressed with core's `reply_recipients` and
  `reply_redirected`, leaving out the account's addresses, from the one the
  original reached, as core's `reply` sends it. `r` in the reader, Shift+R
  and Shift+F open an answer to it, which `Mailbox::send` hands to core's
  `reply` or `forward`; core writes its subject, with `reply_subject` and
  `forward_subject`, and quotes the original unless Ctrl+Q left it out. The
  demo keeps what it sends, with its messages, in its `DemoSession`, so Sent
  lists it and the reader opens it; an answer joins the conversation it
  answers, quoting it as core does in plain text. Ctrl+A lists the files a
  message carries over it: a path typed there goes to core's
  `validate_attachments`, with the files attached already, and its size is
  read on the blocking pool, and Tab reads the path's folder there too, so a
  share that stopped answering never holds up the interface; both are
  reads, numbered and aborted by a newer one. A forward lists the
  original's files too, and those left out go to core as `leave_out`.
  Closing a written message asks `Question::Close`: `s` saves it, `d`
  discards it and any other key goes back to it. `Compose::written` reads
  the message without asking for a recipient, which `ready` adds for
  sending. `Mailbox::save` calls core's `save_draft`, `save_reply_draft` or
  `save_forward_draft` by the message's kind, or `update_draft` when
  `Outgoing::draft` names a draft, which `Mailbox::send` then sends with
  `send_draft`; all are writes, never aborted. A reopened draft is a plain
  message whatever it answered: while its text stays as it opened,
  `written` gives back the body Proton holds, HTML included, and once
  changed, the text typed, which the view warns about under the fields.
  Delete on a file a reopened draft holds marks it to leave the draft and
  asks nothing of Proton. `App::hand_over` first asks
  `Effect::RemoveFromDraft` for each file marked, one at a time, which
  `Mailbox::remove_from_draft` answers with core's
  `remove_draft_attachments`, and `Compose::file_removed` drops each as it
  goes; then it asks `Effect::AttachToDraft` for each new file, one at a
  time, and `Compose::file_saved` moves each to the draft's own under the ID
  Proton gave it, so a retry removes none twice and uploads none twice; the
  save or the send follows with no files. Discarding the changes
  (`App::discard`) leaves the marked files on the draft and asks
  `Effect::DiscardAdded` to take off it the files it took in this sitting,
  before a save or a send that failed; the status bar says how the draft is
  left (`left_in_drafts`) only once that write succeeds, and names the
  failure otherwise: as it was, less any file already removed for good, and
  maybe with the changes when they were handed over
  (`Reopened::rewritten`), since a send writes over the draft before it goes.
  All three are
  writes, never aborted. `ReadingMessage::draft` carries a draft
  message's ID: `E` and `:edit` (`Message::EditDraft`) ask `Effect::Draft`,
  a numbered read with its own abort slot that `Mailbox::draft` answers
  with core's `draft_content`, dropped when another was asked for since or
  a message is being written; Enter in Drafts loads the conversation and
  then asks for its newest draft. After a save or a send the folders and
  the list load again, and so does the open conversation when the message
  was a reopened draft or a saved answer. The demo's `DemoSession::keep`
  puts a message in Sent or in Drafts and rewrites a continued draft. Its
  `attach_to_draft` returns the attachment ID it gives a file, and its
  `remove_from_draft` takes files off a draft by ID, refusing a message
  that is no draft or a file the draft does not hold, as core does. On
  Unix the interface asks the terminal to mark pastes, and stops asking
  whenever it gives the terminal back, on Ctrl+Z and on a panic too:
  crossterm's reader there stops after the first kilobyte of keys that come
  at once, until another key comes, while it reads a marked paste to its
  end, which arrives as one event. Windows reads keys from the console,
  which marks no pastes, and a terminal may not mark them either:
  [`tui/paste.rs`](../crates/ruston-cli/src/tui/paste.rs) takes the events
  that came with each one read, and three or more keys that type, not all
  the same, read together become one paste, since keys typed come one at a
  time and a held key repeats one. Where keys type (`App::typing`), the keys
  that edit, which a slow connection may bring along, stay in their place, each
  run of text between them a paste of its own; elsewhere they are dropped. The
  loop then handles them one at a time, each after the last one's change.
  [`tui/command.rs`](../crates/ruston-cli/src/tui/command.rs) is the command
  line `:` opens: its text, the lines run before, Tab's completion and what a
  line asks for; while it is open the state gets each key as typed, and runs
  the command as the keys would, with `:move` reaching any folder. `/` and
  `:search` list what `Mailbox::search` finds in all mail, a page at a time
  as a folder's list, under the same request numbers; Esc lists again the
  place shown before, and a refresh or a change searches again. The filters
  typed beside the words go into core's `SearchOpts`, as `messages search`'s
  options do; their days are checked first with core's `search_window`, which
  refuses a range that ends before it starts, and the folder after `in:` is
  found among the places, which carry their paths, by core's
  `folder_id_among`, as `messages search --folder` finds it, so a name that
  several share, or none has, is refused before anything is asked; it is asked
  for by label ID, and Tab completes it from the places' names.
  The demo shares one rule with its `conversations search`: the words in
  a conversation's subject, the people among its senders and recipients,
  its time and its places. `:local` asks `Mailbox::search_local` instead,
  which searches the
  local index that `ruston-cli index` builds, as `search` does, on Tokio's
  blocking pool, and makes list rows of the conversations the messages it
  finds belong to; it needs no connection, though opening a result does.
  Its line is read as `:search`'s is, by the same function, its folder found
  the same way; core's index finds by words alone, so `search_local` narrows
  what it finds, rather than only the best matches a list holds, by each
  message's sender, recipients, time and labels, matching people and days
  as the demo's searches do, and a line of filters alone is refused, saying
  so. Core's `Cache::search_where` reads the matches one at a time, best
  first, and stops once a list of them passes the filters, so the search
  holds no more than it shows.
  [`tui/view.rs`](../crates/ruston-cli/src/tui/view.rs) draws that state with
  ratatui: three panes side by side, or the focused one alone in a narrow
  terminal, a status bar and the list of keys, in the terminal's colors with
  one accent, Ruston Mail's violet: exact where `COLORTERM` says the terminal
  shows any color, and on Windows; the 256-color palette's nearest where
  `TERM` says it has those, since a color a terminal cannot show may come out
  as another; its magenta otherwise; and none under `NO_COLOR`. The reader wraps its lines to the
  pane; ratatui's unstable `Paragraph::line_count` gives the wrapped rows, and
  the view records how far the state may scroll, as only it knows the pane's
  size. It does the same for the list of keys, which takes two columns where
  the terminal is wide enough for them and scrolls where it is too short.
  For the same reason the view records which message is at the reader's top,
  and scrolls the reader to the message the state asks for, where a
  conversation opens or one just folded or opened, as the desktop lands on
  one: unless it starts in the upper third already. It also records where it
  drew each pane and the first row of each list it showed, for the mouse.
  A list makes only the rows it shows, the ones ratatui would show of them
  all, since it is drawn after every key and may hold thousands of
  conversations.
  Every piece of text from the mail
  passes through `terminal.rs`'s `screen_line` or `screen_text`, which drop
  what output filtering drops and turn tabs, and on one line line breaks, into
  spaces, since a cell holding one would move the cursor.
- Command handlers call `ruston_core::Client`. Put terminal prompts and output
  formatting in the CLI; put shared mail behavior in the core. Output helpers
  are in [`render.rs`](../crates/ruston-cli/src/render.rs); `action_result`
  reports what a command did to a list of IDs, naming the action after the
  command, and settings, emptied folders and written bodies have reports of
  their own. Its
  [`render/html.rs`](../crates/ruston-cli/src/render/html.rs) writes the
  rich body core reads from an HTML message as Markdown-style text, for the
  default read format and for every message `conversations read` shows: each
  word within its style's markers, struck text included, and each line of a
  link within its brackets. It represents at most eight levels of quotes and
  lists and caps converted output at 1 MiB, including a truncation notice, and
  a thread cuts a plain body at the same size, which the terminal interface
  would otherwise lay out whole at every key.
  Output is accumulated directly in a bounded buffer, and core's
  `rich::parse_within` keeps the body's text, span storage, link targets and
  blocks within the same budget, so conversion stops earlier when that is full.
  Its tokenizer receives UTF-8 chunks and stops receiving input after
  truncation. List state stores only the eight levels kept and counts omitted
  levels for correct unwinding.
  Link targets are shared across spans, and oversized destinations are rendered
  as plain labels. Visible text is appended in runs within the staging budget
  at UTF-8 boundaries. Merging spans and formatting link groups retain the
  current shared target, including equal adjacent anchors, so subsequent runs
  use pointer equality instead of rereading a long URL. Explicit HTML/raw, JSON,
  and file exports keep the full body.
- [`terminal.rs`](../crates/ruston-cli/src/terminal.rs) owns the CLI output
  boundary. Renderers, command status messages, interactive prompts, argument
  errors, and diagnostics use its shared control filter. It processes formatted
  text in one pass, removing C0/C1 controls and DEL except line feeds and tabs,
  and the invisible direction and zero-width marks that core's
  `text::is_invisible_mark` names. Line feeds stay for the layout; a field
  that is one line in a listing, as a subject, a person's name, an
  attachment's name or an entry of what a permanent delete is about to
  remove, goes through `screen_line`, so a line break a sender put in it
  cannot start a line that passes for another. Human-readable output is
  filtered even when redirected. JSON escapes these characters without changing the decoded
  values, and goes out while it serializes, so a large thread is not held a
  second time as text. Explicit `raw` and `html` bodies retain
  their contents when redirected, but are filtered on a terminal. File exports,
  attachment writes, and the CAPTCHA helper's HTTP responses bypass this display
  layer. The CLI and the desktop each install their own logging; core only
  emits `tracing` events and installs none. Standard output
  goes through one writer: when its reader closes the pipe early, as `| head`
  does, the command exits quietly with status 0, and any other write failure
  ends it with status 1. Diagnostics on standard error are best effort. A
  failed command prints its error followed by each underlying cause, so a
  failed request says whether DNS, the connection, TLS or a timeout failed.
  `--help` ends with the exit statuses: 2 is clap's usage error, and a
  missing, expired or refused session has its own, 6. Arguments that can only fail or would
  be ignored are refused while parsing, before a session is resumed:
  `attachments download` with neither an ID nor `--all`, or with both; `spam`,
  `ham` and `label` without a message; `labels update` and `addresses update`
  with nothing to change; a snooze with both
  `--until` and `--in`, neither, a time already gone or a duration that is not
  positive; a `--page-size` outside 1 to 100, the most Ruston asks Proton for
  at once, since paging takes a short page for the last one; and an
  `--api-url` that is not https, which only an address on this machine may
  skip, for a local test server.
- [`commands/messages.rs`](../crates/ruston-cli/src/commands/messages.rs)
  offers a numbered sender choice when `messages send` runs in a terminal with
  multiple addresses mail can go out from and no `--from`.
  Noninteractive and JSON sends
  keep the primary-address default from core. It also detects likely HTML in
  an interactive send without `--html` and asks before changing the format;
  scripted sends keep the explicit flag behavior. Permanent deletes ask first,
  all with the same question and consent rule from
  [`commands/prompt.rs`](../crates/ruston-cli/src/commands/prompt.rs), which
  also holds the CLI's other terminal questions: `messages delete` lists the
  subject and sender each reference matched, taken from the search for search
  text and fetched only for an exact ID, `drafts delete` lists each draft, and
  `messages empty` accepts only Trash or Spam. Without a terminal to ask on,
  all three need `--yes`. Core's `delete_draft` refuses the whole request if
  any ID is not a draft.
  `save_draft` and `update_draft` upload attached files to the draft once its
  content is written, and refuse a delivery time or an expiration, which only
  sending applies; the draft commands do not offer those, nor a message
  password. A new draft whose attachments fail to upload is deleted again.
  `update_draft` refuses any other message and keeps the draft's address
  unless another is named; a draft with attachments, which are keyed to that
  address, cannot change it. `save_reply_draft` and `save_forward_draft`
  write an answer as `reply` and `forward` would and send nothing, the reply
  addressed to the recipients given alone, so those its writer removed do
  not come back;
  `attach_to_draft` adds files, leaves the content alone and gives the ID
  Proton gave each; `remove_draft_attachments` takes files off a draft by
  those IDs, for good, refusing one the draft does not hold before anything
  is removed; `draft_content`
  gives a draft's raw fields, its body as text beside its HTML, for an editor
  to go on with; `reply_content` and `forward_content` give what a reply or
  a forward says, the original quoted under it, for the draft of one to be
  written again; and `send_draft` rewrites a draft and sends it, looking up
  its recipients before it changes anything and never deleting it. Writing a
  draft again keeps the display names it has for the addresses it still
  goes to. Those that take a draft refuse a message that is
  not one.
- CLI [demo mode](../crates/ruston-cli/src/demo.rs) is dispatched before live
  commands, an area to a function in
  [`demo/commands.rs`](../crates/ruston-cli/src/demo/commands.rs) as
  `commands::run` has them, over the mail, people, labels and counts that
  [`demo/data.rs`](../crates/ruston-cli/src/demo/data.rs) writes once each,
  and saves its sample attachments as the live command does, with
  core's `save_under_free_name`: never over a file or through a link already
  there, and reported the same way. Its commands report through the same
  `render` functions, with the same action names, as the live ones, and
  `render::mark_demo` makes `json_out` add `"demo": true` to every JSON object
  it writes; lists are objects in both modes, so they can carry it. Each demo
  command first writes a note to standard error, since `RUSTON_DEMO` alone
  turns the demo on. The desktop has its own demo mailbox in `src/mail/demo.rs`.
- [`mail/`](../crates/ruston-core/src/mail/) exposes the high-level `Client`
  operations, including read, send, organize, drafts, and sync. The public API
  is summarized in [`lib.rs`](../crates/ruston-core/src/lib.rs).
  HTML replies and forwards escape sender details and quoted plain text; quoted
  HTML retains the sanitized markup produced by the read path. Plain-text ones
  quote an HTML original as its text. An answer's subject gains "Re: " or
  "Fw: " unless it already starts with "Re:", "Fw:" or "Fwd:", and the draft
  tells Proton whether it replies, replies to all, or forwards. The original is
  fetched once and decrypted for its text alone, so quoting looks up no sender
  keys; `SendOptions::quote` set to `Quote::Omitted` leaves it out without
  decrypting it, which the composer's quote choice and the CLI's `--no-quote`
  ask for. A forward re-keys the original's attachments for the draft, except
  those `SendOptions::leave_out` names by ID, which the composer's Remove and
  the CLI's `--leave-out` fill. The files inside a PGP/MIME original are not
  Proton's to copy: the forward opens the body once more for them and uploads
  each to the draft as a new attachment, within the limits of new files and
  with the same exceptions. One function,
  `reply_recipients`, decides where an answer goes when `Client::reply` is
  given no recipients; mail the account sent, without also receiving it, is
  answered to its recipients rather than to the account itself. Given any
  recipients, `Client::reply` sends to exactly those, as their writer chose
  them. Read messages carry their Reply-To addresses so the desktop composer
  opens a reply with the same recipients in its fields, where they can be
  changed, and `reply_redirected` flags a Reply-To that bypasses the sender.
  Conversation reads fetch missing bodies with at most three requests in flight,
  then decrypt them in oldest-first order before returning the complete thread
  to either frontend. The keys of every distinct sender are asked for together
  while the bodies download, so each sender is looked up once, no body waits
  for another's lookup, and a body waits for its sender's only to be opened.
  Decrypting, MIME parsing and sanitizing run on the blocking pool, up
  to three bodies at a time while the next ones download. A decrypted MIME body
  reads as every part of its HTML version, in order, or of its text version
  when it has none, so text around an image is not cut after the first part.
  It is parsed from the decrypted bytes, so a part in another charset, such as
  8-bit Latin-1, is decoded as that charset rather than replaced; attachment
  decryption and signature checks run there too. Both frontends read threads
  through `read_conversation_each`: a message that downloads but cannot be
  opened comes back as `ConversationMessage::Unreadable`, with its headers,
  and the rest still open. A failed request still fails the whole read, and
  `read_conversation` keeps failing on any message it cannot open. The desktop
  reads a message listed on its own through `read_message_or_unreadable`, the
  same way; `read_message` still fails on one it cannot open.
- [`mail/attachments.rs`](../crates/ruston-core/src/mail/attachments.rs) also
  hands out, from its
  [`files.rs`](../crates/ruston-core/src/mail/attachments/files.rs), the
  filename policy and the writing shared by both frontends.
  `save_under_free_name` saves into a folder under the first free name,
  `report.pdf`, then `report (1).pdf` and so on, and `write_new_file` writes to
  a path the user chose. Both create the file exclusively, then mark it with
  `mark_downloaded`, best effort: on Windows a `Zone.Identifier` stream naming
  the Internet zone, so SmartScreen and Office's Protected View apply, and on
  macOS the quarantine properties of an email attachment, set through
  CoreFoundation, so Gatekeeper applies; nothing on Linux. Core can pass decrypted
  attachments to a caller one at a time; the CLI uses this path for `--all`,
  fetching message metadata once and saving each file before the next download.
  The convenience API that returns all attachment bytes has a total size limit.
  Before downloading a signed attachment, core resolves the sender's public
  keys through its bounded key cache, whose entries expire after ten minutes.
  Keys Proton marks as compromised are left out, for attachments and message
  bodies alike. A sender Proton has no keys for is kept too, as an empty
  entry, so their mail opens without asking again; `Client` lists those
  senders (`senders_without_keys`) and forgets them, which the desktop's
  Settings › Advanced shows and its **Ask again** does. A failed lookup
  returns its own error, is never kept, and a body read during one is shown
  unverified. After decryption it verifies the nonempty
  armored detached `Signature` against the plaintext. Missing usable keys,
  malformed signatures, and mismatches return `AttachmentVerificationFailed`
  before any bytes reach a caller or saving callback; discarded plaintext is
  zeroized. Unsigned attachments retain their existing behavior. All download
  methods and EML export share this check. `Client::download_attachment`
  fetches the message for the attachment's key packets;
  `download_listed_attachment` starts from a message already read. The desktop
  adapter remembers the last 256 attachments of the messages it read, each
  with its message's metadata, so saving one from the reader fetches no
  message; one it has forgotten takes the longer way. The desktop preserves the typed
  failure through its adapter and shows that the file was not saved; the CLI
  reports the core error. Low-level crypto decryption remains separate from
  signature verification for compatibility.
  A PGP/MIME body (a `multipart/` MIME type) carries attachments Proton cannot
  see. Reading one appends them to `FullMessage::attachments`, named `mime-`
  and their position in the body, with no key packets or signature, and
  `list_attachments` opens such a body, unverified, to list them. Downloading
  one fetches and decrypts the message again with the sender's keys and
  returns that part, while `for_each_attachment` opens the body once with
  them for all its parts, and export takes them from the body it opens for
  the file, the only body it asks the sender's keys for; only an `Invalid` body verdict
  refuses it with `AttachmentVerificationFailed`, while an unsigned body, or
  one left unverified because no sender keys were found, lets it through, as
  reading shows such a body. Core reads such a body with mail-parser and lets
  go of the messages nested in it one after the other, so a body of tens of
  thousands of `message/rfc822` parts, each inside the last, does not run a
  worker thread out of stack. A body of more than a thousand parts is read
  as text with none of them, as an HTML body too costly to build is read as
  its text.
- [`mail/export.rs`](../crates/ruston-core/src/mail/export.rs) owns live CLI EML
  reconstruction. It decrypts a message and then downloads each attachment
  using the same metadata, those inside a PGP/MIME body taken from the body
  it decrypted, writing MIME parts sequentially to a hidden
  temporary file. Up to three messages of a page are under way at once and
  are reported in listing order; when one stops the export, the others are
  let go of and their hidden files removed. Message-ID comes from Proton's
  `ExternalID`, and In-Reply-To and References from the message's raw
  `Header`; an ID that is
  not printable ASCII, or that holds a bracket, is left out rather than
  written. A complete file is hard-linked to its final name, which
  fails rather than replace an existing export; file systems without hard
  links rename it once the name is checked free. A message whose file already
  exists counts as exported, so a rerun resumes. `export_folder_report` lists
  the messages it skipped because they, or their attachments, could not be
  opened, or because Proton refused a request for what it asked (a 4xx other
  than 401, 403 and 429); any other failed request, or a failed write, stops
  the export. It goes through each
  message once while the folder changes: one that mail arriving meanwhile
  pushes onto the next page is passed over there, and a total that shrinks
  lists the pages already gone through again, where deleted or moved mail
  moved later messages. It lists no further than one page past the folder's
  total, as far as arriving mail pushes a message, so a full page answered
  whatever page was asked does not keep it listing. The CLI
  [export handler](../crates/ruston-cli/src/commands/export.rs) chooses the
  destination and reports the result, exiting with an error when a message was
  skipped; demo mode writes fictional sample mail.
- [`private_file.rs`](../crates/ruston-core/src/private_file.rs) creates the
  files that hold decrypted mail so only their owner can open them: mode `0600`
  on Unix, and on Windows an access list for the owner, the system and
  administrators, in place as the file is created, that inherits nothing from
  its folder. The EML export and saved attachments write with it, and
  `mail::export` re-exports it for the CLI, which saves decrypted bodies with
  it.
- [`text.rs`](../crates/ruston-core/src/text.rs) names the characters that
  draw as nothing, `is_invisible_mark`: attachment file names, the CLI's
  output and desktop notifications drop them.
- [`api/`](../crates/ruston-core/src/api/) contains typed Proton endpoints.
  Actions on several messages or conversations go in requests of at most
  `api::MAX_IDS_PER_REQUEST` (50) IDs, one after another, since Proton refuses
  more than its maximum for an endpoint (code 2024); a request that fails stops
  the rest, and no IDs asks nothing. They read the response Proton gives for
  each ID (`Code` 1001 with `Responses`), and fail with an API error that names
  the IDs it refused in any of the requests, instead of reporting all of them
  done;
  [`model/`](../crates/ruston-core/src/model/) contains API data types;
  [`transport/`](../crates/ruston-core/src/transport/) handles HTTP requests,
  authentication headers, token refresh, retries, bounded response bodies, and
  a total deadline per HTTP attempt. A response is judged by its envelope
  (`Code`, `Error`, `Details`) without building the rest of the body, which the
  caller then decodes once; bodies a caller does not need are skipped, and an
  API error keeps the first 4 KiB of its body. Ordinary requests have 60 seconds;
  attachment transfers have 180 seconds. Opening a connection has its own
  10-second limit within that deadline. A request Proton answers busy is sent
  again up to three times, as many as go-proton-api: after a 429, which refuses
  a request before Proton handles it, and after a 503 only when it is a read
  (a `GET`), since a gateway may answer 503 once Proton has acted, and a send
  must never go twice. Each retry waits what `Retry-After` asks, up to 30
  seconds, or 5 seconds when it asks nothing, between attempts and outside
  their deadlines; a request asked to wait longer fails at once with Proton's
  answer, as Proton's web client does from 10 seconds. Responses are requested
  gzip-compressed. TLS prefers the X25519MLKEM768 post-quantum hybrid key
  exchange: core declares reqwest's rustls only to turn on its
  `prefer-post-quantum` feature. Requests stay at the API's origin: a redirect
  to another scheme, host or port fails, at most ten are followed, and no
  `Referer` is sent. Plain HTTP is refused unless the API address is
  `localhost` or a loopback address. Sign-in and resume build the client with
  `HttpClient::try_new`, so a system without root certificates gets an error
  instead of a panic; `HttpClient::new` keeps its panicking signature. The client follows the HTTP and HTTPS proxies configured
  on macOS and Windows, and the proxy environment variables on every
  platform. The desktop also applies deadlines to
  complete view operations, and those that move attachments (saving one,
  sending new ones) include the transfer deadline; opening a conversation
  allows a request's time for it and one for each message its row lists. The
  CLI uses the transport deadlines directly.
  The application's own safety limits are 32 MiB for ordinary responses and
  64 MiB for encrypted attachment responses. These are transport limits, not
  Proton Mail attachment quotas. The attachment limit leaves room for OpenPGP
  overhead above the 50 MiB that decryption accepts (proton-rpgp's reading
  limit, which also counts the packet around the file). Core opens at most
  49 MiB, refuses an attachment Proton reports above that before downloading,
  and reports it, or a response over its limit, as `AttachmentTooLarge`. They count decompressed bytes, so a
  compressed response cannot exceed them. A response that states its length
  within the limit has that length reserved before it is read; a compressed one
  states none and grows as it arrives. Complete attachment multipart uploads also
  have a 128 MiB safety cap and reserve their final size once. The HTTP transport
  moves raw buffers into a prepared reqwest request and shares its allocation
  between attempts, including authentication, rate-limit, and verification
  retries; it does not clone the byte vector or rebuild JSON on each attempt.
  A JSON body leaves the `Request` as it is written out, so its value, which
  can hold session keys, is dropped before the first attempt rather than kept
  through the retries.
  The public `Request` and `Body` types retain their existing constructors and
  representations. Requests sharing auth state coordinate refresh
  after a 401 and reuse successfully rotated tokens.
  HTTP request diagnostics borrow the prepared URL's path rather than rebuilding
  or logging the complete URL. They omit queries, origins, URL credentials and
  fragments on every attempt. Core [`error.rs`](../crates/ruston-core/src/error.rs)
  owns the shared `From<reqwest::Error>` conversion, which strips the attached
  URL while preserving the error kind and source. This covers request building,
  execution and response-body failures, so both frontends receive the same
  sanitized HTTP errors. Paths can still contain resource IDs; other logging
  targets and server-provided errors keep their existing behavior.
- [`auth/`](../crates/ruston-core/src/auth/) handles the SRP sign-in, and
  [`mail/login.rs`](../crates/ruston-core/src/mail/login.rs) a `Client`'s
  session around it: signing in, resuming, settling and signing out, with the
  options and prompts they take. `Client::login_with_prompts`
  asks through `LoginPrompts` for what the account needs and the options do not
  carry: a TOTP code once any human verification is done, and a separate mailbox
  password once the account password is accepted, so neither repeats the other.
  The SRP proofs, which hash the password, are worked out on the blocking pool,
  as the keys are unlocked.
  Once Proton has accepted the password, `auth::or_end_session` ends the session
  if the second factor, unlocking the keys or saving the session then fails.
  [`crypto/`](../crates/ruston-core/src/crypto/) unlocks keys and handles
  message cryptography. Each address key is unlocked once per session and kept
  as an unlocked export in zeroized memory, so later operations skip its
  passphrase derivation; the armored key and passphrase stay as a fallback.
  User keys only open address keys, so `KeyStore` keeps none of them: unlocking
  returns the key password for the saved session and lets the rest go.
  `KeyStore` also keeps the keys of an address Proton has disabled, or does
  not let send, to open the mail that reached it, but no mail goes out from
  one: it is never the default sender nor an answer's, and naming it is
  refused, so the desktop's **From** and the CLI's sender choice leave it out
  too.
  An address's keys are kept primary first, then those Proton has not marked
  compromised or obsolete, whatever order the API lists them in; messages are
  signed and drafts encrypted with the first. OpenPGP dates and checks
  signatures at Proton's time: the transport hands each response's `Date` to
  `crypto::clock`, which keeps how far this machine's clock is off, as far as
  the round trip and the header's whole seconds let it tell, and on the first
  one sets proton-crypto's process-wide clock to this machine's time moved by
  it. Before any response, and in the demo, OpenPGP keeps this machine's time.
  [`html.rs`](../crates/ruston-core/src/html.rs) sanitizes
  HTML before either frontend renders it. Links keep only `http`, `https` and
  `mailto` URLs and relative ones are dropped, for exports and quoted replies
  as much as for the readers; the sanitizer is built once. Its crate-private
  `to_text` turns an outgoing HTML body into plain text for PGP/Inline
  recipients, who can only receive text: `send.rs` encrypts that version
  under a session key of its own for their package alone. It is a third HTML
  tokenizer beside the CLI's and the desktop's converters, and all three take
  the hidden, block and void elements from its tables.

## Where to start

| Change or question | Start here | Follow the boundary into |
| --- | --- | --- |
| Desktop sign-in and prompts | [`src/app/auth.rs`](../src/app/auth.rs), [`src/ui/login.rs`](../src/ui/login.rs) | [`src/mail/auth.rs`](../src/mail/auth.rs), [`src/mail/proton/sign_in.rs`](../src/mail/proton/sign_in.rs), [`src/mail/proton.rs`](../src/mail/proton.rs), core [`auth/`](../crates/ruston-core/src/auth/), core [`mail/login.rs`](../crates/ruston-core/src/mail/login.rs), [`session/`](../crates/ruston-core/src/session/) |
| CLI sign-in and human verification | [`commands/auth.rs`](../crates/ruston-cli/src/commands/auth.rs), [`hv.rs`](../crates/ruston-cli/src/hv.rs) | Core [`auth/`](../crates/ruston-core/src/auth/), core [`mail/login.rs`](../crates/ruston-core/src/mail/login.rs), [`transport/`](../crates/ruston-core/src/transport/), [`session/`](../crates/ruston-core/src/session/) |
| Mailbox lists, search, and thread grouping | [`src/app/mailbox.rs`](../src/app/mailbox.rs), [`src/mail/threading.rs`](../src/mail/threading.rs) | [`src/mail/proton.rs`](../src/mail/proton.rs), core [`mail/read.rs`](../crates/ruston-core/src/mail/read.rs) and [`api/conversations.rs`](../crates/ruston-core/src/api/conversations.rs) |
| Reading and HTML display | [`src/app/reader.rs`](../src/app/reader.rs), [`src/ui/reader.rs`](../src/ui/reader.rs) | Core [`html/rich.rs`](../crates/ruston-core/src/html/rich.rs), [`mail/read.rs`](../crates/ruston-core/src/mail/read.rs) and [`html.rs`](../crates/ruston-core/src/html.rs) |
| Desktop email links and instance activation | [`src/mailto.rs`](../src/mailto.rs), [`src/launch.rs`](../src/launch.rs), [`src/app/mailto.rs`](../src/app/mailto.rs) | [`src/launch/macos.rs`](../src/launch/macos.rs), [`src/ui/mod.rs`](../src/ui/mod.rs), platform packaging |
| CLI message reading | [`commands/messages.rs`](../crates/ruston-cli/src/commands/messages.rs) | [`render.rs`](../crates/ruston-cli/src/render.rs), [`render/html.rs`](../crates/ruston-cli/src/render/html.rs), core [`html/rich.rs`](../crates/ruston-core/src/html/rich.rs) and [`mail/read.rs`](../crates/ruston-core/src/mail/read.rs) |
| Compose, send, and outgoing attachments | [`src/app/compose.rs`](../src/app/compose.rs), [`src/mail/outgoing.rs`](../src/mail/outgoing.rs) | [`src/mail/proton.rs`](../src/mail/proton.rs), core [`mail/send.rs`](../crates/ruston-core/src/mail/send.rs), [`mail/recipients.rs`](../crates/ruston-core/src/mail/recipients.rs), [`mail/attachments.rs`](../crates/ruston-core/src/mail/attachments.rs) |
| Downloading received attachments | Desktop [`src/app/attachments.rs`](../src/app/attachments.rs), [`src/ui/reader/attachments.rs`](../src/ui/reader/attachments.rs), [`src/downloads.rs`](../src/downloads.rs); CLI [`commands/attachments.rs`](../crates/ruston-cli/src/commands/attachments.rs) | [`src/mail/proton.rs`](../src/mail/proton.rs), core [`mail/attachments.rs`](../crates/ruston-core/src/mail/attachments.rs) |
| Desktop update notice | [`src/releases.rs`](../src/releases.rs), [`src/app/updates.rs`](../src/app/updates.rs) | [`src/ui/settings.rs`](../src/ui/settings.rs), [`src/ui/mailbox.rs`](../src/ui/mailbox.rs), [`src/ui/mod.rs`](../src/ui/mod.rs) |
| Native file dialogs and revealing saved files | [`src/ui/dialogs.rs`](../src/ui/dialogs.rs), [`src/file_manager.rs`](../src/file_manager.rs) | [`src/ui/mod.rs`](../src/ui/mod.rs), [`src/app/effect.rs`](../src/app/effect.rs) |
| CLI EML export | [`commands/export.rs`](../crates/ruston-cli/src/commands/export.rs) | Core [`mail/export.rs`](../crates/ruston-core/src/mail/export.rs), [`mail/read.rs`](../crates/ruston-core/src/mail/read.rs), [`mail/attachments.rs`](../crates/ruston-core/src/mail/attachments.rs) |
| CLI terminal interface | [`tui.rs`](../crates/ruston-cli/src/tui.rs), [`tui/app.rs`](../crates/ruston-cli/src/tui/app.rs), [`tui/view.rs`](../crates/ruston-cli/src/tui/view.rs), [`tui/reading.rs`](../crates/ruston-cli/src/tui/reading.rs), [`tui/command.rs`](../crates/ruston-cli/src/tui/command.rs), [`tui/compose.rs`](../crates/ruston-cli/src/tui/compose.rs), [`tui/editor.rs`](../crates/ruston-cli/src/tui/editor.rs) | [`mailbox.rs`](../crates/ruston-cli/src/mailbox.rs), [`main.rs`](../crates/ruston-cli/src/main.rs), [`terminal.rs`](../crates/ruston-cli/src/terminal.rs), [`demo.rs`](../crates/ruston-cli/src/demo.rs) |
| CLI syntax, behavior, or output | [`crates/ruston-cli/src/cli.rs`](../crates/ruston-cli/src/cli.rs), [`commands/`](../crates/ruston-cli/src/commands/) | [`render.rs`](../crates/ruston-cli/src/render.rs), corresponding core `mail/` operation |
| Proton request or response | [`crates/ruston-core/src/api/`](../crates/ruston-core/src/api/) | [`transport/`](../crates/ruston-core/src/transport/), [`model/`](../crates/ruston-core/src/model/), [wire tests](../crates/ruston-core/tests/api_wiremock.rs) |
| Sessions and desktop preferences | Core [`session/`](../crates/ruston-core/src/session/) | Desktop [`settings.rs`](../src/settings.rs), [privacy guide](PRIVACY.md) |
| CLI sync, watch, and local search | [`commands/sync.rs`](../crates/ruston-cli/src/commands/sync.rs), [`commands/watch.rs`](../crates/ruston-cli/src/commands/watch.rs), [`commands/search.rs`](../crates/ruston-cli/src/commands/search.rs) | Core [`mail/sync.rs`](../crates/ruston-core/src/mail/sync.rs), [`cache.rs`](../crates/ruston-core/src/cache.rs), [privacy guide](PRIVACY.md) |
| Offline demo data | [`src/mail/demo.rs`](../src/mail/demo.rs), [`crates/ruston-cli/src/demo.rs`](../crates/ruston-cli/src/demo.rs) | Each frontend's entry point |
| Desktop identity and icons | [`src/ui/identity.rs`](../src/ui/identity.rs), [`build.rs`](../build.rs) | [`packaging/linux/`](../packaging/linux/), [`assets/icons/hicolor/`](../assets/icons/hicolor/), [`assets/windows/`](../assets/windows/), [`packaging/macos/`](../packaging/macos/) |
| macOS menus, window chrome, and safe root closing | [`src/ui/macos.rs`](../src/ui/macos.rs), [`src/ui/close.rs`](../src/ui/close.rs) | [`src/ui/mod.rs`](../src/ui/mod.rs), [`src/ui/theme.rs`](../src/ui/theme.rs), [`src/ui/settings.rs`](../src/ui/settings.rs), [`src/app/compose.rs`](../src/app/compose.rs) |
| Labels kept on this device | Core [`local_labels.rs`](../crates/ruston-core/src/local_labels.rs), [`src/app/local_labels.rs`](../src/app/local_labels.rs), [`commands/local_labels.rs`](../crates/ruston-cli/src/commands/local_labels.rs) | [`src/app/folders.rs`](../src/app/folders.rs), [`src/app/listing.rs`](../src/app/listing.rs), [`src/ui/mailbox.rs`](../src/ui/mailbox.rs), [`src/ui/reader.rs`](../src/ui/reader.rs), core [`mail/read.rs`](../crates/ruston-core/src/mail/read.rs) |
| Deleting Trash and Spam on its own | [`src/auto_delete.rs`](../src/auto_delete.rs), [`src/app/auto_delete.rs`](../src/app/auto_delete.rs) | [`src/accounts.rs`](../src/accounts.rs), [`src/ui/settings.rs`](../src/ui/settings.rs), [`src/mail/proton.rs`](../src/mail/proton.rs), [privacy guide](PRIVACY.md) |
| Desktop new-mail detection and notifications | [`src/app/notifications.rs`](../src/app/notifications.rs), [`src/ui/notifications.rs`](../src/ui/notifications.rs) | [`src/ui/auto_refresh.rs`](../src/ui/auto_refresh.rs), [`src/mail/proton.rs`](../src/mail/proton.rs), native [`src/ui/notifications/`](../src/ui/notifications/) |
| Build, packaging, and CI | [Workspace manifest](../Cargo.toml), [`packaging/`](../packaging/) | [CI workflows](../.github/workflows/), [development guide](DEVELOPMENT.md) |

## Local state and tests

Both frontends use the `ruston` session profile by default, so a login in one
can be resumed by the other. The CLI accepts `--profile` for separate sessions;
its former `default` session remains available with `--profile default`.
The desktop's settings record its accounts, at most five
([`src/accounts.rs`](../src/accounts.rs)): each one's profile, `ruston` for the
first and the first free of `ruston-2` to `ruston-5` for the others, the
address it last signed in as, the folder it last read, how long its Trash and
Spam keep mail before deleting it on their own, which signature it writes with
and its own text for one, and which one is open; a
damaged or hand-edited list keeps only those profiles, each once. Another
address signing in under a profile is another account, which starts in its own
Inbox, deleting nothing on its own and with no signature. An account that deletes on its own keeps
its last check in `auto-delete-<profile>.json` beside the settings, which
turning that off, signing out, or another account opening under the profile
forgets. The labels an account keeps on this device are not there: core
keeps them by account, and they outlast its session. One account is open at a time
([`src/app/accounts.rs`](../src/app/accounts.rs)). Switching closes the open
mailbox as signing out does, dropping every piece of that session's state,
but revokes nothing: the session stays saved, and the other account's opens
as at startup, its answer applied only while that account is still the one
being opened. Adding one closes the mailbox the same way and signs in under
the first free profile, which joins the list only once the sign-in succeeds.
One the list has already is not added: by the address typed, before signing
in, or by the primary address Proton names once signed in, when the session
just made is signed out of as Sign out would; core clears a profile's saved
session only while it is the one signed out of, so the account's own stays.
The sign-in screen offers the other accounts, to open one instead of signing
in, so an account whose session ended, even at startup, holds none of the
others back. The root window asks before a change of account discards a
written message and holds it while changes are on their way to Proton, as it
does for signing out. Signing out of an account, once this device has
forgotten its session, removes it from the list and opens the next one; a
cleanup that failed keeps it there, since its session may still be saved.
Core validates profile names as single path components before resolving session
and cache paths; the CLI applies the same validation while parsing `--profile`.
Both use core session storage: non-secret metadata in a platform config
directory and credentials in the OS keychain. The storage identifier is
`ruston-mail`, defined in core
[`lib.rs`](../crates/ruston-core/src/lib.rs). Desktop preferences live
separately in `Ruston Mail`'s config directory. Core
[`session/`](../crates/ruston-core/src/session/) stores access and refresh
tokens as one keychain entry and the session's API address as another; loading
rejects metadata whose address differs from it. A `ProfileStorage` holds one
profile's files and its secret store together, so the file of one profile is
never read or written beside another's secrets; `Client` keeps the one its
session is saved in. Session writes and token refresh use a per-profile
file lock. A process waits at most 30 seconds for it, trying again every 50 ms,
and then fails with a "profile is busy" session error, so another process
stopped while holding it cannot stall it for good. Sign-in and resume read and save the session on Tokio's blocking
pool, since the keychain may wait for the person to unlock it and the lock for
another process; a deadline around them still ends on time. They unlock the
account's keys there too, since deriving each key's passphrase is slow by
design. On a 401, another process's rotated tokens are reloaded before
refreshing again. Tokens reloaded that way, or renewed meanwhile by another
request, may have expired too: a 401 with them refreshes once more, so a
request asks Proton for new tokens at most once. The rotated pair moves out of
the response, whose body is wiped, into secrets, and the persistence callback
borrows them as `&Tokens`, so saving them makes no copy in the clear.
Persistence errors still reach the request. The desktop
reports them as a session it could not access and keeps the mailbox open,
since unlocking the credential store fixes the next request; only an expired
session signs it out, including one found while saving an attachment. That reload reads
only the tokens and the bound API address, never the key passphrase. Once the refresh
request is sent, the rotation finishes on a task of its own that holds both
locks, so cancelling the request that needed it, through a view deadline or a
discarded load, cannot lose the new token pair. A program about to end,
which would cut that task short as well, waits for it with `Client::settle`.
The task lets the tokens go once stored and saves them right after, which a
program returning from `main` lets finish. One ending at once, as on Ctrl+C,
waits with `Client::settle_session` for the profile lock instead: the rotation
holds it until the new pair is saved, and the wait needs no client.
A refresh answered with 429, a 5xx status or a verification challenge reports that error
and keeps the session; only a refused refresh token is `Unauthorized`. Signing out of a
shared profile signs out both frontends. Core runs local session cleanup under
that lock on a blocking worker before trying remote revocation. The 30-second
revocation deadline does not include or cancel cleanup, and a started cleanup
worker continues if its caller is cancelled. Revocation runs on a detached
copy of the HTTP client: it may refresh an expired access token in memory, but
never loads or saves the shared session, and `Client::logout` reports whether
Proton confirmed the revocation.
Cleanup checks the saved session UID under the profile lock so a pending logout
cannot erase a replacement login in the same profile. When the CLI cannot resume
a session to log out, `Client::forget_session` clears it under the same lock
without contacting Proton.
Local storage failures reach the CLI and are shown on the desktop sign-in screen;
the desktop still discards its in-memory mailbox and draft.

The desktop keeps mailbox data in memory. The core also offers a SQLite cache
used by CLI sync and local search. Login and resume ask for the user and its
addresses at once, and login asks for the key salts alongside them. Each user
key opens with the passphrase its own salt derives, one without a salt with the
primary key's, and with the password itself when the primary has none either,
as Proton's web client does; a key whose passphrase cannot be worked out is
left out like one that does not open. They retain
the authenticated `User.ID` alongside the API base URL in `Client`; session UIDs and email addresses
are not cache identities. All client cache operations go through `open_cache`
in [`mail/sync.rs`](../crates/ruston-core/src/mail/sync.rs). The ones that make
requests, `sync`, `cache_folder` and `index_folder`, take the opened cache by
value, so no reference to a SQLite connection, which is not `Sync`, lives
across a request and their futures can run on `tokio::spawn`. The session
metadata also records the `User.ID`, so `LocalCache` opens the same database
from the saved session without a request; the CLI's `messages list --cached`
and `search` use it and work offline. `Client::search_local_read_only` alone
skips `open_cache`: it opens an existing account database read-only, creating,
migrating, binding and tightening nothing, refuses a symlink, a folder others
could write and another account's database, and answers `None` when there is
none, so a program that keeps no mail on disk can search an index the CLI
built. SQLite runs on the blocking pool there. Metadata writes replace the file with
one rename under the profile lock. It selects
`accounts/<profile>/<sha256-of-identity>.db` under the cache directory and checks
the complete account identity stored in SQLite before using the database. A
test pins the identity's JSON and the file name it yields: changing either
would leave every existing cache, and its decrypted bodies, orphaned.
An empty database is bound under an immediate transaction; an unexpected owner
or unbound data causes an error. A binding never changes, so opening a cache
already bound to the account reads it without a lock. The schema version lives
in SQLite's `user_version`: a cache at this version, without the label-only
index an older process may put back, opens without taking the write lock, so a
command that only reads never waits for another process's sync. An older cache
is migrated step by step, each step under its own immediate transaction, and
one that a newer version wrote is refused rather than used. Account bindings are never reassigned, so a
pending index or sync for one account cannot write into another account's cache.
Signing in again to the same account and server reuses its cache. Legacy
`<profile>.db` caches have no verified owner and are left untouched and unused;
run CLI sync/backfill and `index` to recreate them for the current account.
Signing out clears credentials, but retains the account's disk cache.
Indexing a folder stores decrypted message bodies in that local database;
it is not encrypted at rest
by this code. An HTML body goes in as `html::searchable_text` writes it, its
visible text without the addresses its links lead to, and the searchable
participants are the names and addresses of the sender and every recipient.
`msg_fts_rows.as_text` marks a body indexed that way; rows from before it,
which held the HTML, and rows an older version still writes read 0, so
`index` reads those bodies again. Only opening to write adds the column,
keeping the schema version, so an older version still opens the cache and
reading one without it needs no migration. It keeps no signature verdicts, so it decrypts without looking up
sender keys. Up to three bodies download at once and are saved in listing
order, so a stop leaves exactly the messages before it indexed. Mail sent or
received keeps its body, so a message already in the index is not downloaded
again: only its listed metadata is stored. A draft, which has neither of
Proton's received and sent flags, is read again, since it may have been
edited. On Unix, core creates the cache directory and database with
private permissions and tightens older cache permissions before opening them;
explicit cache paths require a private parent directory. Cache writes and index
maintenance live in [`cache.rs`](../crates/ruston-core/src/cache.rs), which
removes indexed bodies when messages are deleted; its tables, indexes and the
migration that brings an older cache up to date are in
[`cache/schema.rs`](../crates/ruston-core/src/cache/schema.rs). FTS maintenance resolves
message IDs through the indexed `msg_fts_rows` table and targets FTS `rowid`s,
avoiding a full scan for each deletion, invalidation, or header update. A
header update skips rows whose subject and participants did not change, since
FTS5 rewrites a whole document, body included, for any change. Opening
an older cache migrates this relation in an immediate transaction: it renames
the existing FTS table to `msg_fts_index`, preserves its contents and rowids,
and backfills only the ID/rowid map. `msg_fts` remains a compatibility view;
its mutation triggers update FTS and the map together, including writes from
older processes. The view exposes the FTS search and rank columns so existing
readers keep working. Bulk cache resets clear FTS and the map directly in the
same transaction to avoid materializing bodies through the view.
Duplicate IDs and orphaned bodies are included in the
map, and deletion removes every matching row. A failed migration rolls back;
reopening is idempotent. Shadow tables are never modified directly. Every
connection turns on SQLite's `secure_delete`, and opening turns on FTS5's
persistent `secure-delete` once, reading only FTS5's settings table to see
whether it already is. Removed rows and index entries are then overwritten in
the file instead of lingering in free pages or until segments merge.
Cached folder listings use
an index on label and message time. Opening an older cache backfills that time
in one transaction; triggers keep the index current when an older process
writes without the new column. That index also serves lookups by label alone,
so opening drops the label-only index earlier versions kept; an older process
recreates it, and the next newer open drops it again. The event stream in
[`mail/sync.rs`](../crates/ruston-core/src/mail/sync.rs)
invalidates an indexed body on a full message update. Each incremental event
batch and its cursor commit together only if the stored cursor still matches
the one used to fetch the batch; a competing sync causes a retry error,
`Error::CacheChanged`, without applying stale data. On a cache with no cursor
yet, backfill and indexing first
pin one to Proton's latest event, so the next sync applies every change made
after their listing; rows stored without a cursor were never reconciled before.
They capture that cursor before each page request and retain it for all body
downloads from that page. Before writing, SQLite's immediate transaction checks
that cursor. A competing sync or resync causes a retry error without applying
the stale result. Backfill commits each page atomically; indexing commits metadata
and the body together, or metadata and body invalidation when the message is
gone or its body cannot be opened. Any other failed read stops indexing with
its error and writes nothing for that message.
No database transaction is held during a network request or decryption, and
completed pages or messages remain cached if a later result is rejected.
`Cache`'s public methods only open and read; every write goes through one of
these checks, and the unchecked writes tests set up data with exist only in
test builds.
Initial cursor creation is also conditional. A batch that says more events
follow but leaves the cursor where it was ends the sync with
`Error::CacheChanged` rather than ask for the same batch again. When Proton
requests a full refresh, sync pages through all message metadata into temporary
SQLite tables, then replaces the cache and event cursor in one transaction. A
failed rebuild leaves the cached offline data and cursor intact. Sync catches up
on events from the new cursor, taken before the first page, after the
replacement, so mail that comes, goes or changes while the pages are listed
does not stop the rebuild; a total that shrinks lists the pages already
listed again, where deleted mail moved later messages, and only a listing
that kept its total is checked against what was staged. A page that fails in
a way that may pass (`Error::may_pass`: the connection, or Proton busy or
down) is asked for again after half a second and after two; the staging
stays in temporary tables, private to the connection, so a rebuild that
stops still starts over. The full refresh clears
the local body index by dropping and recreating its FTS5 table in that
transaction: `secure_delete` overwrites the freed pages at once, where deleting
the rows one by one under FTS5's `secure-delete` took seconds per thousand
bodies while holding the write lock. Run CLI `index` again to rebuild search. See
[Privacy and local data](PRIVACY.md) before changing storage or diagnostics.
Demo modes use fictional data and do not contact Proton. A desktop process
started in demo mode keeps that promise after **Exit demo**: `App` remembers how
it was booted and [`app/auth.rs`](../src/app/auth.rs) refuses to start a sign-in.
An email link that reaches such a process with its mailbox closed is refused
with a notice by [`app/mailto.rs`](../src/app/mailto.rs), instead of waiting
for a sign-in that cannot happen.

CLI [`watch --folder`](../crates/ruston-cli/src/commands/watch.rs) backfills
metadata and indexes the selected folder on its first tick. Later ticks use
sync events for metadata and reindex only after creates, content updates, or a
full refresh; flag and label changes keep the indexed bodies. `watch` polls the event API at the configured interval; it does not
use Server-Sent Events. A failed tick never counts as a successful one. When
the failure may pass (the network, Proton being busy or down, or the cache
changing during a sync), the tick is tried again after a wait that doubles up
to 10 minutes, and that try indexes whatever its sync brings, since the failed
one may have taken in changes it never indexed. Any other failure, a refused
session first, stops the command.

Most unit tests live beside the code they cover. Core HTTP contract tests are
in [`tests/api_wiremock.rs`](../crates/ruston-core/tests/api_wiremock.rs).
[`tests/live.rs`](../crates/ruston-core/tests/live.rs) requires explicit Proton
test credentials and otherwise skips its live cases. Each case signs in under
a profile of its own and signs out before its checks, so a failure leaves no
session or keychain entry behind. CLI parser and demo tests
are in [`crates/ruston-cli/src/main.rs`](../crates/ruston-cli/src/main.rs).
Run and check commands are in [Development](DEVELOPMENT.md).

The shared [CI workflow](../.github/workflows/ci.yml) checks Linux, macOS and
Windows on x86_64 and arm64, Windows with the native MSVC toolchain. All
platforms run the same Clippy and test gates; formatting and documentation,
which read the same sources on both architectures, are checked on one of each
system. Only runs on `main` save the build cache, which pull requests read.
Linux validates the desktop entry and the AppStream metadata in
[`packaging/linux/`](../packaging/linux/), which describe the application to
software centers and AppImage catalogs. Windows additionally builds both
executables and checks them with
[`verify-windows.ps1`](../packaging/windows/verify-windows.ps1): architecture,
window or console subsystem, the exploit mitigations (high-entropy ASLR, DEP
and Control Flow Guard), DLLs Windows includes, manifest, and version
information. Root [`build.rs`](../build.rs) uses `winresource` only for Windows
targets to embed the ICO, Cargo version and an application manifest in
`ruston.exe`; the CLI's [`build.rs`](../crates/ruston-cli/build.rs) embeds its
version and manifest, inline so the published crate needs no files outside it.
[`.cargo/config.toml`](../.cargo/config.toml) links the C runtime statically
for MSVC targets, so neither executable needs the Visual C++ redistributable,
and builds them, the C that build scripts compile included, with Control Flow
Guard.
Committed Linux PNGs
and the Windows ICO are derived from the existing logo by
[`packaging/generate-desktop-icons.py`](../packaging/generate-desktop-icons.py).
The committed `THIRD_PARTY_NOTICES.txt` comes from
[`packaging/third-party-licenses.py`](../packaging/third-party-licenses.py):
the notice of every crate the binaries use on the six release targets,
procedural macros aside, under the least demanding license it offers (none
for one that offers a license asking nothing of a binary, such as 0BSD,
Unlicense or Zlib; its MIT or ISC text alone when it offers either; every
license file it publishes otherwise), and the notices of the Bootstrap icons
and egui's fonts; it ends by acknowledging protonmail-rs, which Ruston Mail
was originally based on. A CI job fails when it no longer matches
the dependencies, and every package carries it beside `LICENSE`: in the
macOS app's `Resources`, the AppImage's `usr/share/doc/ruston-mail` and the
Windows ZIP and installation folder, where Settings' About card looks for it
through [`licenses.rs`](../src/licenses.rs).
A Windows-only identity test reads back the process AppUserModelID with the
native API without opening a window.
Native Windows Credential Manager, file dialogs, and window behavior need an
interactive session; the [development guide](DEVELOPMENT.md#windows-native-validation)
defines those manual smoke checks separately from automated test coverage.

The [release workflow](../.github/workflows/release-artifacts.yml) builds the
release artifacts on every push to `main` without publishing them. For a
`vX.Y.Z` tag on a commit of `main` that matches the workspace version, it builds
them again and publishes a draft release. Each artifact is built for one
architecture on a native runner:
- macOS runners run [`package.sh`](../packaging/macos/package.sh), which puts
  `ruston-cli` inside the signed app, then
  [`verify-bundle.sh`](../packaging/macos/verify-bundle.sh).
- Ubuntu 22.04 runners run [`appimage.sh`](../packaging/linux/appimage.sh) with
  pinned, digest-checked AppImage tools. The AppImage's
  [`AppRun`](../packaging/linux/AppRun) starts the app or the CLI, and
  [`check-glibc.sh`](../packaging/linux/check-glibc.sh) holds the glibc floor at
  2.35.
- Windows Server 2025 and Windows 11 ARM runners run
  [`package.ps1`](../packaging/windows/package.ps1) with a pinned,
  digest-checked Inno Setup. It checks both executables with
  `verify-windows.ps1` and writes a per-user installer, from
  [`ruston-mail.iss`](../packaging/windows/ruston-mail.iss), and a portable ZIP.
  The installer adds the Start menu shortcut with the app's AppUserModelID and
  optionally the email-link registration and a `PATH` entry, all removed again
  on uninstall.
- Every macOS and Linux app is started once with
  [`smoke-test.sh`](../packaging/smoke-test.sh). On Windows,
  [`smoke-test.ps1`](../packaging/windows/smoke-test.ps1) requires the window
  to open and draw without an error box, since a failure to start shows one
  instead of ending the process, and
  [`test-installer.ps1`](../packaging/windows/test-installer.ps1) installs,
  starts and uninstalls the installer.

Only the publishing job may write to the repository. It adds `SHA256SUMS.txt`,
build provenance attestations, and notes that
[`release-notes.sh`](../packaging/release-notes.sh) writes from the Conventional
Commits since the previous tag, grouped by the areas that
[`release-note-areas.tsv`](../packaging/release-note-areas.tsv) gives their
scopes, with thanks to who opened the issues and sent the pull requests behind
them, which it asks GitHub for. It never replaces files already uploaded, since
builds are not bit-for-bit reproducible: a published release fails the job, and
so does a draft that already has files. A draft keeps its notes, which may have
been edited by hand.

## Keeping this map current

Review this page with every change. Update the affected section in the same
change when a package boundary, responsibility, important flow, persistence
behavior, or starting path changes. Keep the route to code and tests useful;
avoid copying API details that already live beside the implementation.

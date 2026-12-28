# Using Ruston Mail

Ruston Mail has three panes: folders on the left, conversations in the middle,
and the open conversation on the right. Drag either divider to resize them.
The app remembers the layout for the next run, along with the window's size and
place, and on Windows and Linux whether it was maximized. A place on a screen
that is no longer connected is not reused.

When a small window or a high interface scale leaves too little room for all
three panes, the app shows one pane at a time. The reader keeps at least 410
points, room for its buttons on one line, so the three panes need a window of
about 812 points, or about 663 with the sidebar folded into its strip; dragging
a divider never narrows the reader past that either. With nothing open in the
reader, it gives its room to the list, down to 120 points; opening a
conversation takes the 410 back, and the list returns to its width once nothing
is open again. The window can be as narrow as
480 points, so it fits half a laptop screen in this mode. Use **Folders**, **Mail**, and
**Reader** at the top to move between them; **Reader** becomes **Message**
while writing in the reading pane. Opening a conversation switches to its
content, and the search shortcut returns to **Mail**. Widening the window or
reducing the interface scale brings back the three panes and their saved widths.
Switching panes keeps the open conversation, draft, and list position.

## Signing in

Enter your Proton username or email and password. Ruston Mail asks for a TOTP
code, a separate mailbox password, or Proton's browser-based human verification
when the account needs one. That verification is a CAPTCHA: Ruston Mail opens
Proton's verification page in your browser, and once you solve it there you
choose **I completed the verification**. If Proton asks for another kind, such
as a code by email or text message, Ruston Mail says it does not support it
yet. A mailbox password is asked for once the password
and code are accepted, in the same sign-in, so you do not enter them again.
Each step opens with the cursor in its first empty field, so you can type right
away. A sign-in that waits more than two minutes
for Proton stops and says it took too long; the time you spend solving the
verification or finding a code does not count. The command line signs in the
same way; see [Signing in from the terminal](#signing-in-from-the-terminal).

A saved session opens automatically on later runs. If it cannot open for a
reason that may pass, such as no network, Proton being unavailable, or locked
password storage, the session stays saved: the sign-in screen shows why, with
**Try again**, so you do not have to sign in again. Opening it also stops after
two minutes. Signing out asks Proton to
revoke that session and removes its local copy, with the folder you last read
in it, so the next sign-in opens the Inbox. If you are writing a message,
Ruston asks before discarding it. While a message is being sent, **Sign out**
is unavailable until the send finishes.

If Proton ends the session while you are writing, the message waits in memory,
never on disk, and comes back when you sign in again to the same account. The
sign-in screen says so; signing in to another account discards it, and closing
Ruston asks first. A message that was being sent comes back asking you to check
Sent before sending it again.

FIDO2 and WebAuthn security keys are not supported yet.

### Several accounts

Ruston Mail signs in to up to five Proton accounts, one open at a time. The
address at the foot of the sidebar, with a chevron after it, opens the
accounts: choose another to switch
to it, or **Add account** to sign in to one more. The others keep their
sessions saved, as a restart does, and check no mail and send no notifications
until you open them. Each opens in the folder you last read in it, unless
**Folder at start**, under Settings → General, names one for all. Switching opens the other account's saved session; if it
has ended, you sign in to that account again, with its address filled in. The
sign-in screen lists your other accounts, so you can open one instead, when
adding an account or when one's session has ended, even as Ruston starts;
adding one already in the list says so instead. Typed as its username or
another of its addresses, it is found once signed in, and Ruston signs out of
that new session at once, leaving the one in the list as it was. As
when signing out, switching or adding asks before
discarding a message you are writing, waits for changes still on their way to
Proton, and is unavailable while a message is being sent. Signing out of an
account removes it from the list and opens the next one, or the sign-in screen
once none is left.

The command line reaches the same sessions. Each account keeps its session in
a profile, `ruston` or `ruston-2` to `ruston-5`, which the account menu shows
when you point at an account: `ruston`, the command line's default, needs no
`--profile`, and the others take `--profile ruston-2` and so on.

## Finding mail

The sidebar contains Proton's standard folders, followed by your custom folders
and labels, each under a heading of its own. A subfolder comes right after the
folder it is in, indented a step for each level, and each label shows its tag
in the color it has in Proton. Unread counts update as mail changes. If your folders and labels
cannot be loaded, the open folder stays open and the next refresh tries again.
Folders and labels scroll independently when they do not fit. The account,
Settings, and sign-out actions remain at the bottom of the sidebar.
The **+** at the end of the **Folders** heading makes a folder: type its name
and choose **Create**, or press `Enter`, and it joins the sidebar once Proton
has made it. The **+** at the end of the **Labels** heading makes a label the
same way, in the color you choose from the ones Proton takes. If Proton
refuses it, as it does a name a folder or a label already has, or one more
than your plan allows, the dialog says why in Proton's words and stays open;
**Cancel** or `Esc` gives it up.
A right click on one of your folders or labels opens what can be done with
it, and so does the button with three dots beside its name over its list:
- **New folder inside…** makes a folder in that folder. Proton takes three
  levels, so a folder of the third level does not offer it.
- **Rename…** gives a folder another name, and **Edit…** a label another name
  or color. The folder stays open, with its mail, under its new name.
- **Delete…** asks first. A deleted folder takes the folders inside it with
  it; its conversations are not deleted, and stay in your account out of any
  folder, where a search finds them. A deleted label comes off every
  conversation that carries it. If the folder was open, the Inbox opens.

Under **On this device** are labels Ruston Mail keeps for the account on this
computer alone, as many as you like whatever your plan: Proton is never told
of them, so Proton's own apps and your other devices do not show them. The
**+** at the end of that heading makes one, with a name and a color; it is
given to a conversation and taken away from the same **Labels** menus as
Proton's labels, where these come last under **On this device**, marks its
rows with a dot in its color, and opens from the sidebar as a list of the
conversations that carry it, wherever each one is. It is renamed, recolored
and deleted from the same menu as Proton's. Such a label goes on a whole
conversation, not on one of its messages, and shows no unread count; an
account last read in one opens in its Inbox the next time. These labels are
the account's own: signing out leaves them on this computer, and they show
again only once that same account is signed in, whichever of your accounts'
places it takes; another account never sees them. The command line works on
the same labels (`ruston-cli local-labels`), and what it changes while the
app is open shows in the app the next time the account opens.
The button beside **Ruston Mail** folds the sidebar into a strip of icons and
gives its room to the reader: **New message**, Proton's folders, each with a
dot while it holds unread mail, your folders, your labels and the labels of
this device behind a menu each, and **Settings** at the foot; each says its name when the pointer rests
on it. The strip's top button unfolds it again, as does **View > Show
Sidebar** (`Ctrl+Cmd+S`) on macOS; on Linux and Windows `F9` folds and
unfolds it. Ruston Mail remembers the choice, and
**Reset window and pane sizes** unfolds it; a window narrow enough for one
column always shows the whole sidebar.
While the desktop has focus, it checks for new mail about once a minute. While
open without focus, it checks about every three minutes, including minimized
windows. Returning after at least 30 seconds can trigger an earlier check,
unless one just succeeded or a failure is still backing off. Busy operations
delay automatic checks; failed folder refreshes increase the wait to at most five minutes.
Closing the app or signing out stops these checks. The demo does not poll Proton.
**Refresh**, the turning arrow beside the folder's name, asks for the list
again, and stays marked until it is back. The checks above leave the button as
it is; pressing it during one shows that refresh instead of starting another.

When **Show desktop notifications for new mail** is enabled, Ruston checks the
20 latest Inbox message records separately from the folder on screen. The first
successful check establishes a silent reference, so existing mail is not
announced at sign-in or when enabling the option. Later checks announce at most
one newly observed unread message, even if another message became read and the
total unread count stayed unchanged. Replies have their own message IDs;
marking existing mail unread does not create a new-mail notification. This is
periodic, best-effort detection rather than push delivery; large bursts,
backdated messages, or mail already read elsewhere can be omitted.

Notifications use the Linux desktop notification service, Windows native
toasts under Ruston's identity, and UserNotifications on macOS. On macOS, run
Ruston Mail.app from the Applications folder and allow the system permission
prompt; anywhere else, macOS can refuse that permission without asking. Settings shows the
permission/service status. System notification preferences and Do Not Disturb
still determine presentation; macOS normally suppresses banners while Ruston
is in the foreground. A new notification replaces the previous one, and
signing out or turning notifications off takes Ruston's away.
On Windows, Ruston creates a per-user Start menu shortcut if needed. Clicking a
transient toast on Windows, or a notification on macOS, while Ruston is running
restores and focuses the mailbox window.

Typing in the search field narrows the conversations already loaded, and the
open conversation stays open even when it no longer matches. Press `Enter` to
ask Proton to search the whole mailbox; while the folder is still loading, the
search starts once it has loaded. What Proton finds is titled **Search
results**, since it comes from every folder. Clear the field to return to the
open folder.

**Filter**, beside the search field, chooses which of the open folder's
conversations the list shows: **All**, **Unread**, **Read**, or **With
attachments**, as Proton finds them across the whole folder. It also chooses
their order, **Newest first** or **Oldest first**. The button stays marked
while the list shows anything but all of them, newest first; choose those
again and that list is back at once as it was. A conversation you read while
only unread ones are listed stays where it is until the list is loaded again,
by **Refresh** or an automatic check, so the rows do not move while you read;
so does one you mark unread among the read ones. The one open in the reader
stays past that, with its buttons, until you open another. Another folder opens with
all its conversations, newest first.

When Proton cannot be reached, a search can look on this device instead: turn
on **Search this device when Proton cannot be reached** under Settings ›
Advanced. It then searches the index that `ruston-cli index` builds, which
Ruston Mail reads without changing, and the line under the search field says
the results come from this device. That index holds your mail decrypted and
unencrypted, so the setting is off until you turn it on; without an index the
search fails as before and says there was none to look in. Opening a result
still needs Proton.

When Proton has no keys to check a sender's signatures with, Ruston Mail
remembers it for ten minutes instead of asking again each time their mail
opens, so it opens sooner. Settings › Advanced lists those senders; a key one
of them publishes meanwhile shows after the ten minutes, or at once after
**Ask again**, which forgets them.

Folder lists and server search load 50 conversations at a time. Use **Load more**
at the end of the list to request another page when available. Loading another
page keeps the open message and your position in the list. Refresh keeps verified
message groups visible while updating them in the background. Repeated refreshes
do not add duplicate messages. Conversation grouping preserves the reader and
anchors the list to the same message or conversation when rows change. A list
at the top stays at the top, including on startup. If the open message's row is
temporarily absent, its content stays visible; row actions become available again
when that row returns.

If a refresh, **Load more**, or a search fails while conversations are listed, a
line above them says so; **Try again** repeats what failed, so after a failed
search it searches again rather than reloading the folder.

## Reading and organizing

Messages in a conversation appear oldest first. The newest message and any you
have not read start open; older messages and quoted replies start folded. These
defaults can be changed in Settings. A long conversation opens scrolled to its
first unread message, or to its newest one. Its subject and the buttons under
it stay at the top while its messages scroll; a subject of more than three lines
is cut short there and shows whole with the pointer over it. An open message lists the people
it was sent to under **To**, and those copied under **Cc** and **Bcc** on
lines of their own; Bcc is known only for mail you sent.

Text in a message can be selected with the mouse and copied. While you select,
the wheel scrolls the message, and holding the pointer at the reader's top or
bottom edge scrolls it that way. The selection stays when where it starts
scrolls out of sight, so Shift and a click can take it further.

Ruston checks some grouped conversations in the background to separate repeated
incoming messages. These checks are limited and cancelled when you change
folders, the filter or the order, submit a search, refresh, or sign out.
Conversations keep Proton's grouping when a check cannot run or finish. Under
a filter, a conversation separated this way lists only the messages the filter
shows, such as the unread ones.

Each message shows its body signature status, even when folded: verified,
unsigned, not verified, or invalid. Folded messages keep the sender's address
next to the name the sender chose, because a signature vouches for the address,
not for the name. An invalid signature is highlighted in red;
treat that message's contents with caution. A signature that none of the
sender's keys made is invalid too, since anyone could have made it. The status
applies to the body, not to its attachments. Verification uses available
sender keys, never one Proton marks as compromised, and does not establish the
sender's identity independently. If the sender's keys cannot be fetched, the
message shows as not verified. Signatures are checked, and yours are dated, by
Proton's clock once Proton has answered, so a computer clock that is set wrong
does not make good signatures look invalid.

A message that cannot be decrypted, for example because it was encrypted to a
key your account no longer has, shows a notice instead of its text, whether it
is part of a conversation or listed on its own. The rest of the conversation
still opens, and you can still reply to it or forward it, without its text
quoted.

HTML mail is converted to native text and layout. Headings, lists, links, basic
formatting, and quotes remain, but scripts and remote content do not run. Lines
the sender set with no room between them, such as a booking's date under its
label or the lines of a signature, read as consecutive lines, here and in the
command line, while paragraphs keep the space between them. A line the
sender draws across the message between its sections shows as one. A few
short cells a sender sets side by side, such as a booking's check-in beside its
checkout, stay side by side where the reader is wide enough and one under the
other where it is not; the command line writes them one after the other. Bold,
italic, struck-through and centered text count whether the sender marked them
with tags, with `align`, or set them with styles, as newsletters often do; a short centered
line is centered, a longer one starts at the left, and each line a line break
ends is centered on its own. As in a browser, a `center`
element or an `align` around a table set across the page centers the table, not
its text. A link the sender drew as a
button, alone on a background of its own, is a button, and still asks where it
goes first. **Use the sender's text styles** in Settings leaves the styles
out, keeping the tags. A table of data,
such as a receipt's lines or a timetable, keeps its columns, scrolling sideways
when it is wider than the reader; a table that only lays a newsletter out reads
as text. **Show tables of data in columns** in Settings reads them all as text,
a row to a line. The command line writes them as columns between pipes. A
picture the message carries within it, such as a logo, a signature or a photo
placed in the text, is shown where the sender put it, no wider than the
reader: PNG, JPEG, WebP and GIF, a GIF as its first frame. It comes with the
message, so nothing is fetched from the web to show it; **Show pictures a
message carries within it** in Settings leaves them as their descriptions.
Images on the web are never loaded: one appears as its description when it has
one, and a line at the top of the message says how many others are not shown,
tracking pixels aside, so a newsletter made only of pictures does not look
empty. A picture inside a link, such as a host's photo linking to their
profile, is that link: its description, or the picture, opens it, still asking
first. The command line shows none and says how many at the end, writing one
inside a link as that link. Text the
sender hid
stays hidden, as in a browser: a newsletter's preview line, or a letter slipped
into a word to get past filters. **Show text the sender hid** in Settings shows
it, in grey; the command line always leaves it out.

The reader's buttons sit on one row over the conversation: its actions,
joined in one group of icons, each named when the pointer rests on it, and at
the end **Reply**, **Reply all** and **Forward** for its newest message.

The reader can:

- Archive a conversation.
- Star or unstar it.
- Mark it read or unread.
- Move it to Spam or Trash.
- Move it back to the Inbox. In Archive and Trash this is the first button; in
  Spam it is **Not spam**.
- Move it into one of your folders, or back to the Inbox, with **Move to…**, the
  folder with an arrow. Its list ends in **New folder…**, which asks for a
  name, makes the folder and moves the conversation into it.
- Add or remove a custom label from the tag button, which is filled while the
  conversation carries one. In the list, a conversation shows a dot in the
  color of each of your labels it carries, up to three and a count of the
  rest, before its count of messages; their names show when the pointer rests
  on them.
- Undo the latest move while its notice remains visible at the foot of the
  list, for 5 seconds unless you choose another time under Settings →
  Interface; it stays while the pointer rests on it. Under a label,
  Starred, or in search results the conversation's folder is not known, so a
  move made there offers no undo until you have moved it once from that view;
  **Move to…** can still put it back.

Right-click a conversation in the list, or click it with two fingers on a
trackpad, for the same moves the reader offers it, **Move to…** among them,
**Mark as read** or **Mark as unread**, **Add star** or **Remove star**, and
**Labels**, which checks the labels it carries. **Move to…** and **Labels** open
their lists beside the menu. They act on that conversation without opening it,
so it is not marked read, and the open one stays open.

You can also drag a conversation from the list onto a folder in the sidebar,
or onto an icon of the folded sidebar, to move it there; a conversation chosen
with others takes them all along. A folder outlines itself while the
conversations can go there: the places their menu's moves offer, so not where
they already are, Drafts, Sent, Starred or a label. Your own folders take a
drag only while the sidebar is unfolded. `Esc`, or letting go anywhere else,
moves nothing. The move can be undone as any other. With a touch screen,
dragging the list scrolls it instead.

To act on several conversations at once, choose them in the list: click one
with `Cmd` (`Ctrl` on Linux and Windows) to add it to those chosen or take it
out, click with `Shift` to choose every conversation from the last one clicked,
press `Shift` with `Up` or `Down` to choose the next ones from the open
conversation, or press `Cmd`/`Ctrl` + `A` to choose every conversation listed.
The reader then says how many are selected and offers the moves
and flags for all of them: **Mark as read** while any is unread, and **Add
star** unless all are starred; labels are applied one conversation at a time.
Right-clicking one of them offers the same, and `Delete` moves them all to
Trash. A move of several can be undone together, from the same notice. `Esc`
clears the selection, and a plain click or arrow opens one conversation again.
Conversations chosen together reach Proton in one request, up to 50 at a time;
if Proton refuses it, all of them come back and the folder reloads.
In one column, the selection is under **Reader**.

Actions show at once, without waiting for Proton: a moved conversation leaves
the list and the next one opens, and its undo is offered right away. Under
Starred or a label, a conversation moved to another folder keeps its star and
labels, so it stays in the list; a move to Spam or Trash still takes it out.
Actions taken in quick succession go to Proton one after another, in order.
They also work while the list refreshes, on its own or after **Refresh**, and
the refreshed list keeps what they changed. Only a folder's first load, a
search on its way and **Load more** hold them back for a moment. If Proton
refuses one, the reader says so and the change is taken back; a moved
conversation comes back when the folder reloads.

If an automatic read is still pending, **Mark unread** waits for it to succeed
before it is sent. If that read fails or times out, the pending action reports
an error and is taken back.

In Trash and in Spam, **Delete permanently** deletes the conversation for
good, from the reader's toolbar or a row's menu, and with several chosen it
deletes all of them; **Empty Trash** or **Empty Spam**, beside **Refresh**,
deletes everything there. Each asks first, and nothing it deletes can be
brought back, so no undo is offered. Search results never offer it, since they
can come from any folder. Ruston Mail cannot move a folder into another, or
out of the one it is in, yet.

To have Trash and Spam emptied of old mail on their own, choose how long mail
may stay there in **Delete mail in Trash and Spam**, under Settings ›
General: **After a day**, **After a week** or **After a month** (30 days).
**Never**, the default, keeps it there. Ruston Mail asks once before it
starts, and each account has its own choice. It checks while it is open, at
most once an hour, and as it starts if a check is due; nothing is checked
while it is closed. The first check deletes nothing: it notes what is in
Trash and Spam. A check a whole day, week or month later deletes for good
what it finds there again, and says at the foot of the window how many
messages went. Mail no longer there by then stays, and mail put there since
waits for the check after, so nothing goes sooner than the period after
Ruston Mail first found it there. The demo never deletes anything this way.
While it is on, Trash and Spam say so at the top of their list, with how long
mail stays and **Change**, which opens Settings › General.

Right-click a link in a message for **Open link…**, which asks first like a
click does, or **Copy link**, which copies its address without opening it.
Right-click a message's header for **Copy sender's address** or **Copy
recipients' addresses**, which copy the addresses without names, separated by
commas, ready to paste into a recipient field.

Web links open in the system browser. Resting the pointer on a link shows its
address, with a host in another script written in ASCII and a long address
cut short, even when links open without asking. A confirmation dialog over the
window shows the destination first by default; a long address scrolls inside
it, and `Esc` dismisses it before anything else. Email (`mailto:`) links use Ruston's
composer after the same confirmation, which names every recipient the new
message would get, those a `?to=` adds included; past three it names the
first three and how many more.

A message from a mailing list says so above its text, with **Unsubscribe** when
the list says how to leave it. What that does depends on the list:

- Many take it in one step: after you confirm it, Proton asks the list to stop
  writing to you, and the message then says you unsubscribed.
- Some have a web page for it. A confirmation shows its address first, even
  when links open without asking, and you finish on that page.
- Others take a message. Ruston Mail writes it in the composer, from the
  address the list wrote to, and you review and send it yourself.

Ruston Mail only learns that you left a list in the first case, or when you did
it that way in another Proton app. In the terminal, `messages unsubscribe`
leaves the lists that take it in one step.

## Opening email links

When Ruston is selected as your system's email-link handler, an external
`mailto:` link opens a new message with its recipients, subject, and body.
You review and send it yourself. UTF-8 text and up to 100 different recipients
are supported. A link with more recipients is rejected, and so is one whose
recipient domain is not written in ASCII, as in the composer. CC/BCC,
attachments, and arbitrary mail headers
in the link are ignored. Link bodies are treated as text, never interpreted as HTML.
A link Ruston cannot open still opens the window, or brings it forward, with a
notice that the link was not opened.

If needed, sign in first; the link waits in memory. An existing draft is never
replaced, including a blank draft or a message being sent. A notice lets you
dismiss the waiting link; otherwise, finish or close your draft normally to
open it. Links also wait while Settings, link confirmation, a file dialog, or
the main-window closing confirmation is open. Closing the app or ending a
session clears pending links. At most 16 links can wait, with 16 KiB per URL;
launching Ruston Mail with more at once stops and says there are too many.

Launching Ruston again activates the existing instance for that user; the demo
has its own instance. The system can restrict bringing a window to the front,
especially on Wayland, where it can show an attention indicator instead.
See the [setup instructions](DEVELOPMENT.md#email-link-handlers-and-activation)
to enable email-link handling on your platform. On Windows, the installer's
email-link option registers Ruston; then choose it for MAILTO in Settings >
Apps > Default apps.

## Attachments

A message's files are listed after its text, under a line that counts them and
adds up their size, each with an icon for its kind, its name and its size.
Choose a file to save it in the system Downloads folder. Ruston Mail
uses a safe file name and never replaces an existing file; it adds a number to
the new name instead. Saved attachments are marked as downloaded from the
internet, like a browser's downloads: on macOS, Gatekeeper checks a program
before it opens, and on Windows, SmartScreen checks it before it runs and
Office opens documents in Protected View.

The parts of a message's body, such as a picture some mail apps place within
the text, are listed after its files, under **In the message**, and save the
same way.

Choose the folder at the end of a file, **Save as…**, to select another folder
or filename in the native save dialog. Cancelling does not download or write the attachment. Choose a new
filename: this action also never replaces an existing file, even if the native
dialog offers replacement. If the destination exists, Ruston shows an error
and you can choose another name.

A saved attachment is confirmed at the foot of the list, with a button that
reveals it in the file manager; a save that fails marks its file and says why
under the files. Use **Attach…**
beside **Send** in the composer to add local files to an outgoing message, or
drop files on the window that shows the message being written. Dropping files
is not available on Wayland.
On Linux, **Show in folder** asks the file manager to select the saved file;
if the desktop does not support selection, it opens the containing folder.

Received attachments larger than 49 MiB cannot be opened.

When an incoming attachment carries a signature, Ruston verifies it before
saving the file. An invalid or malformed signature, or missing verification
keys, prevents the download and shows an error. You can retry if keys become
available later. If the sender's keys cannot be fetched, for example while
offline, Ruston reports that problem instead, and you can retry. Attachments
without a signature can still be saved; their contents have not been
authenticated by a signature. These checks also apply to CLI downloads and EML
exports.

A PGP/MIME message, as PGP users outside Proton send, carries its attachments
inside its encrypted body, where Proton cannot see them. Ruston lists them
with the message's other attachments; in the CLI their IDs are `mime-1`,
`mime-2` and so on, by their place in the message. They have no signature of
their own: the body's covers them. Ruston refuses to save one only when the
body's signature is invalid, and saves it otherwise, as it shows such a body:
unsigned, or unverified because the sender's keys are not available. A
forward sends them as attachments of its own, pictures shown in the body
among them. A body of more than a thousand parts shows as plain text, with
no attachments listed from inside it.

New local attachments are limited to 32 MiB per file and 128 MiB combined in
both the desktop and CLI. These are Ruston's safety limits; Proton may impose
additional limits. Files that become too large before upload are rejected too.
The desktop keeps your message open and displays the size error. Forwarded
attachments already stored on Proton do not count toward this local file limit.

## Writing

Select **Write** for a new message. When your account has more than one
address mail can go out from, **From**, above **To**, chooses the one the
message goes out from; an address disabled in Proton is not offered. A new
message starts with the first in Proton's order, as Proton's web client
does. Recipient fields accept multiple addresses
separated by commas or semicolons. Invalid addresses stop the whole send instead
of being silently skipped. Domains are written in ASCII: unaccented letters,
digits, and hyphens. Type an international domain, including one with accents,
in its `xn--` form. Letters from another script that only look Latin, as in a
fake `paypal.com`, are refused. When a domain's script is the only problem, the
composer says how to send it anyway.

To end what you write with the same text every time, choose a **Signature**
under Settings › Writing: **None**, the default, adds nothing; **Ruston Mail's**
adds the text you type in the box there; **Proton's** adds the signature each
address has in Proton's settings, the one of the address the message goes out
from, as text: its formatting and pictures are left out, and links show their
address after their words. You change Proton's on the web; Settings shows each
address's as it will be added. Choosing Proton's leaves your own text unused,
kept for when you choose it again. New messages, replies and forwards then open
with the signature below a blank line, and what you write goes above it; change
or delete it in a message before sending, and it stays as it is in Settings.
Choosing another address in **From** changes Proton's to that address's, while
the message still ends with the one it had. A message left as it opened,
signature and all, closes without asking. Each account has its own choice.

To type international domains as they are written, turn on **Accept
international domain names** under Settings → Advanced. The composer then
sends each such domain in its ASCII `xn--` form and names both forms in a
warning, such as `münchen.de is sent as xn--mnchen-3ya.de`; a fake
`paypal.com` shows up there as `xn--pypal-4ve.com`. Email links that open the
composer still refuse these domains, whatever the setting says.

After you leave a recipient field, the composer shows how Proton will protect
the message: end-to-end encrypted for every recipient, or a warning that
names the addresses that will not get an end-to-end encrypted copy. That
includes a Proton address whose owner turned end-to-end encryption off, for
example because it forwards mail to another provider. Addresses
are looked up once per draft and only after the field loses focus. If a lookup
fails, the warning names that address too and claims nothing about it. Only
the first 100 recipients are looked up, one request each; the warning counts
any more as not checked, as the terminal interface's question before sending
does. A reply
opens with its recipients filled in and looks them up at once, so their notice
shows as it opens; the recipients an email link fills in wait until you leave
one of their fields, since the link comes from outside. Turn off **Check
recipient encryption while writing** under Settings → Advanced to ask Proton
nothing until you send; the notice is not shown then.

**More options**, under the recipients, also holds two choices for how the
message goes; folded again, the composer says in a line each which are set.
**Message password** protects the copy of every recipient without end-to-end
encryption: instead of the message, they get a link that opens it with the
password, which you tell them some other way. The recipients' notice then names
who opens it with the password, and nobody gets a copy Proton could read.
**Password hint**, shown once a password is typed, is shown to whoever opens
that link and is not encrypted, so write nothing in it that gives the password
away. The
password is typed hidden, with a button to show it, and keeps no undo history.
**Expiration** makes the message delete itself an hour, a day, three days or
seven days after it is sent. Proton removes it from Proton mailboxes and from
copies opened with the message password; a copy that reaches another provider
stays there, and the composer names in red the recipients it will not expire
for. A new message, a reply and a forward all take both.

The composer opens in the reading pane by default, so folders and conversations
stay visible. Settings can open it in a separate window instead. The same choice
applies to new messages, replies, and forwards. One message is written at a
time: asking for another while one is open brings the open one forward and
says why. It opens with the cursor in
**To** for a new message or a forward, and in the message for a reply. While it
fills the reading pane, the list keys (`j`, `k`, the arrows and `Enter`) wait,
so they never open a conversation out of sight. A conversation clicked in the
list meanwhile shows in the reader, with the draft folded into a strip above it;
**Continue writing**, **New message** or **Reply** brings the draft back. While
the draft is folded, the list keys and `Esc` act on the conversation shown.
The composer scrolls vertically when its fields or attachments exceed the
available height, in either placement. Closing it with something written asks
first, in a dialog over its window: **Keep writing**, **Save draft** or
**Discard**. Once a message is sent, the composer closes and the foot of the
list says so; when a send fails, the reason shows right under **Send**.

**Save draft** keeps what you wrote in Proton's Drafts folder and closes the
composer, so the message can be finished later, here or in any Proton app.
Nothing is saved while you write: a message is in Drafts only once you save
it. A
draft needs no recipient, only something written and no half-typed address. A
reply or a forward is saved with the original quoted under it and, for a
forward, the original's files. A draft keeps no message password or
expiration: saving says so when either was set, and you set them again when
you send it. If Proton cannot be reached the reason shows under the buttons
and the message stays open; when the answer never came, check Drafts before
saving again.

With **Always save drafts when closing** turned on under Settings › Writing,
which it is not by default, closing a message you wrote without sending it
saves it in Drafts and closes, without the question. It still asks when a
half-typed address would be dropped, and when the message cannot be saved it
stays open and says why. **Discard** asks first, as before, and never saves.

To go on with a draft, open it in Drafts and choose **Edit draft**, which
stands where other mail has **Reply**, **Reply all** and **Forward**. The
composer opens with its recipients, subject, text and the address it was
written from, and lists its files under **Saved with the draft**. **Send**
sends that same draft, which leaves Drafts; **Save draft** writes your changes
over it; **Close** leaves it in Drafts, asking first when you changed
something: **Keep writing**, **Save changes** or **Discard changes**. Files
you attach now join the draft one at a time before it is saved or sent, so a
file that fails leaves the ones before it on the draft. **Remove** beside a
file under **Saved with the draft** takes it off the draft the next time the
draft is saved or sent, for good; until then Proton still holds it, and
**Discard changes** keeps it. **Discard changes** leaves the draft as it was
last saved: files that joined it since, before a save or a send that failed,
are taken off it again, and the foot of the list says so if they could not
be. A draft that has files cannot change the address it is sent from, since
they are encrypted to that one. Pictures set in the text of a draft written
elsewhere are listed among its files. A draft written with formatting in
another app shows as plain text:
left as it is, it is saved and sent with its formatting; once you change its
text, what you see is what goes, and the composer says so.

Closing the main window asks before discarding a written message, whether the
composer is in the reading pane or a separate window. Choose **Keep writing**
to cancel, **Save draft and close** to keep the message in Drafts and then
exit, or **Discard and close** to exit without it. Signing out and changing
account ask the same. If the message cannot be saved, the window stays open
and the composer says why. With **Always save drafts when closing** on, the
message is saved and the window closes without the question. Repeating the close
request does not
discard the draft. Closing is blocked while a message is being sent or saved,
or a native file dialog is open.
If changes you just made, such as moves or stars, are still on their way to
Proton, the window says so and closes once they arrive. **Close now** closes at
once and loses them, as closing again does; **Keep open** stays. Signing out
waits for them the same way, with **Sign out now** and **Stay signed in**. And
closing while signing out waits until this device has forgotten the session.
On macOS, **Quit Ruston Mail** in the application menu and `Cmd+Q` use the same
confirmation. Direct termination, including **Quit** from the Dock or system
shutdown, can bypass it; a message you did not save as a draft is lost, and
nothing you write is saved to disk.

On macOS, **File > New Message** (`Cmd+N`) uses the same composer and preserves
an existing draft. **Ruston Mail > Settings…** (`Cmd+,`) opens preferences;
both commands are available while signed in. The main window reserves space
for native window buttons according to their measured size and interface zoom.
**File > Close Window** (`Cmd+W`) closes the window in front with the same
confirmation as its close button; closing the main window quits. **Edit** has
Cut, Copy, Paste and Select All for text, as well as in native file dialogs,
along with the system's Emoji & Symbols and Dictation; Undo and Redo keep
working with `Cmd+Z` and `Shift+Cmd+Z`. **View** has **Hide Sidebar**
(`Ctrl+Cmd+S`), **Actual Size**
(`Cmd+0`), **Zoom In** (`Cmd++`) and **Zoom Out** (`Cmd+-`), which step the
interface scale from Settings, and **Enter Full Screen**. **Window > Minimize**
(`Cmd+M`), **Zoom** and the list of open windows work as in other Mac apps.

The reader also offers **Reply**, **Reply all**, and **Forward**: at the end of
the row over the conversation, for its newest message, and in a conversation of
several messages at the end of each open message too. A reply opens
addressed to the addresses the original message asks replies to go to (its
Reply-To), or to its sender; **Reply all** also copies in its other recipients,
except your own addresses. Replying to a message you sent continues with the
people you sent it to. These recipients are in the composer's **To** and **Cc**
fields, where you can add or remove anyone before sending, and the composer
warns when the message's Reply-To sends the reply somewhere other than its
sender. The subject
is written for you. Replies and forwards go out from the address the original
message reached, or from the first when mail can no longer go out from that
one, which **From** shows and can change.
The original's text is quoted under yours when it can be
opened, unless you untick **Quote the original under your text** in the
composer; a forward also carries the original's files, images in its body
included. The composer lists the attachments a forward sends, each with
**Remove** to leave it out; images in the body always go.

Messages can be sent as plain text or HTML. The editor remains plain text in
both modes: text that looks like an HTML tag is sent as text, not executed as
markup. Recipients outside Proton who receive PGP-encrypted mail through a
published key get an HTML message as plain text, since that kind of PGP mail
carries text only; links keep their address in angle brackets.

The desktop app does not schedule messages, ask for read receipts, or write
formatted text yet.

## Settings

Select **Settings** in the sidebar to show preferences in place of the
conversation list and reader. Settings comes in sections: **Reading**,
**Writing**, **Appearance**, **General**, **Advanced**, **Keyboard** and
**About**, one shown at a time. While Settings is open the
sidebar lists them where the folders were, each with its icon, under **Mail**,
which returns to the mailbox, as in Proton's web client; folded, the strip of
icons lists them instead, and a window narrow enough for one column shows them
as a row above the page. A change takes effect and is saved as you make it;
there is nothing to apply. Settings opens again to the section you left. Press
`Esc`, or choose **Mail** or **Back to mail**, to return.

The **About** section, the last, shows the app version, credits, and license.
Choose **Source code** to open the project's repository in your browser, or
**Third-party notices** to read the licenses of the software Ruston Mail
includes, which open in your system's app for text files. Only a packaged app
has that button: a build from source has no notices beside it.
Turn on **Check for updates** there to have Ruston Mail ask GitHub
as it starts and once a day whether a newer release is out; it is off by
default. A newer version is announced at the foot of the window and stays in
About, with a **Download** button that opens its release page in your browser.
Nothing is downloaded or installed for you. About also says when you have the
latest version, or when GitHub could not be asked. The
[privacy guide](PRIVACY.md#network-connections) lists what the check sends.
**Advanced**, before the keyboard shortcuts, holds choices most people can leave
alone.

Settings control:

- Whether opening mail marks it read.
- Whether all messages and quoted text start unfolded.
- Whether text the sender hid shows, in grey.
- Whether the sender's text styles count, or only its tags.
- Whether tables of data keep their columns.
- Whether the pictures a message carries within it are shown.
- Whether links require confirmation.
- Whether the composer opens in the reading pane or a new window.
- Which signature ends what you write, none by default: your own text, or
  each address's signature from Proton, for the account open (Writing).
- Plain-text or HTML sending.
- Whether closing a message you wrote saves it in Drafts without asking, which
  it does not by default (Writing).
- Whether the composer checks recipient encryption while you write (Advanced).
- Whether recipient fields accept international domain names (Advanced).
- Whether a search looks in this device's index when Proton cannot be reached
  (Advanced).
- On macOS and Windows, what draws the window: see [Graphics](#graphics)
  (Advanced).
- The senders Proton has no keys for, which Ruston Mail does not ask about
  again for ten minutes, with **Ask again** (Advanced).
- Whether mail left in Trash and Spam is deleted for good on its own, after a
  day, a week or a month, for the account open (General).
- The folder shown at startup.
- Dark or light appearance, or the system's, which a new install starts with.
- Interface scale.
- Text size, apart from the interface scale: from 90% to 150%, 100% by
  default. Rows and buttons grow or shrink with the text; icons, spacing and
  panes keep their size.
- How long notices at the foot of the window, such as **Message sent**, stay:
  from 3 to 10 seconds, 5 by default.
- Ruston's own typeface, which a new install starts with, or the system's
  interface font; Ruston's stays the fallback either way.
- A button to reset the window and pane sizes to their defaults immediately.
- Whether Ruston Mail asks GitHub for its latest release (About).
- On macOS, whether the Dock icon shows the unread inbox count; on Windows,
  whether the taskbar button does; on Linux, whether the dock icon does, on
  docks that show counts, such as Ubuntu's dock and KDE's task manager.
  Windows shows it only while badges are on in its taskbar settings (Settings
  › Personalization › Taskbar › Taskbar behaviors).

Window size and pane widths are remembered automatically. Use **Reset window and
pane sizes** under Settings → Appearance to restore the defaults.
Choose the **Theme**, System, Dark or Light, under Settings → Appearance. The
selection is saved for the next run. System follows the light or dark mode of
macOS or Windows as it changes, and on Linux the dark or light style chosen in
the desktop's settings, which the desktop portal tells. It keeps the last scheme
you chose, which shows where the desktop prefers neither or has no portal, and
which an older version of Ruston opens with. The sign-in screen also has a
theme button in its header, which switches to the other scheme from the one on
screen, and a control beside each password field to show or hide what you
type.

**Use system interface font** under Settings → Appearance changes no text size.
A new install starts with Ruston's own typeface, and with the System theme;
settings saved by an earlier version keep what they had. macOS
tries San Francisco, Windows Segoe UI, and Linux the configured Fontconfig
sans-serif family; unavailable fonts fall back to Ruston's.
Installed language fonts also provide missing characters in either mode. They
load in the background after the window opens, so text in other scripts can
show placeholder boxes for a moment at startup. What none of those has, emoji
included, comes from whichever font the system has for it, emoji in color.
Coverage depends on local fonts; there are no font downloads. This expands
glyph coverage but does not provide complete bidirectional/RTL text layout.

## Graphics

On Windows, Ruston Mail draws with DirectX 12 on the graphics processor that
uses the least power, or with Windows' software renderer where there is none,
as in many virtual machines. As it opens, DirectX 12 asks every graphics
processor what it can do, which can wake a second one for a moment; Ruston then
lets go of it. If DirectX 12 cannot draw the window, Ruston uses
OpenGL instead.

On macOS, Ruston Mail draws with Metal, on the graphics processor that uses
the least power on a Mac with two, and with OpenGL if Metal cannot draw the
window. Linux always draws with OpenGL.

On Windows and macOS, **Graphics** under Settings → Advanced changes this from
the next start on: **High performance** draws on the fastest graphics processor
instead, and **OpenGL** helps when a graphics driver draws the window wrongly.
If OpenGL cannot draw the window, Ruston goes back to DirectX 12 or Metal.

If the window is drawn too badly to reach Settings, start Ruston with
`RUSTON_RENDERER=opengl`, which uses OpenGL whatever Settings says. On Windows,
set it for your user in PowerShell and start Ruston again:

```powershell
[Environment]::SetEnvironmentVariable('RUSTON_RENDERER', 'opengl', 'User')
```

Pass `$null` instead of `'opengl'` to go back to what Settings says.

## Keyboard shortcuts

| Key | Action |
| --- | --- |
| `j` or `Down` | Open the next conversation |
| `k` or `Up` | Open the previous conversation |
| `Enter` | Open the selected conversation; search all mail from the search field |
| `Esc` | Close the open menu, or else the topmost view or prompt |
| `Cmd`/`Ctrl` + `R` | Refresh the folder |
| `/`, or `Cmd`/`Ctrl` + `F` | Focus the search field |
| `Cmd`/`Ctrl` + `,` | Open Settings on macOS; open or close Settings on Linux/Windows |
| `n`, or `Cmd`/`Ctrl` + `N` | Write a new message |
| `Cmd`/`Ctrl` + `Enter` | Send the message being written |
| `r` | Mark as read; once it is read, reply to the open conversation's newest message |
| `Shift` + `R`, `Shift` + `F` | Reply to all, or forward, the open conversation's newest message |
| `u` | Mark as unread |
| `*` | Add the star, or remove it when every conversation chosen has it |
| `i`, `a`, `s` | Move to Inbox, Archive or Spam |
| `Shift` + `Down` or `Up` | Choose the next or previous conversation too |
| `Cmd`/`Ctrl` + `A` | Choose every conversation listed, outside a text field |
| `t`, `Delete`, or `Cmd`/`Ctrl` + `Backspace` | Move to Trash |
| `Cmd`/`Ctrl` + `Z` | Undo a move, while the list still offers to |
| `Shift` + `U`, `Shift` + `A` | List the unread conversations alone, or all of them |
| `?` | Show these keys, in Settings |
| `F9` on Linux/Windows, `Ctrl` + `Cmd` + `S` on macOS | Fold the sidebar into a strip of icons, or unfold it |
| `Cmd`/`Ctrl` + `+` (or `=`), `-`, `0` | Zoom in, zoom out, or back to 100%, in the interface scale's steps |

The single keys are Proton Mail's own, and those that act on mail act on the
selected conversation or on all those chosen. Ruston Mail does not take Proton's
`g` keys for folders, `m`, `l`, `x` or its command panel, and `Cmd`/`Ctrl` +
`Backspace` moves to Trash here, where Proton deletes for good. To turn the
single keys off, untick **Single-key shortcuts** in **Settings** ›
**Keyboard**: then only the keys held with `Cmd`/`Ctrl`, the arrows, `Enter`,
`Delete` and `Escape` act.

Shortcuts do not run while a text field is using the same key, and the single
keys wait while a menu is open. After `Enter` in the search field, or in a
single-line field of the composer, the field keeps the keyboard, so what you
type next goes on in it; `Tab` or a click elsewhere gives the keys back. When `Tab` has
put focus on a button or a row, which shows a violet ring, the arrows move that
focus and `Enter` presses it; `j` and `k` still move through the list. On
Windows, `Ctrl` + `Alt` with a key runs no `Ctrl` shortcut, since Windows types
with it what `AltGr` types.

Screen readers cannot read the composer when it opens in a new window yet:
with one, keep **Settings** › **Writing** on **Reading pane**, the default.

On macOS, turning on **Reduce motion** (System Settings › Accessibility ›
Display), on Windows turning off **Animation effects** (Windows Settings ›
Accessibility › Visual effects), or on Linux turning animations off in the
desktop's accessibility settings, as GNOME's has, holds Ruston still too: no
fades or gliding scrolls, and loading placeholders and a waiting ring that do
not pulse.

Screen readers announce each conversation row with what it shows: whether it is
unread, who and what it is about, its date, its star, how many messages it has
and whether it has attachments, and whether it is the conversation open. Each
text field is announced by its name: the label above it when signing in and
in the composer, **Message** for the message itself and **Search mail** for the
search.

## Command line

`ruston-cli` works with the same account from a terminal. Releases carry it
inside the app:

- **macOS:** at `Ruston Mail.app/Contents/MacOS/ruston-cli`. To run it as
  `ruston-cli`, link it into a folder on your `PATH`, such as `/usr/local/bin`,
  which the first line creates where nothing has yet:

  ```sh
  sudo mkdir -p /usr/local/bin
  sudo ln -sf "/Applications/Ruston Mail.app/Contents/MacOS/ruston-cli" /usr/local/bin/ruston-cli
  ```

- **Linux:** pass `--cli` as the AppImage's first argument, or start the
  AppImage through a link named `ruston-cli`.
- **Windows:** `ruston-cli.exe` sits beside `ruston.exe`, in
  `%LOCALAPPDATA%\Programs\Ruston Mail` after installing. Select *Add
  ruston-cli to the PATH* in the installer to run it as `ruston-cli` from any
  terminal; with the portable ZIP, run it from its folder or add the folder to
  your `PATH`.

From source, run `cargo run -p ruston-cli -- --help`. `ruston-cli --help` lists
every command, and `ruston-cli <command> --help` its options.

Ctrl+C stops a command, or the terminal interface while it is still signing
in or opening the session. When it comes while the session is renewing its
sign-in tokens, the program first lets the new ones be saved, so you stay
signed in, and says so if that takes a moment; a second Ctrl+C stops it at
once.

### Signing in from the terminal

`ruston-cli login` signs in. The desktop and the command line share that
session, so signing in to either is enough for both; another account takes a
profile of its own (see [Several accounts](#several-accounts)). `login` asks
for your username and password, and for a TOTP code or a separate mailbox
password when the account needs them, without showing what you type. In
scripts, give them as `PROTON_USER`, `PROTON_PASSWORD`, `PROTON_TOTP` and
`PROTON_MAILBOX_PASSWORD` rather than as options, which other programs can
read.

Proton sometimes asks a sign-in to pass a CAPTCHA first. The default, and the
recommended way, opens Proton's verification page in a Chrome, Chromium,
Brave or Edge window of its own, with a throwaway profile removed afterwards,
or in your default browser when none of them is installed: solve the CAPTCHA
there, then press Enter in the terminal. `ruston-cli tui` signs in the same
way when no session is saved.

Other options, for when the default does not suit:

- `--captcha-token TOKEN`, or `PROTON_HV_TOKEN`: a CAPTCHA token solved
  beforehand, sent as it is, with no browser.
- `--captcha-manual`: the way earlier versions used by default. The API's own
  captcha page opens in your browser, and its token comes back to the
  terminal through a snippet pasted into the browser console or a bookmarklet
  saved once, as the terminal explains. Use it only if the default does not
  work.
- `--client web`, `ios` or `android` signs in as that official Proton app,
  and `--app-version` or `--user-agent` set one of its headers instead.
  `--api-url` signs in to another API address: https, or http to this machine
  for a local test server.

### Terminal interface

`ruston-cli tui`, or `ruston-cli` with no command in a terminal, opens a
terminal interface with folders, conversations and a reader, whose keys are
Proton Mail's wherever Proton has one; `?` lists them, in two columns where
the terminal is wide enough, and `j` and `k` scroll the list where it does not
all fit. With no session saved,
it signs in first, as `ruston-cli login` does, and `--demo` opens the
fictional mailbox, which keeps the changes you make until the interface
closes. Away from a terminal, as in a script, `ruston-cli` with no command
still prints the help and ends with status 2. It keeps your terminal's colors
and draws its accent, on the pane in use, its questions, the keys it names and
the labels in the list, in Ruston Mail's violet: exactly in terminals that say they show any color
(`COLORTERM=truecolor`) and on Windows, the nearest violet of the 256-color
palette in others, and the terminal's magenta where it has only the basic
colors. `NO_COLOR` turns colors off.

It lists the folders and labels with how many of their conversations are
unread, a folder's conversations, newest first, each marked unread (•),
starred (★) or with attachments (+), and the conversation you open, with the
labels it bears under its subject, then each message's headers, its
signature's verdict and its body as
`conversations read` shows it. The list's bottom edge names those marks. A
row also names, in brackets after its subject, the labels its conversation
bears, but the label listed: when the row lacks room for both, the subject
gives up to a third of its room to them, and +2 says two more did not fit.
Where the list is narrow, as beside the other panes in a terminal under 155
columns wide, a row's day leaves out its year, which the reader shows, and
its sender takes a quarter of the row, cut short with …, so the subject
keeps room. The
selected row shows inverted in the pane that has the keys and underlined in
the others, since bold marks an unread conversation. The list holds 50
conversations at first and loads 50 more each time you move down past its last. `g` followed by a letter
goes to a folder, as in Proton: `i` the Inbox, `a` Archive, `e` Sent, `*`
Starred, `d` Drafts, `t` Trash, `s` Spam and `m` All mail. A quoted passage of
three lines or more, such as the message a reply answers, folds into one line
unless the whole message is quoted; `z` shows or hides them, keeping the line
at the top of the reader where it is, and says so when the open conversation
has none to fold. As on the desktop, a message you have
read folds into one line, unless it is the newest: when it came, who sent it,
with the address beside the name, its signature's verdict and its first
words. The newest message and those not read yet stay open, and `e` shows
them all, or folds them again. Enter, in the reader, folds the message at its
top, or opens it; both keys keep that message at the top. A conversation opens at its first
message not read yet, or else at its newest, as on the desktop, unless that
message starts in the top third of the reader already. Quoted lines show dimmed, so one too
long for the pane stays apart from new text on every row it wraps to. Links
show as text with the address they open; `b` lists those of the open conversation, and
one opens in your browser only once you answer `y` to the address it shows.
Each message lists its attachments under its headers, the parts of its body,
such as a picture placed within its text, last, as *In the message*; `v` lists
those of the open conversation: Enter saves one, checking its signature as
`ruston-cli attachments download` does, into your Downloads folder, or the
current folder when there is none, never over a file already there. Opening an
unread conversation marks it read once it shows, as the desktop does, unless
you start it with `ruston-cli tui --keep-unread`.

The mouse works too. A click on a folder or a conversation selects it, and a
click on the one selected in the pane that has the keys opens it; a click on a
message folded into a line opens it, and a click anywhere in a pane gives it
the keys. The wheel scrolls the list or the reader under it, leaving the keys
and the list's selection where they are, or the keys while `?` shows them.
The mouse does nothing while you write a message, while a question waits for
an answer or while the command line is open. As the interface takes the
mouse, your terminal selects text only with a key held as you drag: Shift in
most terminals, Windows Terminal included, Option in iTerm2, and Fn in
macOS's Terminal.

`*` stars or unstars the conversation selected in the list, or the one the
reader shows, `u` marks it unread and `r`, in the list, read, `a` archives it,
`s` moves it to Spam, `i` to the Inbox, and `t` or Delete to Trash; then the
list and the counts load again, and a conversation the reader shows that left
the folder listed is put away. `l` starts `:label`, which puts one of your
labels on it, `L` (Shift+L) starts `:unlabel`, which takes one off, with Tab
offering only its labels, and `m` starts `:move`. After a move out of the
folder listed, `Z` (Shift+Z) or `:undo` takes the conversations moved back
to it, as the desktop's Undo does, while the status bar offers `Z`: until
another change is made, or another folder or a search is listed. Under a
label, Starred, All mail or a search's results, where the folder each
conversation came from is not known, no move is taken back. Space or `x` marks the selected
conversation and moves down, and Ctrl+A marks them all: with some marked, an
action from the list acts on all of them, and Esc takes the marks away. While
a list loads, the rows shown before it take no marks and no actions. In
Trash or Spam, Ctrl+Backspace or `:delete` deletes the conversation forever,
and `:empty` everything in the folder, only once you answer `y` to the
question that names it; any other key keeps the mail. Text you paste goes
where keys type, on the command line or in a message, and never answers a
question or acts as a key from the list. A terminal that marks pastes sends
them whole; one that does not, such as Windows' console, sends a key for each
character, so three or more keys that come at once, not all the same, count
as pasted. Where you type, the keys that edit or move among them, as on a slow
connection, still do so in their place.

`:` or Ctrl+K opens a command line at the foot; Tab completes a command or a
name, Up and Down bring back the lines run before, Enter runs it and Esc
closes it. `/` or Ctrl+F starts one at `:search`, which looks for words in all
of your mail and lists what it finds; Esc in that list goes back to the folder
listed before. Filters beside the words narrow it, as the options of
`messages search` do: `from:` and `to:` to mail from or to an address,
`after:` and `before:` to the days from and up to one written YYYY-MM-DD, in
UTC, and `in:` to a folder or label, named as `messages search --folder`
names it: by its name or its path, such as `Taxes/2024`, by its ID, or `all`
for all mail. Tab completes its name, and a name several folders or labels
share is refused, naming their paths. A value with spaces goes between
double quotes, and a range that ends before it starts is refused, as in
`messages search`; for example, `:search budget from:alex after:2026-01-01
in:"Bank statements"`. `?` names the filters
under the keys. `:local` looks instead in the local index that
`ruston-cli index` builds, without a connection; opening what it finds still
needs one. It takes the same filters, which narrow all the index finds for
the words by each message's sender, recipients, day, and folders and labels;
the index finds mail by its words, so filters alone are refused.

`n` or Ctrl+N, as in Proton Mail, or `:compose` writes a new message, which
takes the whole screen. In the reader, `r` replies to the conversation's last
message, `R` (Shift+R) replies to everyone it went to, and `F` (Shift+F)
forwards it with its files, as in Proton; `:reply`, `:replyall` and
`:forward` do the same. A reply opens addressed as Proton would address it,
which you can change, and says when the message asked for replies to go to
someone other than its sender. Proton writes an answer's subject, and the
original goes under your text unless Ctrl+Q leaves it out. A message goes
from your primary address, or an answer from the one the original reached
while mail can still go out from it; From shows which.
Ctrl+A, for Proton's Ctrl+Shift+A, which many terminals
cannot tell from it, lists the files the message carries: type the path of
one, Tab completes it as a shell does, `~` being your home folder, and Enter
attaches it, once it is a file that can be read, of at most 32 MiB, with all
the files together at most 128 MiB. Up and Down choose a file listed, and
Delete takes it away, or leaves one of a forwarded message's files out.
To, Cc and Bcc take addresses separated by commas or semicolons; a domain in
another script is refused unless you type it in its `xn--` form, as the
desktop does unless told otherwise. Tab and Shift+Tab move between the fields
and the text under them, and Up and Down do too; Enter starts a new line in
the text, and in a field moves to the next one. Ctrl+Enter sends it, as in
Proton, or Ctrl+S, for terminals that send Ctrl+Enter as Enter, such as WSL in
Windows Terminal. First a question names who gets it and how Proton will
protect it for each of them, and only `y` sends it. When Proton may have
taken it without confirming so, the message stays open and says to check Sent
before sending it again. On Linux and macOS, what you paste comes whole: its
lines stay lines in the text, and in To, Cc, Bcc or Subject they are joined,
addresses by commas. A message goes as plain text.

Esc or Ctrl+C closes the message, at once when nothing was written. Otherwise
a question offers to keep it: `s` saves it in Proton's Drafts folder and
closes it, so you can finish it later, here or in any Proton app; `d` discards
it; any other key goes back to it. Nothing is saved on its own, and nothing
you write is kept on disk: a message is in Drafts only once you save it. A
draft needs nobody to go to yet, only addresses that read as addresses. A
reply or a forward is saved as it would be sent, with Proton's subject, the
original quoted under your text unless left out, and a forward's files. When
it cannot be saved, the message stays open and says why; when Proton did not
answer in time, check Drafts before saving it again, since it may be there.

To go on writing a draft, press Enter on it in Drafts (`g` then `d`), or, with
a conversation that holds one open in the reader, `E` (Shift+E) or `:edit`:
the draft at the reader's top, or else the conversation's newest, which the
reader marks with a *Draft* line under its headers. It opens with its
recipients, its subject, its text and the address it was written from, as a
message of its own: what it answers and the original it quotes are already in
it, so Ctrl+Q does nothing there, and Proton still threads it when it goes.
Ctrl+Enter or Ctrl+S sends that same draft, which leaves Drafts, or stays
there when it does not go. Esc or Ctrl+C closes it at once when you changed
nothing, and else asks: `s` writes your changes over it, `d` discards them and
leaves the draft in Drafts as Proton has it: as it was, unless a save or a send
that failed had already written your changes, which the status bar then says may
have happened. The files saved with a draft are listed
with their sizes: Delete on one marks it to be removed, and Delete again keeps
it. Nothing is removed until you save or send: then the files marked leave the
draft for good, one at a time, and those you attach now join it one at a time,
so after a failure none is removed or uploaded twice. Discarding the changes
leaves the files marked on the draft, and takes off it again the files it took
before a save or a send that failed; a file already removed stays removed, and
the status bar says so.
A draft written with formatting, as Proton's own apps write them, shows
as plain text under a line that says so: left as it is, it is saved and sent
with its formatting; once you change its text, what you see is what goes,
without the formatting. After a message is saved or sent, the folders and the
list load again. The demo keeps what it sends in its Sent and what it saves in
its Drafts until the interface closes.

| Key | Action |
| --- | --- |
| Tab, Shift+Tab | Next or previous pane |
| `j`, `k`, Up, Down | Move, or scroll the reader |
| Enter, Right | Open the folder or conversation; in Drafts, open the draft to go on writing it |
| Enter, in the reader | Fold the message at its top, or open it |
| Left | Go back a pane |
| Click | Select a folder or conversation, open the one selected, or open a folded message |
| Mouse wheel | Scroll the list or the reader under it, or the keys |
| PageUp, PageDown | Scroll the reader a page |
| Home, End, Ctrl+Up, Ctrl+Down | Go to the top or the bottom |
| `g`, then `i`, `a`, `e`, `*`, `d`, `t`, `s` or `m` | Go to the Inbox, Archive, Sent, Starred, Drafts, Trash, Spam or All mail |
| `z` | Show or hide quoted text |
| `e` | Show the messages already read, or fold them again |
| `b` | List the open conversation's links, to open one |
| `v` | List the open conversation's attachments, to save one |
| `*` | Star or unstar the conversation |
| `r`, `u` | Mark it read, from the list, or unread |
| `a` | Archive it |
| `s`, `i` | Move it to Spam, or to the Inbox |
| `t`, Delete | Move it to Trash |
| `Z` | Take the last move back, while the status bar offers it |
| Ctrl+Backspace | Delete it forever, in Trash or Spam, once you answer `y` |
| `l`, `L`, `m` | Label it, remove a label, or move it to a folder |
| `n`, Ctrl+N | Write a new message |
| `r`, `R`, `F` | In the reader: reply, reply to all, or forward |
| `E` | Go on writing the draft of the open conversation |
| Space, `x` | Mark it, for an action on all marked |
| Ctrl+A | Mark them all, or none |
| `/`, Ctrl+F | Search all mail |
| `:`, Ctrl+K | Type a command |
| Ctrl+R | Refresh the folders and the list |
| `?` | Show or hide the keys |
| Esc | Close the keys, clear the marks, or go back a pane |
| `q`, Ctrl+C | Quit |
| Ctrl+Z | Suspend to the shell, on Linux and macOS |

| While writing | Action |
| --- | --- |
| Tab, Shift+Tab | Next or previous field |
| Up, Down | Move a row, or to the field above or below |
| Enter | Start a new line in the text, or go to the next field |
| Ctrl+Enter, Ctrl+S | Send it, once you answer `y` |
| Ctrl+Q | In an answer, leave the original out, or put it back |
| Ctrl+A | List the files it carries, to attach one or take one away |
| Esc, Ctrl+C | Close it; when something is written, `s` then saves it in Drafts, `d` discards it, and any other key goes back to it |

| Command | Action |
| --- | --- |
| `:folder NAME` | Open the folder or label with that name |
| `:move FOLDER` | Move the conversation to a folder of yours, or to Inbox, Archive, Spam or Trash |
| `:star`, `:unstar` | Star the conversation, or take its star away |
| `:read`, `:unread` | Mark it read or unread |
| `:archive`, `:trash` | Archive it, or move it to Trash |
| `:spam`, `:notspam` | Move it to Spam, or out of Spam to the Inbox |
| `:undo` | Take the last move back |
| `:label LABEL`, `:unlabel LABEL` | Put one of your labels on it, or take it off |
| `:compose` | Write a new message |
| `:reply`, `:replyall`, `:forward` | Reply to the open conversation, reply to all, or forward it |
| `:edit` | Go on writing the draft of the open conversation |
| `:delete` | Delete it forever, in Trash or Spam, once you answer `y` |
| `:empty` | Delete everything in Trash or Spam forever, once you answer `y` |
| `:search WORDS` | Search all mail for the words, narrowed by `from:`, `to:`, `after:`, `before:` or `in:` beside them |
| `:local WORDS` | Search the local index for the words, offline, narrowed by the same filters |
| `:refresh` | Refresh the folders and the list, or the search |
| `:attachments` | List the conversation's attachments, to save one |
| `:help` | Show the keys |
| `:q`, `:quit` | Quit |

The CLI shares the desktop session by default. Use `--profile NAME` when you
want a separate login; an existing CLI `default` session remains available with
`--profile default`. `NAME` must be a single path component without separators.

`messages reply` and `messages forward` quote the original under the body,
as the desktop does; `--no-quote` leaves it out, while a forward still carries
its attachments. `messages forward --leave-out ID` leaves out one of them, by
the ID `attachments list` shows; repeat it for more.

When sending from a terminal, the CLI asks before treating a body that looks
like HTML as HTML. For scripts, pass `--html` explicitly. Recipients reached
through a published PGP key get an HTML body as plain text.

The options that shape a sign-in, described in
[Signing in from the terminal](#signing-in-from-the-terminal), belong to
`login` alone: `ruston-cli login --help` lists them, and another command
refuses them. `messages send --eo-password` without a value asks twice,
without showing what you type, for the password that protects the message.
`messages send --send-at` reports the message as scheduled, with the time
Proton sends it, since it has not left yet; its JSON carries that time as
`scheduled_at`.

`drafts save` and `drafts edit` upload `--attach` files to the draft. If one
cannot be uploaded, `drafts save` deletes the draft it made, while `drafts
edit` keeps the files attached before it. An edited draft stays written from
its own address unless `--from` names another; one with attachments keeps its
address, since they are encrypted to it. A draft keeps no delivery time,
expiration, or message password: `--send-at`, `--expires`, and
`--eo-password` are options of `messages send`.

Options that take a folder, such as `--folder` and `--dest`, and the label of
`messages label`, accept a system folder (`inbox`, `sent`, `archive`, `all`…),
or one of your folders or labels by its name or path (`Taxes/2024`), ignoring
case, or by its ID. A name two folders share is refused; give its path. Reading
the local cache with `messages list --cached` works offline, so it takes only
system folders and IDs.

`local-labels` works on the labels kept on this device alone, the ones the
desktop app lists under **On this device**: `list`, `create --name NAME`,
`update LABEL` with `--name` or `--color`, `delete LABEL…`, `add LABEL ID…`
and `rm LABEL ID…` to give a label to conversations or take it off, and
`show LABEL` to list the conversations that carry it. A label is named by its
name, ignoring case, or by its ID, and a conversation by its ID, as
`conversations list` prints it. The labels are the signed-in account's, so
the profile must be signed in. Proton is told nothing of them: only `show`
and `add` ask it for anything, the conversations by their IDs. `add` refuses
an ID that is no conversation's, and then labels none.

Output can be piped into tools that stop reading early, such as `head`: the
CLI then ends quietly with exit status 0. A script can tell a refused or
missing session, exit status 6, which signing in again fixes, from a mistake in
the command, exit status 2; `--help` lists them all. With `--json`, a command
that acts on messages, conversations, drafts, labels or filters reports
`{"status": "ok", "action": …, "count": …, "ids": […]}`, where `action` is the
command's own name, such as `move`, `delete` or `enable`. Lists come as an
object too, the list under its name (`{"labels": […]}`, `{"counts": […]}`), and
the demo's JSON adds `"demo": true`. `watch --json` writes an object for each
round, with the fields `sync --json` reports, as the round ends.

Each CLI HTTP attempt has a 60-second deadline; attachment transfers have 180
seconds. Commands with multiple requests can take longer, and so can a request
Proton answers busy: it is tried again up to three times, each after the wait
Proton asks for, up to 30 seconds.
A timed-out final send is reported as unconfirmed with its draft ID. Check Sent
before retrying, since Proton may have accepted the message.

The CLI's `export --out DIRECTORY` saves reconstructed `.eml` messages with
their decrypted attachments. These files are plaintext on disk. Existing files
are never replaced: running the same export again into the same directory
resumes it, skipping the messages already there, so use an empty directory to
start over. A message that cannot be decrypted, or whose attachments cannot or
fail their signature check, or for which Proton refuses a request, as it does
for a sender's address it no longer has, is skipped and listed, the rest are
still exported, and the command
then exits with an error. A network or session failure, or Proton being busy,
stops the export; run it again to continue. Mail that arrives, or is deleted or moved, while it runs does not
make it count a message twice toward `--max` or pass over one that was in
the folder all along. Each file keeps the headers a mail program needs to place it in its
conversation (Message-ID, In-Reply-To and References) and a Reply-To that
names someone besides the sender. The export does not preserve the original
wire message or every original header; see [Privacy and local data](PRIVACY.md)
for details.

`index` builds an optional local search index for `search`. It stores
decrypted message bodies in a SQLite database that Ruston Mail does not
encrypt: the text of each body, without the addresses an HTML body's links
lead to, and the names and addresses of the sender and recipients, copies
included. A network, session, or rate-limit failure stops `index` with an
error and keeps what was already indexed; run it again to continue. Running it
again downloads only the bodies it does not hold yet, drafts, which can
change, and bodies that earlier versions indexed as HTML; the count it prints
includes the messages already indexed.

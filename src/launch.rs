//! Per-user desktop activation. Only bounded, authenticated mailto requests
//! cross the connection between launches, a socket in the private activation
//! directory on Unix and loopback TCP on Windows; message contents never reach
//! the filesystem.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(test)]
mod tests;

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::mailto::{MAX_PENDING, MAX_URL_BYTES, Request};

/// How long one connect, read or write of the exchange may take, and how
/// long the instance listens to a launch once it has connected.
const IO_TIMEOUT: Duration = Duration::from_secs(1);
/// How long a launch that finds neither the lock free nor an instance to
/// connect to keeps trying both.
const TAKEOVER_DEADLINE: Duration = Duration::from_secs(3);
/// The wait between two of those tries.
const RETRY_PAUSE: Duration = Duration::from_millis(25);
/// How long a connection may take to authenticate. Any local user can connect
/// to a loopback port and the worker serves one connection at a time, so idle
/// connections must not use up a later launch's retries.
const HEADER_TIMEOUT: Duration = Duration::from_millis(200);
/// The socket a Unix instance listens on, inside the private activation
/// directory, so no other user can reach it.
#[cfg(unix)]
const SOCKET: &str = "socket";
/// What a launch sends first, then the instance's token, to which the
/// instance answers [`ACCEPTED`]. After that, for each link: its length as a
/// big-endian `u32`, the link, and one byte back, [`ACCEPTED`] or
/// [`REFUSED`]. Versions installed side by side talk to each other, so none
/// of this can change.
const MAGIC: &[u8; 4] = b"RM01";
/// The length of the secret a launch reads from the endpoint record and must
/// show to be heard.
const TOKEN_LEN: usize = 32;
type Token = [u8; TOKEN_LEN];
/// The byte that says a handshake or a link was taken.
const ACCEPTED: u8 = 1;
/// The byte that says a link was not taken; the connection ends there.
const REFUSED: u8 = 0;
/// Forwarded in place of a mailto link over the size limit, which the
/// receiving process would drop without an answer. Every version refuses to
/// open a lone `%`, so the window still says the link was not opened.
const OVERSIZED_LINK: &str = "mailto:%";

pub enum Start {
    Forwarded,
    Primary(Instance),
}

/// Startup arguments retain their original URI only for forwarding to another
/// process. Within this process, the parsed request is carried directly; a
/// mailto link this version cannot open has none.
pub struct Argument {
    url: String,
    request: Option<Request>,
}

#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum Event {
    Activate,
    Mailto(Request),
    Rejected,
}

#[derive(Clone)]
struct Sender {
    events: mpsc::SyncSender<Event>,
    context: Arc<Mutex<Option<egui::Context>>>,
    overflow: Arc<AtomicBool>,
}

impl Sender {
    fn send(&self, event: Event) -> bool {
        let accepted = self.events.try_send(event).is_ok();
        if !accepted {
            self.overflow.store(true, Ordering::Relaxed);
        }
        if let Some(context) = self.context.lock().ok().and_then(|context| context.clone()) {
            context.request_repaint();
        }
        accepted
    }
}

pub struct Instance {
    // The OS releases this lock after a crash. Never unlink the lock file:
    // another process could otherwise lock a different inode at the same path.
    _lock: File,
    endpoint: PathBuf,
    /// Wakes the worker's blocking accept, and removes the socket file after.
    waker: Waker,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    receiver: mpsc::Receiver<Event>,
    sender: Sender,
    #[cfg(target_os = "macos")]
    _urls: Option<macos::UrlEvents>,
}

impl Instance {
    pub fn start(demo: bool, urls: Vec<Argument>) -> io::Result<Start> {
        let directories =
            directories::ProjectDirs::from("", "", "Ruston Mail").ok_or_else(|| {
                io::Error::other("could not find the desktop configuration directory")
            })?;
        // Windows roams the configuration directory with the user's profile,
        // sometimes to a network share, where another computer would find the
        // lock held. The lock and endpoint belong to this computer.
        #[cfg(target_os = "windows")]
        let base = directories.data_local_dir();
        #[cfg(not(target_os = "windows"))]
        let base = directories.config_dir();
        // A demo process must never forward an email link to a real account.
        let folder = base.join(if demo {
            "activation-demo"
        } else {
            "activation"
        });
        let start = Self::start_at(&folder, urls)?;
        #[cfg(target_os = "macos")]
        let start = match start {
            Start::Primary(mut instance) => {
                instance._urls = Some(macos::UrlEvents::install(instance.sender.clone())?);
                Start::Primary(instance)
            }
            other => other,
        };
        Ok(start)
    }

    fn start_at(folder: &Path, urls: Vec<Argument>) -> io::Result<Start> {
        if urls.len() > MAX_PENDING {
            return Err(too_many_links());
        }
        private_directory(folder)?;
        let endpoint = folder.join("endpoint");
        let lock = match find_primary(folder, &endpoint)? {
            Found::Lock(lock) => lock,
            Found::Primary(stream) => {
                forward_to_primary(stream, urls)?;
                return Ok(Start::Forwarded);
            }
        };
        let Listening {
            acceptor,
            port,
            waker,
        } = listen(folder)?;
        let mut token: Token = [0; TOKEN_LEN];
        getrandom::fill(&mut token).map_err(|error| io::Error::other(error.to_string()))?;
        let (events, receiver) = mpsc::sync_channel(MAX_PENDING);
        let sender = Sender {
            events,
            context: Arc::new(Mutex::new(None)),
            overflow: Arc::new(AtomicBool::new(false)),
        };
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let worker_sender = sender.clone();
        let worker = thread::Builder::new()
            .name("ruston-activation".into())
            .spawn(move || {
                loop {
                    let connection = acceptor.accept_channel();
                    if worker_stop.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Ok(mut stream) = connection {
                        let _ = receive(stream.as_mut(), &token, &worker_sender);
                    }
                }
            })?;
        let instance = Self {
            _lock: lock,
            endpoint,
            waker,
            stop,
            worker: Some(worker),
            receiver,
            sender,
            #[cfg(target_os = "macos")]
            _urls: None,
        };
        // Seed startup links before making the endpoint available to secondaries.
        for argument in urls {
            instance
                .sender
                .send(argument.request.map_or(Event::Rejected, Event::Mailto));
        }
        let record = EndpointRecord {
            port,
            token,
            process: std::process::id(),
        };
        // The window opens without a record too; later launches just cannot
        // hand it their links. Desktop logging is off by default, so say so on
        // standard error.
        if let Err(error) = record.publish(&instance.endpoint) {
            eprintln!("Ruston Mail: later launches cannot pass links to this window: {error}");
        }
        Ok(Start::Primary(instance))
    }

    pub fn attach(&self, context: &egui::Context) {
        if let Ok(mut current) = self.sender.context.lock() {
            *current = Some(context.clone());
        }
    }

    pub fn drain(&self) -> Vec<Event> {
        let mut events: Vec<_> = self.receiver.try_iter().take(MAX_PENDING).collect();
        if self.sender.overflow.swap(false, Ordering::Relaxed) {
            events.push(Event::Rejected);
        }
        events
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Wake blocking accept without leaving a polling thread behind. A
        // listener nothing reaches, its socket removed meanwhile, leaves the
        // worker waiting: it ends with the process, which waiting for it
        // would keep from ending.
        if self.waker.wake()
            && let Some(worker) = self.worker.take()
        {
            let _ = worker.join();
        }
        let _ = fs::remove_file(&self.endpoint);
        self.waker.remove_socket();
    }
}

/// One end of a connection between two launches.
trait Channel: Read + Write + Send {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
}

impl Channel for TcpStream {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_read_timeout(self, timeout)
    }

    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_write_timeout(self, timeout)
    }
}

#[cfg(unix)]
impl Channel for UnixStream {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        UnixStream::set_read_timeout(self, timeout)
    }

    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        UnixStream::set_write_timeout(self, timeout)
    }
}

/// What the worker accepts later launches' connections from.
trait Acceptor: Send {
    fn accept_channel(&self) -> io::Result<Box<dyn Channel>>;
}

impl Acceptor for TcpListener {
    fn accept_channel(&self) -> io::Result<Box<dyn Channel>> {
        Ok(Box::new(self.accept()?.0))
    }
}

#[cfg(unix)]
impl Acceptor for UnixListener {
    fn accept_channel(&self) -> io::Result<Box<dyn Channel>> {
        Ok(Box::new(self.accept()?.0))
    }
}

/// Where an instance listens: what accepts connections, the port its
/// endpoint record publishes (0 for the socket in the activation directory),
/// and what wakes the worker when the instance closes.
struct Listening {
    acceptor: Box<dyn Acceptor>,
    port: u16,
    waker: Waker,
}

/// Reaches the listener an instance's worker waits on, to wake it when the
/// instance closes, and knows what the listener leaves on disk.
struct Waker {
    /// Connects to the listener, saying whether it reached it.
    wake: Box<dyn Fn() -> bool + Send>,
    /// The socket file, removed once the worker has stopped.
    socket: Option<PathBuf>,
}

impl Waker {
    /// Wakes the worker, saying whether it reached the listener.
    fn wake(&self) -> bool {
        (self.wake)()
    }

    fn remove_socket(&self) {
        if let Some(path) = &self.socket {
            let _ = fs::remove_file(path);
        }
    }
}

/// Listens on a socket in `folder`, which only its owner can enter, so no
/// other user can reach it. A path longer than the system allows for a
/// socket, as a long home folder can make one on macOS, listens on loopback
/// TCP instead.
#[cfg(unix)]
fn listen(folder: &Path) -> io::Result<Listening> {
    use std::os::unix::fs::PermissionsExt;

    let path = folder.join(SOCKET);
    // A crashed instance's socket; this launch holds the lock now.
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let listener = match UnixListener::bind(&path) {
        Ok(listener) => listener,
        Err(error) if error.kind() == io::ErrorKind::InvalidInput => return listen_tcp(),
        Err(error) => return Err(error),
    };
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    let wake = path.clone();
    Ok(Listening {
        acceptor: Box::new(listener),
        port: 0,
        waker: Waker {
            wake: Box::new(move || UnixStream::connect(&wake).is_ok()),
            socket: Some(path),
        },
    })
}

/// Windows has no socket in a private directory to listen on: loopback TCP,
/// whose port any local user can reach, guarded by the token.
#[cfg(not(unix))]
fn listen(_folder: &Path) -> io::Result<Listening> {
    listen_tcp()
}

fn listen_tcp() -> io::Result<Listening> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let address = listener.local_addr()?;
    Ok(Listening {
        acceptor: Box::new(listener),
        port: address.port(),
        waker: Waker {
            wake: Box::new(move || TcpStream::connect_timeout(&address, IO_TIMEOUT).is_ok()),
            socket: None,
        },
    })
}

/// Opens a connection to the instance `record` describes: its socket in
/// `folder` when it publishes no port.
#[cfg(unix)]
fn open_channel(folder: &Path, record: &EndpointRecord) -> io::Result<Box<dyn Channel>> {
    if record.port == 0 {
        Ok(Box::new(UnixStream::connect(folder.join(SOCKET))?))
    } else {
        open_tcp(record.port)
    }
}

#[cfg(not(unix))]
fn open_channel(_folder: &Path, record: &EndpointRecord) -> io::Result<Box<dyn Channel>> {
    open_tcp(record.port)
}

fn open_tcp(port: u16) -> io::Result<Box<dyn Channel>> {
    Ok(Box::new(TcpStream::connect_timeout(
        &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        IO_TIMEOUT,
    )?))
}

fn private_directory(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)?;
    if !fs::symlink_metadata(path)?.is_dir() {
        return Err(io::Error::other(
            "activation directory is not a regular directory",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn private_file(path: &Path, truncate: bool) -> io::Result<File> {
    if let Ok(metadata) = fs::symlink_metadata(path)
        && !metadata.is_file()
    {
        return Err(io::Error::other("activation file is not a regular file"));
    }
    let mut options = OpenOptions::new();
    options
        .read(true)
        .write(true)
        .create(true)
        .truncate(truncate);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

/// What a later launch reads to reach the running instance: the port, the
/// token and the process ID, big-endian. A port of 0 means the socket in the
/// activation directory.
struct EndpointRecord {
    port: u16,
    token: Token,
    /// Lets a later launch hand this process the foreground on Windows.
    process: u32,
}

impl EndpointRecord {
    const LEN: usize = 2 + TOKEN_LEN + 4;

    fn encode(&self) -> [u8; Self::LEN] {
        let mut bytes = [0_u8; Self::LEN];
        let (port, rest) = bytes.split_at_mut(size_of::<u16>());
        let (token, process) = rest.split_at_mut(self.token.len());
        port.copy_from_slice(&self.port.to_be_bytes());
        token.copy_from_slice(&self.token);
        process.copy_from_slice(&self.process.to_be_bytes());
        bytes
    }

    fn decode(bytes: [u8; Self::LEN]) -> Self {
        let [port_high, port_low, token @ .., p0, p1, p2, p3] = bytes;
        Self {
            port: u16::from_be_bytes([port_high, port_low]),
            token,
            process: u32::from_be_bytes([p0, p1, p2, p3]),
        }
    }

    /// Writes the record later launches read to reach this process. It lives
    /// only as long as the process and other processes read it from the page
    /// cache, so it is not flushed to disk: on macOS that would be a full
    /// device flush.
    fn publish(&self, endpoint: &Path) -> io::Result<()> {
        private_file(endpoint, true)?.write_all(&self.encode())
    }

    fn read(endpoint: &Path) -> io::Result<Self> {
        if !fs::symlink_metadata(endpoint)?.is_file() {
            return Err(io::Error::other(
                "activation endpoint is not a regular file",
            ));
        }
        let mut bytes = [0_u8; Self::LEN];
        File::open(endpoint)?.read_exact(&mut bytes)?;
        Ok(Self::decode(bytes))
    }
}

/// Takes the per-user instance lock, or returns `None` while another process
/// holds it.
fn claim(folder: &Path, endpoint: &Path) -> io::Result<Option<File>> {
    let lock = private_file(&folder.join("instance.lock"), false)?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(None),
        Err(TryLockError::Error(error)) => return Err(error),
    }
    // A stale record must not route a URL to a port reused after a crash.
    match fs::remove_file(endpoint) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    Ok(Some(lock))
}

/// What a launch found: the instance lock, now its own, or the running
/// instance to hand its links to.
enum Found {
    Lock(File),
    Primary(Box<dyn Channel>),
}

/// Takes the instance lock, or connects to the instance that holds it. That
/// instance may still be publishing its endpoint, or be closing, when its
/// lock comes free and this launch takes over. Only discovery and connect are
/// retried, never a request after bytes have been sent.
fn find_primary(folder: &Path, endpoint: &Path) -> io::Result<Found> {
    let deadline = Instant::now() + TAKEOVER_DEADLINE;
    loop {
        if let Some(lock) = claim(folder, endpoint)? {
            return Ok(Found::Lock(lock));
        }
        match connect(folder, endpoint) {
            Ok(stream) => return Ok(Found::Primary(stream)),
            Err(error) if Instant::now() >= deadline => return Err(error),
            Err(_) => thread::sleep(RETRY_PAUSE),
        }
    }
}

/// Hands this launch's links, or a plain activation, to the running instance.
fn forward_to_primary(mut stream: Box<dyn Channel>, urls: Vec<Argument>) -> io::Result<()> {
    let stream = stream.as_mut();
    if urls.is_empty() {
        return forward(stream, "");
    }
    for argument in urls {
        let url = if argument.url.len() > MAX_URL_BYTES {
            OVERSIZED_LINK
        } else {
            &argument.url
        };
        forward(stream, url)?;
    }
    Ok(())
}

fn connect(folder: &Path, endpoint: &Path) -> io::Result<Box<dyn Channel>> {
    let record = EndpointRecord::read(endpoint)?;
    let mut stream = open_channel(folder, &record)?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    stream.write_all(MAGIC)?;
    stream.write_all(&record.token)?;
    let mut acknowledgement = [0];
    stream.read_exact(&mut acknowledgement)?;
    if acknowledgement != [ACCEPTED] {
        return Err(io::Error::other("activation handshake failed"));
    }
    #[cfg(target_os = "windows")]
    {
        // SAFETY: this API accepts a process ID by value. The launching process
        // can grant its foreground rights to the authenticated existing instance;
        // Windows may still decline if it has no foreground rights itself.
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(record.process);
        }
    }
    Ok(stream)
}

fn forward(stream: &mut dyn Channel, url: &str) -> io::Result<()> {
    stream.write_all(&(url.len() as u32).to_be_bytes())?;
    stream.write_all(url.as_bytes())?;
    let mut response = [0];
    stream.read_exact(&mut response)?;
    if response == [ACCEPTED] {
        Ok(())
    } else {
        Err(io::Error::other(
            "email link was not accepted; please try again later",
        ))
    }
}

fn receive(stream: &mut dyn Channel, token: &Token, sender: &Sender) -> io::Result<()> {
    let deadline = Instant::now() + IO_TIMEOUT;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let header_deadline = Instant::now() + HEADER_TIMEOUT;
    let mut magic = [0_u8; 4];
    let mut received: Token = [0; TOKEN_LEN];
    read_until(stream, &mut magic, header_deadline)?;
    read_until(stream, &mut received, header_deadline)?;
    if &magic != MAGIC || !same_token(&received, token) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "invalid activation token",
        ));
    }
    stream.write_all(&[ACCEPTED])?;
    // One connection forwards up to the bounded command-line request count.
    for _ in 0..MAX_PENDING {
        let mut length = [0_u8; 4];
        read_until(stream, &mut length, deadline)?;
        let length = u32::from_be_bytes(length) as usize;
        if length > MAX_URL_BYTES {
            return Err(io::Error::other("email link exceeds the size limit"));
        }
        let mut bytes = vec![0_u8; length];
        read_until(stream, &mut bytes, deadline)?;
        let url = String::from_utf8(bytes).map_err(|_| io::Error::other("invalid email link"))?;
        // The wire is an external boundary: authenticate and validate here,
        // then move the parsed request through the rest of this process.
        let event = if url.is_empty() {
            Some(Event::Activate)
        } else {
            match Request::parse(&url) {
                Some(request) => Some(Event::Mailto(request)),
                // The window still says a link arrived and was not opened.
                None if Request::is_mailto(&url) => Some(Event::Rejected),
                None => None,
            }
        };
        let accepted = event.is_some_and(|event| sender.send(event));
        stream.write_all(&[if accepted { ACCEPTED } else { REFUSED }])?;
        if !accepted {
            break;
        }
    }
    Ok(())
}

/// Compares every byte whatever the first difference, so the time a guess
/// takes to be rejected does not say how much of it was right.
fn same_token(received: &Token, token: &Token) -> bool {
    let mut difference = 0_u8;
    for (a, b) in received.iter().zip(token) {
        difference |= std::hint::black_box(a ^ b);
    }
    difference == 0
}

/// A total deadline prevents a slow peer from extending read_exact indefinitely
/// by sending one byte before each socket timeout, including during shutdown.
fn read_until(
    stream: &mut dyn Channel,
    mut buffer: &mut [u8],
    deadline: Instant,
) -> io::Result<()> {
    while !buffer.is_empty() {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .filter(|duration| !duration.is_zero())
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "activation timed out"))?;
        stream.set_read_timeout(Some(remaining))?;
        match stream.read(buffer) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "incomplete activation request",
                ));
            }
            Ok(count) => buffer = &mut buffer[count..],
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Why a launch with more email links than one start takes stops: said as
/// it is, rather than as a link that is not valid.
fn too_many_links() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("more than {MAX_PENDING} email links at once"),
    )
}

/// Desktop URI arguments are data, never shell commands or frontend switches.
/// Anything but a mailto link stops the launch. A mailto link this version
/// cannot open still reaches the window, which says it was not opened.
pub fn arguments(args: impl IntoIterator<Item = std::ffi::OsString>) -> io::Result<Vec<Argument>> {
    let mut urls = Vec::new();
    for arg in args {
        if arg == "--" {
            continue;
        }
        // Finder may still provide a process serial number on older macOS.
        #[cfg(target_os = "macos")]
        if arg.to_string_lossy().starts_with("-psn_") {
            continue;
        }
        let url = arg
            .into_string()
            .map_err(|_| io::Error::other("invalid desktop argument"))?;
        if urls.len() == MAX_PENDING {
            return Err(too_many_links());
        }
        let request = Request::parse(&url);
        if request.is_none() && !Request::is_mailto(&url) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a valid mailto link",
            ));
        }
        urls.push(Argument { url, request });
    }
    Ok(urls)
}

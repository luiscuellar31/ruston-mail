//! CLI output boundary: readable text is safe even when piped into a terminal.

use ruston_core::error::exit_status;
use ruston_core::text::is_invisible_mark;
use std::fmt::{self, Write as _};
use std::io::{self, IsTerminal, Write as _};
use tracing::{Event, Subscriber};
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields, format::Writer};
use tracing_subscriber::registry::LookupSpan;

/// Filter the complete formatted output, including every interpolated field.
pub(crate) struct SafeArgs<'a>(pub(crate) fmt::Arguments<'a>);

impl fmt::Display for SafeArgs<'_> {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::write(
            &mut ControlFilter {
                output,
                json: false,
            },
            self.0,
        )
    }
}

/// Escape controls left literal by JSON serialization without changing values.
pub(crate) struct JsonText<'a>(pub(crate) &'a str);

impl fmt::Display for JsonText<'_> {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        ControlFilter { output, json: true }.write_str(self.0)
    }
}

/// Writes `value` to standard output as pretty JSON while it serializes, so a
/// large thread is not held a second time as text. Strings get the escaping
/// `JsonText` gives serialized text.
pub(crate) fn write_json<T: serde::Serialize + ?Sized>(value: &T) {
    let mut output = Stdout(io::stdout().lock());
    if let Err(error) = serialize_json(&mut output, value) {
        // A failed write has already ended the command; only a value JSON
        // cannot represent gets here, possibly after part of it went out.
        output_failed(&error);
    }
    let _ = output.write_all(b"\n");
}

fn serialize_json<T: serde::Serialize + ?Sized>(
    output: impl io::Write,
    value: &T,
) -> serde_json::Result<()> {
    value.serialize(&mut serde_json::Serializer::with_formatter(
        output,
        SafeJson::default(),
    ))
}

/// serde_json's pretty layout, with string contents written through
/// `JsonText`: serialization escapes C0 controls but leaves DEL, C1 controls
/// and the invisible marks literal.
#[derive(Default)]
struct SafeJson(serde_json::ser::PrettyFormatter<'static>);

impl serde_json::ser::Formatter for SafeJson {
    fn write_string_fragment<W: ?Sized + io::Write>(
        &mut self,
        writer: &mut W,
        fragment: &str,
    ) -> io::Result<()> {
        std::write!(writer, "{}", JsonText(fragment))
    }

    fn begin_array<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.begin_array(writer)
    }

    fn end_array<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.end_array(writer)
    }

    fn begin_array_value<W: ?Sized + io::Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        self.0.begin_array_value(writer, first)
    }

    fn end_array_value<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.end_array_value(writer)
    }

    fn begin_object<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.begin_object(writer)
    }

    fn end_object<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.end_object(writer)
    }

    fn begin_object_key<W: ?Sized + io::Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        self.0.begin_object_key(writer, first)
    }

    fn begin_object_value<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.begin_object_value(writer)
    }

    fn end_object_value<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.end_object_value(writer)
    }
}

/// Standard output for serializers: like `write_stdout`, a failed write ends
/// the command.
struct Stdout(io::StdoutLock<'static>);

impl io::Write for Stdout {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if let Err(error) = self.0.write_all(bytes) {
            stdout_failed(error);
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Err(error) = self.0.flush() {
            stdout_failed(error);
        }
        Ok(())
    }
}

struct ControlFilter<'a> {
    output: &'a mut dyn fmt::Write,
    json: bool,
}

/// Terminal controls and the invisible marks that reorder or hide text, such
/// as direction overrides; layout controls stay.
pub(crate) fn is_filtered(c: char) -> bool {
    (c.is_control() && !matches!(c, '\n' | '\t')) || is_invisible_mark(c)
}

/// Mail text as the terminal interface may draw it: the characters output
/// filtering drops are dropped here too, and a tab becomes spaces, since a
/// cell holding one would move the cursor. Line breaks stay, for the caller
/// to split lines at.
pub(crate) fn screen_text(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\t' => clean.push_str("    "),
            c if is_filtered(c) => {}
            c => clean.push(c),
        }
    }
    clean
}

/// [`screen_text`] for text kept to one line, such as a subject or a name:
/// a line break becomes a space, so it cannot spill into the next row.
pub(crate) fn screen_line(text: &str) -> String {
    screen_text(text).replace('\n', " ")
}

impl fmt::Write for ControlFilter<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let mut start = 0;
        for (index, c) in text.char_indices() {
            if is_filtered(c) {
                self.output.write_str(&text[start..index])?;
                if self.json {
                    std::write!(self.output, "\\u{:04x}", u32::from(c))?;
                }
                start = index + c.len_utf8();
            }
        }
        self.output.write_str(&text[start..])
    }
}

macro_rules! print {
    ($($arg:tt)*) => {
        $crate::terminal::write_stdout(format_args!(
            "{}",
            $crate::terminal::SafeArgs(format_args!($($arg)*))
        ))
    };
}

macro_rules! println {
    () => { $crate::terminal::write_stdout(format_args!("\n")) };
    ($($arg:tt)*) => {
        $crate::terminal::write_stdout(format_args!(
            "{}\n",
            $crate::terminal::SafeArgs(format_args!($($arg)*))
        ))
    };
}

macro_rules! eprint {
    ($($arg:tt)*) => {
        $crate::terminal::write_stderr(format_args!(
            "{}",
            $crate::terminal::SafeArgs(format_args!($($arg)*))
        ))
    };
}

macro_rules! eprintln {
    ($($arg:tt)*) => {
        $crate::terminal::write_stderr(format_args!(
            "{}\n",
            $crate::terminal::SafeArgs(format_args!($($arg)*))
        ))
    };
}

macro_rules! write {
    ($output:expr, $($arg:tt)*) => {
        std::write!($output, "{}", $crate::terminal::SafeArgs(format_args!($($arg)*)))
    };
}

macro_rules! writeln {
    ($output:expr, $($arg:tt)*) => {
        std::writeln!($output, "{}", $crate::terminal::SafeArgs(format_args!($($arg)*)))
    };
}

pub(crate) use {eprint, eprintln, print, println, write, writeln};

/// Writes command output. When the reader stops early, as `| head` does once
/// it has its lines, the command ends quietly and successfully; any other
/// failure to write ends it with an error.
pub(crate) fn write_stdout(output: fmt::Arguments<'_>) {
    if let Err(error) = io::stdout().lock().write_fmt(output) {
        stdout_failed(error);
    }
}

/// Diagnostics are best effort: with stderr gone, there is nowhere left to
/// report that it is gone.
pub(crate) fn write_stderr(output: fmt::Arguments<'_>) {
    let _ = io::stderr().lock().write_fmt(output);
}

fn stdout_failed(error: io::Error) -> ! {
    if error.kind() == io::ErrorKind::BrokenPipe {
        std::process::exit(0);
    }
    output_failed(&error)
}

/// Says on standard error that the output could not be written, and ends the
/// command.
fn output_failed(error: &dyn fmt::Display) -> ! {
    write_stderr(format_args!(
        "error: cannot write output: {}\n",
        SafeArgs(format_args!("{error}"))
    ));
    std::process::exit(exit_status::OTHER);
}

/// How a body is written to stdout.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BodyFormat {
    /// Readable text, with terminal controls filtered wherever it goes.
    Readable,
    /// A format the user named, raw or HTML: written as it is unless stdout
    /// is a terminal.
    Named,
}

/// Preserve named body formats only when stdout is not a terminal.
pub(crate) fn print_body(body: &str, format: BodyFormat) {
    let stdout = io::stdout();
    let is_terminal = stdout.is_terminal();
    if let Err(error) = write_body(&mut stdout.lock(), body, format, is_terminal) {
        stdout_failed(error);
    }
}

fn write_body(
    output: &mut impl io::Write,
    body: &str,
    format: BodyFormat,
    is_terminal: bool,
) -> io::Result<()> {
    if format == BodyFormat::Named && !is_terminal {
        output.write_all(body.as_bytes())?;
    } else {
        std::write!(output, "{}", SafeArgs(format_args!("{body}")))?;
    }
    if !body.ends_with('\n') {
        output.write_all(b"\n")?;
    }
    Ok(())
}

/// Filter diagnostics after formatting, including display fields and span data.
struct SafeEvents;

impl<S, N> FormatEvent<S, N> for SafeEvents
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        context: &FmtContext<'_, S, N>,
        mut output: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let mut filter = ControlFilter {
            output: &mut output,
            json: false,
        };
        tracing_subscriber::fmt::format()
            .with_ansi(false)
            .format_event(context, Writer::new(&mut filter), event)
    }
}

/// What each `-v` count shows when `RUST_LOG` is not set.
fn default_filter(verbose: u8) -> &'static str {
    match verbose {
        // rpgp warns whenever it writes a key it read in another form, as
        // unlocking address keys does on every resume, and html5ever of each
        // tag or text a table holds outside its cells, as many a mail's
        // layout does. Nothing is wrong, so only `-v` shows them.
        0 => "warn,pgp=error,html5ever=error",
        1 => "info,ruston_core=debug,ruston_cli=debug",
        2 => "info,ruston_core=trace,ruston_cli=debug",
        _ => "trace",
    }
}

pub(crate) fn init_tracing(verbose: u8) {
    use tracing_subscriber::EnvFilter;

    let filter = if std::env::var("RUST_LOG").is_ok() {
        EnvFilter::from_default_env()
    } else {
        EnvFilter::new(default_filter(verbose))
    };
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false)
        .event_format(SafeEvents)
        .with_writer(io::stderr)
        .try_init();
}

#[cfg(test)]
mod tests {
    use super::*;

    const ATTACK: &str = "before\x1b]52;c;Y2xpcGJvYXJk\x07\x1b[2J\x1b]0;title\x1b\\\u{9d}52;c;payload\u{9c}\u{9b}2J\rafter\x08\0\x7f\u{202e}fdp.scr\u{2066}";

    fn assert_safe(text: &str) {
        assert!(text.chars().all(|c| !is_filtered(c)));
    }

    struct Capture(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl io::Write for Capture {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn the_terminal_interface_draws_mail_text_without_controls_or_tabs() {
        let text = screen_text(&format!("Subject: {ATTACK}\r\n\tsecond line"));
        assert_safe(&text);
        assert!(!text.contains('\t'), "{text:?}");
        assert!(text.contains("\n    second line"), "{text:?}");
        assert!(text.contains("fdp.scr"), "{text:?}");

        // A one-line field keeps to its row, however many lines it holds.
        let line = screen_line(&format!("a\nb\r\nc\t{ATTACK}"));
        assert_safe(&line);
        assert!(!line.contains('\n') && !line.contains('\t'), "{line:?}");
        assert!(line.starts_with("a b c    "), "{line:?}");
    }

    #[test]
    fn filters_formatted_fields_and_all_controls_except_layout() {
        let output = format!(
            "{}",
            SafeArgs(format_args!(
                "Subject: {ATTACK}\n\tFrom: {}",
                "José <a@example.test>"
            ))
        );
        assert_safe(&output);
        assert!(output.contains("José <a@example.test>"));
        assert!(output.contains("\n\tFrom:"));
        // A direction override would make the name read "Factura_rcs.pdf".
        assert!(output.contains("fdp.scr"));
        for c in (0..=0x9f)
            .filter_map(char::from_u32)
            .filter(|c| c.is_control())
        {
            let output = format!("{}", SafeArgs(format_args!("a{c}b")));
            assert_eq!(
                output,
                if matches!(c, '\n' | '\t') {
                    format!("a{c}b")
                } else {
                    "ab".into()
                }
            );
        }
    }

    #[test]
    fn explicit_body_formats_preserve_data_only_outside_a_terminal() {
        let body = format!("{ATTACK}\n");
        for (format, terminal) in [
            (BodyFormat::Readable, false),
            (BodyFormat::Readable, true),
            (BodyFormat::Named, true),
            (BodyFormat::Named, false),
        ] {
            let mut output = Vec::new();
            write_body(&mut output, &body, format, terminal).unwrap();
            let text = String::from_utf8(output).unwrap();
            if format == BodyFormat::Named && !terminal {
                assert_eq!(text, body);
            } else {
                assert_safe(&text);
                assert!(text.ends_with('\n'));
            }
        }
    }

    #[test]
    fn json_output_is_safe_and_round_trips_original_values() {
        let value = serde_json::json!({"body": ATTACK, "subject": "Olá\u{85}\x7f\n\t"});
        let serialized = serde_json::to_string_pretty(&value).unwrap();
        let displayed = format!("{}", JsonText(&serialized));
        assert_safe(&displayed);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&displayed).unwrap(),
            value
        );
    }

    #[test]
    fn streamed_json_matches_the_escaped_serialized_text() {
        let value = serde_json::json!({
            "body": ATTACK,
            "subject": "Olá\u{85}\x7f\n\t",
            "empty": { "list": [], "map": {} },
            "numbers": [0, -1, 2.5, null, true],
            "nested": [{ "key\u{202e}": ATTACK }],
        });
        let mut streamed = Vec::new();
        serialize_json(&mut streamed, &value).unwrap();
        let streamed = String::from_utf8(streamed).unwrap();
        assert_safe(&streamed);
        assert_eq!(
            streamed,
            format!(
                "{}",
                JsonText(&serde_json::to_string_pretty(&value).unwrap())
            )
        );
    }

    #[test]
    fn diagnostics_filter_message_display_fields_and_span_fields() {
        use std::sync::{Arc, Mutex};

        let captured = Arc::new(Mutex::new(Vec::new()));
        let writer = captured.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .event_format(SafeEvents)
            .with_writer(move || Capture(writer.clone()))
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            let span = tracing::info_span!("account", address = %ATTACK);
            let _entered = span.enter();
            tracing::warn!(remote_id = %ATTACK, "error: {ATTACK}");
        });
        let text = String::from_utf8(captured.lock().unwrap().clone()).unwrap();
        assert!(text.contains("remote_id"));
        assert!(text.contains("address"));
        assert_safe(&text);
    }

    #[test]
    fn library_warnings_from_rpgp_and_html5ever_wait_for_verbose_output() {
        use std::sync::{Arc, Mutex};

        let shown = |verbose| {
            let captured = Arc::new(Mutex::new(Vec::new()));
            let writer = captured.clone();
            let subscriber = tracing_subscriber::fmt()
                .with_env_filter(tracing_subscriber::EnvFilter::new(default_filter(verbose)))
                .with_ansi(false)
                .event_format(SafeEvents)
                .with_writer(move || Capture(writer.clone()))
                .finish();
            tracing::subscriber::with_default(subscriber, || {
                // The target rpgp's `log` records carry once bridged.
                tracing::warn!(
                    target: "pgp::packet::packet_sum",
                    "packet header mismatch between reading and writing"
                );
                tracing::warn!(
                    target: "html5ever::tree_builder",
                    "foster parenting not implemented"
                );
                tracing::warn!(target: "ruston_core::crypto", "address key token invalid");
            });
            String::from_utf8(captured.lock().unwrap().clone()).unwrap()
        };

        let quiet = shown(0);
        assert!(!quiet.contains("packet header mismatch"), "{quiet}");
        assert!(!quiet.contains("foster parenting"), "{quiet}");
        assert!(quiet.contains("address key token invalid"), "{quiet}");
        let verbose = shown(1);
        assert!(verbose.contains("packet header mismatch"), "{verbose}");
        assert!(verbose.contains("foster parenting"), "{verbose}");
    }
}

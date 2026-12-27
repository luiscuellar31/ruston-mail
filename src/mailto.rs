//! The deliberately small subset of RFC 6068 that the composer supports.

pub const MAX_URL_BYTES: usize = 16 * 1024;
pub const MAX_PENDING: usize = 16;
/// Distinct recipients one link may name. A link comes from elsewhere, and
/// each address it fills in is looked up as the draft is written.
const MAX_RECIPIENTS: usize = 100;

#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct Request {
    recipients: Vec<String>,
    subject: String,
    body: String,
}

impl Request {
    /// The addresses it writes to, as the composer takes them.
    pub fn recipients(&self) -> &[String] {
        &self.recipients
    }

    /// Its recipients as the composer's To field shows them.
    pub fn to(&self) -> String {
        self.recipients.join(", ")
    }

    pub fn subject(&self) -> &str {
        &self.subject
    }

    pub fn body(&self) -> &str {
        &self.body
    }

    /// Whether `input` is a mailto link at all, whether or not it can be
    /// opened: the scheme test [`parse`](Self::parse) starts with.
    pub fn is_mailto(input: &str) -> bool {
        after_scheme(input).is_some()
    }

    pub fn parse(input: &str) -> Option<Self> {
        // Check before any URL normalization can strip newlines or controls.
        if input.len() > MAX_URL_BYTES || input.chars().any(char::is_control) {
            return None;
        }
        let rest = after_scheme(input)?;
        if rest.starts_with("//") || rest.contains('#') {
            return None;
        }
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let mut to = decode(path)?;
        let mut query_to = None;
        let mut subject = None;
        let mut body = None;
        for field in query.split('&').filter(|field| !field.is_empty()) {
            let (key, value) = field.split_once('=')?;
            let key = decode(key)?.to_ascii_lowercase();
            let value = decode(value)?;
            match key.as_str() {
                "to" => set_once(&mut query_to, value)?,
                "subject" => set_once(&mut subject, value)?,
                "body" => set_once(&mut body, value)?,
                // Never accept attachments, arbitrary headers, or commands.
                _ => {}
            }
        }
        if let Some(extra) = query_to.filter(|value| !value.is_empty()) {
            if !to.is_empty() {
                to.push(',');
            }
            to.push_str(&extra);
        }
        Self::new(&to, subject.unwrap_or_default(), &body.unwrap_or_default())
    }

    /// A message to the addresses in `to`, separated by commas, in words that
    /// come from elsewhere: refused with controls in it, too many
    /// recipients, or one no mail can go to.
    pub fn new(to: &str, subject: String, body: &str) -> Option<Self> {
        let body = body.replace("\r\n", "\n").replace('\r', "\n");
        if to.chars().any(char::is_control)
            || subject.chars().any(char::is_control)
            || body
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
        {
            return None;
        }
        // Links come from elsewhere, so a domain in another script is refused
        // whatever Settings let the composer take from the keyboard.
        let recipients = crate::mail::recipients(to, crate::mail::Domains::Ascii);
        if !recipients.rejected.is_empty() || recipients.accepted.len() > MAX_RECIPIENTS {
            return None;
        }
        Some(Self {
            recipients: recipients.accepted,
            subject,
            body,
        })
    }
}

/// What follows the `mailto:` of `input`, if it is a mail link.
fn after_scheme(input: &str) -> Option<&str> {
    let (scheme, rest) = input.trim().split_once(':')?;
    scheme.eq_ignore_ascii_case("mailto").then_some(rest)
}

fn set_once(slot: &mut Option<String>, value: String) -> Option<()> {
    if slot.is_some() {
        return None;
    }
    *slot = Some(value);
    Some(())
}

fn decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'%'
            && !bytes
                .get(index + 1..index + 3)?
                .iter()
                .all(u8::is_ascii_hexdigit)
        {
            return None;
        }
    }
    // Unlike form decoding, a literal '+' stays a '+', including subaddresses.
    Some(urlencoding::decode(value).ok()?.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipients_utf8_and_body_are_decoded_once_without_form_plus_rules() {
        let request = Request::parse("MAILTO:alice+work@example.org?TO=bob%40example.org&Subject=Reuni%C3%B3n+%26+notas&body=Hola%0D%0A%2520%20%3Cb%3E").unwrap();
        assert_eq!(request.to(), "alice+work@example.org, bob@example.org");
        assert_eq!(request.subject, "Reunión+&+notas");
        assert_eq!(request.body, "Hola\n%20 <b>");
        assert!(
            Request::parse("mailto:?subject=Hello")
                .unwrap()
                .recipients
                .is_empty()
        );
    }

    #[test]
    fn hostile_or_ambiguous_links_are_rejected() {
        for input in [
            "https://example.org",
            "mailto://alice@example.org",
            "mailto:a@example.org#fragment",
            "mailto:a@example.org?subject=%0ABcc:b@example.org",
            "mailto:a%0D@example.org",
            // A Cyrillic "а" makes this look like paypal.com.
            "mailto:ceo@p%D0%B0ypal.com",
            "mailto:a@example.org?body=%00",
            "mailto:a@example.org?body=%FF",
            "mailto:a@example.org?body=%0",
            "mailto:a@example.org?body=%GG",
            "mailto:a@example.org?subject=one&SUBJECT=two",
            "mailto:not-an-address",
            "mail\nto:a@example.org",
            "mailto:a@example.org?subject=a\tb",
        ] {
            assert!(Request::parse(input).is_none(), "accepted {input:?}");
        }
        assert!(Request::parse(&format!("mailto:?body={}", "x".repeat(MAX_URL_BYTES))).is_none());
    }

    #[test]
    fn a_link_names_at_most_a_hundred_recipients() {
        let link = |count: usize| {
            let to: Vec<String> = (0..count)
                .map(|index| format!("person{index}@example.org"))
                .collect();
            format!("mailto:{}", to.join(","))
        };
        let request = Request::parse(&link(MAX_RECIPIENTS)).unwrap();
        assert_eq!(request.recipients.len(), MAX_RECIPIENTS);
        assert!(Request::parse(&link(MAX_RECIPIENTS + 1)).is_none());
        // The same address twice is one recipient.
        let repeated = format!("{}?to=PERSON0@example.org", link(MAX_RECIPIENTS));
        assert!(Request::parse(&repeated).is_some());
    }

    #[test]
    fn unsupported_fields_cannot_inject_sender_attachments_or_hidden_recipients() {
        let request = Request::parse("mailto:a@example.org?from=other@example.org&bcc=hidden@example.org&attach=/etc/passwd&subject=Hello").unwrap();
        assert_eq!(request.to(), "a@example.org");
        assert_eq!(request.subject, "Hello");
        assert!(request.body.is_empty());
    }
}

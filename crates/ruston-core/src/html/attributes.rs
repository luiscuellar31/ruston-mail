//! Tags with far more attributes than any mail gives one, closed early. The
//! tokenizer compares each attribute of a tag with all those before it, and
//! hands the tag over only once it ends, so nothing that reads its tokens
//! can stop it: eighty thousand in one tag took over ten seconds.

use std::borrow::Cow;

/// The most attributes a tag keeps. Mail gives one a few dozen at most.
const MAX_ATTRIBUTES: usize = 256;

/// Where the tokenizer may be within a tag. A slash, and the end of a quoted
/// value, leave it where a space does, before an attribute.
#[derive(Clone, Copy)]
enum Within {
    TagName,
    BeforeAttribute,
    AttributeName,
    AfterName,
    BeforeValue,
    DoubleQuoted,
    SingleQuoted,
    Unquoted,
}

use Within::{
    AfterName, AttributeName, BeforeAttribute, BeforeValue, DoubleQuoted, SingleQuoted, TagName,
    Unquoted,
};

const PLACES: [Within; 8] = [
    TagName,
    BeforeAttribute,
    AttributeName,
    AfterName,
    BeforeValue,
    DoubleQuoted,
    SingleQuoted,
    Unquoted,
];

impl Within {
    /// Where `byte` leads, or `None` when it ends the tag.
    fn after(self, byte: u8) -> Option<Self> {
        let space = matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | b'\x0c');
        Some(match (self, byte) {
            (DoubleQuoted, b'"') | (SingleQuoted, b'\'') => BeforeAttribute,
            (DoubleQuoted | SingleQuoted, _) => self,
            (_, b'>') => return None,
            (BeforeValue, b'"') => DoubleQuoted,
            (BeforeValue, b'\'') => SingleQuoted,
            (BeforeValue, _) if space => BeforeValue,
            (BeforeValue, _) => Unquoted,
            (Unquoted, _) if !space => Unquoted,
            (AttributeName | AfterName, b'=') => BeforeValue,
            (AttributeName | AfterName, _) if space => AfterName,
            (_, b'/') => BeforeAttribute,
            (_, _) if space => BeforeAttribute,
            (TagName, _) => TagName,
            _ => AttributeName,
        })
    }
}

/// `html` with each tag of over [`MAX_ATTRIBUTES`] closed before the next
/// one, which leaves the rest of them as text.
pub(super) fn bounded(html: &str) -> Cow<'_, str> {
    bounded_to(html, MAX_ATTRIBUTES)
}

/// What a `<` opens depends on what is around it, as in a comment or a
/// script, which takes a parser to tell. So a tag is followed from every `<`
/// that could open one, all in one pass: those that are at the same place go
/// on alike from there, and count as the one with the most attributes.
fn bounded_to(html: &str, most: usize) -> Cow<'_, str> {
    let bytes = html.as_bytes();
    let mut out = String::new();
    let mut copied = 0;
    // The places a tag is at now, a bit for each, and for each of them the
    // most attributes of one that is there. There is seldom more than one.
    let mut live = 0_u8;
    let mut counts = [0; PLACES.len()];
    let mut outside = true;
    let mut at = 0;
    loop {
        if outside {
            let Some(open) = bytes[at..].iter().position(|&byte| byte == b'<') else {
                break;
            };
            at += open + 1;
        }
        let Some(&byte) = bytes.get(at) else {
            break;
        };
        let (mut next, mut reached) = (0_u8, [0; PLACES.len()]);
        while live != 0 {
            let place = PLACES[live.trailing_zeros() as usize];
            live &= live - 1;
            let Some(to) = place.after(byte) else {
                continue;
            };
            let begins = matches!(to, AttributeName) && !matches!(place, AttributeName);
            let count = counts[place as usize] + usize::from(begins);
            if count <= most {
                next |= 1 << to as u8;
                reached[to as usize] = reached[to as usize].max(count);
            } else if copied < at {
                // Only an ASCII character leads here, so one starts at `at`.
                out.push_str(&html[copied..at]);
                out.push('>');
                copied = at;
            }
        }
        let before = &bytes[..at];
        if byte.is_ascii_alphabetic() && (before.ends_with(b"<") || before.ends_with(b"</")) {
            next |= 1 << TagName as u8;
        }
        (live, counts) = (next, reached);
        let may_open = byte == b'<' || (byte == b'/' && before.ends_with(b"<"));
        outside = !may_open && live == 0;
        at += 1;
    }
    if out.is_empty() {
        return Cow::Borrowed(html);
    }
    out.push_str(&html[copied..]);
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use html5ever::tendril::StrTendril;
    use html5ever::tokenizer::states::RawKind;
    use html5ever::tokenizer::{
        BufferQueue, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
    };

    use super::*;

    /// The most attributes the tokenizer gives one tag.
    #[derive(Default)]
    struct Most(Cell<usize>);

    impl TokenSink for Most {
        type Handle = ();

        fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
            let Token::TagToken(tag) = token else {
                return TokenSinkResult::Continue;
            };
            self.0.set(self.0.get().max(tag.attrs.len()));
            if &*tag.name == "style" {
                return TokenSinkResult::RawData(RawKind::Rawtext);
            }
            TokenSinkResult::Continue
        }
    }

    fn most_attributes(html: &str) -> usize {
        let tokenizer = Tokenizer::new(Most::default(), TokenizerOpts::default());
        let input = BufferQueue::default();
        input.push_back(StrTendril::from_slice(html));
        let _ = tokenizer.feed(&input);
        tokenizer.end();
        tokenizer.sink.0.get()
    }

    #[test]
    fn a_tag_past_the_most_attributes_is_closed_there() {
        assert_eq!(bounded_to("<p a b=1 c>d</p>", 3), "<p a b=1 c>d</p>");
        assert_eq!(bounded_to("<p a b=1 c>d</p>", 2), "<p a b=1 >c>d</p>");
        // What a value holds is no attribute, nor what is between tags.
        let kept = "a b c d <p a='1 2 3 4>' b=\"5 6 7 8>\">e f g h</p> <!-- i j k l -->";
        assert_eq!(bounded_to(kept, 2), kept);
        // The next one may begin with a character of several bytes, or open
        // a tag of its own once the one before it ends.
        assert_eq!(bounded_to("<p a ñ <b c d", 1), "<p a >ñ <b c >d");
        assert_eq!(bounded_to("<p a <b c d", 1), "<p a ><b c >d");
    }

    #[test]
    fn no_tag_the_tokenizer_reads_has_more() {
        const PARTS: [&str; 16] = [
            "<", "</", ">", "/", " ", "\n", "=", "'", "\"", "a", "b", "é", "<!--", "-->",
            "<style>", "</style",
        ];
        let mut random = 1_u64;
        for _ in 0..20_000 {
            let mut html = String::new();
            for name in 0..60 {
                random ^= random << 13;
                random ^= random >> 7;
                random ^= random << 17;
                html.push_str(PARTS[(random % 16) as usize]);
                // Names that differ, since those alike count once.
                html.push_str(&name.to_string().repeat(usize::from(random & 64 != 0)));
            }
            let kept = bounded_to(&html, 3);
            assert!(most_attributes(&kept) <= 3, "{html:?} became {kept:?}");
            if most_attributes(&html) > 3 {
                assert_ne!(kept, html);
            }
        }
    }
}

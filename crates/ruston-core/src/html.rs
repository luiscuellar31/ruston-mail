//! The HTML of message bodies: made safe to show, and read as plain text.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet};
use std::rc::{Rc, Weak};
use std::sync::LazyLock;

use html5ever::tendril::StrTendril;
use html5ever::tokenizer::states::RawKind;
use html5ever::tokenizer::{
    BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};
use html5ever::tree_builder::{
    ElementFlags, NodeOrText, QuirksMode, TreeBuilder, TreeBuilderOpts, TreeSink,
};
use html5ever::{Attribute, ExpandedName, QualName, TokenizerResult, local_name, ns};

/// Whether a MIME type describes HTML, including optional charset parameters.
pub fn is_html_mime(mime_type: &str) -> bool {
    mime_type.split(';').next().is_some_and(|kind| {
        kind.trim()
            .eq_ignore_ascii_case(crate::model::MimeType::Html.as_str())
    })
}

/// Escape untrusted text before inserting it into HTML element content.
pub fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(character),
        }
    }
    out
}

pub mod rich;
mod spacing;

/// The same sanitizer serves every body, so it is built once.
static SANITIZER: LazyLock<ammonia::Builder<'static>> = LazyLock::new(|| {
    let mut builder = ammonia::Builder::new();
    builder
        // Hidden elements go with their content, as in plain text; ammonia
        // already drops script and style that way.
        .add_clean_content_tags(HIDDEN_ELEMENTS)
        // What hides text the sender hid stays, and what makes it bold,
        // italic, struck or centered, and no other style: the readers can
        // still tell them, and a quote in a reply keeps them too.
        .add_generic_attributes(&["hidden", "style"])
        // Margins, padding and borders only as whether a block has room or a
        // line above or below it, rewritten before the styles are sifted.
        .attribute_filter(|_, attribute, value| {
            Some(if attribute == "style" {
                spacing::normalize(value).into()
            } else {
                value.into()
            })
        })
        .filter_style_properties(HashSet::from(STYLE_PROPERTIES))
        // Older mail centers with `align`, which ammonia keeps on cells
        // and rows only.
        .add_tag_attributes("p", &["align"])
        .add_tag_attributes("div", &["align"])
        .add_tag_attributes("h1", &["align"])
        .add_tag_attributes("h2", &["align"])
        .add_tag_attributes("h3", &["align"])
        .add_tag_attributes("h4", &["align"])
        .add_tag_attributes("h5", &["align"])
        .add_tag_attributes("h6", &["align"])
        // The background of a cell is what draws a link as a button, and a
        // table set across the page does not center its text as `center`
        // and `align` around it would.
        .add_tag_attributes("table", &["bgcolor", "width"])
        .add_tag_attributes("td", &["bgcolor"])
        .add_tag_attributes("th", &["bgcolor"])
        // A link may lead to the web or to an address, and nowhere else. Every
        // output keeps this, EML exports and quoted replies included, not only
        // the readers that filter links themselves.
        .url_schemes(HashSet::from(URL_SCHEMES))
        .url_relative(ammonia::UrlRelative::Deny);
    builder
});

/// Remove active and hidden content while retaining safe HTML formatting.
/// Image tags may remain; renderers decide whether to display or fetch them.
/// Links keep only http, https and mailto URLs. What hides text the sender
/// hid stays, for the readers to tell.
///
/// A body whose markup would cost too much to build a tree of, as elements
/// opened tens of thousands deep do, or whose tree would hold far more than
/// its tags name, is kept as its text alone: its words stay, with their line
/// breaks, and its markup goes.
pub fn sanitize(html: &str) -> String {
    if tree_cost(html).is_too_much() {
        return escape_text(&to_text(html)).replace('\n', "<br>");
    }
    SANITIZER.clean(html).to_string()
}

/// The most the tree of a body may cost to build, in the steps
/// [`TreeCost::work`] counts. The parser walks the elements open around a
/// tag for each tag it reads, so a body that opens `<div>` forty thousand
/// times over takes eight hundred million steps, and seconds. A newsletter
/// of a megabyte takes about a million.
const MAX_TREE_WORK: usize = 20_000_000;

/// The most the tree of a body may hold, as [`TreeCost::size`] counts it. The
/// parser gives each block a copy of every `<b>`, `<font>` and the like left
/// open before it, so three thousand of those and two thousand paragraphs,
/// fifty kilobytes in all, make six million elements, which took two seconds
/// and over a gigabyte. A newsletter of a megabyte holds under a hundred
/// thousand.
const MAX_TREE_SIZE: usize = 250_000;

/// Elements the parser keeps a list of, to open them again in each block
/// that follows one they were left open in.
const FORMATTING_ELEMENTS: &[&str] = &[
    "a", "b", "big", "code", "em", "font", "i", "nobr", "s", "small", "strike", "strong", "tt", "u",
];

/// What one attribute costs, in steps, each time the parser compares two of
/// [`FORMATTING_ELEMENTS`]. It compares each one it opens with those still
/// open, to keep three at most that are alike, and copies and sorts the
/// attributes of both to do so: six thousand `<b>`, each with eight
/// attributes of its own, took six seconds.
const FORMATTING_ATTRIBUTE_STEPS: usize = 6;

/// What tells two of [`FORMATTING_ELEMENTS`] alike: the name, and the
/// attributes in order.
type Formatting = (html5ever::LocalName, Vec<Attribute>);

/// How much of a body is read between two looks at what it has cost so far,
/// in bytes.
const TREE_PIECE_BYTES: usize = 1024;

/// What the tree of a body costs, counted no further than a little past
/// either limit.
struct TreeCost {
    /// For each tag, one step for every element still open around it. It
    /// counts no fewer elements open than the parser keeps, apart from the
    /// few it adds unasked, such as a table's body and rows: a tag closes an
    /// element only where the parser surely does. A `<b>`, a `<font>` or the
    /// like costs more: see [`FORMATTING_ATTRIBUTE_STEPS`].
    work: usize,
    /// The nodes of the tree: its elements, each with its attributes, and
    /// its comments. Text between two of them is one node more, so counting
    /// them bounds the text as well.
    size: usize,
}

impl TreeCost {
    fn is_too_much(&self) -> bool {
        self.work > MAX_TREE_WORK || self.size > MAX_TREE_SIZE
    }
}

/// What building the tree of `html` costs. Nothing short of the parser tells
/// how many elements it will make, so the sanitizer's own builds the tree
/// here, as the sanitizer has it do, of elements that are counted and not
/// kept.
fn tree_cost(html: &str) -> TreeCost {
    let tree = SizeSink::default();
    let context = tree.create_element(
        QualName::new(None, ns!(html), local_name!("div")),
        Vec::new(),
        ElementFlags::default(),
    );
    let sink = CostSink {
        open: RefCell::default(),
        formatting: RefCell::default(),
        alike: RefCell::default(),
        compared: Cell::default(),
        work: Cell::default(),
        builder: TreeBuilder::new_for_fragment(tree, context, None, TreeBuilderOpts::default()),
    };
    let tokenizer = Tokenizer::new(sink, TokenizerOpts::default());
    let input = BufferQueue::default();
    let mut rest = html;
    while !rest.is_empty() && !tokenizer.sink.cost().is_too_much() {
        let (piece, after) = rest.split_at(rest.floor_char_boundary(TREE_PIECE_BYTES));
        input.push_back(StrTendril::from_slice(piece));
        // The parser stops at the end of each script, for one that runs them.
        while !matches!(tokenizer.feed(&input), TokenizerResult::Done) {}
        rest = after;
    }
    tokenizer.end();
    tokenizer.sink.cost()
}

/// Elements a sender may leave open: the next of the same name closes one,
/// and so does the end of what holds them, so a run of them is no deeper
/// than one.
const CLOSED_BY_THEIR_NEXT: &[&str] = &[
    "dd", "dt", "li", "optgroup", "option", "p", "rp", "rt", "tbody", "td", "tfoot", "th", "thead",
    "tr",
];

/// Counts what the tree of a body costs while the parser builds it.
struct CostSink {
    open: RefCell<Vec<html5ever::LocalName>>,
    /// Each of [`FORMATTING_ELEMENTS`] still open, with how many elements
    /// were open around it, and its kind, or `None` for one that took the
    /// place of an older one like it in the parser's list.
    formatting: RefCell<Vec<(usize, Option<Rc<Formatting>>)>>,
    /// How many of `formatting` are alike, for each kind the parser lists.
    alike: RefCell<BTreeMap<Rc<Formatting>, usize>>,
    /// What the parser lists: how many elements, and their attributes.
    compared: Cell<(usize, usize)>,
    work: Cell<usize>,
    /// The parser, which also tells the tokenizer where text is not markup,
    /// as in a script or a style.
    builder: TreeBuilder<Rc<Sized>, SizeSink>,
}

impl CostSink {
    /// Notes one of [`FORMATTING_ELEMENTS`] opening inside `depth` elements,
    /// and tells the steps comparing it with those the parser lists costs.
    fn open_formatting(&self, tag: &Tag, depth: usize) -> usize {
        let (listed, attributes) = self.compared.get();
        let steps = (listed * tag.attrs.len() + attributes) * FORMATTING_ATTRIBUTE_STEPS;
        let mut sorted = tag.attrs.clone();
        sorted.sort();
        let kind = Rc::new((tag.name.clone(), sorted));
        let mut alike = self.alike.borrow_mut();
        let count = alike.entry(kind.clone()).or_default();
        // The parser lists three at most that are alike.
        let listed_kind = if *count < 3 {
            *count += 1;
            self.compared
                .set((listed + 1, attributes + tag.attrs.len()));
            Some(kind)
        } else {
            None
        };
        self.formatting.borrow_mut().push((depth, listed_kind));
        steps
    }

    /// Notes the last of [`FORMATTING_ELEMENTS`] left open ending.
    fn close_formatting(&self) {
        let Some((_, Some(kind))) = self.formatting.borrow_mut().pop() else {
            return;
        };
        let (listed, attributes) = self.compared.get();
        self.compared.set((listed - 1, attributes - kind.1.len()));
        let mut alike = self.alike.borrow_mut();
        if let Some(count) = alike.get_mut(&kind) {
            *count -= 1;
            if *count == 0 {
                alike.remove(&kind);
            }
        }
    }

    fn cost(&self) -> TreeCost {
        let tree = &self.builder.sink;
        TreeCost {
            work: self.work.get().saturating_add(tree.work.get()),
            size: tree.size.get(),
        }
    }
}

impl TokenSink for CostSink {
    type Handle = Rc<Sized>;

    fn process_token(&self, token: Token, line_number: u64) -> TokenSinkResult<Rc<Sized>> {
        if let Token::TagToken(tag) = &token {
            let mut open = self.open.borrow_mut();
            let mut steps = open.len();
            let formats = FORMATTING_ELEMENTS.contains(&&*tag.name);
            match tag.kind {
                TagKind::StartTag => {
                    if CLOSED_BY_THEIR_NEXT.contains(&&*tag.name) {
                        close(&mut open, &tag.name);
                    }
                    let depth = open.len();
                    if !VOID_ELEMENTS.contains(&&*tag.name) {
                        open.push(tag.name.clone());
                    }
                    if formats {
                        steps = steps.saturating_add(self.open_formatting(tag, depth));
                    }
                }
                // Nothing but its own end closes one of the formatting
                // elements here, so the last one open is the one that ends.
                TagKind::EndTag => {
                    if close(&mut open, &tag.name) && formats {
                        self.close_formatting();
                    }
                }
            }
            self.work.set(self.work.get().saturating_add(steps));
        }
        // Before each run of text, and a line break ends one, the parser
        // checks the last formatting element left open is still open: it
        // walks from the innermost element open down to it.
        if let Token::CharacterTokens(_) = &token
            && let Some(&(depth, _)) = self.formatting.borrow().last()
        {
            let walked = self.open.borrow().len().saturating_sub(depth);
            self.work.set(self.work.get().saturating_add(walked));
        }
        // The parser is what the limits spare, so it reads no more past one.
        if self.cost().is_too_much() {
            return TokenSinkResult::Continue;
        }
        self.builder.process_token(token, line_number)
    }

    fn end(&self) {
        self.builder.end();
    }

    fn adjusted_current_node_present_but_not_in_html_namespace(&self) -> bool {
        self.builder
            .adjusted_current_node_present_but_not_in_html_namespace()
    }
}

/// Closes the nearest open `name`, with what is open inside it, when that is
/// only elements a sender may leave open. Under anything else it stays open:
/// the parser may keep it, as it keeps a `div` whose end comes inside a table.
fn close(open: &mut Vec<html5ever::LocalName>, name: &html5ever::LocalName) -> bool {
    for index in (0..open.len()).rev() {
        if open[index] == *name {
            open.truncate(index);
            return true;
        }
        if !CLOSED_BY_THEIR_NEXT.contains(&&*open[index]) {
            return false;
        }
    }
    false
}

/// What the parser asks about an element of a tree that is not kept, and
/// where it sits, which is what putting a node before it costs.
struct Sized {
    name: QualName,
    mathml_annotation_xml_integration_point: bool,
    /// What holds it, once it is placed.
    parent: RefCell<Weak<Sized>>,
    /// How many nodes it holds, a run of text being one.
    children: Cell<usize>,
    /// Whether the last of them is text, which more text joins.
    ends_in_text: Cell<bool>,
    /// How many nodes come before it in what holds it.
    before: Cell<usize>,
    /// Whether the node just before it is text, which text put before it
    /// joins.
    after_text: Cell<bool>,
}

impl Sized {
    fn new(name: QualName, mathml_annotation_xml_integration_point: bool) -> Rc<Self> {
        Rc::new(Self {
            name,
            mathml_annotation_xml_integration_point,
            parent: RefCell::default(),
            children: Cell::default(),
            ends_in_text: Cell::default(),
            before: Cell::default(),
            after_text: Cell::default(),
        })
    }

    /// Puts it in `parent`, after `before` nodes, the last of them text or not.
    fn place(&self, parent: &Rc<Self>, before: usize, after_text: bool) {
        *self.parent.borrow_mut() = Rc::downgrade(parent);
        self.before.set(before);
        self.after_text.set(after_text);
        parent.children.set(parent.children.get().saturating_add(1));
    }
}

/// A tree that keeps none of its nodes, and counts those made for it: the
/// elements with their attributes, and the comments. It also counts the
/// steps of putting a node before another, which the sanitizer's tree takes
/// by looking for that one among what holds it, from the first: markup in a
/// table outside its cells goes before the table, every time.
#[derive(Default)]
struct SizeSink {
    size: Cell<usize>,
    work: Cell<usize>,
}

impl SizeSink {
    /// A node the parser asks nothing about: the document, or a comment.
    fn other_node() -> Rc<Sized> {
        Sized::new(QualName::new(None, ns!(), local_name!("")), false)
    }
}

impl TreeSink for SizeSink {
    type Handle = Rc<Sized>;
    type Output = ();
    type ElemName<'a> = ExpandedName<'a>;

    fn finish(self) {}

    fn get_document(&self) -> Rc<Sized> {
        Self::other_node()
    }

    fn elem_name<'a>(&'a self, target: &'a Rc<Sized>) -> ExpandedName<'a> {
        target.name.expanded()
    }

    fn create_element(
        &self,
        name: QualName,
        attributes: Vec<Attribute>,
        flags: ElementFlags,
    ) -> Rc<Sized> {
        self.size
            .set(self.size.get().saturating_add(1 + attributes.len()));
        Sized::new(name, flags.mathml_annotation_xml_integration_point)
    }

    fn create_comment(&self, _text: StrTendril) -> Rc<Sized> {
        self.size.set(self.size.get().saturating_add(1));
        Self::other_node()
    }

    fn create_pi(&self, _target: StrTendril, _data: StrTendril) -> Rc<Sized> {
        self.size.set(self.size.get().saturating_add(1));
        Self::other_node()
    }

    fn get_template_contents(&self, target: &Rc<Sized>) -> Rc<Sized> {
        target.clone()
    }

    fn same_node(&self, x: &Rc<Sized>, y: &Rc<Sized>) -> bool {
        Rc::ptr_eq(x, y)
    }

    fn is_mathml_annotation_xml_integration_point(&self, target: &Rc<Sized>) -> bool {
        target.mathml_annotation_xml_integration_point
    }

    fn parse_error(&self, _message: Cow<'static, str>) {}
    fn set_quirks_mode(&self, _mode: QuirksMode) {}
    fn append(&self, parent: &Rc<Sized>, child: NodeOrText<Rc<Sized>>) {
        match child {
            NodeOrText::AppendNode(node) => {
                node.place(parent, parent.children.get(), parent.ends_in_text.get());
                parent.ends_in_text.set(false);
            }
            // Text joins the text it follows.
            NodeOrText::AppendText(_) => {
                if !parent.ends_in_text.replace(true) {
                    parent.children.set(parent.children.get().saturating_add(1));
                }
            }
        }
    }

    fn append_before_sibling(&self, sibling: &Rc<Sized>, child: NodeOrText<Rc<Sized>>) {
        let Some(parent) = sibling.parent.borrow().upgrade() else {
            return;
        };
        let before = sibling.before.get();
        self.work.set(self.work.get().saturating_add(before + 1));
        match child {
            NodeOrText::AppendNode(node) => {
                node.place(&parent, before, sibling.after_text.get());
                sibling.after_text.set(false);
            }
            // Text joins the text just before it.
            NodeOrText::AppendText(_) if sibling.after_text.get() => return,
            NodeOrText::AppendText(_) => {
                sibling.after_text.set(true);
                parent.children.set(parent.children.get().saturating_add(1));
            }
        }
        sibling.before.set(before + 1);
    }

    fn append_based_on_parent_node(
        &self,
        element: &Rc<Sized>,
        previous: &Rc<Sized>,
        child: NodeOrText<Rc<Sized>>,
    ) {
        if element.parent.borrow().upgrade().is_some() {
            self.append_before_sibling(element, child);
        } else {
            self.append(previous, child);
        }
    }

    fn append_doctype_to_document(&self, _: StrTendril, _: StrTendril, _: StrTendril) {}
    fn add_attrs_if_missing(&self, _target: &Rc<Sized>, _attributes: Vec<Attribute>) {}

    fn remove_from_parent(&self, target: &Rc<Sized>) {
        let parent = target.parent.replace(Weak::new()).upgrade();
        if let Some(parent) = parent {
            parent.children.set(parent.children.get().saturating_sub(1));
        }
    }

    /// The parser moves them only into an element it has just made, so each
    /// keeps its place among them.
    fn reparent_children(&self, node: &Rc<Sized>, new_parent: &Rc<Sized>) {
        new_parent.children.set(
            new_parent
                .children
                .get()
                .saturating_add(node.children.replace(0)),
        );
        new_parent
            .ends_in_text
            .set(node.ends_in_text.replace(false));
    }
}

/// Elements whose content is never read.
pub const HIDDEN_ELEMENTS: &[&str] = &[
    "head", "iframe", "noscript", "script", "style", "svg", "template", "textarea", "title",
];
/// Where a link may lead: the web or an address.
const LINK_SCHEMES: [&str; 3] = ["http", "https", "mailto"];
/// The addresses a sanitized body keeps: where a link may lead, and `cid`,
/// by which an image names a part of its own message. No link follows one.
const URL_SCHEMES: [&str; 4] = ["http", "https", "mailto", "cid"];
/// The style properties a sanitized body keeps: those that hide text, those
/// that make it bold, italic, struck through or centered, and the background
/// color that draws a link as a button. None of them can load anything.
const STYLE_PROPERTIES: [&str; 12] = [
    "display",
    "visibility",
    "font-weight",
    "font-style",
    "text-decoration",
    "text-decoration-line",
    "text-align",
    "background-color",
    // Only as `spacing::normalize` writes them.
    "margin-top",
    "margin-bottom",
    "border-top",
    "border-bottom",
];

/// The declarations of `tag`'s style, each property and value in lowercase,
/// the value without `!important`, which changes nothing here; ammonia
/// writes it `! important`.
pub(crate) fn declarations(tag: &Tag) -> impl Iterator<Item = (String, String)> + '_ {
    tag.attrs
        .iter()
        .filter(|attribute| &*attribute.name.local == "style")
        .flat_map(|attribute| attribute.value.split(';'))
        .filter_map(|declaration| {
            let (property, value) = declaration.split_once(':')?;
            let value = value.split('!').next().unwrap_or("").trim();
            Some((
                property.trim().to_ascii_lowercase(),
                value.to_ascii_lowercase(),
            ))
        })
}

/// Whether the sender hid an element with what it holds: with the `hidden`
/// attribute, or a style of `display: none` or `visibility: hidden`, as a
/// newsletter's preview text is hidden, or a letter slipped into a word.
pub(crate) fn hides(tag: &Tag) -> bool {
    tag.attrs
        .iter()
        .any(|attribute| &*attribute.name.local == "hidden")
        || declarations(tag).any(|(property, value)| match property.as_str() {
            "display" => value == "none",
            "visibility" => matches!(value.as_str(), "hidden" | "collapse"),
            _ => false,
        })
}

/// An element whose content is left out, or set apart, until it ends: its
/// name, and how many elements of that name opened within it are still
/// open, so that the end of one of those does not end it.
#[derive(Debug, Default)]
pub(crate) struct Skipping(Option<(String, usize)>);

impl Skipping {
    /// Whether an element is being skipped.
    pub(crate) fn active(&self) -> bool {
        self.0.is_some()
    }

    /// Skips the element `name` that starts now.
    pub(crate) fn start(&mut self, name: &str) {
        self.0 = Some((name.to_owned(), 0));
    }

    /// Notes `tag` starting within the element skipped. A void element has no
    /// end to wait for.
    pub(crate) fn open(&mut self, tag: &Tag) {
        let name = &*tag.name;
        if let Some((skipped, nested)) = &mut self.0
            && skipped == name
            && !VOID_ELEMENTS.contains(&name)
        {
            *nested += 1;
        }
    }

    /// Notes the end of an element `name`; the skipped one's ends the skip.
    pub(crate) fn close(&mut self, name: &str) {
        if let Some((skipped, nested)) = &mut self.0
            && skipped == name
        {
            if *nested == 0 {
                self.0 = None;
            } else {
                *nested -= 1;
            }
        }
    }
}
/// Elements that start and end a block of their own.
pub const BLOCK_ELEMENTS: &[&str] = &[
    "address",
    "article",
    "aside",
    "center",
    "dd",
    "div",
    "dl",
    "dt",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "main",
    "nav",
    "p",
    "section",
    "table",
    "tbody",
    "tfoot",
    "thead",
    "tr",
];
/// Elements that have no content and no end tag.
pub const VOID_ELEMENTS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];
/// Deeper quotes and lists keep the prefix and indent of this level.
const MAX_TEXT_DEPTH: usize = 8;

/// Plain text from an HTML body, for recipients who can only receive text.
/// Blocks are separated by a blank line, and line breaks, list items and
/// quotes are kept. A link is written as its text followed by `<url>`. Hidden
/// content and images are dropped, and nothing is cut short.
pub(crate) fn to_text(html: &str) -> String {
    text_of(html, Links::WithAddress)
}

/// An HTML body's words as the local search index keeps them: its text as
/// [`to_text`] writes it, without the addresses its links lead to, which can
/// sign someone in or unsubscribe them.
pub(crate) fn searchable_text(html: &str) -> String {
    text_of(html, Links::TextOnly)
}

fn text_of(html: &str, links: Links) -> String {
    let builder = TextBuilder {
        links,
        ..TextBuilder::default()
    };
    let tokenizer = Tokenizer::new(TextSink(RefCell::new(builder)), TokenizerOpts::default());
    let input = BufferQueue::default();
    input.push_back(StrTendril::from_slice(html));
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    tokenizer.sink.0.take().finish()
}

/// What a link becomes in text.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Links {
    /// Its text, followed by the address it leads to.
    #[default]
    WithAddress,
    /// Its text alone.
    TextOnly,
}

struct TextSink(RefCell<TextBuilder>);

impl TokenSink for TextSink {
    type Handle = ();

    fn process_token(&self, token: Token, _line_number: u64) -> TokenSinkResult<()> {
        let mut text = self.0.borrow_mut();
        match token {
            Token::TagToken(tag) => return text.tag(&tag),
            Token::CharacterTokens(characters) => text.characters(&characters),
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

#[derive(Default)]
struct TextBuilder {
    /// The finished blocks.
    out: String,
    /// The block being written.
    block: String,
    /// Whether a space separates the next word from the last one.
    space: bool,
    /// The hidden element being skipped, or the one the sender hid.
    hidden: Skipping,
    /// How many `<blockquote>` elements are open.
    quote_depth: usize,
    /// Open lists: `None` for bullets, or the next number.
    lists: Vec<Option<u32>>,
    /// The marker of the list item whose first block is being written.
    item: Option<String>,
    /// Whether the last block was a list item, so the next one follows it
    /// on the next line.
    after_item: bool,
    /// How many `<pre>` elements are open: their text keeps its spacing.
    pre_depth: usize,
    /// The open link's address, and where its text starts in `block`.
    link: Option<(String, usize)>,
    /// What links become.
    links: Links,
}

impl TextBuilder {
    fn tag(&mut self, tag: &Tag) -> TokenSinkResult<()> {
        let name = &*tag.name;
        match tag.kind {
            TagKind::StartTag => {
                self.start(name, tag);
                if tag.self_closing && !VOID_ELEMENTS.contains(&name) {
                    self.end(name);
                }
                match name {
                    "script" => TokenSinkResult::RawData(RawKind::ScriptData),
                    "style" => TokenSinkResult::RawData(RawKind::Rawtext),
                    "title" | "textarea" => TokenSinkResult::RawData(RawKind::Rcdata),
                    _ => TokenSinkResult::Continue,
                }
            }
            TagKind::EndTag => {
                self.end(name);
                TokenSinkResult::Continue
            }
        }
    }

    fn start(&mut self, name: &str, tag: &Tag) {
        if self.hidden.active() {
            self.hidden.open(tag);
            return;
        }
        if HIDDEN_ELEMENTS.contains(&name) || hides(tag) {
            // A hidden void element has nothing to skip but itself.
            if !VOID_ELEMENTS.contains(&name) {
                self.hidden.start(name);
            }
            return;
        }
        match name {
            "br" => self.line_break(),
            "hr" => {
                self.flush();
                self.push_block("---", None);
            }
            "ul" | "ol" => {
                self.flush();
                self.lists.push((name == "ol").then_some(1));
            }
            "li" => {
                self.flush();
                self.item = Some(match self.lists.last_mut() {
                    Some(Some(number)) => {
                        let marker = format!("{number}.");
                        *number = number.saturating_add(1);
                        marker
                    }
                    _ => "-".to_owned(),
                });
            }
            "blockquote" => {
                self.flush();
                self.quote_depth += 1;
            }
            "pre" => {
                self.flush();
                self.pre_depth += 1;
            }
            "a" if self.links == Links::WithAddress => {
                self.link = link_target(tag).map(|url| {
                    self.separate();
                    (url, self.block.len())
                });
            }
            "td" | "th" => self.space = !self.block.is_empty(),
            _ if BLOCK_ELEMENTS.contains(&name) => self.flush(),
            _ => {}
        }
    }

    fn end(&mut self, name: &str) {
        if self.hidden.active() {
            self.hidden.close(name);
            return;
        }
        match name {
            "ul" | "ol" => {
                self.flush();
                self.lists.pop();
                self.item = None;
            }
            "li" => {
                self.flush();
                self.item = None;
            }
            "blockquote" => {
                self.flush();
                self.quote_depth = self.quote_depth.saturating_sub(1);
            }
            "pre" if self.pre_depth > 1 => self.pre_depth -= 1,
            "pre" if self.pre_depth == 1 => self.close_pre(),
            "a" => self.end_link(),
            "br" => self.line_break(),
            _ if BLOCK_ELEMENTS.contains(&name) => self.flush(),
            _ => {}
        }
    }

    fn characters(&mut self, text: &str) {
        if self.hidden.active() {
            return;
        }
        if self.pre_depth > 0 {
            self.block.extend(
                text.chars()
                    .filter(|c| !c.is_control() || matches!(c, '\n' | '\t')),
            );
            return;
        }
        for c in text.chars() {
            if c.is_whitespace() {
                self.space = true;
            } else if !c.is_control() {
                self.separate();
                self.block.push(c);
            }
        }
    }

    /// Writes the space owed before the next word, unless the line is new.
    fn separate(&mut self) {
        if self.space && !self.block.is_empty() && !self.block.ends_with('\n') {
            self.block.push(' ');
        }
        self.space = false;
    }

    /// Ends the outermost `<pre>`, writing its text, spacing kept, as one
    /// block.
    fn close_pre(&mut self) {
        self.pre_depth = 0;
        // As in HTML, a newline right after <pre> is not content.
        let text = std::mem::take(&mut self.block);
        let text = text.strip_prefix('\n').unwrap_or(&text).trim_end();
        if !text.trim().is_empty() {
            let marker = self.item.take();
            self.push_block(text, marker);
        }
    }

    fn line_break(&mut self) {
        self.space = false;
        if self.pre_depth > 0 || !self.block.is_empty() {
            self.block.push('\n');
        }
    }

    fn end_link(&mut self) {
        let Some((url, start)) = self.link.take() else {
            return;
        };
        let text = self.block.get(start..).unwrap_or_default().trim();
        if text.is_empty() {
            self.separate();
            self.block.push('<');
            self.block.push_str(&url);
            self.block.push('>');
        } else if text != url && Some(text) != url.strip_prefix("mailto:") {
            self.block.push_str(" <");
            self.block.push_str(&url);
            self.block.push('>');
        }
    }

    fn flush(&mut self) {
        self.space = false;
        if let Some((_, start)) = &mut self.link {
            // A link that spans blocks keeps the text of its last one.
            *start = 0;
        }
        let block = std::mem::take(&mut self.block);
        let lines: Vec<&str> = block.lines().map(str::trim_end).collect();
        let text = lines.join("\n");
        let text = text.trim_matches('\n');
        if !text.is_empty() {
            let marker = self.item.take();
            self.push_block(text, marker);
        }
    }

    /// Adds a finished block, prefixed for the quotes and lists it is in.
    fn push_block(&mut self, text: &str, marker: Option<String>) {
        if !self.out.is_empty() {
            self.out.push_str(if self.after_item && marker.is_some() {
                "\n"
            } else {
                "\n\n"
            });
        }
        let quote = "> ".repeat(self.quote_depth.min(MAX_TEXT_DEPTH));
        let indent = "  ".repeat(self.lists.len().saturating_sub(1).min(MAX_TEXT_DEPTH));
        for (index, line) in text.lines().enumerate() {
            if index > 0 {
                self.out.push('\n');
            }
            self.out.push_str(&quote);
            if !self.lists.is_empty() {
                self.out.push_str(&indent);
                match (&marker, index) {
                    (Some(marker), 0) => {
                        self.out.push_str(marker);
                        self.out.push(' ');
                    }
                    _ => self.out.push_str("  "),
                }
            }
            self.out.push_str(line);
        }
        self.after_item = marker.is_some();
    }

    fn finish(mut self) -> String {
        self.end_link();
        // A <pre> still open ends with the body, unless hidden content left
        // open swallows that end as well: flush then writes what it held.
        if self.pre_depth > 0 && !self.hidden.active() {
            self.close_pre();
        }
        self.flush();
        self.out
    }
}

/// The address of a link to the web or to a mailbox; any other is dropped.
fn link_target(tag: &Tag) -> Option<String> {
    let href = tag
        .attrs
        .iter()
        .find(|attribute| &*attribute.name.local == "href")?
        .value
        .trim();
    let url = reqwest::Url::parse(href).ok()?;
    LINK_SCHEMES
        .contains(&url.scheme())
        .then(|| url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_too_costly_to_build_is_kept_as_its_text() {
        // Every tag makes the parser walk the elements open around it, so
        // forty thousand of them, one inside the other, took seconds.
        let hostile = format!("{}first<br>second &amp; third", "<div>".repeat(40_000));
        assert!(tree_cost(&hostile).work > MAX_TREE_WORK);
        assert_eq!(sanitize(&hostile), "first<br>second &amp; third");
        // A deep run that stays shallow for long is counted too, and so is
        // what an end tag in the wrong place leaves open.
        let tail = format!("{}{}", "<div>".repeat(4_000), "<p>x".repeat(5_100));
        assert!(tree_cost(&tail).work > MAX_TREE_WORK);
        for left_open in ["<div><table><td></div>", "<b><div></b>", "<p><button></p>"] {
            let nested = left_open.repeat(20_000);
            assert!(tree_cost(&nested).work > MAX_TREE_WORK, "{left_open}");
        }

        // What real mail nests and repeats is built as before: elements
        // closed in order, and those HTML lets a sender leave open.
        let deep = format!("{}deep{}", "<div>".repeat(4_096), "</div>".repeat(4_096));
        assert!(sanitize(&deep).starts_with("<div><div>"));
        for unclosed in [
            "<p>line<p>next<li>item<li>more<tr><td>cell<td>next<br>",
            "<ul><li>one<li>two</ul><p>after",
            "<table><tr><td>a<td>b<tr><td>c</table>",
            "<div><p>open</div>",
        ] {
            let body = unclosed.repeat(20_000);
            assert!(tree_cost(&body).work < MAX_TREE_WORK / 10, "{unclosed}");
        }
        let newsletter = "<table><tr><td><p><b>word</b></p></td></tr></table>".repeat(20_000);
        assert!(tree_cost(&newsletter).work < MAX_TREE_WORK / 10);
        assert!(sanitize(&newsletter).contains("<b>word</b>"));
    }

    #[test]
    fn a_tree_far_larger_than_its_markup_is_kept_as_its_text() {
        // Each paragraph gets a copy of every `<b>` left open before it: a
        // million elements from two thousand tags.
        let mut hostile = String::from("<p>");
        for id in 0..1_000 {
            hostile.push_str(&format!("<b id={id}>"));
        }
        hostile.push_str(&"word</p><p>".repeat(1_000));
        let cost = tree_cost(&hostile);
        assert!(cost.work < MAX_TREE_WORK && cost.size > MAX_TREE_SIZE);
        let kept = sanitize(&hostile);
        assert!(kept.starts_with("word<br>"), "{}", &kept[..40]);
        assert!(kept.len() < hostile.len());
        // The copies are counted wherever the parser makes them, in a table
        // as well, where it moves them out before the table.
        let mut in_table = String::from("<table>");
        for id in 0..1_000 {
            in_table.push_str(&format!("<b id={id}>"));
        }
        in_table.push_str(&"<tr>word".repeat(1_000));
        assert!(tree_cost(&in_table).size > MAX_TREE_SIZE);

        // Telling whether two of them are alike costs the parser a copy of
        // the attributes of both, for each pair.
        let mut compared = String::new();
        for id in 0..3_000 {
            compared.push_str(&format!("<b id={id} a=1 b=2 c=3 d=4 e=5 f=6 g=7>"));
        }
        assert!(tree_cost(&compared).work > MAX_TREE_WORK);
        assert_eq!(sanitize(&format!("{compared}word")), "word");

        // What real mail leaves open is built as before: the parser keeps
        // three copies at most of elements that are alike, and compares
        // with no more.
        let unclosed = "<p><b>title<font color=\"red\">word</p>".repeat(1_000);
        assert!(tree_cost(&unclosed).size < MAX_TREE_SIZE / 10);
        assert!(sanitize(&unclosed).ends_with("<b>titleword</b></b></b></b></p>"));
        let newsletter = "<table><tr><td><p><b>word</b></p></td></tr></table>".repeat(20_000);
        assert!(tree_cost(&newsletter).size < MAX_TREE_SIZE / 2);
        let fonts = "<p><font face=\"a\" size=\"2\" color=\"red\">word</p>".repeat(1_500);
        let (cost, before) = (
            tree_cost(&fonts),
            tree_cost(&"<p><b>word</p>".repeat(1_500)),
        );
        assert!(cost.work < before.work * 11 / 10);
        let links: String = (0..20_000)
            .map(|id| format!("<p><font face=\"a\" size=\"2\"><a href=\"https://e.x/{id}\" style=\"color: red\">link</a></font></p>"))
            .collect();
        let cost = tree_cost(&links);
        assert!(cost.work < MAX_TREE_WORK / 10 && cost.size < MAX_TREE_SIZE);
        // A character of several bytes may fall where two pieces meet.
        assert!(sanitize(&"<p>añ€😀</p>".repeat(1_000)).ends_with("<p>añ€😀</p>"));
    }

    #[test]
    fn comments_between_words_count_toward_the_tree() {
        // A comment is a node of the tree, and keeps the words on either side
        // of it apart, two more: two million of them took nearly a gigabyte.
        let hostile = "x<!>".repeat(MAX_TREE_SIZE + 1_000);
        assert!(tree_cost(&hostile).size > MAX_TREE_SIZE);
        let kept = sanitize(&hostile);
        assert!(
            kept.starts_with("xxx") && !kept.contains('<'),
            "{}",
            &kept[..40]
        );

        // What real mail comments, as the conditional markup for Outlook, is
        // built as before.
        let conditional = "<!--[if mso]><table><tr><td><![endif]--><p>word</p>\
                           <!--[if mso]></td></tr></table><![endif]-->"
            .repeat(2_000);
        assert!(tree_cost(&conditional).size < MAX_TREE_SIZE / 10);
        assert!(sanitize(&conditional).contains("<p>word</p>"));
    }

    #[test]
    fn text_under_an_open_formatting_element_counts_the_walk_down_to_it() {
        // Before each run of text the parser walks from the innermost element
        // open down to the last `<b>` or `<font>` left open, and each line
        // break ends a run: under six thousand elements, four hundred
        // thousand of them took a second.
        let hostile = format!("<b>{}{}", "<div>".repeat(6_000), "\n".repeat(4_000));
        assert!(tree_cost(&hostile).work > MAX_TREE_WORK);
        assert!(!sanitize(&hostile).contains("<div>"));
        // With none of them open, the same text walks nowhere.
        let plain = format!("{}{}", "<div>".repeat(6_000), "\n".repeat(4_000));
        assert!(tree_cost(&plain).work < MAX_TREE_WORK);

        // Real mail that sets a whole layout in one font stays far under.
        let font = format!(
            "<font face=\"Arial\">{}</font>",
            "<table><tr><td><p>line\nline\nline</p></td></tr></table>\n".repeat(5_000)
        );
        assert!(tree_cost(&font).work < MAX_TREE_WORK / 10);
    }

    #[test]
    fn what_a_table_holds_outside_its_cells_costs_where_it_goes() {
        // Markup in a table but outside its cells goes before the table, and
        // the tree looks for the table among what holds it, from the first,
        // each time: a hundred thousand line breaks took a second and a half.
        let hostile = format!("<table>{}", "<br>".repeat(10_000));
        assert!(tree_cost(&hostile).work > MAX_TREE_WORK);
        assert!(!sanitize(&hostile).contains("<table"));
        // Text that goes there costs the same, though it joins the text before.
        let text = format!("<table>{}", "<br>".repeat(5_000)) + &"x<!---->".repeat(5_000);
        assert!(tree_cost(&text).work > MAX_TREE_WORK);

        // What real mail leaves outside its cells, a hidden line here and
        // there, is built as before.
        let stray = "<table><span style=\"display:none\">hidden</span>\
                     <tr><td>cell</td></tr></table>"
            .repeat(1_000);
        assert!(tree_cost(&stray).work < MAX_TREE_WORK / 10);
        assert!(sanitize(&stray).contains("<td>cell</td>"));
    }

    #[test]
    fn a_drawing_goes_with_everything_in_it() {
        // An SVG's labels are not words of the message, whether it is read
        // as text or kept as sanitized HTML.
        let html = "<p>Hello</p><svg><text>drawn label</text></svg><p>Bye</p>";
        assert_eq!(to_text(html), "Hello\n\nBye");
        let clean = sanitize(html);
        assert!(!clean.contains("drawn label"), "{clean}");
    }

    #[test]
    fn text_follows_paragraphs_and_line_breaks() {
        // The shape the desktop sends for what was typed.
        assert_eq!(
            to_text("<p>Hi Alex,<br>How are you?</p>\n<p>See you Thursday.</p>"),
            "Hi Alex,\nHow are you?\n\nSee you Thursday."
        );
        assert_eq!(
            to_text("<div>a   b\n\tc</div><div>Fish &amp; chips &lt;3</div>"),
            "a b c\n\nFish & chips <3"
        );
        assert_eq!(to_text("Bare <i>text</i>, no block"), "Bare text, no block");
    }

    #[test]
    fn text_starts_a_block_wherever_the_desktop_reader_does() {
        assert_eq!(
            to_text(
                "<dl><dt>Term</dt><dd>One</dd><dd>Two</dd></dl><nav>Menu</nav>Intro<h2>Title</h2>Body"
            ),
            "Term\n\nOne\n\nTwo\n\nMenu\n\nIntro\n\nTitle\n\nBody"
        );
    }

    #[test]
    fn text_keeps_lists_quotes_and_preformatted_lines() {
        assert_eq!(
            to_text("<ul><li>one</li><li>two<ol><li>first</li><li>second</li></ol></li></ul>"),
            "- one\n- two\n  1. first\n  2. second"
        );
        assert_eq!(
            to_text(
                "<p>Reply</p><blockquote><p>Original</p>\
                 <blockquote><p>Older</p></blockquote></blockquote>"
            ),
            "Reply\n\n> Original\n\n> > Older"
        );
        assert_eq!(
            to_text("<pre>\n  indented\n    code</pre><p>after</p>"),
            "  indented\n    code\n\nafter"
        );
        // Hostile nesting keeps the prefix of the deepest level kept.
        let deep = format!(
            "{}deep{}",
            "<blockquote>".repeat(40),
            "</blockquote>".repeat(40)
        );
        assert_eq!(to_text(&deep), format!("{}deep", "> ".repeat(8)));
    }

    #[test]
    fn a_pre_left_open_ends_with_the_body() {
        assert_eq!(
            to_text("<p>a</p><pre><pre>\n  x  \n    y  "),
            "a\n\n  x  \n    y"
        );
        // Hidden content left open keeps the <pre> open too, so its text
        // ends as an ordinary block.
        assert_eq!(to_text("<pre>\n  x  \n  y<script>z"), "  x\n  y");
    }

    #[test]
    fn text_names_where_links_go_and_drops_hidden_content() {
        assert_eq!(
            to_text(concat!(
                r#"<p>See <a href="https://proton.me">Proton</a>, "#,
                r#"<a href="https://example.org/">https://example.org/</a>, "#,
                r#"<a href="mailto:ana@example.org">ana@example.org</a> and "#,
                r#"<a href="javascript:evil()">this</a>.</p>"#
            )),
            "See Proton <https://proton.me/>, https://example.org/, ana@example.org and this."
        );
        assert_eq!(
            to_text(concat!(
                "<head><title>Title</title><style>p { color: red }</style></head>",
                "<script>document.write('<p>no</p>')</script>",
                r#"<p>Visible<img src="https://track.example/p.gif" alt="pixel"></p>"#
            )),
            "Visible"
        );
    }

    #[test]
    fn searchable_text_keeps_what_links_say_and_not_where_they_go() {
        assert_eq!(
            searchable_text(concat!(
                r#"<p><a href="https://example.test/reset?token=s3cret">Reset your password</a>, "#,
                r#"<a href="https://example.test/u?id=42"></a>or write to "#,
                r#"<a href="mailto:ana@example.org">ana@example.org</a>.</p>"#,
                r#"<img src="https://track.example/p.gif?u=42">"#
            )),
            "Reset your password, or write to ana@example.org."
        );
    }

    #[test]
    fn scripts_handlers_and_script_links_go_while_formatting_stays() {
        let clean = sanitize(concat!(
            "<p>Dear <b>Ana</b>,<SCRIPT>steal(document.cookie)</SCRIPT></p>",
            r#"<a href="JavaScript:steal()">open</a>"#,
            r#"<img src="https://img.example/logo.png" onerror="steal()" onload="steal()">"#,
            r#"<div onclick="steal()" onmouseover="steal()"><em>Totals</em></div>"#,
        ));
        for kept in ["<b>Ana</b>", "open</a>", "<img", "<em>Totals</em>"] {
            assert!(clean.contains(kept), "{kept} was lost: {clean}");
        }
        let lower = clean.to_lowercase();
        for gone in [
            "<script",
            "steal",
            "javascript:",
            "onerror",
            "onload",
            "onclick",
            "onmouseover",
        ] {
            assert!(!lower.contains(gone), "{gone} survived: {clean}");
        }
    }

    #[test]
    fn a_web_link_keeps_its_address_and_shares_nothing_with_it() {
        let clean = sanitize(r#"<a href="https://example.org/report?q=1">the report</a>"#);
        assert!(
            clean.contains(r#"href="https://example.org/report?q=1""#),
            "{clean}"
        );
        // The page it opens gets no hold on this one, nor learns where it
        // was opened from.
        assert!(clean.contains(r#"rel="noopener noreferrer""#), "{clean}");
        assert!(clean.contains(">the report</a>"), "{clean}");
    }

    #[test]
    fn links_lead_only_to_the_web_or_an_address() {
        let clean = sanitize(concat!(
            r#"<a href="https://proton.me">web</a><a href="mailto:ana@example.org">mail</a>"#,
            r#"<a href="ssh://host">shell</a><a href="magnet:?xt=urn:btih:x">torrent</a>"#,
            r#"<a href="webcal://cal.example/x">calendar</a><a href="sms:+123">text</a>"#,
            r#"<a href="/account/reset">relative</a><a href="ftp://files.example">files</a>"#,
        ));

        assert!(clean.contains(r#"href="https://proton.me""#), "{clean}");
        assert!(
            clean.contains(r#"href="mailto:ana@example.org""#),
            "{clean}"
        );
        for gone in [
            "ssh:",
            "magnet:",
            "webcal:",
            "sms:",
            "/account/reset",
            "ftp:",
        ] {
            assert!(!clean.contains(gone), "{gone} survived: {clean}");
        }
        // Only the destination goes; the words stay readable.
        for text in ["shell", "torrent", "calendar", "relative"] {
            assert!(clean.contains(text), "{text} was lost: {clean}");
        }
    }

    #[test]
    fn keeps_what_hides_text_or_styles_it_and_no_other_style() {
        let clean = sanitize(
            "<p style=\"color:red; display:none; background:url(https://t.example/x)\" \
             onclick=\"steal()\">a</p><span hidden title=\"t\">b</span>\
             <div style=\"font-weight:700; font-style:italic; text-decoration:line-through; \
             text-align:center; font-family:Comic Sans\">c</div>\
             <table><tr><td bgcolor=\"#07f\" style=\"background-color:#07f; \
             background-image:url(https://t.example/b.png)\">d</td></tr></table>",
        );
        for kept in [
            "display",
            "hidden",
            "font-weight",
            "font-style",
            "line-through",
            "text-align",
            "bgcolor",
            "background-color",
        ] {
            assert!(clean.contains(kept), "{kept} was lost: {clean}");
        }
        assert!(!clean.contains("font-family"), "{clean}");
        assert!(!clean.contains("background-image"), "{clean}");
        for gone in ["red", "url(", "onclick", "steal"] {
            assert!(!clean.contains(gone), "{gone} survived: {clean}");
        }
    }

    #[test]
    fn margins_padding_and_borders_come_through_only_as_what_the_readers_use() {
        let clean = sanitize(
            "<p style=\"margin:0; color:red\">a</p>\
             <div style=\"padding-bottom:8px !important; margin-left:-999px\">b</div>\
             <table style=\"border-top:1px solid #ddd\"><tr>\
             <td style=\"border:1px solid #333\">c</td></tr></table>\
             <p style=\"/* x */margin-top:-50px\">d</p>",
        );
        for kept in [
            "<p style=\"margin-top:0;margin-bottom:0\">a</p>",
            "<div style=\"margin-bottom:1em\">b</div>",
            "<table style=\"border-top:1px solid\">",
            "<p style=\"margin-top:0\">d</p>",
        ] {
            assert!(clean.contains(kept), "{kept} is not in {clean}");
        }
        for gone in ["red", "-999", "#333", "#ddd", "-50", "/*"] {
            assert!(!clean.contains(gone), "{gone} survived: {clean}");
        }
    }

    #[test]
    fn tells_text_the_sender_hid() {
        let tag = |attributes: &str| {
            let html = format!("<p {attributes}>");
            let mut found = None;
            let sink = TagSink(RefCell::new(&mut found));
            let tokenizer = Tokenizer::new(sink, TokenizerOpts::default());
            let input = BufferQueue::default();
            input.push_back(StrTendril::from_slice(&html));
            let _ = tokenizer.feed(&input);
            tokenizer.end();
            found.expect("a tag")
        };
        for hidden in [
            "hidden",
            "style='display:none'",
            "style='DISPLAY : None !IMPORTANT'",
            "style='display:none ! important'",
            "style='color: red; visibility: hidden'",
            "style='visibility:collapse'",
        ] {
            assert!(hides(&tag(hidden)), "{hidden}");
        }
        for shown in [
            "style='display:block'",
            "style='display:none-ish'",
            "style='max-height:0; overflow:hidden'",
            "style='visibility'",
            "title='display:none'",
        ] {
            assert!(!hides(&tag(shown)), "{shown}");
        }
    }

    /// Keeps the first tag a tokenizer reads.
    struct TagSink<'a>(RefCell<&'a mut Option<Tag>>);

    impl TokenSink for TagSink<'_> {
        type Handle = ();

        fn process_token(&self, token: Token, _line_number: u64) -> TokenSinkResult<()> {
            if let Token::TagToken(tag) = token {
                self.0.borrow_mut().get_or_insert(tag);
            }
            TokenSinkResult::Continue
        }
    }

    #[test]
    fn plain_text_leaves_out_what_the_sender_hid() {
        assert_eq!(
            to_text(
                "<div style='display:none'>Preview<div>nested</div>still hidden</div>\
                 <p>Pay<span style='display:none'>x</span>Pal<br hidden>here</p>"
            ),
            "PayPalhere"
        );
    }

    #[test]
    fn keeps_the_address_of_an_image_within_the_message_and_follows_no_link_to_one() {
        let clean = sanitize(
            "<img src=\"cid:logo@example.com\"><a href=\"cid:logo@example.com\">part</a>\
             <img src=\"data:image/png;base64,AAAA\"><img src=\"file:///etc/passwd\">",
        );
        assert!(clean.contains("src=\"cid:logo@example.com\""), "{clean}");
        assert!(
            !clean.contains("data:") && !clean.contains("file:"),
            "{clean}"
        );
        // A link to a part leads nowhere a reader would follow.
        assert_eq!(to_text(&clean), "part");
    }

    #[test]
    fn drops_hidden_elements_with_their_text() {
        let clean = sanitize(
            "<head><title>Hidden subject</title></head><p>Visible</p><noscript>Hidden</noscript>",
        );
        assert!(clean.contains("Visible"));
        assert!(!clean.contains("Hidden"));
    }

    #[test]
    fn recognizes_html_with_charset_parameters() {
        assert!(is_html_mime("text/html"));
        assert!(is_html_mime("Text/HTML; charset=UTF-8"));
        assert!(!is_html_mime("text/html-extra"));
        assert!(!is_html_mime("text/plain"));
    }
}

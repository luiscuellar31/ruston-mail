use super::*;

/// One line per block: kind, quote depth as `>`, and its text.
fn outline(html: &str) -> Vec<String> {
    let text = |spans: &[RichSpan]| spans.iter().map(|s| s.text.as_str()).collect::<String>();
    parse(html)
        .blocks
        .iter()
        .map(|block| {
            let line = match &block.kind {
                BlockKind::Paragraph(spans) => format!("p {}", text(spans)),
                BlockKind::Heading { level, spans } => format!("h{level} {}", text(spans)),
                BlockKind::ListItem {
                    marker,
                    depth,
                    spans,
                } => format!("li{depth} {} {}", marker.label(), text(spans)),
                BlockKind::Preformatted(content) => format!("pre {content}"),
                BlockKind::Image { description, .. } => format!("img {description}"),
                BlockKind::Rule => "hr".to_owned(),
                BlockKind::Table(rows) => {
                    let rows: Vec<String> = rows
                        .iter()
                        .map(|row| {
                            let cells: Vec<String> =
                                row.cells.iter().map(|cell| text(cell)).collect();
                            cells.join("|")
                        })
                        .collect();
                    format!("table {}", rows.join(" / "))
                }
                BlockKind::Columns(columns) => {
                    let columns: Vec<String> = columns
                        .iter()
                        .map(|cell| {
                            let lines: Vec<String> = cell
                                .iter()
                                .map(|block| match &block.kind {
                                    BlockKind::Paragraph(spans) => text(spans),
                                    other => format!("{other:?}"),
                                })
                                .collect();
                            lines.join("/")
                        })
                        .collect();
                    format!("columns {}", columns.join(" | "))
                }
            };
            format!("{}{line}", ">".repeat(usize::from(block.quote_depth)))
        })
        .collect()
}

fn spans(html: &str) -> Vec<RichSpan> {
    match parse(html)
        .blocks
        .into_iter()
        .next()
        .map(|block| block.kind)
    {
        Some(BlockKind::Paragraph(spans)) => spans,
        other => panic!("expected a paragraph, got {other:?}"),
    }
}

/// Each block's text, a heading's after `#`, with `+` before a paragraph
/// that follows the one before it closely.
fn lines(html: &str) -> Vec<String> {
    let text = |spans: &[RichSpan]| spans.iter().map(|s| s.text.as_str()).collect::<String>();
    parse(html)
        .blocks
        .iter()
        .map(|block| {
            let line = match &block.kind {
                BlockKind::Paragraph(spans) => text(spans),
                BlockKind::Heading { spans, .. } => format!("# {}", text(spans)),
                other => format!("{other:?}"),
            };
            format!("{}{line}", if block.joined { "+" } else { "" })
        })
        .collect()
}

#[test]
fn lines_the_sender_set_without_room_follow_each_other() {
    // A booking's date under its label, set with margins of none, however
    // long the lines.
    assert_eq!(
        lines(
            "<table><tr><th>\
             <p style='margin:0'>Tuesday,</p>\
             <p style='margin:0;margin-bottom:0px !important'>Oct 24, 2017</p>\
             <p style='margin:0'>Check in anytime after 3PM, or ask the host to arrange \
             a later arrival if your flight lands after dark</p>\
             </th></tr></table>"
        ),
        [
            "Tuesday,",
            "+Oct 24, 2017",
            "+Check in anytime after 3PM, or ask the host to arrange a later arrival \
             if your flight lands after dark",
        ]
    );
    // Paragraphs keep the room a browser gives them.
    assert_eq!(
        lines("<p>Hi Alex,</p><p>See you Thursday.</p>"),
        ["Hi Alex,", "See you Thursday."]
    );
    // Lines written as bare blocks, as Gmail and Apple Mail write them,
    // with a blank one between paragraphs.
    assert_eq!(
        lines(
            "<div>Hi Alex,</div><div><br></div><div>Thanks for the notes.</div>\
             <div>Best,</div><div>Ana</div>"
        ),
        ["Hi Alex,", "Thanks for the notes.", "+Best,", "+Ana"]
    );
    // A long one in a bare block keeps its room, unless a style says none.
    let long = "word ".repeat(20);
    let long = long.trim();
    assert_eq!(
        lines(&format!("<div>{long}</div><div>{long}</div>")),
        [long, long]
    );
    assert_eq!(
        lines(&format!(
            "<div style='margin:0'>{long}</div><div style='margin:0'>{long}</div>"
        )),
        [long.to_owned(), format!("+{long}")]
    );
}

#[test]
fn room_stays_between_rows_headings_quotes_and_after_a_spacer() {
    // A spacer's padding, and a blank line of `&nbsp;`, leave room.
    assert_eq!(
        lines(
            "<p style='margin:0'>A</p><div style='padding-bottom:8px'></div>\
             <p style='margin:0'>B</p>"
        ),
        ["A", "B"]
    );
    assert_eq!(
        lines("<div>A</div><div>&nbsp;</div><div>B</div>"),
        ["A", "B"]
    );
    // Rows and cells keep the room of paragraphs.
    assert_eq!(
        lines("<table><tr><td>One</td></tr><tr><td>Two</td></tr></table>"),
        ["One", "Two"]
    );
    // Headings and quotes are never set tight.
    assert_eq!(
        lines("<div>Total</div><h2 style='margin:0'>$65</h2><div>Paid</div>"),
        ["Total", "# $65", "Paid"]
    );
    assert_eq!(
        lines("<p style='margin:0'>A</p><blockquote><p style='margin:0'>B</p></blockquote>"),
        ["A", "B"]
    );
}

#[test]
fn lines_a_sender_draws_between_sections_show() {
    assert_eq!(
        outline(
            "<p>Booked</p><table style='border-top:1px solid #ddd'><tr><td>Address</td>\
             </tr></table><div style='border-bottom:1px solid'>Guests</div><p>After</p>"
        ),
        ["p Booked", "hr", "p Address", "p Guests", "hr", "p After"]
    );
    // None before anything, none that ends the body, never two in a row.
    assert_eq!(
        outline(
            "<div style='border-top:1px solid'>First</div><hr>\
             <div style='border-top:1px solid'>Second</div>\
             <div style='border-bottom:1px solid'>Last</div>"
        ),
        ["p First", "hr", "p Second", "p Last"]
    );
    // A box, as a button is drawn, is no line; a table of data keeps its own,
    // and the line above it.
    assert_eq!(
        outline(
            "<p>A</p><div style='border:1px solid'>Boxed</div>\
             <table style='border-top:1px solid'><tr><th>Item</th><th>Price</th></tr>\
             <tr><td style='border-top:1px solid'>Tea</td>\
             <td style='border-top:1px solid'>$3</td></tr></table>"
        ),
        ["p A", "p Boxed", "hr", "table Item|Price / Tea|$3"]
    );
    // A line inside a table of data goes with its grid, and takes nothing
    // that follows the table with it.
    assert_eq!(
        outline(
            "<table><tr><th>Item</th><th>Price</th></tr>\
             <tr><td style='border-top:1px solid'>Tea</td><td>$3</td></tr></table><p>Last</p>"
        ),
        ["table Item|Price / Tea|$3", "p Last"]
    );
    // A row whose cells have lines under them has one, after the row.
    assert_eq!(
        outline(
            "<table><tr><td style='border-bottom:1px solid'>Name</td>\
             <td style='border-bottom:1px solid'>Ana</td></tr><tr><td>Total</td></tr></table>"
        ),
        ["p Name Ana", "hr", "p Total"]
    );
}

#[test]
fn short_cells_a_row_sets_side_by_side_read_as_columns() {
    // A booking's check-in beside its checkout, a picture between them.
    assert_eq!(
        outline(
            "<table><tr><th><p style='margin:0'>Tuesday,</p><p style='margin:0'>Oct 24</p></th>\
             <th><img src='https://example.com/slash.png' alt=''></th>\
             <th><p>Friday,</p><p>Oct 27</p></th></tr></table>"
        ),
        ["columns Tuesday,/Oct 24 | Friday,/Oct 27"]
    );
    // An address beside the link to it, with the line under the row.
    assert_eq!(
        outline(
            "<p>Before</p><table><tr><td style='border-bottom:1px solid'><p>Address</p>\
             <p>650 Street</p></td><td style='border-bottom:1px solid'>\
             <p><a href='https://example.com/map'>Get directions</a></p></td></tr></table>\
             <p>After</p>"
        ),
        [
            "p Before",
            "columns Address/650 Street | Get directions",
            "hr",
            "p After"
        ]
    );
    // Their lines keep how closely they follow one another.
    let body = parse(
        "<table><tr><td><p style='margin:0'>A</p><p style='margin:0'>B</p></td>\
         <td><p>C</p></td></tr></table>",
    );
    let [
        RichBlock {
            kind: BlockKind::Columns(columns),
            ..
        },
    ] = &body.blocks[..]
    else {
        panic!("one row of columns: {:?}", body.blocks);
    };
    let joined: Vec<Vec<bool>> = columns
        .iter()
        .map(|cell| cell.iter().map(|block| block.joined).collect())
        .collect();
    assert_eq!(joined, [vec![false, true], vec![false]]);
    assert_eq!(body.plain_text(), "A\nB\nC\n");
}

#[test]
fn rows_that_are_not_a_few_short_cells_read_as_before() {
    for (html, outlined) in [
        // One cell with text, however many around it.
        (
            "<table><tr><td><p>Only</p></td><td></td></tr></table>",
            vec!["p Only"],
        ),
        // Text running on from cell to cell reads on one line, as before.
        (
            "<table><tr><td>Name</td><td>Ana</td></tr></table>",
            vec!["p Name Ana"],
        ),
        // Two rows.
        (
            "<table><tr><td><p>A</p></td><td><p>B</p></td></tr>\
             <tr><td><p>C</p></td></tr></table>",
            vec!["p A", "p B", "p C"],
        ),
        // A picture, a heading or a table within.
        (
            "<table><tr><td><p>A</p></td><td><img src='cid:logo' alt='Logo'></td></tr></table>",
            vec!["p A", "img Logo"],
        ),
        (
            "<table><tr><td><h2>A</h2></td><td><p>B</p></td></tr></table>",
            vec!["h2 A", "p B"],
        ),
        (
            "<table><tr><td><p>A</p></td><td><table><tr><td><p>B</p></td></tr></table>\
             </td></tr></table>",
            vec!["p A", "p B"],
        ),
    ] {
        assert_eq!(outline(html), outlined, "{html}");
    }
    // A cell of more than a few short lines.
    let long = "word ".repeat(30);
    let long = long.trim();
    assert_eq!(
        outline(&format!(
            "<table><tr><td><p>A</p></td><td><p>{long}</p></td></tr></table>"
        )),
        ["p A".to_owned(), format!("p {long}")]
    );
    // Five cells.
    assert_eq!(
        outline(
            "<table><tr><td><p>1</p></td><td><p>2</p></td><td><p>3</p></td>\
             <td><p>4</p></td><td><p>5</p></td></tr></table>"
        ),
        ["p 1", "p 2", "p 3", "p 4", "p 5"]
    );
}

#[test]
fn styled_runs_share_one_long_link_target() {
    let target = format!("https://example.test/{}", "x".repeat(32 * 1024));
    let body = spans(&format!(
        "<a href='{target}'>plain<b>bold</b><i>italic</i>tail</a>"
    ));
    assert_eq!(body.len(), 4);
    let first = body[0].link.as_deref().unwrap();
    assert_eq!(first, target);
    for span in &body {
        let link = span.link.as_deref().unwrap();
        assert!(std::ptr::eq(first, link));
    }
}

#[test]
fn equal_adjacent_links_refresh_the_shared_target_when_runs_merge() {
    let target: Arc<str> = Arc::from(format!("https://example.test/{}", "x".repeat(32 * 1024)));
    let next: Arc<str> = Arc::from(target.as_ref());
    assert!(!Arc::ptr_eq(&target, &next));
    let mut builder = Builder {
        link: Some(target),
        ..Builder::new(usize::MAX)
    };
    builder.text("first");
    builder.link = Some(next.clone());
    builder.text("second");
    assert_eq!(builder.spans.len(), 1);
    assert_eq!(builder.spans[0].text, "firstsecond");
    assert!(Arc::ptr_eq(builder.spans[0].link.as_ref().unwrap(), &next));
    let cloned = builder.spans[0].clone();
    assert!(Arc::ptr_eq(cloned.link.as_ref().unwrap(), &next));
}

#[test]
fn text_runs_keep_unicode_whitespace_entities_and_link_styles() {
    let body = spans(
        "<p>\u{2003}<a href='https://example.test/'>α\t β<br><b>猫 &amp; <i>é</i></b></a> tail</p>",
    );
    assert_eq!(
        body.iter()
            .map(|span| span.text.as_str())
            .collect::<String>(),
        "α β\n猫 & é tail"
    );
    let cat = body.iter().find(|span| span.text.contains('猫')).unwrap();
    assert!(cat.strong);
    let accented = body.iter().find(|span| span.text == "é").unwrap();
    assert!(accented.strong && accented.emphasis);
    assert!(Arc::ptr_eq(
        cat.link.as_ref().unwrap(),
        accented.link.as_ref().unwrap()
    ));
    assert!(body.last().unwrap().link.is_none());
    fn require_send_sync<T: Send + Sync>() {}
    require_send_sync::<RichBody>();
}

#[test]
fn a_control_character_separates_words_without_a_space() {
    // A terminal would obey it, and the desktop would draw it as a box.
    assert_eq!(
        outline("<p>Fish &amp; chips &#27; safe</p><p>é\u{1b}tail</p><pre>a\u{7}b\tc</pre>"),
        ["p Fish & chips safe", "p étail", "pre ab\tc"]
    );
}

#[test]
#[ignore = "manual scaling benchmark with fictional long HTML links"]
fn measure_long_link_conversion_scaling() {
    for size in [32 * 1024, 64 * 1024, 128 * 1024] {
        let target = format!("https://example.test/{}", "x".repeat(size));
        let label = "z".repeat(size);
        let html = format!("<a href='{target}'>x</a><a href='{target}'>{label}</a>");
        let sanitized = crate::html::sanitize(&html);
        let start = std::time::Instant::now();
        let body = parse(&sanitized);
        eprintln!("URL/label={size} bytes in {:?}", start.elapsed());
        assert_eq!(body.plain_text(), format!("x{label}\n"));
    }
}

#[test]
fn input_read_in_chunks_keeps_characters_entities_and_links_whole() {
    let text = "é".repeat(INPUT_CHUNK_BYTES / 2 - 2);
    let target = format!("https://example.test/{}", "x".repeat(INPUT_CHUNK_BYTES * 2));
    let html = format!("<p>{text}🐈 &amp; tail <a href='{target}'>link</a></p>");
    let body = parse_within(&html, 1024 * 1024);
    let [first, last] = &spans(&html)[..] else {
        panic!("expected two runs");
    };
    assert_eq!(first.text, format!("{text}🐈 & tail "));
    assert_eq!(last.text, "link");
    assert_eq!(last.link.as_deref(), Some(target.as_str()));
    assert!(!body.truncated);
}

#[test]
fn text_the_sender_hid_is_read_and_set_apart() {
    let body = parse(&crate::html::sanitize(
        "<div style=\"display:none !important; max-height:0\">Preview text\
         <div>nested</div>still hidden</div>\
         <p>Pay<span style=\"display: none\">x</span>Pal and \
         <span hidden>secret</span> one space <span style='visibility:hidden'>gone</span></p>\
         <img style=\"display:none\" alt=\"Pixel\"><p>Shown</p>",
    ));
    let blocks: Vec<(String, bool)> = body
        .blocks
        .iter()
        .map(|block| {
            let text = match &block.kind {
                BlockKind::Paragraph(spans) => spans.iter().map(|s| s.text.as_str()).collect(),
                BlockKind::Image { description, .. } => format!("img {description}"),
                other => panic!("unexpected {other:?}"),
            };
            (text, block.hidden)
        })
        .collect();
    let block = |text: &str, hidden: bool| (text.to_owned(), hidden);
    assert_eq!(
        blocks,
        [
            // An element of the same name within the hidden one ends first.
            block("Preview text", true),
            block("nested", true),
            block("still hidden", true),
            block("PayxPal and secret one space gone", false),
            block("img Pixel", true),
            block("Shown", false),
        ]
    );
    // Left out, the hidden letter joins the word again, and one space stays.
    assert_eq!(body.plain_text(), "PayPal and one space\nShown\n");
    let BlockKind::Paragraph(spans) = &body.blocks[3].kind else {
        panic!("expected a paragraph");
    };
    let hidden: Vec<&str> = spans
        .iter()
        .filter(|span| span.hidden)
        .map(|span| span.text.as_str())
        .collect();
    assert_eq!(hidden, ["x", "secret ", "gone"]);
}

#[test]
fn text_the_sender_hid_within_preformatted_text_is_left_out() {
    let body = parse(&crate::html::sanitize(
        "<pre>Total: 10<span style=\"display:none\">00</span> EUR\n\
         a<span hidden>x<br>y</span>b<br style=\"display:none\">c</pre>\
         <div style=\"display:none\"><pre>all of it</pre></div>",
    ));
    assert_eq!(body.plain_text(), "Total: 10 EUR\nabc\n");
    // A block hidden whole keeps its text, for a reader that shows it.
    let hidden: Vec<(&str, bool)> = body
        .blocks
        .iter()
        .map(|block| match &block.kind {
            BlockKind::Preformatted(text) => (text.as_str(), block.hidden),
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(hidden, [("Total: 10 EUR\nabc", false), ("all of it", true)]);
    assert_eq!(
        crate::html::to_text(&crate::html::sanitize(
            "<pre>10<span hidden>00</span></pre>"
        )),
        "10"
    );
}

#[test]
fn the_senders_style_sets_bold_italic_and_struck_text_apart_from_tags() {
    let spans = spans(&crate::html::sanitize(
        "<p><span style=\"font-weight:700\">a</span> <span style=\"font-style:oblique 10deg\">b</span> \
         <span style=\"text-decoration: underline line-through\">c<a href='https://example.test/' \
         style='text-decoration:none'>d</a></span> <b style=\"font-weight:normal\">e</b> \
         <span style=\"font-weight:bold\">f<span style=\"font-weight:400\">g</span></span></p>",
    ));
    let styled = |word: &str| {
        let span = spans.iter().find(|span| span.text.trim() == word).unwrap();
        (span.strong, span.styled)
    };
    let style = |strong, emphasis, struck| SenderStyle {
        strong,
        emphasis,
        struck,
    };

    assert_eq!(styled("a"), (false, style(true, false, false)));
    assert_eq!(styled("b"), (false, style(false, true, false)));
    // A line through text goes through a link within it too.
    assert_eq!(styled("c"), (false, style(false, false, true)));
    assert_eq!(styled("d"), (false, style(false, false, true)));
    // The tag still counts; the style only takes back what it gave.
    assert_eq!(styled("e"), (true, style(false, false, false)));
    // The innermost style decides.
    assert_eq!(styled("f"), (false, style(true, false, false)));
    assert_eq!(styled("g"), (false, style(false, false, false)));
}

#[test]
fn the_senders_style_or_a_center_element_centers_blocks() {
    let body = parse(&crate::html::sanitize(
        "<div style=\"text-align:center\"><p>a</p><div>b<div>c</div>d</div>\
         <p style=\"text-align:left\">e</p></div><p>f</p><center>g</center>",
    ));
    let centered: Vec<(String, bool)> = body
        .blocks
        .iter()
        .map(|block| {
            let BlockKind::Paragraph(spans) = &block.kind else {
                panic!("expected a paragraph");
            };
            (join(spans), block.centered)
        })
        .collect();
    let line = |text: &str, centered: bool| (text.to_owned(), centered);
    assert_eq!(
        centered,
        [
            line("a", true),
            line("b", true),
            line("c", true),
            line("d", true),
            line("e", false),
            line("f", false),
            line("g", true),
        ]
    );
}

#[test]
fn the_align_attribute_centers_as_the_style_does() {
    let body = parse(&crate::html::sanitize(
        "<p align=\"center\">a</p><div align=\"CENTER\"><h2>b</h2></div>\
         <table><tr><td align=\"center\">c</td></tr>\
         <tr align=\"center\"><td>d</td></tr>\
         <tr><td align=\"center\" style=\"text-align:left\">e</td></tr></table>\
         <table align=\"center\"><tr><td>f</td></tr></table><p align=\"right\">g</p>",
    ));
    let centered: Vec<(String, bool)> = body
        .blocks
        .iter()
        .map(|block| match &block.kind {
            BlockKind::Paragraph(spans) | BlockKind::Heading { spans, .. } => {
                (join(spans), block.centered)
            }
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    let line = |text: &str, centered: bool| (text.to_owned(), centered);
    assert_eq!(
        centered,
        [
            line("a", true),
            line("b", true),
            // A cell centers its text, though the row ends after it does.
            line("c", true),
            line("d", true),
            // The style has the last word.
            line("e", false),
            // A centered table is not centered text.
            line("f", false),
            line("g", false),
        ]
    );
}

#[test]
fn a_table_across_the_page_keeps_none_of_the_centering_a_center_element_gives() {
    // Browsers center a table that `center` or `align` hold, not its text:
    // one across the page reads from the left, unless a cell centers itself
    // or a style centers its text. A table as wide as what it holds, as a
    // button's, stays where it was put.
    let body = parse(&crate::html::sanitize(
        "<center><table width=\"100%\"><tr><td>a</td></tr>\
         <tr><td align=\"center\">b</td></tr></table>\
         <table><tr><td>c</td></tr></table></center>\
         <table><tr><td align=\"center\">\
         <table width=\"100%\"><tr><td>d</td></tr></table></td></tr></table>\
         <div style=\"text-align:center\"><table width=\"100%\"><tr><td>e</td></tr></table></div>",
    ));
    let centered: Vec<(String, bool)> = body
        .blocks
        .iter()
        .map(|block| {
            let BlockKind::Paragraph(spans) = &block.kind else {
                panic!("expected a paragraph");
            };
            (join(spans), block.centered)
        })
        .collect();
    let line = |text: &str, centered: bool| (text.to_owned(), centered);
    assert_eq!(
        centered,
        [
            line("a", false),
            line("b", true),
            line("c", true),
            line("d", false),
            line("e", true),
        ]
    );
}

#[test]
fn deep_styles_stop_being_followed_but_still_unwind() {
    let html = format!(
        "{}deep{}<p>after</p>",
        "<span style='font-weight:bold'>".repeat(200),
        "</span>".repeat(200)
    );
    let body = parse(&html);
    let BlockKind::Paragraph(spans) = &body.blocks[0].kind else {
        panic!("expected a paragraph");
    };
    assert!(spans[0].styled.strong);
    let BlockKind::Paragraph(after) = &body.blocks[1].kind else {
        panic!("expected a paragraph");
    };
    assert!(!after[0].styled.strong);
}

/// The text of each run of `html` the sender drew as a button.
fn buttons(html: &str) -> Vec<String> {
    parse(&crate::html::sanitize(html))
        .blocks
        .iter()
        .flat_map(|block| match &block.kind {
            BlockKind::Paragraph(spans) => spans.clone(),
            _ => Vec::new(),
        })
        .filter(|span| span.button)
        .map(|span| span.text)
        .collect()
}

#[test]
fn a_link_alone_on_a_background_of_its_own_is_a_button() {
    // The link's own background.
    assert_eq!(
        buttons(
            "<p>Hi <a href='https://shop.example/' style='background-color:#07f; \
             color:#fff'>Shop now</a> or read on</p>"
        ),
        ["Shop now"]
    );
    // The cell's, with the link in more than one style.
    assert_eq!(
        buttons(
            "<table><tr><td bgcolor='#0077FF'><a href='https://shop.example/'>Buy \
             <b>now</b></a></td><td style='background-color: rgb(0, 0, 0)'>\
             <p><a href='https://shop.example/later'>Later</a></p></td></tr></table>"
        ),
        ["Buy ", "now", "Later"]
    );
    // The table's around its one cell.
    assert_eq!(
        buttons(
            "<table style='background-color:#00aeef'><tr><td>\
             <a href='https://shop.example/'>Subscribe</a></td></tr></table>"
        ),
        ["Subscribe"]
    );
}

#[test]
fn text_on_a_colored_ground_is_not_a_button() {
    let long = "word ".repeat(20);
    for html in [
        // A passage with a link in it.
        "<div style='background-color:#eee'>Read <a href='https://x.example/'>more</a></div>"
            .to_owned(),
        // Two links.
        "<td bgcolor='#eee'><a href='https://x.example/'>one</a> \
         <a href='https://y.example/'>two</a></td>"
            .to_owned(),
        // No link, or one that leads nowhere it may.
        "<p style='background-color:#eee'>Sale</p>".to_owned(),
        "<a href='javascript:alert(1)' style='background-color:#eee'>Sale</a>".to_owned(),
        // White, or no color at all.
        "<a href='https://x.example/' style='background-color:#FFFFFF'>plain</a>".to_owned(),
        "<a href='https://x.example/' style='background-color: transparent'>plain</a>".to_owned(),
        // Too long to be a button.
        format!("<a href='https://x.example/' style='background-color:#07f'>{long}</a>"),
    ] {
        assert_eq!(buttons(&html), Vec::<String>::new(), "{html}");
    }
}

#[test]
fn paragraphs_and_line_breaks() {
    let html = "<div><p>Hello <b>Alex</b>,</p><p>Line one<br>Line two</p></div>";

    assert_eq!(outline(html), ["p Hello Alex,", "p Line one\nLine two"]);
}

#[test]
fn headings_lists_and_quotes_keep_their_structure() {
    let html = "<h1>Title</h1><ul><li>One</li><li>Two<ol><li>Nested</li></ol></li></ul>\
                <hr><blockquote><p>Quoted</p><blockquote>Deeper</blockquote></blockquote>";

    assert_eq!(
        outline(html),
        [
            "h1 Title",
            "li1 • One",
            "li1 • Two",
            "li2 1. Nested",
            "hr",
            ">p Quoted",
            ">>p Deeper",
        ]
    );
}

#[test]
fn an_item_goes_on_under_its_text_after_a_list_within_it() {
    let html = "<ol><li><p>One</p><p>more</p><ul><li><p>a</p><p>b</p></li></ul>after</li>\
                <li>Two</li></ol><ul><li><ul><li>inner</li></ul>outer</li></ul>";

    assert_eq!(
        outline(html),
        [
            "li1 1. One",
            "li1  more",
            "li2 • a",
            "li2  b",
            "li1  after",
            "li1 2. Two",
            // An item whose list came first keeps its marker for its text.
            "li2 • inner",
            "li1 • outer",
        ]
    );
}

#[test]
fn inline_styles_become_spans() {
    let spans = spans(
        "<p>Plain <strong>bold</strong> <em>italic</em> <code>code</code> <s>old</s> \
         <a href=\"https://example.com/x\">link</a></p>",
    );
    let styled = |word: &str| spans.iter().find(|s| s.text.trim() == word).unwrap();

    assert!(!styled("Plain").strong && styled("Plain").link.is_none());
    assert!(styled("bold").strong);
    assert!(styled("italic").emphasis);
    assert!(styled("code").code);
    assert!(styled("old").struck);
    assert_eq!(
        styled("link").link.as_deref(),
        Some("https://example.com/x")
    );
}

#[test]
fn only_web_and_mail_links_stay_clickable() {
    let spans = spans(
        "<p><a href=\"javascript:alert(1)\">a</a> <a href=\"/relative\">b</a> \
         <a href=\"mailto:team@example.org\">c</a> <a href=\"ftp://example.com\">d</a></p>",
    );
    let link = |word: &str| {
        spans
            .iter()
            .find(|s| s.text.trim() == word)
            .and_then(|s| s.link.clone())
    };

    assert_eq!(link("a"), None);
    assert_eq!(link("b"), None);
    assert_eq!(link("c").as_deref(), Some("mailto:team@example.org"));
    assert_eq!(link("d"), None);
}

#[test]
fn preformatted_text_keeps_its_spacing() {
    let html = "<pre>\n  let x = 1;\n    indented\n</pre><p>After</p>";

    assert_eq!(outline(html), ["pre   let x = 1;\n    indented", "p After"]);
}

#[test]
fn hidden_content_is_dropped_and_entities_decoded() {
    let html = "<head><title>Subject</title><style>p { color: red } a < b</style></head>\
                <p>Fish &amp; chips &lt;3 &copy; &#x263A;</p>\
                <script>document.write(\"<p>x</p>\")</script>";

    assert_eq!(outline(html), ["p Fish & chips <3 © ☺"]);
}

#[test]
fn images_keep_only_their_description() {
    let html = "<p>Logo <img src=\"https://tracker.example/p.gif\" alt=\"\"> text</p>\
                <img src=\"cid:logo\" alt=\" Company logo \">";

    assert_eq!(outline(html), ["p Logo text", "img Company logo"]);
}

#[test]
fn a_picture_inside_a_link_keeps_where_the_link_goes() {
    let body = parse(
        "<a href='https://example.com/profile'><img src='https://example.com/p.jpg' alt='Go to Marie'></a>\
         <img src='https://example.com/q.jpg' alt='Not linked'>\
         <a href='javascript:alert(1)'><img src='https://example.com/r.jpg' alt='Unsafe'></a>\
         <a href='https://example.com/card'><img src='cid:card' alt=''></a>",
    );
    let pictures: Vec<(&str, Option<&str>)> = body
        .blocks
        .iter()
        .filter_map(|block| match &block.kind {
            BlockKind::Image {
                description, link, ..
            } => Some((description.as_str(), link.as_deref())),
            _ => None,
        })
        .collect();
    assert_eq!(
        pictures,
        [
            ("Go to Marie", Some("https://example.com/profile")),
            ("Not linked", None),
            // Only web and mail links stay, here as in text.
            ("Unsafe", None),
            // One the message carries, with no description, keeps it too.
            ("", Some("https://example.com/card")),
        ]
    );
}

#[test]
fn images_with_no_description_are_counted_but_pixels_and_hidden_ones_are_not() {
    let body = parse(
        "<p>Sale</p><img src='https://shop.example/banner.png'><img src='https://t.example/o.gif' width='1' height='1'>\
         <img src='https://t.example/p.gif' style='width:0' height='0px'>\
         <div style='display:none'><img src='https://shop.example/preview.png'></div>\
         <img src='cid:logo' alt='Logo'><img src='https://shop.example/photo.jpg' width='600'>",
    );
    assert_eq!(body.undescribed_images, 2);
    assert_eq!(body.plain_text(), "Sale\n[Image: Logo]\n");
}

#[test]
fn a_table_of_data_keeps_its_rows_and_columns() {
    let html = crate::html::sanitize(
        "<p>Order</p><table><thead><tr><th>Item</th><th>Qty</th><th>Price</th></tr></thead>\
         <tbody><tr><td>Coffee</td><td>2</td><td><b>$7.00</b></td></tr>\
         <tr><td><a href='https://shop.example/tea'>Tea</a><br>green</td><td>1</td>\
         <td>$3.50</td></tr><tr><td colspan='2'>Total</td><td>$10.50</td></tr></tbody>\
         </table><p>Thanks</p>",
    );
    assert_eq!(
        outline(&html),
        [
            "p Order",
            "table Item|Qty|Price / Coffee|2|$7.00 / Tea green|1|$3.50 / Total|$10.50",
            "p Thanks",
        ]
    );
    let body = parse(&html);
    let BlockKind::Table(rows) = &body.blocks[1].kind else {
        panic!("expected a table");
    };
    assert!(rows[0].header && !rows[1].header);
    assert!(rows[1].cells[2][0].strong);
    assert_eq!(
        rows[2].cells[0][0].link.as_deref(),
        Some("https://shop.example/tea")
    );
    // Plain text reads it as before, a row to a line.
    assert_eq!(
        body.plain_text(),
        "Order\nItem Qty Price\nCoffee 2 $7.00\nTea green 1 $3.50\nTotal $10.50\nThanks\n"
    );
}

#[test]
fn a_table_that_lays_a_page_out_reads_as_its_rows() {
    let long = "word ".repeat(40);
    for (html, read) in [
        // One row, as a newsletter's footer links are.
        (
            "<table><tr><td>Unsubscribe</td><td>Preferences</td></tr></table>".to_owned(),
            vec!["p Unsubscribe Preferences"],
        ),
        // One column.
        (
            "<table><tr><td>a</td></tr><tr><td>b</td></tr></table>".to_owned(),
            vec!["p a", "p b"],
        ),
        // Pictures beside their names, as a product grid has.
        (
            "<table><tr><td><img alt='Shoe'></td><td>Shoe</td></tr>\
             <tr><td><img alt='Hat'></td><td>Hat</td></tr></table>"
                .to_owned(),
            vec!["img Shoe", "p Shoe", "img Hat", "p Hat"],
        ),
        // Paragraphs side by side.
        (
            format!(
                "<table><tr><td>{long}</td><td>b</td></tr><tr><td>c</td><td>d</td></tr></table>"
            ),
            vec![format!("p {} b", long.trim()).leak() as &str, "p c d"],
        ),
        // Rows of different widths, with no headings to say what they are.
        (
            "<table><tr><td>a</td><td>b</td><td>c</td></tr><tr><td>d</td><td>e</td></tr></table>"
                .to_owned(),
            vec!["p a b c", "p d e"],
        ),
    ] {
        assert_eq!(outline(&html), read, "{html}");
    }

    // A table of data within one that lays the page out is read as one.
    assert_eq!(
        outline(
            "<table><tr><td><table><tr><td>a</td><td>b</td></tr><tr><td>c</td><td>d</td></tr>\
             </table></td><td>side</td></tr><tr><td>x</td><td>y</td></tr></table>"
        ),
        ["table a|b / c|d", "p side", "p x y"]
    );
}

#[test]
fn a_hidden_table_of_data_stays_hidden() {
    let body = parse(&crate::html::sanitize(
        "<div style='display:none'><table><tr><td>a</td><td>b</td></tr>\
         <tr><td>c</td><td>d</td></tr></table></div><p>shown</p>",
    ));
    assert!(matches!(body.blocks[0].kind, BlockKind::Table(_)));
    assert!(body.blocks[0].hidden);
    assert_eq!(body.plain_text(), "shown\n");
}

#[test]
fn an_image_that_travels_in_the_message_names_its_part() {
    let body = parse(&crate::html::sanitize(
        "<p>Hi</p><img src=\"cid:logo@example.com\" alt=\"Logo\"><img src=\"CID:photo\">\
         <img src=\"https://t.example/p.png\"><img src=\"cid:pixel\" width=\"1\" height=\"1\">\
         <div style=\"display:none\"><img src=\"cid:hidden\"></div>",
    ));
    let images: Vec<(&str, Option<&str>, bool)> = body
        .blocks
        .iter()
        .filter_map(|block| match &block.kind {
            BlockKind::Image {
                description,
                content_id,
                ..
            } => Some((description.as_str(), content_id.as_deref(), block.hidden)),
            _ => None,
        })
        .collect();
    assert_eq!(
        images,
        [
            ("Logo", Some("logo@example.com"), false),
            // One with no description is kept too: a reader may show it.
            ("", Some("photo"), false),
            ("", Some("hidden"), true),
        ]
    );
    // Only the one on the web is counted as never shown.
    assert_eq!(body.undescribed_images, 1);
    assert_eq!(body.plain_text(), "Hi\n[Image: Logo]\n");
}

#[test]
fn a_grid_of_short_text_is_a_table_of_data() {
    let html = "<table><tr><td>Name</td><td>Value</td></tr>\
                <tr><th>A</th><th>B</th></tr></table>";

    assert_eq!(outline(html), ["table Name|Value / A|B"]);
}

#[test]
fn malformed_or_empty_input_is_handled() {
    assert!(parse("").blocks.is_empty());
    assert_eq!(outline("Text <b unterminated"), ["p Text"]);
    assert_eq!(outline("Plain text only"), ["p Plain text only"]);
    assert_eq!(outline(&"<b>".repeat(70_000)), Vec::<String>::new());
}

#[test]
fn text_follows_reading_order() {
    let body = parse("<p>One <b>two</b></p><img alt=\"Pic\"><pre>code</pre>");

    assert_eq!(body.plain_text(), "One two\n[Image: Pic]\ncode\n");
}

#[test]
fn a_styled_run_never_owns_the_space_beside_it() {
    let body = parse("<p>and a <s>withdrawn</s> point, plus <code>settings.json</code> here</p>");
    let BlockKind::Paragraph(spans) = &body.blocks[0].kind else {
        panic!("expected a paragraph");
    };
    for span in spans {
        assert!(
            !(span.code || span.struck) || span.text.trim() == span.text,
            "{span:?} carries a space its background or strikethrough would cover"
        );
    }
    assert_eq!(
        spans
            .iter()
            .map(|span| span.text.as_str())
            .collect::<String>(),
        "and a withdrawn point, plus settings.json here"
    );
}

#[test]
fn a_space_inside_a_styled_run_stays_inside_it() {
    let body = parse("<p><code>cargo test</code></p>");
    let BlockKind::Paragraph(spans) = &body.blocks[0].kind else {
        panic!("expected a paragraph");
    };
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].text, "cargo test");
    assert!(spans[0].code);
}

#[test]
fn text_within_the_limit_stops_at_a_character() {
    let text = "é猫";
    // A run's storage, and room for the block it ends up in.
    let overhead = std::mem::size_of::<RichSpan>() + BLOCK_SIZE;
    for (limit, expected) in [(overhead - 1, ""), (overhead + 1, ""), (overhead + 4, "é")] {
        let mut builder = Builder::new(limit);
        builder.text(text);
        assert!(builder.truncated);
        assert!(builder.used <= limit);
        let kept: String = builder
            .spans
            .iter()
            .map(|span| span.text.as_str())
            .collect();
        assert_eq!(kept, expected);
    }
}

#[test]
fn a_body_past_its_limit_is_cut_short_and_says_so() {
    let limit = 64 * 1024;
    for html in [
        format!("<p>{}</p><p>AFTER_LIMIT</p>", "é".repeat(limit)),
        format!("<pre>{}</pre><p>AFTER_LIMIT</p>", "é\n".repeat(limit / 2)),
        format!(
            "{}<p>AFTER_LIMIT</p>",
            "<blockquote><p>text</p></blockquote>".repeat(limit / 4)
        ),
        // Many tiny style changes, or blocks with no text, take room too.
        format!("<p>{}</p><p>AFTER_LIMIT</p>", "<b>x</b>x".repeat(limit)),
        format!("{}<p>AFTER_LIMIT</p>", "<hr>".repeat(limit)),
    ] {
        let body = parse_within(&html, limit);
        assert!(body.truncated);
        assert!(!body.plain_text().contains("AFTER_LIMIT"));
        assert!(body.blocks.len() * std::mem::size_of::<RichBlock>() <= limit);
    }
    // What was read before the limit is kept, a long preformatted text too.
    let body = parse_within(&format!("<pre>{}</pre>", "x\n".repeat(limit)), limit);
    assert!(
        matches!(&body.blocks[..], [RichBlock { kind: BlockKind::Preformatted(text), .. }] if text.starts_with("x\nx"))
    );
    // Without a limit nothing is left out.
    let html = format!("<p>{}</p><p>AFTER_LIMIT</p>", "é".repeat(limit));
    let body = parse(&html);
    assert!(!body.truncated);
    assert!(body.plain_text().contains("AFTER_LIMIT"));
}

#[test]
fn the_list_stack_stops_growing_at_its_limit() {
    let mut builder = Builder::new(usize::MAX);
    for _ in 0..1024 {
        builder.start_list(Some(1));
    }
    assert_eq!(builder.lists.len(), MAX_LIST_DEPTH);
    assert_eq!(builder.omitted_lists, 1024 - MAX_LIST_DEPTH);

    // Deep lists unwind to the right outer level, numbered as they were.
    let html = format!(
        "<ol><li>first</li><li>{}deep{}</li><li>last</li></ol>",
        "<ul><li>".repeat(128),
        "</li></ul>".repeat(128)
    );
    let outline = outline(&html);
    assert_eq!(outline.first().map(String::as_str), Some("li1 1. first"));
    assert!(outline.contains(&format!("li{MAX_LIST_DEPTH} • deep")));
    assert_eq!(outline.last().map(String::as_str), Some("li1 3. last"));
}

fn plain(text: &str) -> Vec<RichSpan> {
    vec![RichSpan {
        text: text.to_owned(),
        ..RichSpan::default()
    }]
}

fn block(kind: BlockKind, quote_depth: u8) -> RichBlock {
    RichBlock {
        kind,
        quote_depth,
        hidden: false,
        centered: false,
        joined: false,
    }
}

#[test]
fn plain_text_keeps_structure_one_block_per_line() {
    let body = RichBody {
        blocks: vec![
            block(
                BlockKind::Heading {
                    level: 1,
                    spans: plain("Title"),
                },
                0,
            ),
            block(BlockKind::Paragraph(plain("Hello")), 0),
            block(
                BlockKind::ListItem {
                    marker: ListMarker::Bullet,
                    depth: 1,
                    spans: plain("One"),
                },
                0,
            ),
            block(
                BlockKind::Image {
                    description: "Logo".to_owned(),
                    content_id: None,
                    link: None,
                },
                0,
            ),
            block(BlockKind::Rule, 0),
            block(BlockKind::Paragraph(plain("Quoted")), 1),
            block(
                BlockKind::Preformatted("let x = 1;\n  indented".to_owned()),
                2,
            ),
        ],
        ..RichBody::default()
    };

    assert_eq!(
        body.plain_text(),
        "Title\nHello\n• One\n[Image: Logo]\n---\n> Quoted\n> > let x = 1;\n> >   indented\n"
    );
}

#[test]
fn spaces_after_hidden_text_cost_no_more_as_the_paragraph_grows() {
    // Each space looked back over every hidden run before it for the last
    // text shown, so a paragraph of them cost the square of their number.
    let runs = 100_000;
    let html = format!("<p>shown {}end</p>", "<b hidden>x</b> ".repeat(runs));
    let started = std::time::Instant::now();
    let body = parse(&html);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    // Left out, the hidden letters leave the one space that was shown.
    assert_eq!(body.plain_text(), "shown end\n");
}

use super::*;
use crate::limits::{MAX_ADDRESS_BYTES, MAX_ELEMENTS, MAX_PICTURES};
use crate::text::{NewFile, Text};

fn rendered(source: &str) -> String {
    render(source, &[], Pictures::AsLinks, &mut Budget::new()).unwrap()
}

#[test]
fn blocks() {
    assert_eq!(rendered("a\nb  \nc\n\nd"), "<p>a\nb<br>\nc</p>\n<p>d</p>\n");
    assert_eq!(
        rendered("# a\n## b\n### c\n#### d\n##### e\n###### f"),
        "<h3>a</h3>\n<h4>b</h4>\n<h5>c</h5>\n<h6>d</h6>\n<h6>e</h6>\n<h6>f</h6>\n"
    );
    assert_eq!(
        rendered("> a\n\n***"),
        "<blockquote>\n<p>a</p>\n</blockquote>\n<hr>\n"
    );
    assert_eq!(
        rendered("- a\n- b"),
        "<ul>\n<li><p>a</p>\n</li>\n<li><p>b</p>\n</li>\n</ul>\n"
    );
    assert_eq!(
        rendered("7. a"),
        "<ol start=\"7\">\n<li><p>a</p>\n</li>\n</ol>\n"
    );
    assert_eq!(
        rendered("- [ ] a\n- [x] b"),
        "<ul>\n<li><p>☐ a</p>\n</li>\n<li><p>☑ b</p>\n</li>\n</ul>\n"
    );
}

#[test]
fn tables() {
    assert_eq!(
        rendered("|a|b|\n|-|:-:|\n|c|*d*|"),
        "<table>\n<thead>\n<tr><th>a</th><th>b</th></tr>\n</thead>\n<tbody>\n<tr><td>c</td><td><em>d</em></td></tr>\n</tbody>\n</table>\n"
    );
}

#[test]
fn inside_a_line() {
    assert_eq!(
        rendered("*a* **b** ~~c~~ `<d>` &amp; \\* &lt;"),
        "<p><em>a</em> <strong>b</strong> <del>c</del> <code>&lt;d&gt;</code> &amp; * &lt;</p>\n"
    );
    // Not switched on.
    assert_eq!(rendered("a[^1] $b$ ^c^"), "<p>a[^1] $b$ ^c^</p>\n");
    assert_eq!(rendered("---\na: b\n---"), "<hr>\n<h4>a: b</h4>\n");
}

#[test]
fn code_has_the_colours_of_its_language() {
    let expected = "<pre><code><span class=\"w\">let</span> a;\n</code></pre>\n";
    for label in ["rust", "rs", "rust,ignore", "rust ignore", "rust{x}"] {
        assert_eq!(
            rendered(&format!("```{label}\nlet a;\n```")),
            expected,
            "{label}"
        );
    }
    assert_eq!(
        rendered("```\nlet a;\n```"),
        "<pre><code>let a;\n</code></pre>\n"
    );
    assert_eq!(
        rendered("    let <a>;"),
        "<pre><code>let &lt;a&gt;;</code></pre>\n"
    );
}

#[test]
fn html_is_text() {
    assert_eq!(rendered("a <b>c</b>"), "<p>a &lt;b&gt;c&lt;/b&gt;</p>\n");
    assert_eq!(
        rendered("<div>\n*a*\n</div>"),
        "<pre><code>&lt;div&gt;\n*a*\n&lt;/div&gt;</code></pre>\n"
    );
}

#[test]
fn links_lead_to_three_schemes() {
    for (source, address) in [
        (
            "[a](https://example.org/?b&c)",
            "https://example.org/?b&amp;c",
        ),
        ("[a](HTTP://example.org)", "HTTP://example.org"),
        ("[a](mailto:b@example.org)", "mailto:b@example.org"),
        (
            "[a][b]\n\n[b]: https://example.org/ \"c\"",
            "https://example.org/",
        ),
    ] {
        let expected = format!("<p><a href=\"{address}\" rel=\"nofollow noreferrer\">a</a></p>\n");
        assert_eq!(rendered(source), expected);
    }
    assert_eq!(
        rendered("<b@example.org>"),
        "<p><a href=\"mailto:b@example.org\" rel=\"nofollow noreferrer\">b@example.org</a></p>\n"
    );
    for address in [
        "javascript:a",
        "data:a",
        "ftp://a",
        "//example.org",
        "/a",
        "a.md",
        "#a",
        "",
        "https:a",
        "<https://a b>",
        "https://a&#8203;b",
        "https://a&#9;b",
    ] {
        assert_eq!(
            rendered(&format!("[*a*]({address})")),
            "<p><em>a</em></p>\n",
            "{address}"
        );
    }
}

#[test]
fn an_address_has_a_longest_length() {
    let longest = format!("https://{}", "a".repeat(MAX_ADDRESS_BYTES - 8));
    assert!(rendered(&format!("[a]({longest})")).contains("<a "));
    assert!(!rendered(&format!("[a]({longest}b)")).contains("<a "));
}

#[test]
fn a_link_without_a_text_shows_its_address() {
    assert_eq!(
        rendered("[](https://example.org/&)b"),
        "<p><a href=\"https://example.org/&amp;\" rel=\"nofollow noreferrer\">https://example.org/&amp;</a>b</p>\n"
    );
}

#[test]
fn a_picture_is_a_link_to_it() {
    assert_eq!(
        rendered("![a *b*](https://example.org/a.png \"c\")"),
        "<p><a href=\"https://example.org/a.png\" rel=\"nofollow noreferrer\">🖼 a <em>b</em></a></p>\n"
    );
    assert_eq!(rendered("![a](b.png)"), "<p>🖼 a</p>\n");
    // Only the outer link counts, and the next one is a link again.
    assert_eq!(
        rendered("[![a](https://example.org/a)](https://example.org/b) <https://example.org/c>"),
        "<p><a href=\"https://example.org/b\" rel=\"nofollow noreferrer\">🖼 a</a> <a href=\"https://example.org/c\" rel=\"nofollow noreferrer\">https://example.org/c</a></p>\n"
    );
}

#[test]
fn a_picture_is_shown_when_its_owner_wants_that() {
    let shown = |source: &str| render(source, &[], Pictures::Shown, &mut Budget::new()).unwrap();
    let picture = |address: &str, words: &str| {
        format!("<img loading=\"lazy\" src=\"{address}\" alt=\"{words}\">")
    };
    let link = |address: &str, inner: &str| {
        format!("<a href=\"{address}\" rel=\"nofollow noreferrer\">{inner}</a>")
    };
    let a = "https://a.example/?b&amp;c";
    for (source, expected) in [
        // Whatever stands in it is words.
        (
            "![a *b* `c\nd` \\*  \n<https://e> <f@g> [h](https://i) \"](https://a.example/?b&c \"title\") *j*",
            picture(a, "a b c\nd *\nhttps://e f@g h &#34;") + " <em>j</em>",
        ),
        (
            "**![a](HTTPS://b)**",
            format!("<strong>{}</strong>", picture("HTTPS://b", "a")),
        ),
        ("![](https://b)", picture("https://b", "")),
        // A picture in a picture is its words, and what comes after it is a link again.
        (
            "![a ![b](https://c) d](https://e) [f](https://g)",
            picture("https://e", "a b d") + " " + &link("https://g", "f"),
        ),
        // In a link it is the link, which has words in any case.
        (
            "[![a](https://b)](https://c) d",
            link("https://c", &picture("https://b", "a")) + " d",
        ),
        (
            "[![](https://b)](https://c?&)",
            link("https://c?&amp;", &picture("https://b", "https://c?&amp;")),
        ),
        ("[![a](https://b)](c)", picture("https://b", "a")),
        // One that is not encrypted, and what is no address, is what it is without pictures.
        ("![a](http://b)", link("http://b", "🖼 a")),
        ("![a](mailto:b)", link("mailto:b", "🖼 a")),
        ("![a](b.png)", "🖼 a".to_owned()),
        ("![a](javascript:b)", "🖼 a".to_owned()),
        ("![a](data:image/png;base64,AA)", "🖼 a".to_owned()),
        ("![a](//b)", "🖼 a".to_owned()),
        ("[a](https://b)", link("https://b", "a")),
    ] {
        assert_eq!(shown(source), format!("<p>{expected}</p>\n"), "{source}");
    }
    // An address from a definition.
    let defined = |address: &str| shown(&format!("[a]: {address}\n\n![a] ![b][a]"));
    assert_eq!(
        defined("https://c"),
        format!(
            "<p>{} {}</p>\n",
            picture("https://c", "a"),
            picture("https://c", "b")
        )
    );
    assert_eq!(
        defined("http://c"),
        format!(
            "<p>{} {}</p>\n",
            link("http://c", "🖼 a"),
            link("http://c", "🖼 b")
        )
    );
    assert_eq!(defined("c"), "<p>🖼 a 🖼 b</p>\n");
    // Each is one of the elements of a page.
    let mut budget = Budget::new();
    let before = budget;
    let _html = render("![a *b*](https://c)", &[], Pictures::Shown, &mut budget).unwrap();
    assert_eq!(before.since(budget), 2);
}

/// The limit is one of the page, not of a file or a paragraph.
#[test]
fn a_page_shows_a_limited_number_of_pictures() {
    let file = |name: &str, content: String| NewFile {
        name: name.to_owned(),
        language: None,
        content,
    };
    let count = |[a, b]: [String; 2]| {
        let text = Text::new("", vec![file("a.md", a), file("b.md", b)]).unwrap();
        let html = text.page(Pictures::Shown);
        (html.matches("<img ").count(), html.matches("🖼 a").count())
    };
    let pictures = |count: usize| "![a](https://b) ".repeat(count);
    let half = MAX_PICTURES / 2;
    assert_eq!(MAX_PICTURES, 500);
    assert_eq!(count([pictures(half), pictures(half)]), (MAX_PICTURES, 0));
    assert_eq!(
        count([pictures(half), pictures(half + 1)]),
        (MAX_PICTURES, 1)
    );
    // Neither a link nor a picture that is no address for one takes a place.
    let others = "![a](http://b) [c](https://b) ![](b)\n\n".repeat(MAX_PICTURES);
    assert_eq!(
        count([others, pictures(MAX_PICTURES)]),
        (MAX_PICTURES, MAX_PICTURES)
    );
    // A file that is shown as it was written has none, so the next one has them all.
    let refused = pictures(MAX_PICTURES) + &"*a* ".repeat(MAX_ELEMENTS);
    assert_eq!(count([refused, pictures(MAX_PICTURES)]), (MAX_PICTURES, 0));

    // The words are those of a link then.
    let mut budget = Budget::new();
    let source = pictures(MAX_PICTURES) + "\n\n[![a *b*](https://c)](https://d) ![](https://e)";
    let html = render(&source, &[], Pictures::Shown, &mut budget).unwrap();
    let (_shown, last) = html.split_once("</p>\n").unwrap();
    assert_eq!(
        last,
        "<p><a href=\"https://d\" rel=\"nofollow noreferrer\">🖼 a <em>b</em></a> <a href=\"https://e\" rel=\"nofollow noreferrer\">🖼 https://e</a></p>\n"
    );
}

#[test]
fn an_address_is_a_link_unless_it_is_in_one() {
    assert_eq!(
        rendered("<https://a.example/?b&c>"),
        "<p><a href=\"https://a.example/?b&amp;c\" rel=\"nofollow noreferrer\">https://a.example/?b&amp;c</a></p>\n"
    );
    assert_eq!(
        rendered("[a <https://a.example>](https://b.example)"),
        "<p><a href=\"https://b.example\" rel=\"nofollow noreferrer\">a https://a.example</a></p>\n"
    );
    // A link that leads nowhere is none, so one in a picture of it counts.
    assert_eq!(
        rendered("![a [b](https://b.example) c](d) <https://c.example>")
            .matches("<a ")
            .count(),
        2
    );
    assert_eq!(
        rendered("![a [b](https://b.example) c](https://d.example)"),
        "<p><a href=\"https://d.example\" rel=\"nofollow noreferrer\">🖼 a b c</a></p>\n"
    );
}

#[test]
fn a_link_to_another_file_leads_to_its_place() {
    let file = |name: &str| NewFile {
        name: name.to_owned(),
        language: None,
        content: String::new(),
    };
    let text = Text::new("", vec![file("a.md"), file("b c.rs")]).unwrap();
    let html = render(
        "[a](<./b c.rs>) [b](a.md) [c](d.md)",
        text.files(),
        Pictures::AsLinks,
        &mut Budget::new(),
    )
    .unwrap();
    assert_eq!(
        html,
        "<p><a href=\"#file-2\" rel=\"nofollow noreferrer\">a</a> <a href=\"#file-1\" rel=\"nofollow noreferrer\">b</a> c</p>\n"
    );
}

#[test]
fn what_is_nested_too_deep_is_text() {
    let quotes = |depth: usize| rendered(&format!("{} a", ">".repeat(depth)));
    let deepest = quotes(NESTED);
    assert_eq!(deepest.matches("<blockquote>").count(), NESTED);
    assert!(deepest.contains("<p>a</p>"));
    let deeper = quotes(NESTED + 2);
    assert_eq!(deeper.matches("<blockquote>").count(), NESTED);
    assert!(deeper.contains("<p>&gt;&gt; a</p>"));
    // A list has two levels.
    let lists = |depth: usize| rendered(&format!("{}a", "- ".repeat(depth)));
    assert_eq!(lists(NESTED / 2).matches("<li>").count(), NESTED / 2);
    assert!(lists(NESTED / 2 + 1).contains("<p>- a</p>"));
}

#[test]
fn emphasis_has_the_levels_that_the_blocks_leave() {
    let nested = |depth: usize| format!("{}{}", "*a ".repeat(depth), " b*".repeat(depth));
    let count = |quotes: usize, depth: usize| {
        let html = rendered(&format!("{}{}", ">".repeat(quotes), nested(depth)));
        assert_eq!(html.matches("<em>").count(), html.matches("</em>").count());
        html.matches("<em>").count()
    };
    assert_eq!(count(0, NESTED), NESTED);
    assert_eq!(count(0, NESTED + 9), NESTED);
    assert_eq!(count(4, NESTED), NESTED - 4);
    assert_eq!(count(NESTED, 1), 0);
    // What comes after it has them again.
    let twice = format!("{0} {0}", nested(NESTED + 9));
    assert_eq!(rendered(&twice).matches("<em>").count(), NESTED * 2);
}

#[test]
fn blocks_go_on_and_end() {
    for (source, html) in [
        // A line without `>` belongs to the text above it, unless it starts something.
        ("> a\nb", "<blockquote>\n<p>a\nb</p>\n</blockquote>\n"),
        (
            "> a\n\nb",
            "<blockquote>\n<p>a</p>\n</blockquote>\n<p>b</p>\n",
        ),
        (
            "> a\n# b",
            "<blockquote>\n<p>a</p>\n</blockquote>\n<h3>b</h3>\n",
        ),
        ("> a\n---", "<blockquote>\n<p>a</p>\n</blockquote>\n<hr>\n"),
        ("> a\n===", "<blockquote>\n<p>a\n===</p>\n</blockquote>\n"),
        (
            "> ```\na",
            "<blockquote>\n<pre><code></code></pre>\n</blockquote>\n<p>a</p>\n",
        ),
        (
            "> a\n>\n> b",
            "<blockquote>\n<p>a</p>\n<p>b</p>\n</blockquote>\n",
        ),
        ("   > a", "<blockquote>\n<p>a</p>\n</blockquote>\n"),
        ("    > a", "<pre><code>&gt; a</code></pre>\n"),
        (
            ">     a",
            "<blockquote>\n<pre><code>a</code></pre>\n</blockquote>\n",
        ),
        // Lists.
        (
            "- a\n\n  b\n- c",
            "<ul>\n<li><p>a</p>\n<p>b</p>\n</li>\n<li><p>c</p>\n</li>\n</ul>\n",
        ),
        (
            "- a\n  - b\n- c",
            "<ul>\n<li><p>a</p>\n<ul>\n<li><p>b</p>\n</li>\n</ul>\n</li>\n<li><p>c</p>\n</li>\n</ul>\n",
        ),
        (
            "- a\n+ b",
            "<ul>\n<li><p>a</p>\n</li>\n</ul>\n<ul>\n<li><p>b</p>\n</li>\n</ul>\n",
        ),
        (
            "1. a\n2. b\n3) c",
            "<ol start=\"1\">\n<li><p>a</p>\n</li>\n<li><p>b</p>\n</li>\n</ol>\n<ol start=\"3\">\n<li><p>c</p>\n</li>\n</ol>\n",
        ),
        ("- a\n\nb", "<ul>\n<li><p>a</p>\n</li>\n</ul>\n<p>b</p>\n"),
        (
            "- > a\n- b",
            "<ul>\n<li><blockquote>\n<p>a</p>\n</blockquote>\n</li>\n<li><p>b</p>\n</li>\n</ul>\n",
        ),
        (
            "-     a",
            "<ul>\n<li><pre><code>a</code></pre>\n</li>\n</ul>\n",
        ),
        ("    - a", "<pre><code>- a</code></pre>\n"),
        (
            "-   a\n\n  b",
            "<ul>\n<li><p>a</p>\n</li>\n</ul>\n<p>b</p>\n",
        ),
        ("-   \n  a", "<ul>\n<li><p>a</p>\n</li>\n</ul>\n"),
        ("-\n  a", "<ul>\n<li><p>a</p>\n</li>\n</ul>\n"),
        ("-    a\n     b", "<ul>\n<li><p>a\nb</p>\n</li>\n</ul>\n"),
        (
            "10. a\n\n    b",
            "<ol start=\"10\">\n<li><p>a</p>\n<p>b</p>\n</li>\n</ol>\n",
        ),
        (
            "- [ ]a\n- b [ ] c",
            "<ul>\n<li><p>[ ]a</p>\n</li>\n<li><p>b [ ] c</p>\n</li>\n</ul>\n",
        ),
        (
            "- [X] a\n\n  [x] b",
            "<ul>\n<li><p>☑ a</p>\n<p>[x] b</p>\n</li>\n</ul>\n",
        ),
        (
            "- # a\n  [x] b",
            "<ul>\n<li><h3>a</h3>\n<p>[x] b</p>\n</li>\n</ul>\n",
        ),
        ("[x] a", "<p>[x] a</p>\n"),
        // In a text only what is clearly a list is one.
        ("a\n1984. b\n-", "<h4>a\n1984. b</h4>\n"),
        (
            "a\n*\n1. b",
            "<p>a\n*</p>\n<ol start=\"1\">\n<li><p>b</p>\n</li>\n</ol>\n",
        ),
        ("a\n- b", "<p>a</p>\n<ul>\n<li><p>b</p>\n</li>\n</ul>\n"),
        (
            "- a\n2. b",
            "<ul>\n<li><p>a</p>\n</li>\n</ul>\n<ol start=\"2\">\n<li><p>b</p>\n</li>\n</ol>\n",
        ),
        ("- - -", "<hr>\n"),
    ] {
        assert_eq!(rendered(source), html, "{source}");
    }
}

#[test]
fn blocks_of_text_go_on_and_end() {
    for (source, html) in [
        // Code.
        (
            "    a\n\n      b\n\nc",
            "<pre><code>a\n\n  b</code></pre>\n<p>c</p>\n",
        ),
        ("a\n    b", "<p>a\nb</p>\n"),
        (
            "  ```\n   a\n b\n  ```\nc",
            "<pre><code> a\nb\n</code></pre>\n<p>c</p>\n",
        ),
        (
            "````\n```\n    ````\n````",
            "<pre><code>```\n    ````\n</code></pre>\n",
        ),
        ("```\na", "<pre><code>a\n</code></pre>\n"),
        ("a\n~~~\nb\n~~~", "<p>a</p>\n<pre><code>b\n</code></pre>\n"),
        // Headings.
        ("a\nb\n===\nc\n-", "<h3>a\nb</h3>\n<h4>c</h4>\n"),
        ("## *a* ##", "<h4><em>a</em></h4>\n"),
        ("a\n# b\nc", "<p>a</p>\n<h3>b</h3>\n<p>c</p>\n"),
        // HTML ends with an empty line.
        (
            "a\n  <p>\n  b\n\nc",
            "<p>a</p>\n<pre><code>  &lt;p&gt;\n  b</code></pre>\n<p>c</p>\n",
        ),
        ("", ""),
        ("\n \n", ""),
    ] {
        assert_eq!(rendered(source), html, "{source}");
    }
}

#[test]
fn a_table_has_the_cells_that_were_written() {
    assert_eq!(
        rendered("x\na|b\n-|-\nc\nd|e|`f\\|g`\n\nh"),
        "<p>x</p>\n<table>\n<thead>\n<tr><th>a</th><th>b</th></tr>\n</thead>\n<tbody>\n<tr><td>c</td></tr>\n\
         <tr><td>d</td><td>e</td><td><code>f|g</code></td></tr>\n</tbody>\n</table>\n<p>h</p>\n"
    );
    for (end, html) in [
        ("# c", "<h3>c</h3>\n"),
        ("***", "<hr>\n"),
        ("<div>", "<pre><code>&lt;div&gt;</code></pre>\n"),
        ("```", "<pre><code></code></pre>\n"),
        ("> c", "<blockquote>\n<p>c</p>\n</blockquote>\n"),
        ("- c", "<ul>\n<li><p>c</p>\n</li>\n</ul>\n"),
        ("    c", "<pre><code>c</code></pre>\n"),
    ] {
        let expected = format!("</thead>\n<tbody>\n</tbody>\n</table>\n{html}");
        assert!(
            rendered(&format!("|a|\n|-|\n{end}")).ends_with(&expected),
            "{end}"
        );
    }
    // A line outside of the quote is none of its rows.
    assert!(rendered("> |a|\n> |-|\nb").ends_with("</table>\n</blockquote>\n<p>b</p>\n"));
    assert!(rendered("> a|b\n-|-").starts_with("<blockquote>\n<p>a|b\n-|-</p>"));
}

#[test]
fn a_definition_is_not_shown() {
    assert_eq!(
        rendered("[a]: https://example.org\n[b]: c\nd"),
        "<p>d</p>\n"
    );
    assert_eq!(rendered("[a]: https://example.org"), "");
    // Below a definition there is no heading.
    assert_eq!(rendered("[a]: b\n==="), "<p>===</p>\n");
    assert_eq!(rendered("[a]: b\n---"), "<hr>\n");
    assert_eq!(rendered("[a]: b\nc\n---"), "<h4>c</h4>\n");
    // The second one with a name is shown.
    assert_eq!(rendered("[a]: b\n[a]: c"), "<p>a: c</p>\n");
}

#[test]
fn more_elements_than_a_page_has_are_none() {
    // Each `*a*` is one, the paragraph is another.
    let source = |count: usize| "*a* ".repeat(count);
    let mut budget = Budget::new();
    assert!(
        render(
            &source(MAX_ELEMENTS - 1),
            &[],
            Pictures::AsLinks,
            &mut budget
        )
        .is_some()
    );
    assert!(!budget.spend());
    let mut budget = Budget::new();
    assert_eq!(
        render(&source(MAX_ELEMENTS), &[], Pictures::AsLinks, &mut budget),
        None
    );
    // The budget is as it was: the file gets colours like any other then, and so do the next ones.
    assert_eq!(Budget::new().since(budget), 0);
    // Line breaks, rules and code count too.
    for one in ["`a` ", "a\\\n", "***\n"] {
        assert_eq!(
            render(
                &one.repeat(MAX_ELEMENTS + 1),
                &[],
                Pictures::AsLinks,
                &mut Budget::new()
            ),
            None,
            "{one}"
        );
    }
}

#[test]
fn a_few_bytes_cannot_become_many() {
    // A name of three bytes for an address of 1 900.
    let source = |count: usize| {
        format!(
            "[a]: https://{}\n\n{}",
            "b".repeat(1_900),
            "[a]\n".repeat(count)
        )
    };
    let html = render(&source(5), &[], Pictures::AsLinks, &mut Budget::new()).unwrap();
    assert!(html.len() > 5 * 1_900);
    assert_eq!(
        render(&source(50), &[], Pictures::AsLinks, &mut Budget::new()),
        None
    );
    // What only has many elements is fine: an empty cell is one byte long, and nine on the page.
    let table = format!(
        "a|b\n-|-\n{}",
        format!("{}\n", "|".repeat(1_000)).repeat(90)
    );
    let html = render(&table, &[], Pictures::AsLinks, &mut Budget::new()).unwrap();
    assert!(html.len() > table.len() * MARKDOWN_GROWTH + MARKDOWN_EXTRA);
    let many = "&*a*".repeat(10_000);
    assert!(
        render(&many, &[], Pictures::AsLinks, &mut Budget::new())
            .unwrap()
            .len()
            > many.len() * 3
    );
}

#[test]
fn the_most_bytes_are_those_of_the_growth_and_of_the_elements() {
    assert!(fits(8 * 100 + 4_096 + 24 * 3, 100, 3));
    assert!(!fits(8 * 100 + 4_096 + 24 * 3 + 1, 100, 3));
    assert!(fits(4_096, 0, 0) && !fits(4_097, 0, 0));
}

#[test]
fn a_definition_leads_where_a_link_would() {
    for (to, href) in [
        ("https://a.example/&amp;\\*", "https://a.example/&amp;*"),
        ("<./b.rs>", "#file-1"),
    ] {
        let files = Text::new(
            "",
            vec![NewFile {
                name: "b.rs".to_owned(),
                language: None,
                content: String::new(),
            }],
        )
        .unwrap();
        let html = render(
            &format!("[a]: {to}\n\n[a] [b][a]"),
            files.files(),
            Pictures::AsLinks,
            &mut Budget::new(),
        )
        .unwrap();
        assert_eq!(
            html.matches(&format!("<a href=\"{href}\" ")).count(),
            2,
            "{html}"
        );
    }
    assert_eq!(rendered("[a]: javascript:b\n\n[a] [b][a]"), "<p>a b</p>\n");
}

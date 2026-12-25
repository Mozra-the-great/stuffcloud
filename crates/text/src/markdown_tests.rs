use super::*;
use crate::limits::MAX_ELEMENTS;
use crate::text::{NewFile, Text};

fn rendered(source: &str) -> String {
    render(source, &[], &mut Budget::new()).unwrap()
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
        "<ul>\n<li>a</li>\n<li>b</li>\n</ul>\n"
    );
    assert_eq!(rendered("7. a"), "<ol start=\"7\">\n<li>a</li>\n</ol>\n");
    assert_eq!(
        rendered("- [ ] a\n- [x] b"),
        "<ul>\n<li>☐ a</li>\n<li>☑ b</li>\n</ul>\n"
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
        let expected = format!("<p><a href=\"{address}\" rel=\"nofollow\">a</a></p>\n");
        assert_eq!(rendered(source), expected);
    }
    assert_eq!(
        rendered("<b@example.org>"),
        "<p><a href=\"mailto:b@example.org\" rel=\"nofollow\">b@example.org</a></p>\n"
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
    assert_eq!(rendered(&format!("[a]({longest}b)")), "<p>a</p>\n");
}

#[test]
fn a_link_without_a_text_shows_its_address() {
    assert_eq!(
        rendered("[](https://example.org/&)b"),
        "<p><a href=\"https://example.org/&amp;\" rel=\"nofollow\">https://example.org/&amp;</a>b</p>\n"
    );
}

#[test]
fn a_picture_is_a_link_to_it() {
    assert_eq!(
        rendered("![a *b*](https://example.org/a.png \"c\")"),
        "<p><a href=\"https://example.org/a.png\" rel=\"nofollow\">🖼 a <em>b</em></a></p>\n"
    );
    assert_eq!(rendered("![a](b.png)"), "<p>🖼 a</p>\n");
    // Only the outer link counts, and the next one is a link again.
    assert_eq!(
        rendered("[![a](https://example.org/a)](https://example.org/b) <https://example.org/c>"),
        "<p><a href=\"https://example.org/b\" rel=\"nofollow\">🖼 a</a> <a href=\"https://example.org/c\" rel=\"nofollow\">https://example.org/c</a></p>\n"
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
        &mut Budget::new(),
    )
    .unwrap();
    assert_eq!(
        html,
        "<p><a href=\"#file-2\" rel=\"nofollow\">a</a> <a href=\"#file-1\" rel=\"nofollow\">b</a> c</p>\n"
    );
}

#[test]
fn what_is_nested_too_deep_is_text() {
    let quotes = |depth: usize| rendered(&format!("{} a", ">".repeat(depth)));
    // The paragraph is a level too.
    let deepest = quotes(MAX_DEPTH - 1);
    assert_eq!(deepest.matches("<blockquote>").count(), MAX_DEPTH - 1);
    assert_eq!(deepest.matches("<p>a</p>").count(), 1);
    let deeper = quotes(MAX_DEPTH);
    assert_eq!(deeper.matches("<blockquote>").count(), MAX_DEPTH);
    assert_eq!(deeper.matches("</blockquote>").count(), MAX_DEPTH);
    assert!(!deeper.contains("<p>") && deeper.contains("a\n"));
}

#[test]
fn a_table_or_a_list_is_there_as_a_whole_or_not_at_all() {
    let inside = |depth: usize, content: &str| {
        let mark = "> ".repeat(depth);
        rendered(&format!(
            "{mark}{}",
            content.replace('\n', &format!("\n{mark}"))
        ))
    };
    let table = "|a|b|\n|-|-|\n|c|d|";
    assert!(inside(MAX_DEPTH - 3, table).contains("<td>d</td>"));
    let flat = inside(MAX_DEPTH - 2, table);
    assert!(!flat.contains("<t") && flat.contains("a\nb\n"));
    assert!(inside(MAX_DEPTH - 2, "- a").contains("<li>a</li>"));
    let flat = inside(MAX_DEPTH - 1, "- a");
    assert!(!flat.contains("<ul>") && !flat.contains("<li>") && flat.contains("a\n"));
}

#[test]
fn a_block_after_a_deep_one_is_written_again() {
    let html = rendered(&format!("{} a\n\n*b*", ">".repeat(MAX_DEPTH + 5)));
    assert!(html.ends_with("</blockquote>\n<p><em>b</em></p>\n"));
}

#[test]
fn more_elements_than_a_page_has_are_none() {
    // Each `*a*` is one, the paragraph is another.
    let source = |count: usize| "*a* ".repeat(count);
    let mut budget = Budget::new();
    assert!(render(&source(MAX_ELEMENTS - 1), &[], &mut budget).is_some());
    assert!(!budget.spend());
    let mut budget = Budget::new();
    assert_eq!(render(&source(MAX_ELEMENTS), &[], &mut budget), None);
    // The budget is as it was: the file gets colours like any other then, and so do the next ones.
    assert_eq!(Budget::new().since(budget), 0);
    // Line breaks, rules and code count too.
    for one in ["`a` ", "a\\\n", "***\n"] {
        assert_eq!(
            render(&one.repeat(MAX_ELEMENTS + 1), &[], &mut Budget::new()),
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
    let html = render(&source(5), &[], &mut Budget::new()).unwrap();
    assert!(html.len() > 5 * 1_900);
    assert_eq!(render(&source(50), &[], &mut Budget::new()), None);
    // What only has many elements is fine: a row that is one byte long gets all the cells of its table.
    let table = format!(
        "{}\n{}\n{}",
        "|a".repeat(50),
        "|-".repeat(50),
        "|b\n".repeat(500)
    );
    let html = render(&table, &[], &mut Budget::new()).unwrap();
    assert_eq!(html.matches("<td>").count(), 50 * 500);
    assert!(html.len() > table.len() * MARKDOWN_GROWTH + MARKDOWN_EXTRA);
    let many = "&*a*".repeat(10_000);
    assert!(render(&many, &[], &mut Budget::new()).unwrap().len() > many.len() * 3);
}

#[test]
fn the_most_bytes_are_those_of_the_growth_and_of_the_elements() {
    assert!(fits(8 * 100 + 4_096 + 24 * 3, 100, 3));
    assert!(!fits(8 * 100 + 4_096 + 24 * 3 + 1, 100, 3));
    assert!(fits(4_096, 0, 0) && !fits(4_097, 0, 0));
}

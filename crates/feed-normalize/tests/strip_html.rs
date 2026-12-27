//! Text extraction held to the shapes that break a naive stripper.
//!
//! The cases in `tests/vectors/reference.json` are graded against the reference's answers. These are
//! the crate's own guarantees, stated as tests: what must never survive, what must always survive,
//! and the one flag that says a tail was dropped.
//!
//! ported: tests/test_backends.py::TestStripHtml for the four rendering cases; the rest are the
//! hostile shapes the reference's expression let through, each recorded in the vectors with both
//! answers.

use feed_normalize::{extract, strip_html};

#[test]
fn a_tag_whose_attribute_holds_the_bracket_is_dropped_whole() {
    // The naive expression stopped at the bracket inside the quoted value and printed the rest.
    assert_eq!(strip_html(r#"<a title="x > y">z</a>"#), "z");
    assert_eq!(strip_html(r#"<img src="a.png" alt="a > b">tail"#), "tail");
    assert_eq!(strip_html("<p data-x='>'>one</p>"), "one");
}

#[test]
fn a_script_or_style_body_is_not_text() {
    assert_eq!(strip_html("<script>alert('x')</script>tail"), "tail");
    assert_eq!(strip_html("<style>p{color:red}</style>tail"), "tail");
    assert_eq!(strip_html("<SCRIPT>alert(1)</SCRIPT>tail"), "tail");
    assert_eq!(strip_html("<script>kept</script >tail"), "tail");
    assert_eq!(
        strip_html("<p>before</p><script>if (a < b) { x(); }</script><p>after</p>"),
        "before\n\nafter"
    );
}

#[test]
fn an_unterminated_construct_drops_the_tail_and_says_so() {
    let text = extract("<p>kept</p><script>never closed");
    assert_eq!(text.text, "kept");
    assert!(text.dropped_tail);

    let text = extract("<p>kept</p><a title=\"unclosed");
    assert_eq!(text.text, "kept");
    assert!(text.dropped_tail);

    let text = extract("<p>kept</p><!-- never closed");
    assert_eq!(text.text, "kept");
    assert!(text.dropped_tail);

    let complete = extract("<p>kept</p>");
    assert!(!complete.dropped_tail);
}

#[test]
fn an_unclosed_inline_tag_still_yields_its_text() {
    // The reference did this too, and it is the benign case: the text is outside the tag.
    assert_eq!(strip_html("<p>unclosed <b>bold"), "unclosed bold");
    assert!(!extract("<p>unclosed <b>bold").dropped_tail);
}

#[test]
fn a_less_than_that_starts_nothing_is_text() {
    assert_eq!(strip_html("<p>a < b</p>"), "a < b");
    assert_eq!(strip_html("<p>1 <2 and 3> 2</p>"), "1 <2 and 3> 2");
    assert_eq!(strip_html("a <"), "a <");
}

#[test]
fn entities_are_decoded_once_and_never_rescanned() {
    assert_eq!(strip_html("&amp;lt;"), "&lt;");
    assert_eq!(strip_html("&amp;amp;"), "&amp;");
    assert_eq!(
        strip_html("&lt;b&gt;not a tag&lt;/b&gt;"),
        "<b>not a tag</b>"
    );
    assert_eq!(
        strip_html("Tom &amp; Jerry &#39;go&#39;"),
        "Tom & Jerry 'go'"
    );
    assert_eq!(strip_html("&#65;&#x41;&#X42;"), "AAB");
    assert_eq!(strip_html("&nbsp;x&nbsp;"), "x");
    // An entity this crate does not decode stays as it was written, which is a character.
    assert_eq!(strip_html("&unknown; &#xZZ; &#;"), "&unknown; &#xZZ; &#;");
}

#[test]
fn no_tag_survives_any_hostile_input() {
    let hostile = [
        "<p>a</p>",
        "<p onclick=\"x()\">a</p>",
        "<a href=x>a</a>",
        "<a href='x'>a</a>",
        "<p>a</p >",
        "<P>a</P>",
        "<br/>a",
        "<!--c-->a",
        "<![CDATA[a]]>",
        "<?xml a?>",
        "<p>a<script>b</script>c</p>",
        "<div>a<span>b</span></div>",
        "<p>a<b</p>",
        "a<br",
        "<p title='unclosed>a",
    ];
    for raw in hostile {
        let text = strip_html(raw);
        assert!(
            !text.contains('<'),
            "{raw:?} produced {text:?}, which still holds a bracket"
        );
    }
}

#[test]
fn an_entity_that_decodes_to_markup_is_text_and_the_docs_say_so() {
    // This is the case the module documentation is explicit about: the output is text, not a string
    // to render. A caller that puts it back inside a page must escape it first.
    assert_eq!(
        strip_html("<p>&lt;script&gt;alert(1)&lt;/script&gt;</p>"),
        "<script>alert(1)</script>"
    );
}

#[test]
fn rendering_is_breaks_and_collapsed_blank_lines() {
    assert_eq!(strip_html("<p>Hello <b>world</b></p>"), "Hello world");
    assert_eq!(strip_html("<p>a<br>b</p>"), "a\nb");
    assert_eq!(strip_html("<p>a<br />b</p>"), "a\nb");
    assert_eq!(strip_html("<p>a</p><p><br></p><p>b</p>"), "a\n\nb");
    assert_eq!(strip_html("<p>a\n\n\n\nb</p>"), "a\n\nb");
    assert_eq!(strip_html("<div><p>one</p>two</div>"), "one\n\ntwo");
    assert_eq!(strip_html("  <p>  </p>  "), "");
}

#[test]
fn extraction_is_a_pure_function_of_its_input_and_is_not_meant_to_run_twice() {
    let raw = "<p>a<script>b</script><a title=\">\">c</a>&amp;lt;</p>";
    assert_eq!(
        strip_html(raw),
        strip_html(raw),
        "the same input gives the same text"
    );
    assert_eq!(strip_html(raw), "ac&lt;");

    // The output is text, and text may legitimately hold something that looks like an entity: a
    // second pass decodes it again, which is why this is a single pass by contract and not a
    // formatter to be re-run.
    assert_eq!(strip_html(&strip_html(raw)), "ac<");
}

//! The scanner, held to the hostile shapes a bracket strip fails.
//!
//! ported: the reference's only text rule was `re.sub(r"<[^>]+>", "", body).strip()`, in the module
//! the parsers came from. The cases here are the shapes that expression gets wrong, and the vectors
//! record its answers beside this crate's.

use shadow_ingest::{extract, strip_html};

#[test]
fn markup_never_survives_as_markup() {
    assert_eq!(
        strip_html("<p>Hello from <strong>the public web</strong>!</p>"),
        "Hello from the public web!"
    );
    assert_eq!(strip_html("<div class=\"x\">keep</div>"), "keep");
    assert_eq!(strip_html("text </p > tail"), "text \n\n tail");
}

#[test]
fn a_quoted_attribute_value_does_not_end_the_tag() {
    // The reference's `<[^>]+>` stopped at the `>` inside the attribute and printed the rest of the
    // tag as if it were prose.
    assert_eq!(strip_html("<a title=\"x > y\">z</a>"), "z");
    assert_eq!(strip_html("<a title='x > y'>z</a>"), "z");
    assert_eq!(strip_html("<a title=\"unclosed>z"), "");
}

#[test]
fn script_and_style_bodies_are_not_text() {
    assert_eq!(strip_html("<script>alert(1)</script>tail"), "tail");
    assert_eq!(strip_html("<style>p{color:red}</style>tail"), "tail");
    assert_eq!(
        strip_html("before<script>a<b</script>after"),
        "beforeafter",
        "a script body may contain a bracket and is still not text"
    );
    assert_eq!(
        strip_html("<SCRIPT>alert(1)</SCRIPT>tail"),
        "tail",
        "the name is matched without case"
    );
}

#[test]
fn comments_and_declarations_are_dropped() {
    assert_eq!(strip_html("<!-- comment -->visible"), "visible");
    assert_eq!(strip_html("<!DOCTYPE html>visible"), "visible");
    assert_eq!(strip_html("<?xml version=\"1.0\"?>visible"), "visible");
}

#[test]
fn an_unterminated_construct_drops_its_tail() {
    let text = extract("<p>unterminated <b");
    assert_eq!(text.text, "unterminated");
    assert!(text.dropped_tail);

    let text = extract("<p>unterminated <!-- comment");
    assert_eq!(text.text, "unterminated");
    assert!(text.dropped_tail);

    let text = extract("<p>unterminated <script>alert(1)");
    assert_eq!(text.text, "unterminated");
    assert!(text.dropped_tail);

    let whole = extract("<p>closed</p>");
    assert!(!whole.dropped_tail, "a closed body drops nothing");
}

#[test]
fn entities_are_decoded_once() {
    // The reference replaced each entity over the whole string in turn, so an entity it had just
    // produced was decoded again: `&amp;lt;` came out as `<`.
    assert_eq!(strip_html("&amp;lt; once"), "&lt; once");
    assert_eq!(strip_html("a &lt; b"), "a < b");
    assert_eq!(strip_html("&amp;amp;"), "&amp;");
    assert_eq!(strip_html("&#65;&#x42;"), "AB");
    assert_eq!(strip_html("&unknown; stays"), "&unknown; stays");
    assert!(
        !strip_html("&amp;lt;b&amp;gt;").contains('<'),
        "a decoded bracket is a character, never a tag"
    );
}

#[test]
fn a_lone_bracket_is_text() {
    // Dropping it would be inventing meaning the source did not write.
    assert_eq!(strip_html("a < b"), "a < b");
    assert_eq!(strip_html("3 < 4 > 2"), "3 < 4 > 2");
    assert_eq!(strip_html("<"), "<");
}

#[test]
fn paragraph_and_line_breaks_are_rendered() {
    assert_eq!(strip_html("<p>one</p><p>two</p>"), "one\n\ntwo");
    assert_eq!(strip_html("line<br>break"), "line\nbreak");
    assert_eq!(
        strip_html("<p>a</p><p></p><p></p><p>b</p>"),
        "a\n\nb",
        "runs of three or more newlines collapse to two"
    );
    assert_eq!(strip_html("  <p>trimmed</p>  "), "trimmed");
}

#[test]
fn the_result_is_text_not_a_rendered_string() {
    // It is a value to read. A caller that puts it back inside a page escapes it first, and this
    // test exists so nobody mistakes the output for sanitised markup.
    let text = strip_html("<p>a &lt;b&gt; c</p>");
    assert_eq!(text, "a <b> c");
    assert!(text.contains('<'), "the output may contain a bracket");
}

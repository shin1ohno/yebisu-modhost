use super::*;

#[test]
fn a_long_badge_is_cut_between_letters() {
    let text = |text: &str| match message(text) {
        HostControl::Badge { text } => text,
        _ => String::new(),
    };
    assert_eq!(text(""), "");
    assert_eq!(text("12"), "12");
    assert_eq!(text(&"x".repeat(200)), "x".repeat(MAX_BADGE_BYTES));
    assert_eq!(text(&"漢".repeat(200)), "漢".repeat(MAX_BADGE_BYTES / 3));
}

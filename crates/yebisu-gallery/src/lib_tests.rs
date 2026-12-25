use super::shorten;

#[test]
fn a_text_for_the_person_is_short_and_plain() {
    assert_eq!(shorten("  a mod \n", 20), "a mod");
    assert_eq!(shorten("abcdef", 6), "abcdef");
    assert_eq!(shorten("abcdefg", 6), "abcde…");
    // An escape sequence, a bell, and a character that turns the text around.
    assert_eq!(shorten("a\u{1b}[31mb\u{7}\u{202e}c\nd", 40), "a[31mbc\nd");
}

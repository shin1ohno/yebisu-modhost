use super::*;

#[test]
fn words_end_where_python_ends_them() {
    let word = Pattern::new(r"\btabs\b");
    // The variation selector after an emoji is a letter for the engine only.
    assert!(word.is_in("⚙\u{fe0f}tabs"));
    assert!(!word.is_in("½tabs"));
    assert!(word.is_in("Ⓐtabs"));
    assert!(!word.is_in("étabs"));
    assert!(word.is_in("タブ tabs。"));
    assert!(!word.is_in("タブtabs"));
    assert!(Pattern::new(r"a\sb").is_in("a\u{1d}b"));
}

#[test]
fn places_are_places_in_the_text() {
    let text = "⚙\u{fe0f} ½ of the tab bar";
    let found = Pattern::new(r"tab ?bar").find(text);
    assert_eq!(found.map(|place| &text[place]), Some("tab bar"));
    let groups = Pattern::new(r"(\w+) of (x)?").groups(text);
    let groups = groups.map(|groups| (groups.text(1), groups.get(2)));
    assert_eq!(groups, Some(("½", None)));
}

#[test]
fn split_and_replace() {
    let ends = Pattern::new(r"(?<=[.!?。])\s|\n");
    assert_eq!(ends.split("a. b\nc"), ["a.", "b", "c"]);
    let swap = Pattern::new(r"(a)(b)");
    let swapped = swap.replace("xabab", |groups| groups.text(2).to_owned() + groups.text(1));
    assert_eq!(swapped, "xbaba");
    assert!(Pattern::whole("a|ab").is_in("ab"));
    assert!(!Pattern::whole("a|ab").is_in("ab\n"));
}

#[test]
fn ends_of_a_text_are_counted_in_characters() {
    assert_eq!((head("äbc", 2), tail("abç", 2)), ("äb", "bç"));
    assert_eq!((head("a", 2), tail("a", 2), tail("a", 0)), ("a", "a", ""));
    assert_eq!(strip("\u{1c}\u{3000}a\n"), "a");
    assert_eq!(even_lines("a\r\nb\rc".to_owned()), "a\nb\nc");
}

#[test]
fn a_broken_pattern_matches_nothing_and_is_counted() {
    assert!(!Pattern::new("(broken").is_in("(broken"));
    assert!(faults().contains(&"(broken".to_owned()));
}

#[test]
fn work_that_takes_too_long_ends() {
    let start = Instant::now();
    let word = Pattern::new(r"\bx\b");
    let endless = within(Duration::from_millis(30), || while word.is_in("a x b") {});
    assert!(matches!(endless, Err(Error::TooSlow)));
    assert!(start.elapsed() < Duration::from_secs(5));
    // The next one has its own time.
    let found = within(Duration::from_secs(60), || word.is_in("a x b"));
    assert!(matches!(found, Ok(true)));
}

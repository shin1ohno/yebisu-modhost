use super::*;

#[test]
fn only_what_changes_is_shown() {
    let old = "a\nb\nc\nd\ne\nf\ng";
    assert_eq!(difference(old, old), "");
    let new = "a\nb\nc\nD\ne\nE\nf\ng";
    assert_eq!(difference(old, new), " b\n c\n-d\n+D\n e\n+E\n f\n g");
    assert_eq!(difference("", "x\ny"), "+x\n+y");
    assert_eq!(difference("x\ny", "x"), " x\n-y");
    // Never as if nothing changed.
    assert!(difference("x\r\n", "x\n").contains("ends of lines"));
}

#[test]
fn a_long_change_is_shown_whole() {
    let all = |word: &str| {
        (0..2000)
            .map(|at| format!("{word}{at}\n"))
            .collect::<String>()
    };
    let shown = difference(&all("a"), &all("b"));
    assert_eq!(shown.lines().count(), 4000);
    assert!(shown.starts_with("-a0\n-a1\n"));
}

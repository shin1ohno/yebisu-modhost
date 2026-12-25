use super::*;

#[test]
fn the_answer_of_a_login_shell_is_framed() {
    let said = "Welcome!\nyebisu-path[/a:/b]yebisu-path\nbye";
    assert_eq!(framed(said), Some("/a:/b".into()));
    assert_eq!(framed("yebisu-path[$PATH]yebisu-path"), None);
    assert_eq!(framed("yebisu-path[]yebisu-path"), None);
    assert_eq!(framed("nothing"), None);
    assert!(ask("/bin/sh".as_ref()).is_some());
    assert_eq!(ask("/nonexistent/shell".as_ref()), None);
}

#[test]
fn folders_come_once_and_whole() {
    let paths = ["/a:relative:/b".into(), "/b::/c".into()];
    let all = join(&paths, ["/c", "/d"].map(PathBuf::from).into_iter());
    assert_eq!(all, OsString::from("/a:/b:/c:/d"));
}

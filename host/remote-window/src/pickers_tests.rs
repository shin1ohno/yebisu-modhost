//! Answers.

use super::*;

type Outcome = Result<(), Box<dyn std::error::Error>>;

#[test]
fn an_answer_is_a_list_of_absolute_paths() -> Outcome {
    let pickers = Pickers::new(Arc::default());
    let ask = |multiple| Pick {
        files: true,
        multiple,
        ..Pick::default()
    };
    let strings = |paths: &[&str]| Some(paths.iter().map(ToString::to_string).collect());
    let mut one = pickers.files(ask(false));
    let mut many = pickers.files(ask(true));
    let mut none = pickers.files(ask(true));
    let mut place = pickers.place(Path::new("/tmp"), "new.txt");
    pickers.picked(1, strings(&["relative", "/a", "/b"]));
    pickers.picked(2, strings(&["/a", "/b"]));
    pickers.picked(3, None);
    pickers.picked(4, strings(&["/tmp/x"]));
    // Unknown, or answered already.
    pickers.picked(1, strings(&["/c"]));
    pickers.picked(99, None);
    let paths = |paths: &[&str]| Some(paths.iter().map(PathBuf::from).collect::<Vec<_>>());
    let files = |answer: &mut Receiver<Files>| answer.try_recv().ok().flatten();
    assert_eq!(files(&mut one).ok_or("open")??, paths(&["/a"]));
    assert_eq!(files(&mut many).ok_or("open")??, paths(&["/a", "/b"]));
    assert_eq!(files(&mut none).ok_or("open")??, None);
    let place = place.try_recv()?.ok_or("open")??;
    assert_eq!(place, Some(PathBuf::from("/tmp/x")));
    Ok(())
}

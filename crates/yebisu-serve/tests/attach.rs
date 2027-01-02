//! `attach` end to end: the real commands and the real resident program, a client
//! at one end and a stand-in for Herdr's window at the other.

mod support;

use std::time::Duration;

use support::{Host, client::Test};
use yebisu_scene_wire::{ClientControl, GalleryAnswer, GalleryAsk, HostControl};

/// The stand-in. `yebisu-window` of the test host is a script that runs it.
#[test]
#[ignore = "is a program of the other tests"]
fn window_program() {
    if std::env::var_os("YEBISU_REMOTE").is_some()
        && let Err(error) = support::window::run()
    {
        eprintln!("the stand-in failed: {error}");
        std::process::exit(9);
    }
}

fn is_error(control: &HostControl) -> bool {
    matches!(control, HostControl::Error { .. })
}

#[test]
fn it_starts_one_resident_program_and_a_tap_comes_through() -> Test {
    let mut host = Host::new()?;
    assert!(host.status()?.is_none());
    let mut client = host.attach()?;
    client.until_text("layout main: 0 taps")?;
    client.tap("layout main")?;
    client.until_text("layout main: 1 taps")?;
    let first = host.status()?.ok_or("it does not run")?;
    assert_eq!(first["herdr"], "0.1.21");
    assert_eq!(first["client"], true);
    assert!(client.leave()?.success());

    // It goes on without a client, and the next one finds what was there.
    let mut client = host.attach()?;
    client.until_text("layout main: 1 taps")?;
    let second = host.status()?.ok_or("it does not run")?;
    assert_eq!(second["process"], first["process"]);

    // The app home was made quiet before the first start.
    let settings = std::fs::read_to_string(host.app("settings.json"))?;
    assert!(settings.contains("\"telemetry\": false"), "{settings}");
    assert!(host.app("shared.json").is_file());

    // Nobody else may look into the state.
    use std::os::unix::fs::PermissionsExt;
    for (name, mode) in [("", 0o700), ("serve.sock", 0o600), ("serve.log", 0o600)] {
        let about = std::fs::metadata(host.state(name))?;
        assert_eq!(about.permissions().mode() & 0o777, mode, "{name:?}");
    }

    assert!(host.command(&["stop"]).output()?.status.success());
    client.until("the end", |client| client.is_over)?;
    assert!(host.status()?.is_none());
    assert!(!host.state("serve.sock").exists());
    Ok(())
}

#[test]
fn the_newest_client_wins() -> Test {
    let mut host = Host::new()?;
    let mut first = host.attach()?;
    first.until_text("layout main")?;
    let mut second = host.attach()?;
    second.until_text("layout main")?;
    first.until("the end", |client| client.is_over)?;
    assert!(
        first.heard.last().is_some_and(is_error),
        "{:?}",
        first.heard
    );
    second.tap("layout main")?;
    second.until_text("1 taps")
}

#[test]
fn a_window_that_crashed_comes_back_and_its_last_picture_bridges_the_gap() -> Test {
    let mut host = Host::new()?;
    let mut client = host.attach()?;
    client.until_text("crash")?;
    client.tap("crash")?;
    // The link ends without an error, when there is something to dial for.
    client.until("the end", |client| client.is_over)?;
    assert!(!client.heard.iter().any(is_error), "{:?}", client.heard);
    let mut client = host.attach()?;
    client.until_text("layout main: 0 taps")?;
    client.tap("layout main")?;
    client.until_text("layout main: 1 taps")?;

    // One that crashes all the time is given up, and the gallery still answers.
    let program = host.path("parts/yebisu-window");
    let script = "#!/bin/sh\n[ \"$1\" = --version ] && echo 'herdr-app 0.1.21' && exit\nexit 4\n";
    std::fs::write(program, script)?;
    client.tap("crash")?;
    client.until("an error", |client| client.heard.iter().any(is_error))?;
    let (answer, _) = client.gallery(GalleryAsk::Stop { key: None })?;
    assert_eq!(answer, GalleryAnswer::All { stopped: true });

    // A client that comes now sees what was there last.
    let mut client = host.attach()?;
    client.until_text("layout main: 1 taps")?;
    client.watch(Duration::from_millis(300))?;
    assert!(!client.is_over);
    Ok(())
}

/// A picture without a window must not look live, and a client that hears of it too
/// early would drop the picture with the window.
#[test]
fn a_kept_picture_is_closed_once_the_client_has_it() -> Test {
    let mut host = Host::new()?;
    let mut client = host.attach()?;
    client.until_text("layout main: 0 taps")?;
    host.slow_down()?;
    let closed = HostControl::Closed { win: 1 };
    client.tap("crash")?;
    client.until("the end of the window", |client| {
        client.heard.contains(&closed)
    })?;

    // The same for one that comes meanwhile.
    let mut other = host.attach()?;
    other.is_slow = true;
    other.until_text("layout main: 0 taps")?;
    // No other message counts for it.
    other.send(ClientControl::Ping { n: 2 })?;
    other.watch(Duration::from_millis(500))?;
    assert!(!other.heard.contains(&closed), "{:?}", other.heard);
    other.catch_up()?;
    other.until("the end of the window", |other| {
        other.heard.contains(&closed)
    })?;
    // It dials for the new window by itself: nothing looks like a fault.
    other.until("the end", |other| other.is_over)?;
    assert!(!other.heard.iter().any(is_error), "{:?}", other.heard);
    let count = other.heard.iter().filter(|it| **it == closed).count();
    assert_eq!(count, 1);
    host.attach()?.until_text("layout main: 0 taps")
}

/// Between the moment a window stops to listen and the one it has ended, it is not
/// the next window: who comes then sees its last picture and stays.
#[test]
fn a_window_that_still_ends_is_not_the_next_one() -> Test {
    let mut host = Host::new()?;
    let mut client = host.attach()?;
    client.until_text("layout main: 0 taps")?;
    host.slow_down()?;
    let closed = HostControl::Closed { win: 1 };
    client.tap("hang up")?;
    client.until("the end of the window", |client| {
        client.heard.contains(&closed)
    })?;
    let mut other = host.attach()?;
    other.until("a hello", |other| !other.heard.is_empty())?;
    other.until_text("layout main: 0 taps")?;
    other.until("the end of the window", |other| {
        other.heard.contains(&closed)
    })?;
    other.watch(Duration::from_millis(500))?;
    assert!(!other.is_over, "{:?}", other.heard);
    other.until("the next window", |other| other.is_over)?;
    assert!(!other.heard.iter().any(is_error), "{:?}", other.heard);
    host.attach()?.until_text("layout main: 0 taps")
}

/// The last picture and the first one of a window that comes up now have the same
/// number, so one client never gets both.
#[test]
fn no_frame_has_the_number_of_another_one() -> Test {
    let mut host = Host::new()?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    client.resize(1000)?;
    client.until("the new size", |client| {
        let mut all = client.pictures.values();
        all.any(|frame| frame.scene.width == 1000)
    })?;
    host.slow_down()?;
    client.tap("crash")?;
    client.watch(Duration::from_millis(500))?;
    // The last picture does not fit this client at first.
    let mut client = host.attach()?;
    client.until("a hello", |client| !client.heard.is_empty())?;
    assert!(client.pictures.is_empty());
    client.resize(1000)?;
    client.until_text("layout main")?;
    // It fails when it refuses a frame. To see the window it dials again.
    client.until("the end", |client| client.is_over)?;
    host.attach()?.until_text("layout main: 0 taps")
}

#[test]
fn commands_say_what_is_wrong() -> Test {
    let host = Host::new()?;
    let run = |args: &[&str]| -> Test<(bool, String)> {
        let out = host.command(args).output()?;
        let said = [out.stdout, out.stderr].concat();
        Ok((out.status.success(), String::from_utf8(said)?))
    };
    let (is_fine, said) = run(&["attach", "--proto", "3"])?;
    assert!(!is_fine && said.contains("protocol 3"), "{said}");
    let (is_fine, said) = run(&["nonsense"])?;
    assert!(!is_fine && said.contains("usage:"), "{said}");
    let (is_fine, said) = run(&["stop"])?;
    assert!(!is_fine && said.contains("does not run"), "{said}");
    let (is_fine, said) = run(&["install-service"])?;
    assert!(is_fine && said.contains("yebisu-serve"), "{said}");
    // Only printed.
    assert!(!host.path("home/.config/systemd").exists());
    assert!(!host.path("home/Library").exists());
    let (is_fine, said) = run(&["install-service", "--write"])?;
    assert!(is_fine && said.contains("nothing was enabled"), "{said}");
    Ok(())
}

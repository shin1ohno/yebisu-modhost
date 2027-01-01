//! Whoever stops or removes an entry is not kept waiting, by an installation that is
//! under way or by what the host does for it itself.

mod support;

use std::{
    fs,
    time::{Duration, Instant},
};

use support::{
    Host,
    client::Test,
    put,
    steps::{RUNS, begin, bring, entry, install, item, read, remove, until_made},
};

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

const LOADS: &str = "curl -s https://127.0.0.1:1/x\n";

/// Nothing is installed yet, so both call off what was going to be.
#[test]
fn stopping_and_removing_call_off_a_first_installation() -> Test {
    for is_removed in [false, true] {
        let mut host = Host::new()?;
        let script = format!("{LOADS}touch ~/.started; sleep 30\n");
        let key = entry(&mut host, "notes", RUNS, &[("install.sh", &script)])?;
        let other = entry(&mut host, "other", "Nothing.", &[])?;
        let mut client = host.attach()?;
        let (card, next) = (install(&mut client, &key)?, install(&mut client, &other)?);
        begin(&mut client, 900, &key, &card)?;
        until_made(&host, &mut client, ".started")?;
        // This one waits for the first.
        begin(&mut client, 901, &other, &next)?;
        for key in [&other, &key] {
            let key = key.clone();
            let ask = match is_removed {
                true => yebisu_scene_wire::GalleryAsk::Remove { key },
                false => yebisu_scene_wire::GalleryAsk::Stop { key: Some(key) },
            };
            let notes = support::steps::notes(client.gallery(ask)?.0)?;
            assert!(
                notes.iter().any(|note| note.contains("called off")),
                "{notes:?}"
            );
        }
        client.watch(Duration::from_secs(2))?;
        for key in [&key, &other] {
            assert!(!item(&mut client, key)?.installed);
        }
        assert!(!host.app("mods/notes").exists() && !host.app("mods/other").exists());
        let state = read(&host.state("gallery.json"));
        assert!(!state.contains("me/"), "{state}");
        assert_eq!(fs::read_dir(host.state("setups"))?.count(), 0);
        // Asked for again, it is asked about again.
        install(&mut client, &other)?;
        bring(&mut client, &other)?;
        assert!(item(&mut client, &other)?.installed);
        remove(&mut client, &other)?;
    }
    Ok(())
}

/// The host itself walks through what a step made, and through nothing twice.
#[test]
fn links_that_a_step_makes_hold_nothing_up() -> Test {
    let mut host = Host::new()?;
    let folder = host.path("repositories/me/notes/mods/notes/node_modules");
    fs::create_dir_all(&folder)?;
    for at in 0..6 {
        std::os::unix::fs::symlink(".", folder.join(format!("l{at}")))?;
    }
    let script = format!(
        "{LOADS}D=~/.config/herdr-app/mods/notes/node_modules; mkdir -p $D\n\
         for n in 0 1 2 3 4 5; do ln -s . $D/l$n; done; ln -s / ~/.zshrc; echo x > $D/made\n"
    );
    let files = [
        ("install.sh", script.as_str()),
        ("mods/notes/node_modules/x", "x"),
    ];
    let key = entry(&mut host, "notes", RUNS, &files)?;
    put(&host.path("home/.zshrc"), "mine")?;
    let mut client = host.attach()?;
    let start = Instant::now();
    bring(&mut client, &key)?;
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "{:?}",
        start.elapsed()
    );
    assert!(host.app("mods/notes/node_modules/made").exists());
    remove(&mut client, &key).map(drop)
}

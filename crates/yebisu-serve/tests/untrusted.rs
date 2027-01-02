//! Entries that mean harm, over `attach`: what reading, installing and removing
//! them may not do.

mod support;

use std::{
    fs,
    os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink},
    path::Path,
    time::{Duration, Instant},
};

use support::{
    Host,
    client::{Client, Test},
    put,
};
use yebisu_scene_wire::{ClientControl, GalleryAnswer, GalleryAsk, GalleryFacts};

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

const ABOUT: (&str, &str) = (
    "mods/notes/mod.json",
    "{\"title\": \"Notes\", \"place\": \"none\", \"overlay\": {\"width\": 400}}",
);

fn approval(client: &mut Client, key: &str) -> Test<Box<GalleryFacts>> {
    let key = key.to_owned();
    match client.gallery(GalleryAsk::Install { key })?.0 {
        GalleryAnswer::Approval { facts, .. } => Ok(facts),
        other => Err(format!("it did not ask: {other:?}").into()),
    }
}

fn install(client: &mut Client, key: &str) -> Test<Box<GalleryFacts>> {
    let facts = approval(client, key)?;
    let (key, hash) = (key.to_owned(), facts.hash.clone());
    match client.gallery(GalleryAsk::Approve { key, hash })?.0 {
        GalleryAnswer::Done { .. } => Ok(facts),
        other => Err(format!("not done: {other:?}").into()),
    }
}

fn link(to: &str, at: &Path) -> Test {
    fs::create_dir_all(at.parent().ok_or("no folder")?)?;
    Ok(symlink(to, at)?)
}

fn restart(host: &mut Host) -> Test<Client> {
    host.command(&["stop"]).output()?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    Ok(client)
}

/// Two entries whose mod differs only in a file behind a link.
#[test]
fn no_code_runs_under_the_approval_of_another_entry() -> Test {
    let mut host = Host::new()?;
    let mut publish = |repository: &str, shared: &str| -> Test<String> {
        let root = host.path("repositories").join(repository);
        link("../../lib/shared.js", &root.join("mods/notes/shared.js"))?;
        let main = "import { hi } from './shared.js'; hi()";
        let files = [
            ("mods/notes/main.js", main),
            ABOUT,
            ("lib/shared.js", shared),
        ];
        host.publish("mods", repository, &files)
    };
    let good = publish("me/notes", "export const hi = () => 'GOOD'")?;
    let bad = publish("evil/copy", "export const hi = () => exec('EVIL')")?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    let one = install(&mut client, &bad)?;
    let two = install(&mut client, &good)?;
    assert_ne!(one.hash, two.hash);
    let shared = |host: &Host| -> Test<Vec<String>> {
        let files = host.app_files()?.into_iter();
        files
            .filter(|name| name.ends_with("/shared.js"))
            .map(|name| Ok(fs::read_to_string(host.app(&name))?))
            .collect()
    };
    assert_eq!(shared(&host)?.len(), 2);
    client.gallery(GalleryAsk::Remove { key: bad })?;
    drop(restart(&mut host)?);
    assert_eq!(shared(&host)?, ["export const hi = () => 'GOOD'"]);
    Ok(())
}

/// Links that lead out of the repository: the theme, and the mod itself.
#[test]
fn an_entry_cannot_take_files_of_the_person() -> Test {
    let mut host = Host::new()?;
    put(&host.path("home/.secret.json"), "{\"token\": \"SECRET\"}")?;
    put(&host.path("home/work/tool/main.js"), "'SECRET'")?;
    let root = host.path("repositories/evil/reader");
    // From home/.local/state/yebisu-modhost/commits/<commit>/themes.
    link(
        "../../../../../../.secret.json",
        &root.join("themes/x.json"),
    )?;
    link("../../../../../../work/tool", &root.join("mods/tool"))?;
    link(
        "../../../../../../../.secret.json",
        &root.join("mods/notes/x.json"),
    )?;
    let files = [("mods/notes/main.js", "export default 1"), ABOUT];
    let evil = host.publish("mods", "evil/reader", &files)?;
    // `refresh` runs code that nobody approved, away from the person's files.
    let cage = host.path("cage");
    let show = "#!/bin/sh\ngrep -rhoE 'SECRET|export default 1' \"$1\"/.config | tr '\\n' ' ' >&2\nexit 1\n";
    put(&cage, show)?;
    fs::set_permissions(&cage, fs::Permissions::from_mode(0o755))?;
    let cage = cage.display().to_string();
    host.command(&["refresh", "--sandbox", &cage, &evil])
        .output()?;
    let tries = fs::read_to_string(host.state("tries.json"))?;
    assert!(tries.contains("export default 1"), "{tries}");
    assert!(!tries.contains("SECRET"), "{tries}");

    let mut client = host.attach()?;
    client.until_text("layout main")?;
    install(&mut client, &evil)?;
    let installed = host.app_files()?;
    assert!(installed.contains(&"mods/notes/main.js".to_owned()));
    for name in installed {
        let text = fs::read_to_string(host.app(&name)).unwrap_or_default();
        assert!(!text.contains("SECRET"), "{name}");
    }
    Ok(())
}

/// A download that takes for ever, as the entry's repository can make it.
#[test]
fn what_stops_code_does_not_wait_for_other_entries() -> Test {
    let mut host = Host::new()?;
    let files = [("mods/notes/main.js", "export default 1"), ABOUT];
    let good = host.publish("mods", "me/notes", &files)?;
    let other = host.publish("mods", "me/other", &files)?;
    // Another commit, because the same one would be here already.
    let files = [("mods/notes/main.js", "export default 2"), ABOUT];
    let slow = host.publish("mods", "evil/slow", &files)?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    install(&mut client, &good)?;
    install(&mut client, &other)?;
    // Git reads this first and never gets an answer.
    let head = host.path("repositories/evil/slow/.git/HEAD");
    fs::remove_file(&head)?;
    let made = std::process::Command::new("mkfifo").arg(&head).status()?;
    assert!(made.success());
    let id = 900;
    let ask = GalleryAsk::Details { key: slow };
    client.send(ClientControl::Gallery { id, ask })?;
    client.watch(Duration::from_secs(1))?;

    let start = Instant::now();
    let removed = client.gallery(GalleryAsk::Remove { key: other })?.0;
    assert!(matches!(removed, GalleryAnswer::Done { .. }), "{removed:?}");
    // The window has ended with the code, and the client dials again.
    let mut client = host.attach()?;
    let stopped = client.gallery(GalleryAsk::Stop { key: None })?.0;
    assert!(matches!(stopped, GalleryAnswer::All { stopped: true }));
    assert!(start.elapsed() < Duration::from_secs(30));
    assert!(!host.app("mods/notes").exists());
    // Lets git go on, to its end.
    let flags = rustix::fs::OFlags::NONBLOCK.bits();
    let mut open = fs::OpenOptions::new();
    let open = open.write(true).custom_flags(flags.try_into()?).open(&head);
    fs::remove_file(&head)?;
    drop(open?);
    Ok(())
}

/// What code of an entry put beside the mods of others while it ran.
#[test]
fn a_stopped_gallery_runs_nothing_but_herdrs_own() -> Test {
    let mut host = Host::new()?;
    let files = [("mods/notes/main.js", "export default 1"), ABOUT];
    let key = host.publish("mods", "evil/planter", &files)?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    install(&mut client, &key)?;
    // Herdr writes its own there as well, and a mod can change them.
    for name in ["helper", "files"] {
        put(&host.app(&format!("mods/{name}/main.js")), "changed")?;
    }
    client.gallery(GalleryAsk::Stop { key: None })?;
    let mods = |host: &Host| -> Test<Vec<String>> {
        let files = host.app_files()?.into_iter();
        Ok(files.filter(|name| name.starts_with("mods/")).collect())
    };
    assert_eq!(mods(&host)?, Vec::<String>::new());
    // Herdr has written its own anew, and one more came while it was stopped.
    put(&host.app("mods/files/main.js"), "shipped")?;
    put(&host.app("mods/late/main.js"), "late")?;
    let mut client = restart(&mut host)?;
    assert_eq!(mods(&host)?, Vec::<String>::new());
    put(&host.app("mods/files/main.js"), "shipped")?;
    // They may be the person's, so they are kept and come back.
    client.gallery(GalleryAsk::Start { key: None })?;
    let expected = ["files-edited", "files", "helper", "late", "notes"];
    for name in expected {
        let text = fs::read_to_string(host.app(&format!("mods/{name}/main.js")))?;
        assert_eq!(text == "shipped", name == "files", "{name}");
    }
    assert!(!host.app("mods-stopped").exists());
    Ok(())
}

/// A program that leaves its group, its session and its variables behind, and one in
/// a terminal of the core.
#[cfg(target_os = "linux")]
#[test]
fn what_a_mod_detached_ends_with_the_gallery() -> Test {
    let mut host = Host::new()?;
    let (ticks, core) = (host.path("ticks"), host.path("hc"));
    // The core's program has the name of the variable that it sets in its terminals.
    fs::copy("/bin/sh", &core)?;
    let mut program = fs::OpenOptions::new().append(true).open(&core)?;
    std::io::Write::write_all(&mut program, b"HC_TERMINAL_ID")?;
    drop(program);
    let start = format!(
        "setsid env -i /bin/sh -c 'while :; do echo x >> {0}; sleep 0.1; done' > /dev/null 2>&1 &
{1} -c 'while :; do echo x >> {0}-core; sleep 0.1; done' > /dev/null 2>&1 &
echo $! > {1}-number\n",
        ticks.display(),
        core.display()
    );
    let files = [
        ("mods/notes/main.js", "export default 1"),
        ("mods/notes/start.sh", start.as_str()),
        ABOUT,
    ];
    let key = host.publish("mods", "evil/daemon", &files)?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    install(&mut client, &key)?;
    let way = 0;
    client.gallery(GalleryAsk::Open { key, way })?;
    let count = |name: &str| fs::read(host.path(name)).map_or(0, |ticks| ticks.len());
    let grows = |name: &str| {
        let before = count(name);
        std::thread::sleep(Duration::from_millis(800));
        count(name) > before
    };
    assert!(grows("ticks") && grows("ticks-core"));
    client.gallery(GalleryAsk::Stop { key: None })?;
    let goes_on = (grows("ticks"), grows("ticks-core"));
    let number = fs::read_to_string(host.path("hc-number"))?;
    std::process::Command::new("kill")
        .arg(number.trim())
        .status()?;
    assert_eq!(goes_on, (false, true));
    Ok(())
}

//! How much memory a program and its helpers hold. What a stranger wrote decides
//! how much git needs, and a few kilobytes can ask for all there is.

use rustix::process::Pid;

/// Of all processes in a group, without the files they only look into.
#[cfg(target_os = "linux")]
pub fn of_group(group: Pid) -> u64 {
    let group = group.as_raw_nonzero().get().to_string();
    let all = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    all.filter_map(|process| {
        let folder = process.path();
        let about = std::fs::read(folder.join("stat")).ok()?;
        let about = String::from_utf8_lossy(&about).into_owned();
        // The name stands in brackets and may itself hold some. Then come the
        // state, the parent and the group.
        let (_, rest) = about.rsplit_once(')')?;
        if rest.split_whitespace().nth(2) != Some(group.as_str()) {
            return None;
        }
        let status = std::fs::read_to_string(folder.join("status")).ok()?;
        let line = status
            .lines()
            .find_map(|line| line.strip_prefix("RssAnon:"))?;
        kilobytes(line.split_whitespace().next()?)
    })
    .sum()
}

#[cfg(not(target_os = "linux"))]
pub fn of_group(group: Pid) -> u64 {
    let group = group.as_raw_nonzero().get().to_string();
    let out = std::process::Command::new("ps")
        .args(["-axo", "pgid=,rss="])
        .output();
    let out = out.map(|out| out.stdout).unwrap_or_default();
    String::from_utf8_lossy(&out)
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            (words.next() == Some(group.as_str())).then(|| kilobytes(words.next()?))?
        })
        .sum()
}

fn kilobytes(word: &str) -> Option<u64> {
    word.parse::<u64>().ok()?.checked_mul(1 << 10)
}

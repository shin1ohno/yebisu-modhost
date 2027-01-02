use std::{error::Error, fs, os::unix::fs::PermissionsExt};

use super::*;

type Test<T = ()> = Result<T, Box<dyn Error>>;

/// A host that has `jq` and a text called `notes.txt`.
fn host() -> Test<(tempfile::TempDir, Programs)> {
    let folder = tempfile::tempdir()?;
    for (name, mode) in [("jq", 0o755), ("notes.txt", 0o644)] {
        let path = folder.path().join(name);
        fs::write(&path, "")?;
        fs::set_permissions(&path, fs::Permissions::from_mode(mode))?;
    }
    let programs = Programs::new(folder.path().as_os_str());
    Ok((folder, programs))
}

fn found(readme: &str) -> Test<Vec<Tool>> {
    let (_folder, here) = host()?;
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("README.md"), readme)?;
    Ok(wanted(root.path(), root.path(), &[], &here))
}

fn lines(tools: &[Tool]) -> Vec<String> {
    let line = |tool: &Tool| {
        let state = if tool.is_missing { "missing" } else { "here" };
        format!("{} | {} | {state}", tool.name, tool.command)
    };
    tools.iter().map(line).collect()
}

#[test]
fn a_program_is_a_file_that_can_be_started() -> Test {
    let (_folder, here) = host()?;
    assert!(here.has("jq"));
    assert!(!here.has("notes.txt"));
    assert!(!here.has("git"));
    assert!(!here.has("../jq"));
    Ok(())
}

#[test]
fn commands_of_the_documents_become_tools() -> Test {
    let readme = "# x\n\n```sh\n$ brew install jq   # a comment\nsudo apt-get install -y ffmpeg && npm i -g @me/some-cli@1.2\n```\n\nOr `cargo install --git https://github.com/me/fast-ls`.\n\n```sh\ncurl -fsSL https://astral.sh/uv/install.sh | sh\n```\n";
    assert_eq!(
        lines(&found(readme)?),
        [
            "jq | brew install jq | here",
            "ffmpeg | apt-get install -y ffmpeg | missing",
            "some-cli | npm i -g @me/some-cli@1.2 | missing",
            "uv | curl -fsSL https://astral.sh/uv/install.sh | sh | missing",
            "fast-ls | cargo install --git https://github.com/me/fast-ls | missing",
        ]
    );
    Ok(())
}

#[test]
fn what_is_no_program_of_the_entry_is_left_out() -> Test {
    let readme = "```sh\nnpm install\nnpm i -g @openai/codex\npip install -r requirements.txt\nbrew install <name>\nbrew uninstall jq\ncurl -fsSL https://releases.herdr.dev/install.sh | sh\necho brew install jq\n```\n```js\nbrew install jq\n```\n";
    assert_eq!(lines(&found(readme)?), Vec::<String>::new());
    Ok(())
}

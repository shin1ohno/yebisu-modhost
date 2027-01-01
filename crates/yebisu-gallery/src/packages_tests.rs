use std::{fs, os::unix::fs::PermissionsExt};

use super::*;
use crate::world::{Test, World, put};

fn host(world: &World, programs: &[&str]) -> Test<Programs> {
    let bin = world.path("bin");
    for name in programs {
        put(&bin, name, "#!/bin/sh")?;
        fs::set_permissions(bin.join(name), fs::Permissions::from_mode(0o755))?;
    }
    Ok(Programs::new(bin.as_os_str()))
}

fn tool(name: &str, command: &str) -> Tool {
    Tool {
        name: name.to_owned(),
        command: command.to_owned(),
        is_missing: true,
    }
}

#[test]
fn a_missing_program_comes_with_the_command_of_this_host() -> Test {
    let world = World::new()?;
    let here = host(&world, &["apt-get", "git"])?;
    let tools = vec![
        tool("rg", "brew install ripgrep"),
        tool("odd", "brew install odd"),
        tool("built", "cargo install built"),
    ];
    let code = "exec('git', ['x']); exec('fd', ['.']);
// exec('no', [])
exec('osascript', []); exec('strange', [1]); exec(\"fd\", [])";
    let code = format!("{code}{}if (isMac) exec('mdutil', [])", " ".repeat(300));
    let all = for_host(tools, &code, &|name| name == "built", &here);
    let all: Vec<(&str, &str)> = all
        .iter()
        .map(|tool| (tool.name.as_str(), tool.command.as_str()))
        .collect();
    assert_eq!(
        all,
        [
            ("rg", "sudo apt install ripgrep"),
            // Nobody knows better than its documents.
            ("odd", "brew install odd"),
            ("fd", "sudo apt install fd-find"),
            ("strange", ""),
        ]
    );
    Ok(())
}

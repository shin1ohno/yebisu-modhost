//! What no step can do: accounts and keys.

use std::path::PathBuf;

use super::{Entry, by_hand::Line, read_doc, told::documents};
use crate::place::text::{length, patterns, strip};

patterns! {
    SECRET = r"(?i)\b(?:api[ -]?keys?|(?:access|bot|personal|auth|api|session) tokens?|client (?:id|secret)|passwords?|credentials?|subscription key)\b|\b[A-Z][A-Z0-9_]*_(?:TOKEN|KEY|SECRET|PASSWORD)\b";
    ACT = r"(?i)^(?:\W|\d)*(?:\*\*[^*]+\*\*:?\s*)?(?:then |first |next |now |please )?(?:set|put|add|paste|create|enter|fill|get|generate|export|sign in|log in|run|open|connect|edit|store|save|copy|configure|register|authorize)\b";
    LOGIN = r"^(?:gh|glab|claude|codex|gcloud|aws|az|vercel|heroku|fly|flyctl|supabase|wrangler|npx wrangler|linear|jira|acli|railway|netlify|firebase|spotify_player|ncspot|tea|bw|op|doppler|stripe|hf|huggingface-cli|modal|ollama|tailscale|gemini|opencode|copilot)\s+(?:auth\s+)?(?:login|signin|authenticate|configure|sso login)\b";
    NO_NEED = r"(?i)never|don'?t|do not|no (?:api )?key|without";
    FENCE = r"(?ms)^( *)(`{3,}|~{3,})([^\n]*)\n(.*?)^\1\2";
    PARAGRAPHS = r"\n\s*\n|\n\s*(?:[-*]|\d+[.)])\s|(?<=[.!?])\s";
    MARKS = r"\]\([^)]{0,400}\)|[*\[]";
    SPACES = r"\s+";
}

/// So many lines are enough to know what is asked for.
const MOST: usize = 3;

/// Short lines from the documents, the plainest first.
pub fn yours(entry: &Entry<'_>, lines: &[Line], mods: &[PathBuf]) -> Vec<String> {
    let logins = lines
        .iter()
        .filter(|line| !line.is_above && length(&line.command) < 80 && LOGIN.is_in(&line.command));
    let mut out: Vec<String> = logins.map(|line| line.command.clone()).collect();
    for (file, is_above) in documents(entry.root, &entry.base, mods) {
        if is_above || file.extension().is_some_and(|end| end == "json") {
            continue;
        }
        let text = FENCE.replace(&read_doc(&file), |_| "\n\n".to_owned());
        for sentence in PARAGRAPHS.split(&text) {
            let bare = MARKS.replace(sentence, |_| String::new());
            let bare = SPACES.replace(&bare, |_| " ".to_owned());
            let bare = strip(&bare);
            let is_short = (13..260).contains(&length(bare));
            if is_short && SECRET.is_in(bare) && ACT.is_in(bare) && !NO_NEED.is_in(bare) {
                out.push(bare.to_owned());
            }
        }
    }
    let mut seen: Vec<String> = Vec::new();
    for line in out {
        if !seen.contains(&line) {
            seen.push(line);
        }
    }
    seen.truncate(MOST);
    seen
}

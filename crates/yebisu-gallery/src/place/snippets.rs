//! Code that a recipe asks the owner to paste into a copy of one of Herdr's own
//! mods, put in where the words say exactly where.
//!
//! "Clone `tabs`, and in `mods/my-tabs/main.js` add this after the Changes button"
//! is a change anyone can make without thinking; "add these lines where your mod
//! draws an icon" is not. This is strict: the documents name the copy, every piece
//! of code they give for it has a place that exists exactly once in the installed
//! Herdr's file, every name the code uses is known there (what `herdr` exports is
//! added to the import), and the brackets still match. Otherwise nothing is
//! changed, and the plan says that the step is left to the person. A button for a
//! panel of Herdr's stack is the work of `tab_bar`.

use std::collections::{BTreeMap, BTreeSet};

use indexmap::IndexMap;

use super::{
    patches::{Ask, Changed, LeftOut, cloned, read},
    text::{Pattern, literal, patterns, strip, tail},
};

patterns! {
    FENCE = r"(?ms)^( *)(`{3,}|~{3,})([^\n]*)\n(.*?)^\1\2";
    OLD = r"(?i)\b(?:replace|change|swap|turn|troque|substitua|reemplaza|cambia)\b";
    WITH = r"(?i)\A\W*(?:with|by|to|into|→|por|con)\W*$";
    STRINGS = r#""(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'"#;
    COMMENTS = r"(?s)//[^\n]*|/\*.*?\*/";
    TEMPLATE = r"`(?:\\.|[^`\\])*`";
    IN_TEMPLATE = r"\$\{([^}]*)\}";
    REGEX = r"/(?:\\.|\[(?:\\.|[^\]\\\n])*\]|[^/\\\n\s*])(?:\\.|\[(?:\\.|[^\]\\\n])*\]|[^/\\\n])*/[gimsuy]*(?=[.,;)\s])";
    DECLARED = r"\b(?:const|let|var|function|class)\s+(\w+)";
    DECLARED_PARTS = r"\b(?:const|let|var)\s*[\[{]([^=]*)[\]}]\s*=";
    DECLARATION = r"\b(?:const|let|var)\b([^;]*)";
    NEXT_DECLARED = r",\s*(\w+)\s*=(?![=>])";
    ARROW_LIST = r"\(([^()]*)\)\s*=>";
    ARROW_ONE = r"([A-Za-z_$][\w$]*)\s*=>";
    METHOD = r"(?m)^\s*(?:async\s+)?(\w+)\s*\(([^()]*)\)\s*\{";
    NAME = r"[A-Za-z_$][\w$]*";
    WORD = r"\w+";
    USED = r"(\.\.\.|\?\.|\.)?\s*(?<![\w$])([A-Za-z_$][\w$]*)(?![\w$])(?!\s*:(?!:))";
    CHOSEN = r"[?:]\s*([A-Za-z_$][\w$]*)\s*:";
    SPACES = r"\s+";

    STEP = r"\n\s*(?:\d+\.|[-*])\s|\n\s*\n(?=[^\n]*\n)";
    WHOLE_LINE = r"(?i)(?:line|linha|línea|ligne|Zeile)\b[^`\n]{0,60}`([^`\n]{6,160})`";
    LINE_THAT = r"(?i)\b(?:replace|change|swap|turn|troque|substitua|reemplaza|cambia)\b[^`\n]{0,60}lines? that (?:reads?|says?|contains?)[^`\n]{0,20}`([^`\n]{6,160})`";
    BOTH = r"(?i)\bboth\b";
    TOP_OF = r"\b(?:top|start|beginning) of (?:the )?`?(\w+)\(";
    CONSTANTS = r"\Aconst \w+ = .*;(?:\s*//.*)?$";
    CONSTANT = r"\Aconst (\w+)";
    PUTS_IN = r"(?i)\b(?:replace|change|swap|turn|troque|substitua|reemplaza|cambia)\b|\binstead of\b|\bin place of\b|\binclude|\badd\b|\benabled\b";
    BEFORE_FILES = r"(?i)\bbefore\b[^.\n]{0,40}\bfiles\b";
    BEFORE_WINDOW = r"(?i)\bbefore\b[^.\n]{0,40}\bwindow(?:'s)? buttons\b";
    AFTER_ROW = r"(?i)\bafter the `([\w-]+)` row\b";
    BESIDE_BUTTON = r"(?i)\b(before|after) the `([\w-]+)` button\b";
    AFTER_PANELS = r"(?i)(?:\bafter\b|\bbeside\b|\bnext to\b|\bjunto a\b|\bdespués de\b|\bdepois d)[^.\n]{0,60}\b(?:changes|files|panel buttons|other(?:s| buttons| panel buttons))\b";

    IMPORT = r"(?m)^import\b[^;]*;";
    PANEL_CODE = r#"panelButton\(|const enabled = "#;
    PANEL_BUTTON = r#"panelButton\(\s*["'`]|const enabled = "#;
    PASTE = r"(?i)\b(?:add|paste|insert|put)\b[^\n]{0,160}$";
    SENTENCES = r"\n|(?<=[.!?])\s(?=[A-Z])";
    SMALL_CHANGE = r"(?i)\b(?:change|replace|swap|set)\b[^`\n]{0,30}`([^`\n]{6,80})`\s*(?:to|with|by|→)\s*`([^`\n]{3,80})`";
    WHOLE_MOD = r"export default|extends View";
    HEADING = r"(?m)^#{1,6} ";
    SPEAKS_OF_COPY = r"(?i)mod\.clone|\bclone|\bcopy\b|\bcopia\b";
    RIGHT_AFTER = r"right after the[^\n]{0,60}line\s*$";
    JUST_ADD = r"\A\s*add\s*$";
    OPTIONAL = r"(?i)\bor replace\b|\boptional";
    NUMBERED = r"(?m)^[ \t]*//[ \t]*(\d+[.)][^\n]*)\n";
}

const SCRIPTS: [&str; 5] = ["js", "javascript", "jsx", "mjs", "ts"];
const KNOWN: &str = "await break case catch class const continue default delete do else export extends false finally for from function get if import in instanceof let new null of return set static super switch this throw true try typeof undefined var void while yield async Array Boolean Date Error Infinity JSON Map Math NaN Number Object Promise Reflect RegExp Set String Symbol WeakMap console globalThis isNaN localStorage parseFloat parseInt structuredClone setTimeout clearTimeout encodeURIComponent decodeURIComponent";
const BY_HAND: &str = "it has to be fitted in by hand";

/// The names Herdr's modules offer to a mod, by module.
pub type Exports = BTreeMap<String, BTreeSet<String>>;
/// The modules, in the order they are looked into.
pub const MODULES: [&str; 3] = ["herdr", "gpui-base", "gpui-kit"];

fn squeeze(text: &str) -> String {
    strip(&SPACES.replace(text, |_| " ".to_owned())).to_owned()
}

/// The counts of the brackets outside strings and comments.
fn balance(code: &str) -> [i64; 3] {
    let bare = STRINGS.replace(code, |_| "\"\"".to_owned());
    let bare = COMMENTS.replace(&bare, |_| String::new());
    [('(', ')'), ('[', ']'), ('{', '}')].map(|(open, close)| {
        let steps = bare
            .chars()
            .map(|c| i64::from(c == open) - i64::from(c == close));
        steps.sum()
    })
}

/// The names a piece of code uses from outside itself: not a property, a key or
/// what it declares.
fn names_in(code: &str) -> BTreeSet<String> {
    let bare = COMMENTS.replace(code, |_| String::new());
    let bare = TEMPLATE.replace(&bare, |groups| {
        let inside = IN_TEMPLATE.all(groups.text(0));
        let inside: Vec<&str> = inside.iter().map(|one| one.text(1)).collect();
        format!(" {} ", inside.join(" "))
    });
    let bare = STRINGS.replace(&bare, |_| "\"\"".to_owned());
    let bare = REGEX.replace(&bare, |_| "\"\"".to_owned());
    let mut own: BTreeSet<String> = BTreeSet::new();
    for (list, of) in [(&*DECLARED_PARTS, &*WORD), (&*ARROW_LIST, &*NAME)] {
        for groups in list.all(&bare) {
            let names = of.all(groups.text(1)).into_iter();
            own.extend(names.map(|name| name.text(0).to_owned()));
        }
    }
    for groups in DECLARATION.all(&bare) {
        let names = NEXT_DECLARED.all(groups.text(1)).into_iter();
        own.extend(names.map(|name| name.text(1).to_owned()));
    }
    for groups in METHOD.all(&bare) {
        own.insert(groups.text(1).to_owned());
        let names = NAME.all(groups.text(2)).into_iter();
        own.extend(names.map(|name| name.text(0).to_owned()));
    }
    for one in [&*DECLARED, &*ARROW_ONE] {
        own.extend(
            one.all(&bare)
                .into_iter()
                .map(|name| name.text(1).to_owned()),
        );
    }
    let used = USED.all(&bare).into_iter();
    let used = used.filter(|one| matches!(one.get(1), None | Some("...")));
    let mut names: BTreeSet<String> = used.map(|one| one.text(2).to_owned()).collect();
    names.extend(
        CHOSEN
            .all(&bare)
            .into_iter()
            .map(|one| one.text(1).to_owned()),
    );
    let known: BTreeSet<&str> = KNOWN.split(' ').collect();
    names.retain(|name| !own.contains(name) && !known.contains(name.as_str()));
    names
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn cut(lines: &[&str]) -> usize {
    let full = lines.iter().filter(|line| !line.trim().is_empty());
    full.map(|line| indent(line)).min().unwrap_or_default()
}

/// The piece's lines with the indentation of the line they stand beside.
fn fitted(new: &[&str], beside: &str) -> Vec<String> {
    let pad = &beside[..indent(beside)];
    let cut = cut(new);
    let lines = new.iter().map(|line| match line.get(cut..) {
        Some(rest) if !line.trim().is_empty() => format!("{pad}{rest}"),
        _ => (*line).to_owned(),
    });
    lines.collect()
}

fn one_line(lines: &[String], is: &dyn Fn(&str) -> bool) -> Option<usize> {
    let mut hits = lines.iter().enumerate().filter(|(_, line)| is(line));
    let (at, _) = hits.next()?;
    hits.next().is_none().then_some(at)
}

/// A piece of code from the documents.
struct Piece {
    /// The words before it.
    before: String,
    code: String,
    /// The code it takes the place of.
    old: Option<String>,
}

/// The text with this piece in, or nothing when the words do not say one place.
fn place(text: &str, piece: &Piece) -> Option<String> {
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let new: Vec<&str> = piece.code.trim_matches('\n').split('\n').collect();
    let last = STEP
        .split(tail(&piece.before, 420))
        .pop()
        .unwrap_or_default();
    let is_code = |line: &&&str| !line.trim().is_empty() && !line.trim_start().starts_with("//");
    let chain = new
        .iter()
        .find(is_code)
        .map_or("", |line| line.trim_start());
    let put = |mut lines: Vec<String>, place: std::ops::Range<usize>, new: Vec<String>| {
        lines.splice(place, new);
        Some(lines.join("\n"))
    };
    if let Some(old) = &piece.old {
        // "Replace <code> with <code>"
        let full = |line: &&str| !line.trim().is_empty();
        let want: Vec<String> = old.split('\n').filter(full).map(squeeze).collect();
        let have: Vec<(usize, String)> = lines
            .iter()
            .enumerate()
            .filter(|(_, line)| !line.trim().is_empty())
            .map(|(at, line)| (at, squeeze(line)))
            .collect();
        let mut spots = have.windows(want.len().max(1)).filter(|window| {
            let lines = window.iter().map(|(_, line)| line);
            lines.eq(want.iter())
        });
        let (Some(spot), None) = (spots.next(), spots.next()) else {
            return None;
        };
        let (first, last) = (spot.first()?.0, spot.last()?.0);
        let new = fitted(&new, &lines[first]);
        return put(lines, first..last + 1, new);
    }
    let have: BTreeSet<String> = lines.iter().map(|line| squeeze(line)).collect();
    if new.iter().all(|line| have.contains(&squeeze(line))) {
        // A small change made it already.
        return Some(text.to_owned());
    }
    let whole = WHOLE_LINE.groups(last).filter(|_| OLD.is_in(last));
    if let Some(groups) = whole.or_else(|| LINE_THAT.groups(last)) {
        let named = squeeze(groups.text(1));
        let hits: Vec<usize> = (0..lines.len())
            .filter(|at| squeeze(&lines[*at]).contains(&named))
            .collect();
        let most = if BOTH.is_in(last) { 2 } else { 1 };
        let is_whole =
            |at: &usize| squeeze(&lines[*at]).trim_end_matches(';') == named.trim_end_matches(';');
        if hits.is_empty() || hits.len() > most || hits.len() > 1 && !hits.iter().all(is_whole) {
            return None;
        }
        for at in hits.into_iter().rev() {
            let new = fitted(&new, &lines[at]);
            lines.splice(at..at + 1, new);
        }
        return Some(lines.join("\n"));
    }
    if let Some(groups) = TOP_OF.groups(last) {
        let start = Pattern::new(format!(
            r"\A\s*(?:async\s+)?{}\([^)]*\)\s*\{{\s*$",
            literal(groups.text(1))
        ));
        let at = one_line(&lines, &|line| start.is_in(line))?;
        return put(lines, at + 1..at + 1, fitted(&new, "    "));
    }
    let cut = cut(&new);
    let outer: Vec<&str> = new
        .iter()
        .filter(|line| is_code(line))
        .filter_map(|line| line.get(cut..))
        .filter(|line| !line.starts_with(char::is_whitespace))
        .collect();
    if !outer.is_empty() && outer.iter().all(|line| CONSTANTS.is_in(line)) {
        // `const enabled = …` instead of the line that declares it; what it needs
        // comes before it.
        let spots: Vec<usize> = outer
            .iter()
            .filter_map(|line| {
                let name = CONSTANT.groups(line)?.text(1).to_owned();
                let same = Pattern::new(format!(r"\A\s*const {name} = .*;\s*$"));
                one_line(&lines, &|line| same.is_in(line))
            })
            .collect();
        let [at] = spots.as_slice() else {
            return None;
        };
        if !PUTS_IN.is_in(last) {
            return None;
        }
        let new = fitted(&new, &lines[*at]);
        return put(lines, *at..*at + 1, new);
    }
    if !chain.starts_with('.') {
        return None;
    }
    let (at, is_after) = beside_child(&lines, last)?;
    let line = &lines[at];
    let is_even = |code: &str| balance(code) == [0, 0, 0];
    if !line.trim_start().starts_with('.') || !is_even(line) || !is_even(&piece.code) {
        return None;
    }
    let (at, new) = (at + usize::from(is_after), fitted(&new, line));
    put(lines, at..at, new)
}

/// The line of a child the words name, and whether the new one goes after it.
fn beside_child(lines: &[String], last: &str) -> Option<(usize, bool)> {
    let with = |text: &str| one_line(lines, &|line| line.contains(text));
    let with_pattern = |pattern: String| {
        let pattern = Pattern::new(pattern);
        one_line(lines, &|line| pattern.is_in(line))
    };
    if BEFORE_FILES.is_in(last) {
        return Some((with("panelButton(\"files\"")?, false));
    }
    if BEFORE_WINDOW.is_in(last) {
        return Some((with(".when(w?.buttons")?, false));
    }
    if let Some(groups) = AFTER_ROW.groups(last) {
        let name = literal(groups.text(1));
        let row = with_pattern(format!(r#"\.(?:child|when)\([^\n]*\brow\("{name}""#));
        return Some((row?, true));
    }
    if let Some(groups) = BESIDE_BUTTON.groups(last) {
        let name = literal(groups.text(2));
        let button = with_pattern(format!(r#"\.(?:child|when)\(.*\bbutton\("{name}""#));
        return Some((button?, groups.text(1).eq_ignore_ascii_case("after")));
    }
    AFTER_PANELS
        .is_in(last)
        .then(|| Some((with("panelButton(\"changes\"")?, true)))?
}

/// The text with the names of `herdr` and of Herdr's widgets that the new code uses
/// added to its imports, or nothing when a name is unknown.
fn with_imports(text: String, code: &str, exports: &Exports) -> Option<String> {
    let mut text = text;
    let head = IMPORT.all(&text);
    let head: Vec<&str> = head.iter().map(|one| one.text(0)).collect();
    let head = head.join("\n");
    for name in names_in(code) {
        let word = literal(&name);
        let imported = Pattern::new(format!(r"\b{word}\b"));
        let declared = Pattern::new(format!(
            r"\b(?:const|let|var|function|class)\s+{word}\b|\b(?:const|let|var)\b[^;\n]*,\s*{word}\s*=|\b{word}\s*=>|[{{(,]\s*{word}\s*[,)}}=]"
        ));
        if imported.is_in(&head) || declared.is_in(&text) {
            continue;
        }
        let has = |module: &&&str| exports.get(**module).is_some_and(|all| all.contains(&name));
        let home = MODULES.iter().find(has)?;
        let line = Pattern::new(format!(
            r#"(?m)^import \{{([^}}]*)\}} from ["']{}["'];"#,
            literal(home)
        ));
        let place = line.groups(&text).and_then(|line| line.place(1));
        match place {
            Some(place) => {
                let had = text[place.clone()]
                    .trim_end()
                    .trim_end_matches(',')
                    .to_owned();
                text.replace_range(place, &format!("{had}, {name} "));
            }
            None => text = format!("import {{ {name} }} from \"{home}\";\n{text}"),
        }
    }
    Some(text)
}

/// A fenced piece of the documents with where it stands.
struct Fence<'d> {
    start: usize,
    end: usize,
    is_script: bool,
    code: &'d str,
}

fn fences(docs: &str) -> Vec<Fence<'_>> {
    let all = FENCE.all(docs).into_iter().map(|groups| {
        let language = strip(groups.get(3).unwrap_or_default()).to_lowercase();
        let language = language.split(' ').next().unwrap_or_default();
        let place = groups.all();
        Fence {
            start: place.start,
            end: place.end,
            is_script: SCRIPTS.contains(&language),
            code: groups.place(4).map_or("", |place| &docs[place]),
        }
    });
    all.collect()
}

/// The pieces for each copy, in the order of the documents.
fn pieces(docs: &str, names: &IndexMap<String, String>) -> IndexMap<String, Vec<Piece>> {
    let mut todo: IndexMap<String, Vec<Piece>> = IndexMap::new();
    // Small changes inside a sentence: change `x` to `y` in the copy.
    for name in names.keys() {
        let file = format!("mods/{name}/main.js");
        for sentence in SENTENCES.split(docs) {
            if !sentence.contains(&file) {
                continue;
            }
            for groups in SMALL_CHANGE.all(sentence) {
                let old = groups.text(1);
                let is_cut = old.contains('…') || old.contains("...");
                if old.contains("mod") && old.contains(':') && !is_cut {
                    todo.entry(name.clone()).or_default().push(Piece {
                        before: String::new(),
                        code: groups.text(2).to_owned(),
                        old: Some(old.to_owned()),
                    });
                }
            }
        }
    }
    let fences = fences(docs);
    for (at, fence) in fences.iter().enumerate() {
        if !fence.is_script || WHOLE_MOD.is_in(fence.code) {
            continue;
        }
        let above = tail(&docs[..fence.start], 1500);
        let headings = HEADING.all(above);
        let above = &above[headings.last().map_or(0, |last| last.all().start)..];
        let is_named = |name: &&String| {
            let name = literal(name);
            Pattern::new(format!(r"mods/{name}/main\.js|mods/{name}\b")).is_in(above)
        };
        let named = names.keys().rfind(is_named);
        let only = names.keys().next().filter(|_| names.len() == 1);
        let Some(about) = named.or(only.filter(|_| SPEAKS_OF_COPY.is_in(above))) else {
            continue;
        };
        let before = at.checked_sub(1).and_then(|at| fences.get(at));
        let after = fences.get(at + 1);
        let near = &docs[before.map_or(0, |one| one.end)..fence.start];
        let follow = match after {
            Some(next) => &docs[fence.end..next.start],
            None => super::text::head(&docs[fence.end..], 300),
        };
        let old = before.filter(|one| {
            let start = at.checked_sub(2).and_then(|at| fences.get(at));
            let words = &docs[start.map_or(0, |one| one.end)..one.start];
            WITH.is_in(near) && OLD.is_in(tail(words, 300))
        });
        // The old code: the next piece takes its place.
        let is_old = WITH.is_in(follow) && after.is_some() && OLD.is_in(tail(near, 300));
        let is_hint = RIGHT_AFTER.is_in(strip(near)) && JUST_ADD.is_in(follow);
        if is_old || is_hint || OPTIONAL.is_in(tail(near, 300)) {
            continue;
        }
        let pieces = todo.entry(about.clone()).or_default();
        // One block with numbered steps.
        let steps = NUMBERED.all(fence.code);
        let is_numbered = steps
            .first()
            .is_some_and(|first| fence.code[..first.all().start].trim().is_empty());
        if is_numbered {
            for (at, step) in steps.iter().enumerate() {
                let next = steps.get(at + 1);
                let end = next.map_or(fence.code.len(), |next| next.all().start);
                pieces.push(Piece {
                    before: step.text(1).to_owned(),
                    code: fence.code[step.all().end..end].to_owned(),
                    old: None,
                });
            }
        } else {
            pieces.push(Piece {
                before: near.to_owned(),
                code: fence.code.to_owned(),
                old: old.map(|old| old.code.to_owned()),
            });
        }
    }
    todo
}

/// Whether the documents have code for a copy that they do not name.
fn has_loose_code(docs: &str) -> bool {
    docs.contains("mod.clone")
        && fences(docs).iter().any(|fence| {
            let before = tail(&docs[..fence.start], 420).replace('\n', " ");
            fence.is_script && !PANEL_CODE.is_in(fence.code) && PASTE.is_in(&before)
        })
}

/// What the documents say one of the modules exports.
fn told_exports(docs: &str, exports: &Exports) -> Exports {
    let mut all = exports.clone();
    for module in MODULES {
        let named = Pattern::new(format!(
            r#"((?:`\w+`(?:,| and|,? )*)+)\s*from\s*[`"]{}[`"]"#,
            literal(module)
        ));
        for groups in named.all(docs) {
            let names = Pattern::new(r"`(\w+)`");
            let names = names.all(groups.text(1)).into_iter();
            let names = names.map(|name| name.text(1).to_owned());
            all.entry(module.to_owned()).or_default().extend(names);
        }
    }
    all
}

/// Every copy whose pieces all have a place, and what is left to the person.
pub fn find(ask: &Ask<'_>, exports: &Exports) -> (Vec<Changed>, LeftOut) {
    let Ask {
        docs,
        shipped,
        have,
        ..
    } = *ask;
    let mut names = cloned(docs);
    names.retain(|_, of| shipped.contains_key(of));
    let (mut got, mut lost) = (Vec::new(), LeftOut::new());
    if names.is_empty() {
        if has_loose_code(docs) {
            let what = "the code its documents give for copies of Herdr's mods";
            lost.push((what.to_owned(), BY_HAND.to_owned()));
        }
        return (got, lost);
    }
    let exports = told_exports(docs, exports);
    for (name, pieces) in pieces(docs, &names) {
        let Some(of) = names.get(&name) else {
            continue;
        };
        let start = shipped
            .get(of)
            .and_then(|folder| read(&folder.join("main.js")));
        let Some(start) = start.filter(|_| !have.contains(&name)) else {
            continue;
        };
        let is_button =
            |piece: &Piece| PANEL_BUTTON.is_in(&piece.code) && piece.code.matches('\n').count() < 6;
        if ["tabs", "sheet-tabs"].contains(&of.as_str()) && pieces.iter().all(is_button) {
            // `tab_bar` makes these.
            continue;
        }
        let made = pieces.iter().try_fold(start.clone(), |text, piece| {
            let inline = piece.old.as_ref().filter(|old| {
                let is_statement =
                    old.trim_start().starts_with("const") || old.trim_start().starts_with('.');
                !old.contains(['\n', ';']) && !is_statement
            });
            let text = match inline {
                Some(old) => (1..=2)
                    .contains(&text.matches(old.as_str()).count())
                    .then(|| text.replace(old.as_str(), &piece.code))?,
                None => place(&text, piece)?,
            };
            with_imports(text, &piece.code, &exports)
        });
        match made.filter(|made| *made != start && balance(made) == balance(&start)) {
            Some(made) => got.push(Changed {
                name,
                of: of.clone(),
                files: BTreeMap::from([("main.js".to_owned(), made)]),
                by: "the changes its documents give".to_owned(),
            }),
            None => {
                let what = format!("the code its documents give for a copy of {of}");
                lost.push((what, BY_HAND.to_owned()));
            }
        }
    }
    (got, lost)
}

#[cfg(test)]
#[path = "snippets_tests.rs"]
mod tests;

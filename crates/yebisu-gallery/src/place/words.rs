//! What an entry's documents say in words about its place.

use std::collections::BTreeMap;

use super::{
    docs::flow,
    json::number,
    layout::{Part, Spot},
    text::{Pattern, head, length, literal, patterns, tail},
};

/// A spot with where in the sidebar: `after` or `before` a list.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Place {
    pub spot: Spot,
    pub after: Option<&'static str>,
    pub before: Option<&'static str>,
}

impl Place {
    pub const fn new(spot: Spot) -> Self {
        Self {
            spot,
            after: None,
            before: None,
        }
    }

    const fn after(list: &'static str) -> Self {
        Self {
            spot: "side-extra",
            after: Some(list),
            before: None,
        }
    }

    const fn before(list: &'static str) -> Self {
        Self {
            spot: "side-extra",
            after: None,
            before: Some(list),
        }
    }

    pub const fn after_agents() -> Self {
        Self::after("agents")
    }

    /// The order the rules settle ties by.
    fn rank(&self) -> String {
        match (self.after, self.before) {
            (Some(list), _) => format!("{}:{list}", self.spot),
            (_, Some(list)) => format!("{}:-{list}", self.spot),
            _ => self.spot.to_owned(),
        }
    }

    pub fn part(self, px: Option<f64>, base: Part) -> Part {
        let part = base.with(self.spot, px);
        if self.spot != "side-extra" {
            return part;
        }
        Part {
            after: self.after.map(str::to_owned).or(part.after),
            before: self.before.map(str::to_owned).or(part.before),
            ..part
        }
    }
}

patterns! {
    // Words for a spot, most telling first. Each language only where recipes use it.
    WATCH = r"\b(a|an|one|its|the) (hidden |invisible )?[01] ?px (block|row|column)\b|\b(block|row|column) (of|with|that is|has) (no size|zero size|[01] ?px)\b|\bzero-size\b|\b0 ?[×x] ?0(?: ?px)? (hidden |invisible |floating )*(block|float)\b";
    UNDER_AGENTS = r#"(below|under(neath)?|beneath|after)\s+(the\s+|your\s+)?(existing\s+|shipped\s+)?[`"]?agents[`"]?(\s+(list|block|panel|section))?\b|agents\s*(の下|下方|下面|列表下|아래)|debajo de (los )?agent"#;
    OVER_SPACES = r#"(above|over|before)\s+(the\s+|your\s+)?(existing\s+|shipped\s+)?[`"]?spaces[`"]?(\s+(list|block|panel|section))?\b|top of the (left )?side ?bar|spaces\s*(の上|上方|上面|위)"#;
    UNDER_SPACES = r#"(below|under(neath)?|beneath|after|between)\s+(the\s+|your\s+)?(existing\s+|shipped\s+)?[`"]?spaces[`"]?(\s+(list|block|panel|section))?\b(?! and agents above)|(above|over|before)\s+(the\s+)?[`"]?agents[`"]?(\s+(list|block|panel|section))?\b"#;
    RAIL = r"first child of the root|(far|outer) left (edge|side|of the window)|left edge of the window|\bactivity (rail|bar)\b";
    TOP = r#"(below|under(neath)?|beneath) (the |your )?[`"]?(tab ?bar|tab ?strip|tab row|tabs|sheet-tabs)[`"]?|between the tab ?bar and"#;
    SIDEBAR_FOOT = r"(bottom|foot(er)?) of the (left )?side\s?bar|侧(边)?栏底部|サイドバーの(下|フッター)";
    SIDE_TOP = r"side ?bar'?s? (existing )?(brand|top|header|head) (block|bar|row)|\bbrand block\b";
    TABS_BESIDE = r#"(right|left|beside|next to|after|end) (end |side )?(of |to )?(the )?[`"]?(tab bar|tab strip|tab row|tabs|sheet-tabs)[`"]?|in the tab (bar|row|strip)|to the tab (bar|row)|tab (bar|row)'?s? (button|children)|标签栏(右|左|旁)"#;
    BOTTOM = r#"status ?-?(bar|line|row)|[`"]status[`"]? (row|block|bar)|workspace-status|bottom (bar|row|strip|edge of the window)|bottom of (the|your) (window|work)|状态栏|底部状态|底栏|ステータスバー|상태 ?표시줄|상태 ?바|barra de estado|строк\w+ состояния|statusleiste|barre d'état"#;
    TOP_BAR = r"title ?bar|top bar|across the top|top of the window|标题栏|顶栏|タイトルバー|제목 ?표시줄";
    RIGHT = r"(beside|next to|(to the )?right of) (the |your )?(main |active |focused )?terminals?( block| area| pane)?\b";
    PANEL = r"panel-body|`panel`|files (/|and|or|&) changes|(files|changes) (panel|and|or)|next to (the )?(files|changes)|beside (the )?(files|changes)|right[- ](hand )?(side )?(panel|dock|column|sidebar)|side panel|(右侧|右側|오른쪽|справа)\b.{0,16}(面板|パネル|패널|панел)|右侧面板|panel (derecho|lateral)";
    FLOAT = r#"`?"?floating"?`? (array|block|entry|list|mod)|`floating`|悬浮窗|フローティング"#;
    SIDEBAR = r"\bsidebar-lists\b|\bside\s?bar (block|column|section|widget)\b|\b(to|in|into|at) (the|your|herdr'?s) (left )?side\s?bar\b|侧边栏|侧栏|サイドバー|사이드바|barra lateral|боков\w+ панел|seitenleiste|barre latérale";

    PUT = r"(?i)\b(add|put|place|insert|dock|goes|sits?|lives?|shows? (it )?(up )?|belongs|occupies|takes|install|drop|append|block|appears|always visible|pinned)\b|放|添加|插入|加入|追加|置|配置|추가|넣|añad|agreg|coloc|добав|помест|füge|ajout";

    // What the first paragraph says it is.
    IS_TOAST = r"\b(toast mod|notification (toasts?|cards?)|herdr'?s (own )?(toasts?|notifications?),|replaces? (herdr'?s )?(the )?(shipped |built-in )?toasts?)\b|通知(卡片|弹窗)";
    IS_MENU = r"\b(right-click|context|terminal'?s?) menu (for|of) (the |a )?(terminals?|panes?)|replaces? (herdr'?s |the )?(shipped |built-in )?(terminal|right-click) menu|终端右键菜单";
    IS_HEADER = r"\b(pane headers?|header (on|of|for) (each|every|the) pane|bar (on|above|over) (each|every) (pane|terminal))\b|窗格(顶栏|标题)|ペインヘッダー";
    IS_TABS = r"^.{0,70}\b(tab ?bar|tab strip|(herdr'?s |the )tabs?,|tabs that|tab row)\b|标签栏|タブバー|탭 ?바";
    IS_SPACES = r"^.{0,80}\b(spaces (list|tree|sidebar|section|panel|block)|(herdr'?s |the )spaces( list)?,|list of spaces|sidebar shows spaces)\b|スペース一覧";
    IS_AGENTS = r"^.{0,80}\b(agents? (list|sidebar|section)|(herdr'?s |the )agents( list)?,)";
    IS_FILES = r"\b(files panel (replacement|with)|(herdr'?s |the |shipped )files (panel|mod) (with|,|plus|but))";
    IS_CHANGES = r"\b(changes panel (replacement|with)|(herdr'?s |the |shipped )changes (panel|mod) (with|,|plus|but))";
    IS_SIDEBAR = r"^.{0,60}\b((whole|entire|left|new|complete|replacement) side ?bar|sidebar (for|replacement|that))\b(?! (panel|section|block|widget|card|list|column|row)\b)";
    IS_STATUS = r"^.{0,120}\b(status ?-?(bar|line|strip|row)|bottom bar|\d\dpx footer)\b|状态栏|ステータスバー|barra de estado";
    IS_SIDE_EXTRA = r"\bside ?bar (block|section|widget|card|strip|meter|list|panel)\b|\bsits? in (the|your|herdr'?s) (left )?side ?bar\b|\b(under|below) (the |your )?agents\b";
    IS_FLOAT = r"\b(float(s|ing) (over|on|above|widget|card|panel|button|pill|badge|mascot|pet)|draggable (widget|card|pill)|悬浮)\b";
    IS_PANEL = r"^.{0,160}\b(side panel|panel block|herdr panel|native panel|(files?|explorer|browser|git) panel|an? (compact |live |small |native |herdr |read-only )*pane(l)?\b)|面板|パネル|패널";

    PIECE_WORD = r"\b(tab ?bar|tab strip|tab row|side ?bar|spaces|agents)\b";
    BEFORE_PIECE = r"\b(in|inside|of|at|on|to|into|beside|under|from|near|next to|after|within)\s+(the |your |herdr'?s |an? )*(app'?s )?$";

    SPACES = r"\s+";
    TAGS = r"(?s)<!--.*?-->|<[^>]+>";
    PARAGRAPH = r"\n\s*\n";
    RULER = r"\A(?:[-=\s]*)\z";
    FENCED = r"(?s)```.*?```";
    HIDDEN = r"(?i)\b(?:hidden|invisible)\b";
    NO_SIZE = r"\b0 ?[×x] ?0\b";
    ROLE_WORD = r"\b(?:role|props|part)\b";
    SENTENCE_END = r"(?<=[.!?。])\s|\n";
    SIZE = r#"size["'`]?\W{0,6}\{\s*["']?px["']?\s*:\s*(\d+)"#;
}

fn spots() -> [(Place, &'static Pattern); 15] {
    [
        (Place::new("watch"), &WATCH),
        (Place::after("agents"), &UNDER_AGENTS),
        (Place::before("spaces"), &OVER_SPACES),
        (Place::after("spaces"), &UNDER_SPACES),
        (Place::new("rail"), &RAIL),
        (Place::new("top"), &TOP),
        (Place::after("agents"), &SIDEBAR_FOOT),
        (Place::new("side-top"), &SIDE_TOP),
        (Place::new("tabs-beside"), &TABS_BESIDE),
        (Place::new("bottom"), &BOTTOM),
        (Place::new("top-bar"), &TOP_BAR),
        (Place::new("right"), &RIGHT),
        (Place::new("panel"), &PANEL),
        (Place::new("float"), &FLOAT),
        (Place::after("agents"), &SIDEBAR),
    ]
}

/// The bars of the window.
pub const BARS: [Spot; 6] = ["bottom", "top-bar", "tabs-beside", "top", "rail", "watch"];

/// The spot a short text names. The first pattern wins, so the special ones
/// stand first. Big things do not fit a bar.
pub fn spot(text: &str, is_big: bool) -> Option<Place> {
    let text = text.to_lowercase();
    spots()
        .into_iter()
        .filter(|(place, _)| !is_big || !BARS.contains(&place.spot))
        .find(|(_, pattern)| pattern.is_in(&text))
        .map(|(place, _)| place)
}

/// The text without its markup, on one line.
pub fn plain(text: &str) -> String {
    let line = SPACES.replace(&without_marks(text), |_| " ".to_owned());
    super::text::strip(&line).to_owned()
}

/// A space for every mark, and for a picture or the address of a link. By hand,
/// because a pattern looks for the end of each link again, up to the end of the
/// text.
fn without_marks(text: &str) -> String {
    /// The next one of a character, looked for once.
    struct Next<'t>(&'t str, char, Option<usize>);
    impl Next<'_> {
        fn from(&mut self, at: usize) -> Option<usize> {
            if self.2.is_some_and(|next| next < at) {
                self.2 = self.0[at..].find(self.1).map(|next| at + next);
            }
            self.2
        }
    }
    let next = |c: char| Next(text, c, text.find(c));
    let (mut bracket, mut round) = (next(']'), next(')'));
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let close = match c {
            '!' if text[at..].starts_with("![") => bracket.from(at),
            ']' => Some(at),
            _ => None,
        };
        let close = close.filter(|close| text[*close..].starts_with("]("));
        if let Some(end) = close.and_then(|close| round.from(close)) {
            out.push(' ');
            at = end + 1;
            continue;
        }
        out.push(if "*_`#>[".contains(c) { ' ' } else { c });
        at += c.len_utf8();
    }
    out
}

/// The title and the first paragraph: what the author says it is, in one breath.
pub fn lead(docs: &str) -> (String, String) {
    let bare = TAGS.replace(docs, |_| " ".to_owned());
    let paragraphs: Vec<String> = PARAGRAPH
        .split(&bare)
        .into_iter()
        // Quotes at the top are no first sentence.
        .filter(|text| !text.trim_start().starts_with('>'))
        .map(plain)
        .filter(|text| !text.is_empty() && !RULER.is_in(text))
        .take(5)
        .collect();
    let title = paragraphs.first().map(|text| head(text, 120).to_owned());
    let first = paragraphs
        .iter()
        .skip(1)
        .find(|text| length(text) > 30)
        .map(|text| head(text, 420).to_owned());
    (title.unwrap_or_default(), first.unwrap_or_default())
}

/// How the words told it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    /// The first paragraph says what it is.
    Lead,
    /// A sentence says where to put it.
    Sentence,
}

impl How {
    pub fn words(self) -> &'static str {
        match self {
            Self::Lead => "lead",
            Self::Sentence => "placing sentence",
        }
    }
}

/// The piece or spot from the words alone.
pub fn by_words(docs: &str, name: &str) -> Option<(Place, How)> {
    let (title, first) = lead(docs);
    let opening = if first.is_empty() { title } else { first }.to_lowercase();
    let leads: [(Place, &Pattern); 13] = [
        (Place::new("toast"), &IS_TOAST),
        (Place::new("menu"), &IS_MENU),
        (Place::new("header"), &IS_HEADER),
        (Place::new("tabs"), &IS_TABS),
        (Place::new("spaces"), &IS_SPACES),
        (Place::new("agents"), &IS_AGENTS),
        (Place::new("files"), &IS_FILES),
        (Place::new("changes"), &IS_CHANGES),
        (Place::new("sidebar"), &IS_SIDEBAR),
        (Place::new("status"), &IS_STATUS),
        (Place::after("agents"), &IS_SIDE_EXTRA),
        (Place::new("float"), &IS_FLOAT),
        (Place::new("panel"), &IS_PANEL),
    ];
    for (place, pattern) in leads {
        let Some(found) = pattern.find(&opening) else {
            continue;
        };
        // "Two buttons at the right end of the tab bar" is not a tab bar.
        let said = &opening[found];
        let is_inside = PIECE_WORD
            .find(said)
            .is_some_and(|word| BEFORE_PIECE.is_in(&said[..word.start]));
        let place = match place.spot {
            "tabs" if is_inside => Place::new("tabs-beside"),
            "sidebar" | "spaces" | "agents" if is_inside => Place::after("agents"),
            _ => place,
        };
        return Some((place, How::Lead));
    }
    by_sentences(docs, name)
}

fn by_sentences(docs: &str, name: &str) -> Option<(Place, How)> {
    let name = literal(name);
    let about = Pattern::any_case(&format!(
        r"\blayouts?\b|\bblock\b|\bmod\b|布局|レイアウト|레이아웃|{name}"
    ));
    let telling = Pattern::new(format!(r"\blayout\b|\bblock\b|{name}"));
    let text = FENCED.replace(&flow(head(docs, 24_000)), |_| " ".to_owned());
    let mut scores: BTreeMap<String, (u32, Place)> = BTreeMap::new();
    for sentence in SENTENCE_END.split(&text) {
        if length(sentence) > 500 || !PUT.is_in(sentence) || !about.is_in(sentence) {
            continue;
        }
        // A block that only keeps something, or one of several that this mod has.
        let is_none = |place: &Place| {
            place.spot == "float" && HIDDEN.is_in(sentence)
                || place.spot == "watch" && NO_SIZE.is_in(sentence) && ROLE_WORD.is_in(sentence)
        };
        if let Some(place) = spot(sentence, false).filter(|place| !is_none(place)) {
            let score = scores.entry(place.rank()).or_insert((0, place));
            score.0 += if telling.is_in(sentence) { 2 } else { 1 };
        }
    }
    let (score, place) = scores
        .into_iter()
        .max_by_key(|(rank, (score, _))| (*score, rank.clone()))?
        .1;
    (score >= 2).then_some((place, How::Sentence))
}

/// `size: { "px": N }` in a sentence that names the mod.
pub fn size_near(docs: &str, name: &str) -> Option<f64> {
    for groups in SIZE.all(docs) {
        let place = groups.all();
        let near = [
            tail(&docs[..place.start], 160),
            &docs[place.clone()],
            head(&docs[place.end..], 160),
        ]
        .concat();
        if near.contains(name) {
            let px: f64 = groups.text(1).parse().ok()?;
            return number(Some(&px.into()), 0.0, 1200.0);
        }
    }
    None
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;

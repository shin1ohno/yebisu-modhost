use super::*;

#[test]
fn sentences_name_spots() {
    let named = |text: &str| spot(text, false).map(|place| place.spot);
    assert_eq!(named("add it below the tab bar"), Some("top"));
    assert_eq!(named("goes into the status bar"), Some("bottom"));
    assert_eq!(named("beside the files panel"), Some("panel"));
    assert_eq!(named("サイドバーに追加"), Some("side-extra"));
    assert_eq!(named("nothing about a place"), None);
    let under = spot("put it under the agents list", false);
    assert_eq!(under, Some(Place::after_agents()));
}

#[test]
fn the_first_paragraph_is_the_lead() {
    let docs = "<!-- x -->\n# Tiny Clock\n\n![shot](a.png)\n\nA status bar with the **time** and the date.\n\nMore.";
    let (title, lead) = lead(docs);
    assert_eq!(title, "Tiny Clock");
    assert!(
        lead.contains("A status bar with the time and the date."),
        "{lead}"
    );
}

#[test]
fn documents_that_say_what_it_is_place_it() {
    let docs = "# clock\n\nA status bar with the time and the date.\n";
    let place = by_words(docs, "clock").map(|(place, _)| place.spot);
    assert_eq!(place, Some("status"));
    let docs = "Add `clock` next to it, `\"size\": {\"px\": 34}`.";
    assert_eq!(size_near(docs, "clock"), Some(34.0));
}

#[test]
fn markup_is_left_out() {
    let text = "# *A* [link](x y) ![a [picture](b.png) `c` ](open ![no] [b](";
    assert_eq!(plain(text), "A link c ](open ! no] b](");
}

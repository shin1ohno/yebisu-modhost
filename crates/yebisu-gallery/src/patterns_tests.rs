//! Every pattern of the crate can be read by the engine. One that is too large or
//! badly written would match nothing, and nobody would hear of it.

use crate::{licence, place, scan, tools};

#[test]
fn no_pattern_is_broken() {
    let modules = [
        ("licence", licence::broken_patterns()),
        ("scan", scan::broken_patterns()),
        ("tools", tools::broken_patterns()),
        ("code", place::code::broken_patterns()),
        ("docs", place::docs::broken_patterns()),
        ("files", place::files::broken_patterns()),
        ("layout", place::layout::broken_patterns()),
        ("names", place::names::broken_patterns()),
        ("needs", place::needs::broken_patterns()),
        ("shown", place::shown::broken_patterns()),
        ("spot", place::spot::broken_patterns()),
        ("ways", place::ways::broken_patterns()),
        ("words", place::words::broken_patterns()),
    ];
    for (module, broken) in modules {
        assert_eq!(broken, Vec::<&str>::new(), "{module}");
    }
}

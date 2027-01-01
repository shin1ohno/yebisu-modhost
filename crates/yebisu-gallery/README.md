# yebisu-gallery: the Herdr gallery on a host

Knows the entries, fetches their files, says what reading them tells, finds where they
belong in Herdr's window, and installs and removes them. Nothing here runs code of the
gallery. [`yebisu-serve`](../yebisu-serve/README.md) decides when anything is installed.

| Module | What it does |
| -- | -- |
| `index` | the two official files, asked for with `curl` at most once an hour, kept for a host without a network |
| `store` | the files of an entry by commit: a shallow `git fetch` of that commit alone, without the person's git settings, at most 1 GiB and 100,000 files and folders; 4 GiB for all, the least used go first |
| `tree` | the one list of an entry's files that all below go by, with its limits and its way with links |
| `place` | the plan: which mods, layouts, keys and themes go where, and the ways in |
| `scan`, `tools`, `licence` | the programs and hosts its code names, whether it writes files, the programs its documents want on the host, the licence |
| `content` | the hash an approval names, of every file that would be installed |
| `state` | what is approved, installed and stopped |
| `install` | into Herdr's app home and out again; every file in one step, and an installation cut short is undone |

Everything in an index or a repository is untrusted. Names that could leave a folder or
become an option are refused, links that lead out of a repository are taken out of it when
it is fetched, and devices, endless files, endless ways of links and patterns that take too
long are given up. Nothing reads, hashes or copies a mod by another walk than `tree`'s: two
walks that differ would mean that the person approves one thing and another is installed.

## The placement rules

They are the rules of the test campaign's Python version of 2026-12-25, ported without a
change of behaviour. `examples/plans.rs` plans a whole folder of checkouts, one JSON line
for each entry; with `INSTALL=<folder>` it installs each one there and tells the files. On
2027-01-01 its plans were the same as the Python ones for all 2,846 entries of the gallery
of 2026-12-24: mods, layouts, themes, pictures, assets, keys, ways, scores, notes, guesses,
choices and what is left to fetch. So were all files that an installation into an empty
app home makes, with the ways in, the keys and the helpers. Compared were these files:

| File | SHA-256 begins | Here |
| -- | -- | -- |
| `gallery_place.py` | `45fc0b1f72eb` | `plan`, `draft`, `beside`, `prune`, `ways`, `windows`, and `install` |
| `evidence.py` | `ffbf18ad06e8` | `layout`, `shown`, `docs`, `words`, `code`, `names`, `roles`, `set`, `spot` |
| `needs.py` | `39fb51ef42a5` | `needs`, `companions` |
| `window.py` | `7239217c52d8` | `window` |
| `borrow.py` | `f26eaf43d837` | `borrow` |
| `patched.py` | `928a8e460071` | `patches` |
| `snippets.py` | `7d6024c9ddfb` | `snippets` |
| `tabbar.py` | `50864bfb2e4f` | `tab_bar` |

Two things work in another way than there. What a mod's folder lacks is looked for when the
plan is made and not when it is installed, so the approval covers it. And where several
authors have a mod that this one talks to, those that are not here yet are fetched to see
which of them reads what it sends; the test campaign has all of them.

A repository that is not in the gallery and that an entry's own files name as the home of
its parts is fetched at the commit its link leads to now, if it has at most 60 MB. The
person sees it with its commit before approving, like every other repository.

An entry is given up when reading it takes longer than 20 seconds (the slowest of the
gallery takes 3), has more than 150 mods (the largest has 57) or 200 MB of scripts. Of a
document the first 300 KB are read (the longest has 212).

One thing differs on purpose, outside the plan: a mod never docks itself into the layout
on the screen (`Docking::Never`); the way in is always a layout or a dialog of its own.

`data/mods.txt` names every mod folder of the gallery of 2026-12-24, for mods that an entry
needs from other repositories. The gallery's index has only names without paths; for
repositories that are newer, `Listing::complete` guesses the usual place.

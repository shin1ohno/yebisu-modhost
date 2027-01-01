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

They are the rules of the test campaign's Python version of 2026-12-24
(`gallery_place.py`, `evidence.py`, `needs.py`, `window.py`), ported without a change of
behaviour. `examples/plans.rs` plans a whole folder of checkouts, one JSON line for each
entry. On 2026-12-25 its plans were the same as the Python ones for all 2,846 entries of
the gallery of 2026-12-24: mods with their hashes, layouts, themes, assets, keys, ways,
scores, notes and guesses. Compared were these files:

| File | SHA-256 begins |
| -- | -- |
| `gallery_place.py` | `facb0c251ba6` |
| `evidence.py` | `5e806eed5d34` |
| `needs.py` | `22b1c1686686` |
| `window.py` | `1a2ebabdcd2f` |

The campaign's version has gone on since and has rules that are missing here. The hash of a
mod counts every file now, those behind links too; the Python one leaves some out. With
that, 204 entries, all that have links among them, had the same plans as before.

One thing differs on purpose, outside the plan: a mod never docks itself into the layout
on the screen (`Docking::Never`); the way in is always a layout or a dialog of its own.

`data/mods.txt` names every mod folder of the gallery of 2026-12-24, for mods that an entry
needs from other repositories. The gallery's index has only names without paths; for
repositories that are newer, `Listing::complete` guesses the usual place.

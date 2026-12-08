# What the demo holds, and under what terms

The demo (演示) ships inside the app: a reviewer or a person without the desktop app sees it with no network.
Everything in `fixtures/` is made by `make.sh` from what is in this repository; nothing was downloaded.

| File | What it is | Source | Terms |
|---|---|---|---|
| `fixtures/demo-article.pdf` | "Cell Identity Along a Model Root Tip: A Sample Single-Cell Atlas", four pages with headings, a formula, a figure and a table | Typeset from `article/typeset.swift` by `make.sh`. The study, its numbers and its authors ("Wisp Study Demo Team") are invented for illustration, and the article's first page says so. | Written for this project; the project's own licence. |
| `fixtures/calls/*.json`, `fixtures/calls.json` | What `wisp` (the real tools, `crates/cli`) answered about the `seed` example's libraries with the article added | `make.sh`, from `crates/core/examples/seed.rs` and `paper/` | The project's own licence. The `seed` libraries hold bibliographic records only (titles, authors, journals, abstracts written for the example), no full texts. |

The article's reference list names three real papers (Denyer et al. 2019, Traag et al. 2019, Zhang et al. 2019) by
their bibliographic data alone; nothing of theirs is reproduced.

## Replacing the article

`docs/dev/mobile.md` leaves the choice of the demo's PDFs to the owner. A real open-access paper may take the place
of the sample, provided it is CC BY or CC0 (a reviewer and every user will read it in full) and its source and licence
are added to the table above. To replace it:

1. Put the PDF in `article/` and have `make.sh` copy it to `fixtures/demo-article.pdf` where it now typesets one (its step 1).
2. Change the record `paper/src/main.rs` gives it (title, authors, year, journal, abstract) and its marks (each mark's
   `quote` must be words found on its page).
3. Change the questions the scripted assistant knows and their citations (`WispStudy/Demo/DemoScript.swift`, `cites`:
   page and quotation). `DemoTests` fails when a quotation is no longer on its page.
4. Run `make.sh` and the tests.

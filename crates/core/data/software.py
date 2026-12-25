"""Checks and fills software.tsv, the papers Wisp Study offers for the names of bioinformatics software.

    python3 -I crates/core/data/software.py [the table, by default software.tsv beside this file]

The first four columns and the last are written by hand; the four between are fetched by the DOI, from Crossref
(arXiv's from DataCite), and written back. To add a software, write its row with those four columns empty and run
this. It ends with an error, and writes nothing, when a DOI has no record, a paper was retracted or withdrawn, a row
is written twice, or the rows of one software do not stand together.

One row per paper, tab separated:
name, other names (`|` between), which version or what for, DOI, title, first author, year, journal, group.
The first row of a software is the paper to cite today, as its authors ask or else the newest paper of the method;
the rows after it are for work done with an earlier version.
"""

import html
import json
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

GONE = {"retraction", "withdrawal", "removal"}


def get(url):
    for wait in (0, 2, 5):
        time.sleep(wait)
        try:
            with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "software-table"}), timeout=20) as f:
                return json.load(f)
        except urllib.error.HTTPError as err:
            failed = err
            if err.code not in (429, 500, 502, 503, 504): break
        except Exception as err:
            failed = err
    print(f"{url}: {failed}", file=sys.stderr)
    return {}


def plain(text):
    return re.sub(r"\s+", " ", re.sub(r"<[^>]+>", "", html.unescape(html.unescape(text or "")))).strip()


def crossref(dois):
    wanted = ",".join("doi:" + urllib.parse.quote(doi, safe="/") for doi in dois)
    fields = "DOI,title,author,issued,published-print,published-online,container-title,updated-by"
    works = get(f"https://api.crossref.org/works?rows=100&select={fields}&filter={wanted}").get("message", {}).get("items", [])
    return {work["DOI"].lower(): work for work in works}


def one(doi):
    """A record asked for alone: arXiv's, and those Crossref's filter does not take."""
    if "arxiv" in doi:
        work = get(f"https://api.datacite.org/dois/{doi}").get("data", {}).get("attributes")
        if not work: return None
        first = work["creators"][0]
        return {"title": [work["titles"][0]["title"]], "author": [{"family": first.get("familyName") or first["name"].split(",")[0]}],
                "issued": {"date-parts": [[work["publicationYear"]]]}, "container-title": ["arXiv"]}
    return get("https://api.crossref.org/works/" + urllib.parse.quote(doi, safe="")).get("message")


def filled(work):
    # The first person: a consortium may stand before the authors.
    author = next((a["family"] for a in work.get("author", []) if a.get("family")), "")
    year = next((str(work[k]["date-parts"][0][0]) for k in ("published-print", "published-online", "issued") if work.get(k, {}).get("date-parts", [[None]])[0][0]), "")
    journal = (work.get("container-title") or [""])[0]
    if not journal and work.get("DOI", "").startswith(("10.1101/", "10.64898/")): journal = "bioRxiv"
    return [plain((work.get("title") or [""])[0]), plain(author), year, plain(journal)]


def main():
    path = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).with_name("software.tsv")
    rows = [line.split("\t") for line in path.read_text(encoding="utf-8").splitlines() if line]
    wrong = [f"not nine columns: {row}" for row in rows if len(row) != 9]
    if wrong: sys.exit("\n".join(wrong))
    dois = sorted({row[3].lower() for row in rows})
    works = {}
    for i in range(0, len(dois), 40):
        works.update(crossref(dois[i:i + 40]))
        time.sleep(1)   # one list a second is what Crossref allows
    with ThreadPoolExecutor(3) as pool:
        left = [doi for doi in dois if doi not in works]
        works.update({doi: work for doi, work in zip(left, pool.map(one, left)) if work})
    seen, last = set(), None
    for row in rows:
        name, doi = row[0], row[3].lower()
        if name != last and name in {n for n, _ in seen}: wrong.append(f"{name}: its rows do not stand together")
        if (name, doi) in seen: wrong.append(f"{name}: {doi} twice")
        seen.add((name, doi))
        last = name
        work = works.get(doi)
        if not work:
            wrong.append(f"{name}: no record of {doi}")
            continue
        if GONE & {update.get("type") for update in work.get("updated-by") or []}: wrong.append(f"{name}: {doi} was retracted")
        row[4:8] = filled(work)
        if not all(row[4:7]): wrong.append(f"{name}: {doi} without a title, an author or a year")
    if wrong: sys.exit("\n".join(wrong))
    path.write_text("".join("\t".join(row) + "\n" for row in rows), encoding="utf-8")
    print(f"{len({row[0] for row in rows})} software, {len(rows)} papers")


if __name__ == "__main__":
    main()

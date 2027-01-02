"""Builds journal_names.tsv, how PubMed writes the names of the journals of journals.tsv (`wisp_core::journals`).

    python3 -I crates/core/data/journal_names.py <J_Medline.txt> > crates/core/data/journal_names.tsv

`J_Medline.txt` is the NLM's list of PubMed's journals (https://ftp.ncbi.nlm.nih.gov/pubmed/J_Medline.txt, some
9 MB). Run this again whenever journals.tsv is made anew (`journals.py`).

One row per journal of the table that PubMed lists, joined by ISSN. Columns, tab separated: the ISSN the table has it
under (the eISSN when it has no other), and PubMed's names for it, `|` between, each only when the table has not got it:
the abbreviations, and the title without what `journals::plain` takes off. A name that would then be another
journal's as well is written as PubMed has it (`Microbiology (Reading, England)`), and left out when that is
another journal of the table too.
"""

import re
import sys
from collections import defaultdict
from pathlib import Path


def key(name):
    """The same key `journals::key` makes: lower case, & as and, a possessive 's without its apostrophe, words of letters and digits, no leading 'the'."""
    name = re.sub(r"['’]s\b", "s", name.lower().replace("&", " and "))
    words = re.sub(r"[\W_]+", " ", name).split()
    if words and words[0] == "the":
        words = words[1:]
    return " ".join(words)


def plain(name):
    """What `journals::plain` leaves of a name: no bracket at the end, no subtitle after ' : ', no second language after ' = '."""
    kept = name.strip()
    if kept.endswith(")"):
        depth = 0
        for at in range(len(kept) - 1, -1, -1):
            depth += (kept[at] == ")") - (kept[at] == "(")
            if depth == 0:
                kept = kept[:at].rstrip()
                break
    kept = re.split(r" [:=] ", kept)[0].rstrip()
    return kept or name.strip()


def main(medline):
    table = [line.split("\t") for line in (Path(__file__).parent / "journals.tsv").read_text(encoding="utf-8").splitlines()]
    by_issn, holders = {}, defaultdict(set)
    for at, row in enumerate(table):
        for number in row[1:3]:
            if number:
                by_issn.setdefault(number, at)
        for name in row[0].split("|"):
            holders[key(name)].add(at)

    # Every name PubMed has, and the journal it is for: a place in the table, or a number below 0 for one the table
    # has not, which takes a shortened title from ours (`Angewandte Chemie` is the German edition's too).
    written = []
    for number, record in enumerate(Path(medline).read_text(encoding="utf-8").split("-" * 56)):
        fields = dict(line.split(": ", 1) for line in record.splitlines() if ": " in line)
        rows = {by_issn[n] for n in (fields.get("ISSN (Print)", "").strip(), fields.get("ISSN (Online)", "").strip()) if n in by_issn}
        if len(rows) > 1:
            # Two journals of the table under one record: the one of that name.
            rows = {at for at in rows if at in holders.get(key(plain(fields.get("JournalTitle", ""))), ())}
        at = rows.pop() if len(rows) == 1 else -1 - number
        written += [(at, f, fields[f].strip()) for f in ("MedAbbr", "IsoAbbr", "JournalTitle") if fields.get(f, "").strip()]

    whole, shortened = defaultdict(set), defaultdict(set)
    for at, field, name in written:
        whole[key(name)].add(at)
        shortened[key(plain(name))].add(at)
    names = defaultdict(list)
    for at, field, name in written:
        if at < 0:
            continue
        forms = [(plain(name), whole[key(plain(name))] | shortened[key(plain(name))]), (name, {n for n in whole[key(name)] if n >= 0})]
        # `J Educ (Boston)` without its place is the abbreviation of any Journal of Education.
        if field != "JournalTitle" and at not in holders.get(key(plain(name)), ()):
            del forms[0]
        for form, others in forms:
            owners = holders.get(key(form), set()) | others
            if key(form) and owners == {at}:
                if at not in holders.get(key(form), ()) and key(form) not in map(key, names[at]):
                    names[at].append(re.sub(r"[\s|]+", " ", form))
                break
    for at in sorted(names):
        print(table[at][1] or table[at][2], "|".join(names[at]), sep="\t")


if __name__ == "__main__":
    main(sys.argv[1])

"""Independent, offline acceptance check for numeric Word fixtures with a DOI for every work.

Pass the source DOCX, export.enl (before conversion), export.docx and the two docs saved
by test-endnote-word.ps1. Use --converted for EndNote 2025's closed copy of sdb.eni.
"""
import argparse
import base64
import re
import sqlite3
import struct
import xml.etree.ElementTree as ET
from pathlib import Path
from zipfile import ZipFile

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"


def check(ok, message):
    if not ok:
        raise ValueError(message)


def words(node):
    return "".join(node.itertext()).strip() if node is not None else ""


def numbers(shown):
    return [n for a, b in re.findall(r"(\d+)(?:[-–−](\d+))?", shown)
            for n in range(int(a), int(b or a) + 1)]


def read(path, source=False):
    with ZipFile(path) as archive:
        check(archive.testzip() is None, "ZIP CRC failed")
        root = ET.fromstring(archive.read("word/document.xml"))
        comments = ET.fromstring(archive.read("word/comments.xml")) if "word/comments.xml" in archive.namelist() else []
        media = {name: archive.read(name) for name in archive.namelist() if name.startswith("word/media/")}
    text = "".join(n.text or "" for n in root.iter(W + "t"))
    check("INVALID CITATION" not in text.upper(), "invalid citation")
    groups, deleted, records, stack, libraries = [], [], {}, [], set()
    for node in root.iter():
        if node.tag == W + "fldChar":
            kind = node.get(W + "fldCharType")
            if kind == "begin":
                data = node.findtext(W + "fldData", "")
                stack.append(dict(data=data, code="", display="", deleted=False, result=False))
            elif kind == "separate":
                stack[-1]["result"] = True
            elif kind == "end":
                field = stack.pop()
                code = field["code"].strip()
                if not code.startswith("ADDIN EN.CITE"):
                    continue
                if field["data"]:
                    if not source:
                        check(field["data"].endswith("\n"), "missing LF")
                    raw = base64.b64decode("".join(field["data"].split()), validate=True)
                    if code == "ADDIN EN.CITE.DATA":
                        check(raw == base64.b64decode(stack[-1]["data"]), "nested data mismatch")
                        continue
                    xml = ET.fromstring(raw.rstrip(b"\0"))
                else:
                    xml = ET.fromstring(code[code.index("<EndNote>"):])
                dois = []
                for cite in xml.findall("Cite"):
                    record = cite.find("record")
                    doi = words(record.find("electronic-resource-num")).lower()
                    check(doi, "This fixture requires a DOI on every record")
                    dois.append(doi)
                    key = record.find("foreign-keys/key")
                    number = cite.findtext("RecNum")
                    if not source:
                        check(number == record.findtext("rec-number") == key.text, "record number mismatch")
                        libraries.add(key.get("db-id"))
                    authors = "\r".join(map(words, record.findall("contributors/authors/author")))
                    values = (authors, words(record.find("dates/year")), words(record.find("volume")),
                              words(record.find("pages")), words(record.find("accession-num")))
                    if not field["deleted"] or not source:
                        row = (None if source else int(number), *values)
                        check(records.setdefault(doi, row) == row, "conflicting records for one DOI")
                (deleted if field["deleted"] else groups).append((dois, numbers(field["display"])))
        elif stack and node.tag in (W + "instrText", W + "delInstrText"):
            stack[-1]["code"] += node.text or ""
            stack[-1]["deleted"] |= node.tag == W + "delInstrText"
        elif stack and stack[-1]["result"] and node.tag in (W + "t", W + "delText"):
            stack[-1]["display"] += node.text or ""
    check(not stack, "unclosed field")
    if not source:
        check(len(libraries) == 1 and all(libraries), "expected one travelling library")
        check("Round trip test." in text, "edit was lost")
    counts = [len(comments)] + [len(list(root.iter(W + tag))) for tag in ("commentReference", "drawing", "tbl")]
    revisions = [(n.tag, n.get(W + "author")) for n in root.iter() if n.tag in (W + "ins", W + "del")]
    # Check the actual bibliography paragraphs separately from the travelling data.
    bibliography = ["".join(n.text or "" for n in p.iter(W + "t")).lower() for p in root.iter(W + "p")]
    bibliography = [line for line in bibliography if "doi.org/" in line]
    print(path.name, "groups", len(groups), "deleted", len(deleted), "works", len(records),
          "comments", len(comments), "bibliography", len(bibliography))
    return groups, deleted, records, counts, revisions, media, bibliography, libraries


def library(path, converted=False):
    with sqlite3.connect(path.resolve().as_uri() + "?mode=ro&immutable=1", uri=True) as db:
        table = "refs" if converted else "enl_refs"
        rows = list(db.execute(f"SELECT electronic_resource_number, id, author, year, volume, pages, accession_number FROM {table} ORDER BY id"))
        result = {doi.lower(): tuple(values) for doi, *values in rows}
        ids = list(range(1, len(rows) + 1))
        check(len(result) == len(rows) and [row[1] for row in rows] == ids, "duplicate DOI or sparse numbering")
        if converted:
            check(sorted(r[0] for r in db.execute("SELECT ro_id FROM refs_ord")) == ids, "unmatched native rows")
            orders = list(db.execute("SELECT sorted_order FROM csort"))
            check(orders, "Close the test library to flush its sort index")
            for (order,) in orders:
                check(sorted(struct.unpack(f"<{len(ids)}I", order[4:])) == ids, "native sort index mismatch")
        return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("library", type=Path)
    parser.add_argument("documents", type=Path, nargs="+")
    parser.add_argument("--converted", type=Path)
    args = parser.parse_args()
    groups, deleted, records, counts, revisions, media, _, _ = read(args.source, source=True)
    rows = library(args.library)
    native = None
    if args.converted:
        check(library(args.converted, True) == rows, "native conversion changed records")
        with sqlite3.connect(args.converted.resolve().as_uri() + "?mode=ro&immutable=1", uri=True) as db:
            # Observed in the EndNote 2025 format. Other versions may use different metadata.
            result = db.execute("SELECT value FROM misc WHERE code=14").fetchone()
            if result:
                native = result[0].decode() if isinstance(result[0], bytes) else result[0]
    check({doi: (None, *row[1:]) for doi, row in rows.items()} == records, "source metadata differs")
    for i, path in enumerate(args.documents):
        active, history, saved, parts, changes, images, bibliography, libraries = read(path)
        check([x[0] for x in active] == [x[0] for x in groups], "cited works or their order changed")
        check([x[0] for x in history] == [x[0] for x in deleted], "deleted citations changed")
        check(saved == rows, "travelling records differ from library")
        check(counts == parts, "comment, drawing or table count changed")
        if i == 0:
            check(changes == revisions and images == media, "export changed revisions or images")
        else:
            check(active == groups, "updated citation display numbers changed")
            if images != media:
                print("Review media quality. Word changed the embedded image files on save.")
        if args.converted and libraries != {native}:
            print("Native link unconfirmed. Travelling and converted library IDs differ or are unavailable.")
        check(len(bibliography) == len(rows), "bibliography length changed")
        for doi, row in rows.items():
            check(doi in bibliography[row[0] - 1], "bibliography order mismatch")
    print("Verified citations for", len(rows), "works across", len(args.documents), "documents")


if __name__ == "__main__":
    main()

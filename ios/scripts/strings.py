#!/usr/bin/env python3
"""Lists the app's texts that the String Catalog has no English for.

Run after a build (it reads what the compiler found in `build/`, the derived data of README's commands):
    python3 scripts/strings.py
Nothing printed means every text the app shows has its English.
"""
import glob, json, subprocess, sys, os

here = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
found = {}
for f in glob.glob(os.path.join(here, 'build/Build/Intermediates.noindex/WispStudy.build/*/WispStudy.build/Objects-normal/*/*.stringsdata')):
    out = subprocess.run(['plutil', '-convert', 'json', '-o', '-', f], capture_output=True)
    if out.returncode: continue
    for entries in json.loads(out.stdout).get('tables', {}).values():
        for e in entries: found.setdefault(e['key'], set()).add(os.path.basename(f).removesuffix('.stringsdata'))
if not found: sys.exit('No compiled texts under build/: build the app first.')
catalog = json.load(open(os.path.join(here, 'WispStudy/Localizable.xcstrings')))['strings']
missing = [k for k in sorted(found) if not catalog.get(k, {}).get('shouldTranslate', True) is False and 'en' not in catalog.get(k, {}).get('localizations', {})]
unused = [k for k in sorted(catalog) if k not in found]
for k in missing: print(f'no English: {k!r} ({", ".join(sorted(found[k]))})')
for k in unused: print(f'not used any more: {k!r}')
sys.exit(1 if missing else 0)

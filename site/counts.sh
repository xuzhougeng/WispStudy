#!/bin/sh
# Counts the downloads of every release (desktop and Android) and the stars,
# for the front page and the README's badge. Usage: site/counts.sh <folder>,
# with `gh` signed in; GITHUB_REPOSITORY names another repository.
#
#   counts.json     {"downloads": 10811, "stars": 118}, read by site.js
#   downloads.json  the same downloads as a shields.io endpoint, for the README
#
# SHA256SUMS is left out: the app fetches it to check an update, and with it
# the number came to 1.6 times the installers (which is why the README does not
# use shields' own total). An update the app downloads by itself does count.
# When GitHub does not answer, the numbers already on the page are kept.
set -eu

out=$1
repo=${GITHUB_REPOSITORY:-xuzhougeng/WispStudy}
page=https://xuzhougeng.github.io/WispStudy

if counted=$(gh api --paginate "repos/$repo/releases?per_page=100" --jq '.[].assets[] | select(.name != "SHA256SUMS") | .download_count') \
  && stars=$(gh api "repos/$repo" --jq .stargazers_count) && [ -n "$counted" ] && [ -n "$stars" ]; then
  downloads=$(printf '%s\n' "$counted" | awk '{ n += $1 } END { print n }')
  short=$(awk -v n="$downloads" 'BEGIN { if (n < 1000) print n; else printf "%.1fk\n", int(n / 100) / 10 }')
  printf '{"downloads": %s, "stars": %s}\n' "$downloads" "$stars" > "$out/counts.json"
  printf '{"schemaVersion": 1, "label": "downloads", "message": "%s", "color": "brightgreen"}\n' "$short" > "$out/downloads.json"
else
  for file in counts.json downloads.json; do
    curl -fsS "$page/$file" -o "$out/$file" || rm -f "$out/$file"
  done
fi
cat "$out/counts.json" "$out/downloads.json" 2>/dev/null || true

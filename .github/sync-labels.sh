#!/usr/bin/env bash
# Creates or updates the GitHub labels in .github/labels.yml.
# Needs the GitHub CLI, logged in with write access: gh auth login
# Usage: .github/sync-labels.sh [owner/repo]
set -euo pipefail
repo="${1:-youngoat911/pinakin}"
file="$(dirname "$0")/labels.yml"

# labels.yml is a flat list of name/color/description entries.
python3 - "$file" <<'EOF' | while IFS=$'\t' read -r name color description; do
import re, sys
label = {}
for line in open(sys.argv[1]):
    m = re.match(r'\s*-?\s*(name|color|description):\s*"(.*)"\s*$', line)
    if not m:
        continue
    label[m.group(1)] = m.group(2)
    if len(label) == 3:
        print(f"{label['name']}\t{label['color']}\t{label['description']}")
        label = {}
EOF
  gh label create "$name" --repo "$repo" --color "$color" --description "$description" --force
done

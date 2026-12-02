#!/bin/sh
# Assemble the public site in dist/web: this page at the root, the egui app (built by Trunk) under app/.
#   web/build.sh            condense the results and copy the page
# Build the app first when it changed: (cd crates/hs-app && trunk build --release), which writes dist/web/app.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
python3 "$root/web/build_data.py"
mkdir -p "$root/dist/web/data"
cp "$root/web/index.html" "$root/web/build.html" "$root/web/style.css" "$root/web/app.js" "$root/web/build.js" "$root/dist/web/"
cp "$root/web/data/summary.json" "$root/web/data/levers.json" "$root/dist/web/data/"
# The policy sweep (web/build_sweep.py, run by the sweep workflow); the custom mode works without it, minus outcomes.
if [ -f "$root/web/data/sweep.json" ]; then cp "$root/web/data/sweep.json" "$root/dist/web/data/"; else rm -f "$root/dist/web/data/sweep.json"; fi
[ -f "$root/dist/web/app/index.html" ] || echo "note: dist/web/app is missing; build the app with Trunk (see docs/WEB.md)"
echo "dist/web ready"

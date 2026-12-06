#!/bin/sh
# Renders each mockup to PNG with a headless Chromium (never the desktop session).
# Usage: render.sh <out dir> [names...]
out=$1; shift
here=$(cd "$(dirname "$0")" && pwd)
[ $# -eq 0 ] && set -- $(cd "$here" && ls [0-9]*.html | sed 's/\.html$//')
for n in "$@"; do
  chromium --headless=new --no-sandbox --disable-gpu --hide-scrollbars --force-device-scale-factor=1 \
    --window-size=1440,900 --virtual-time-budget=2000 --screenshot="$out/$n.png" "file://$here/$n.html" 2>/dev/null
done

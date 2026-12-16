#!/bin/sh
# Screenshot the overlay drawing layer in headless Brave: shot-overlay.sh out.png "query"
B="/Applications/Brave Browser.app/Contents/MacOS/Brave Browser"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
"$B" --headless=new --disable-gpu --hide-scrollbars --window-size=${W:-1280},${H:-800} --virtual-time-budget=4000 \
  --screenshot="$1" "file://$ROOT/app/ui/overlay.html?manual&$2" >/dev/null 2>&1

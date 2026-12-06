#!/bin/bash
# Show off the Touch Bar effects: each notification entrance, a desktop switch, then a streak.
# Usage: bash dist/demo.sh [gap-seconds]   (default 9, longer than the 8 s streak window)
gap=${1:-9}
effects=(Flames Lasers Lightning Slam Shockwave Glitch)
for e in "${effects[@]}"; do
  notify-send -a "Rust Bar" "$e" "Entrance effect: $e"
  sleep "$gap"
done

kwin() { gdbus call --session --dest org.kde.KWin --object-path /VirtualDesktopManager "$@" >/dev/null; }
ids=$(gdbus call --session --dest org.kde.KWin --object-path /VirtualDesktopManager \
      --method org.freedesktop.DBus.Properties.Get org.kde.KWin.VirtualDesktopManager desktops | grep -o "'[0-9a-f-]\{36\}'" | tr -d "'")
cur=$(gdbus call --session --dest org.kde.KWin --object-path /VirtualDesktopManager \
      --method org.freedesktop.DBus.Properties.Get org.kde.KWin.VirtualDesktopManager current | grep -o "[0-9a-f-]\{36\}")
last=$(echo "$ids" | tail -1)
for target in "$last" "$cur"; do
  kwin --method org.freedesktop.DBus.Properties.Set org.kde.KWin.VirtualDesktopManager current "<'$target'>"
  sleep 1.5
done

for i in 1 2 3 4 5 6; do
  notify-send -a "Rust Bar" "Streak $i" "Notifications in quick succession"
  sleep 0.8
done

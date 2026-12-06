#!/bin/bash
# Install Rust Bar: a small root key helper (system service), device access for your user,
# and the bar itself (user service). Run from the repo as your normal user (it uses sudo):
#   ./dist/install.sh               build and install
#   ./dist/install.sh --uninstall   remove it and give the bar back to tiny-dfr
set -euo pipefail
cd "$(dirname "$0")/.."

user=$(id -un)
[ "$user" != root ] || { echo "Run this as your normal user, not root (it calls sudo itself)."; exit 1; }

if [ "${1:-}" = "--uninstall" ]; then
  systemctl --user disable --now rust-bar 2>/dev/null || true
  rm -f ~/.config/systemd/user/rust-bar.service ~/.local/bin/rust-bar
  systemctl --user daemon-reload
  sudo systemctl disable --now rust-bar-keyd 2>/dev/null || true
  sudo rm -f /etc/systemd/system/rust-bar-keyd.service /usr/local/bin/rust-bar-keyd \
             /etc/udev/rules.d/80-rust-bar.rules /etc/systemd/system/tiny-dfr.service.d/rust-bar.conf
  sudo systemctl daemon-reload
  sudo udevadm control --reload
  sudo systemctl start tiny-dfr 2>/dev/null || true
  # Plasma doesn't wait for the notification service to come back: restart its shell.
  systemctl --user restart plasma-plasmashell 2>/dev/null || true
  echo "Uninstalled. tiny-dfr is back; your config is still in ~/.config/rust-bar."
  exit 0
fi

# Preflight.
[ -e /sys/class/drm ] && ls /sys/bus/usb/drivers/appletbdrm >/dev/null 2>&1 \
  || echo "warning: the appletbdrm driver isn't loaded; is this a T2 Mac on a t2linux kernel?"
[ -f /etc/udev/rules.d/99-touchbar-tiny-dfr.rules ] || [ -f /usr/lib/udev/rules.d/99-touchbar-tiny-dfr.rules ] \
  || echo "warning: tiny-dfr's udev rules weren't found; install tiny-dfr (it switches the bar into display mode)."
command -v setfacl >/dev/null || { echo "setfacl is missing: install the 'acl' package."; exit 1; }
command -v cargo >/dev/null || { echo "cargo is missing: install Rust from https://rustup.rs"; exit 1; }

cargo build --release

echo "== Key helper (root): /usr/local/bin/rust-bar-keyd, for user $user"
sudo install -m 755 -o root -g root target/release/rust-bar-keyd /usr/local/bin/rust-bar-keyd
sed "s/@USER@/$user/" dist/rust-bar-keyd.service.in | sudo tee /etc/systemd/system/rust-bar-keyd.service >/dev/null
sudo systemctl daemon-reload
sudo systemctl enable rust-bar-keyd
sudo systemctl restart rust-bar-keyd

echo "== Device access for $user"
sed "s/@USER@/$user/g" dist/80-rust-bar.rules.in | sudo tee /etc/udev/rules.d/80-rust-bar.rules >/dev/null
sudo udevadm control --reload
sudo udevadm trigger --action=change --subsystem-match=drm --subsystem-match=input
sudo udevadm settle

echo "== Retire tiny-dfr's service (only one program can drive the bar; its udev rules stay)"
sudo mkdir -p /etc/systemd/system/tiny-dfr.service.d
printf '[Unit]\n# Disabled while Rust Bar is installed.\nConditionPathExists=!/usr/local/bin/rust-bar-keyd\n' \
  | sudo tee /etc/systemd/system/tiny-dfr.service.d/rust-bar.conf >/dev/null
sudo systemctl daemon-reload
sudo systemctl stop tiny-dfr 2>/dev/null || true

echo "== The bar (your user): ~/.local/bin/rust-bar + user service"
mkdir -p ~/.local/bin ~/.config/systemd/user
install -m 755 target/release/rust-bar ~/.local/bin/rust-bar
install -m 644 dist/rust-bar.service ~/.config/systemd/user/rust-bar.service
systemctl --user daemon-reload
systemctl --user enable rust-bar
systemctl --user restart rust-bar

sleep 2
systemctl is-active rust-bar-keyd >/dev/null && systemctl --user is-active rust-bar >/dev/null \
  && echo "Done. The bar is running; edit ~/.config/rust-bar/config.toml to customise it (it reloads on save)." \
  || echo "Something didn't start: see 'journalctl --user -u rust-bar' and 'journalctl -u rust-bar-keyd'."
echo "Notifications move to the bar from your next login."

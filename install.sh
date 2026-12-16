#!/usr/bin/env bash
set -euo pipefail

if [[ $(id -u) != 0 ]]; then echo "Jalankan sudo bash install.sh"; exit 1; fi
case "$(uname -m)" in
  aarch64|x86_64) arch=$(uname -m) ;;
  *) echo "Gunakan ARM64 atau x86_64"; exit 1 ;;
esac
name=billing-rtrw-rust
file="$name-$arch"
src=${BASH_SOURCE[0]:-}
if [[ -n "$src" && -f "$(dirname "$src")/$file" && -f "$(dirname "$src")/SHA256SUMS" ]]; then
  cd "$(dirname "$src")"
else
  command -v curl >/dev/null || { echo "Pasang curl dan ca-certificates dahulu."; exit 1; }
  tmp=$(mktemp -d)
  trap 'rm -f -- "$tmp/$file" "$tmp/$name.service" "$tmp/SHA256SUMS"; rmdir "$tmp"' EXIT
  cd "$tmp"
  base="https://github.com/Calleb635/billing-rtrw-rust/releases/latest/download"
  for asset in SHA256SUMS "$file" "$name.service"; do
    curl --retry 3 --proto '=https' --proto-redir '=https' -fsSL "$base/$asset" -o "$asset"
  done
fi
for asset in "$file" "$name.service"; do
  hash=$(awk -v f="$asset" '$2==f {print $1}' SHA256SUMS)
  [[ "$hash" =~ ^[0-9a-f]{64}$ ]] || { echo "Checksum tidak tersedia untuk $asset"; exit 1; }
  printf '%s  %s\n' "$hash" "$asset" | sha256sum -c -
done
if ! id -u "$name" >/dev/null 2>&1; then
  useradd --system --user-group --home-dir /var/lib/$name --shell /usr/sbin/nologin "$name"
fi
install -d -m 0700 -o "$name" -g "$name" "/var/lib/$name"
if [[ ! -e /etc/$name.env ]]; then
  listen=127.0.0.1
  echo "Masukkan IPv4 LAN server untuk akses jaringan tepercaya. Enter untuk localhost."
  hostname -I || true
  read -r lan </dev/tty
  if [[ -n "$lan" ]]; then
    [[ "$lan" =~ ^(10\.|192\.168\.|172\.(1[6-9]|2[0-9]|3[01])\.) && " $(hostname -I) " == *" $lan "* ]] || { echo "Pilih alamat LAN privat milik server."; exit 1; }
    listen=$lan
  fi
  umask 077
  read -rsp "Sandi admin baru (minimal 12 karakter alfanumerik): " password </dev/tty
  echo
  [[ "$password" =~ ^[a-zA-Z0-9_@.+-]{12,}$ ]] || { echo "Sandi belum sesuai."; exit 1; }
  printf 'BILLING_PASSWORD=%s\nBILLING_LISTEN=%s:3001\n' "$password" "$listen" >"/etc/$name.env"
  unset password
  umask 022
fi
install -m 0755 "$file" "/usr/local/bin/$name.new"
mv -f "/usr/local/bin/$name.new" "/usr/local/bin/$name"
install -m 0644 "$name.service" "/etc/systemd/system/$name.service"
systemctl daemon-reload
systemctl enable "$name"
systemctl restart "$name"
for round in {1..20}; do
  sleep 1
  if systemctl is-active --quiet "$name" && journalctl -u "$name" -b --no-pager -o cat "_PID=$(systemctl show -p MainPID --value "$name")" | grep -F 'Billing tersedia pada' >/dev/null; then
    sed -i '/^BILLING_PASSWORD=/d' "/etc/$name.env"
    echo "Billing aktif. Alamat admin:"
    journalctl -u "$name" -b --no-pager -o cat "_PID=$(systemctl show -p MainPID --value "$name")" | grep -F 'Billing tersedia pada'
    exit 0
  fi
done
echo "Periksa journalctl -u $name -n 30" >&2
exit 1

#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
if [[ $(id -u) != 0 ]]; then echo "Jalankan sudo bash install.sh"; exit 1; fi
case "$(uname -m)" in
  aarch64|x86_64) arch=$(uname -m) ;;
  *) echo "Gunakan ARM64 atau x86_64"; exit 1 ;;
esac
name=billing-rtrw-rust
file="$name-$arch"
if [[ ! -f "$file" || ! -f SHA256SUMS ]]; then
  echo "Ekstrak paket dari GitHub Actions untuk $arch terlebih dahulu."
  exit 1
fi
sha256sum -c SHA256SUMS
if ! id -u "$name" >/dev/null 2>&1; then
  useradd --system --user-group --home-dir /var/lib/$name --shell /usr/sbin/nologin "$name"
fi
install -d -m 0700 -o "$name" -g "$name" "/var/lib/$name"
if [[ ! -e /etc/$name.env ]]; then
  umask 077
  read -rsp "Sandi admin baru (minimal 12 karakter alfanumerik): " password </dev/tty
  echo
  [[ "$password" =~ ^[a-zA-Z0-9_@.+-]{12,}$ ]] || { echo "Sandi belum sesuai."; exit 1; }
  printf 'BILLING_PASSWORD=%s\nBILLING_LISTEN=127.0.0.1:3001\n' "$password" >"/etc/$name.env"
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
    echo "Billing aktif. Cek alamat dengan journalctl -u $name -n 10."
    exit 0
  fi
done
echo "Periksa journalctl -u $name -n 30" >&2
exit 1

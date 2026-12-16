# Billing RT/RW Rust 0.3

Aplikasi Rust untuk paket, pelanggan, tagihan, pembayaran, akses jaringan, dan operasi staf. Server Axum menggunakan SQLite tertanam. Versi ini ditujukan untuk uji penerimaan sebelum migrasi produksi. Referensi fitur berasal dari [billing-rtrw](https://github.com/Calleb635/billing-rtrw) dan dokumentasi AliJayaNet-Bill.

## Instalasi paket Linux

Pada Ubuntu Server dengan systemd, pasang `curl` dan `ca-certificates`. Dari terminal interaktif gunakan

```bash
curl -fsSL https://github.com/Calleb635/billing-rtrw-rust/releases/latest/download/install.sh -o install.sh && sudo bash install.sh
```

1. Dari hasil `git clone`, cukup jalankan `sudo bash install.sh`. Installer mengunduh **rilis stabil terbaru** sesuai arsitektur dan memeriksa SHA256 binary serta unit. Untuk instalasi offline, ekstrak artefak GitHub Actions sesuai arsitektur dan jalankan installer di dalamnya.
2. Tekan Enter untuk localhost atau ketik IPv4 LAN privat yang tercantum. Akses LAN memakai `http://IP_LAN:3001/admin` hanya di jaringan tepercaya. Gunakan HTTPS dengan `COOKIE_SECURE=1` untuk produksi. Masukkan sandi awal 12–256 karakter. Setelah startup berhasil installer menghapus BILLING_PASSWORD dari file env. Database menyimpan hash Argon2id. Pembaruan memakai database dan konfigurasi lama. Cadangkan keduanya sebelum pembaruan.
3. Lihat `sudo systemctl status billing-rtrw-rust` dan `sudo journalctl -u billing-rtrw-rust -n 30`. File konfigurasi layanan ada di `/etc/billing-rtrw-rust.env`, database di `/var/lib/billing-rtrw-rust/data/billing-rust.db`. Setelah mengubah konfigurasi, jalankan `sudo systemctl restart billing-rtrw-rust`.
4. Secara bawaan, akses admin dibatasi ke localhost. Dari komputer Anda jalankan `ssh -L 8301:127.0.0.1:3001 pengguna@IP-STB`, buka `http://127.0.0.1:8301/admin` dan login dengan nama `admin` dan sandi tadi. Gunakan HTTPS untuk akses pelanggan dan staf. Buka **Penyiapan** untuk memeriksa konfigurasi ISP, router, MPWA dan paket.

Paket berupa binary statis MUSL yang dibangun sebelum dipasang di STB. Untuk SNMP saja, sediakan `snmpget` dari paket `snmp`.

## Uninstall total Billing RT/RW Rust

Untuk Ubuntu atau Armbian yang dipasang dengan `install.sh`. **Penghapusan permanen** mencakup akun admin, pelanggan, tagihan, pembayaran, konfigurasi integrasi, dan seluruh isi direktori layanan. Jika router memakai RADIUS dari billing ini, siapkan pengganti sebelum menghentikan layanan agar pelanggan tetap bisa masuk.

### 1. Periksa lokasi dan cadangkan bila perlu

```bash
sudo systemctl show billing-rtrw-rust -p FragmentPath -p DropInPaths -p WorkingDirectory
sudo grep -E '^(BILLING_DB|RADIUS_USERS_FILE)=' /etc/billing-rtrw-rust.env || true
sudo ls -la /var/lib/billing-rtrw-rust
```

Tanpa pengaturan khusus, database berada di `/var/lib/billing-rtrw-rust/data/billing-rust.db`. Periksa juga konfigurasi tambahan jika `DropInPaths` terisi. Catat lokasi berkas khusus sebelum menghapus konfigurasi. Pastikan akun dan grup `billing-rtrw-rust` hanya digunakan oleh layanan ini.

Jika masih membutuhkan data, hentikan layanan dan buat arsip privat di luar direktori aplikasi. Lewati blok ini jika tidak ingin menyimpan salinan.

```bash
sudo systemctl stop billing-rtrw-rust &&
sudo bash -ec '
  umask 077
  backup=$(mktemp /root/billing-rtrw-rust-XXXXXXXX.tar.gz)
  tar -czf "$backup" -C / var/lib/billing-rtrw-rust etc/billing-rtrw-rust.env
  tar -tzf "$backup" >/dev/null
  echo "Arsip tersimpan di $backup"
'
```

Arsip berisi data sensitif. Cadangkan berkas khusus di luar kedua lokasi tersebut secara terpisah.

### 2. Hapus instalasi dan database

Salin seluruh blok berikut ke terminal interaktif. Ketik `HAPUS BILLING` untuk melanjutkan. Jawaban lain membatalkan penghapusan.

```bash
sudo bash <<'UNINSTALL'
set -euo pipefail
name=billing-rtrw-rust
data=/var/lib/billing-rtrw-rust
unit=/etc/systemd/system/billing-rtrw-rust.service
if [[ ! -f "$unit" || -L "$unit" || ! -d "$data" || -L "$data" ]]; then
  echo "Instalasi standar tidak ditemukan. Periksa lokasi secara manual."
  exit 1
fi
mounts=$(findmnt -rn -o TARGET)
if grep -Eq '^/var/lib/billing-rtrw-rust(/|$)' <<<"$mounts"; then
  echo "Ada volume terpasang di direktori data. Periksa isinya terlebih dahulu."
  exit 1
fi
read -r -p "Hapus layanan dan semua data di $data? Ketik HAPUS BILLING untuk konfirmasi: " confirm </dev/tty
[[ "$confirm" == "HAPUS BILLING" ]] || { echo "Dibatalkan."; exit 1; }
systemctl disable --now "$name.service"
if systemctl is-active --quiet "$name.service"; then exit 1; fi
rm -f -- "$unit" /etc/billing-rtrw-rust.env \
  /usr/local/bin/billing-rtrw-rust /usr/local/bin/billing-rtrw-rust.new
rm -rf --one-file-system -- /etc/systemd/system/billing-rtrw-rust.service.d
systemctl daemon-reload
rm -rf --one-file-system -- "$data"
if id -u "$name" >/dev/null 2>&1; then userdel "$name"; fi
if getent group "$name" >/dev/null; then groupdel "$name"; fi
echo "Instalasi standar dan database Billing RT/RW Rust telah dihapus."
UNINSTALL
```

### 3. Periksa hasil dan bersihkan berkas tambahan

```bash
systemctl show billing-rtrw-rust.service -p LoadState -p ActiveState
sudo test ! -e /var/lib/billing-rtrw-rust && echo "Direktori data sudah terhapus"
```

Hasil yang diharapkan adalah `LoadState=not-found` dan `ActiveState=inactive`. Jika ada file khusus, lakukan pemeriksaan berikut.

- Untuk `BILLING_DB` di luar direktori layanan, hapus hanya file SQLite yang sudah dipastikan milik instalasi ini beserta akhiran `-wal`, `-shm`, dan `-journal` bila ada. Jangan hapus direktori induk bersama. Periksa juga berkas `RADIUS_USERS_FILE`.
- Jika pernah melakukan `git clone` atau mengekstrak ZIP, periksa isi folder dan perubahan lokal terlebih dahulu. Contoh berikut hanya untuk salinan di `~/billing-rtrw-rust`. Keluar dari folder tersebut sebelum menghapusnya. Hapus juga unduhan installer dan arsip yang tidak diperlukan setelah memastikan lokasinya.
  ```bash
  cd "$HOME" && ls -la ./billing-rtrw-rust && rm -rI -- ./billing-rtrw-rust
  ```
- Simpan atau hapus cadangan sesuai kebutuhan. Log historis di jurnal sistem, paket bersama seperti SNMP, instalasi Node.js, dan konfigurasi MikroTik tidak disentuh.

## Build dari sumber

Gunakan toolchain Rust stable, linker C dan perangkat build dasar. Pada Ubuntu 22.04 pasang `build-essential` dan Rust stable untuk arsitektur server. Dari direktori repo:

```bash
cargo build --release --locked
read -rsp 'Sandi admin (minimal 12 karakter): ' BILLING_PASSWORD
echo
export BILLING_PASSWORD
./target/release/billing-rtrw-rust
```

Buka `http://127.0.0.1:3001/admin` dan gunakan akun `admin` dengan sandi tersebut. Untuk server jarak jauh, gunakan terowongan SSH atau reverse proxy HTTPS. Sesi admin berlaku 8 jam. Ganti sandi di Penyiapan untuk mencabut seluruh sesi. Nama pengguna dapat ditetapkan melalui `BILLING_ADMIN`, alamat listener dengan `BILLING_LISTEN`, dan file database dengan `BILLING_DB`. Lokasi awal adalah `data/billing-rust.db`. Jalankan berdampingan dengan billing lama menggunakan port lain. Simpan sandi di pengelola layanan saat dipakai berkelanjutan.

## Penyiapan integrasi

Di Admin → Penyiapan, isi grup layanan yang diperlukan dan konfirmasikan sandi admin. Nilai disimpan dalam SQLite dan mengesampingkan environment setelah restart. Lindungi database beserta cadangannya karena nilai rahasia integrasi tersimpan di dalamnya. Siapkan berkas RADIUS_USERS_FILE sebelum mengaktifkan RADIUS. Jika pengaturan gagal saat restart, hentikan layanan, cadangkan DB dan hapus hanya entri yang keliru dari tabel integration_config sebelum menjalankan ulang.

Menu Jaringan → Daftar ONU HSGQ GPON membaca SNMP v2c (paket `snmp`, konfigurasi Net-SNMP akun layanan). Profil percobaan 50224 dari repo Node membaca serial, nama, status mentah, jarak, firmware dan uptime. Dukungan firmware G02ID belum diverifikasi di perangkat. Operasi tulis tetap lewat gateway.

## Alur admin

Buat paket dan pelanggan, tetapkan tanggal siklus, lalu tambahkan biaya sebelum menerbitkan tagihan. Tagihan bulanan menyimpan harga dan rincian pada saat terbit. Menerbitkan ulang periode yang sama membuka invoice yang sudah ada. Item katalog dapat dipasang sebagai biaya per pelanggan atau diterbitkan pada invoice sekali bayar terpisah. Pembayaran invoice sekali bayar tidak memperpanjang masa aktif. Diskon dalam rupiah dapat diubah sebelum pembayaran. Gunakan fungsi cetak browser pada halaman invoice untuk mencetak atau menyimpan PDF.

Pilih tanggal siklus 0 untuk menagih bulan kalender penuh, termasuk Februari 28 atau 29 hari. Untuk tanggal siklus 1–31, periode prabayar dimulai pada tanggal siklus di bulan tagihan. Periode pascabayar berakhir pada tanggal siklus di bulan tagihan. Untuk tanggal 29–31 yang melampaui akhir bulan, aplikasi menggunakan hari terakhir bulan tersebut. Contoh prabayar dengan siklus 15 Januari berakhir 15 Februari. Pembayaran ulang bersifat idempoten.

## Portal pelanggan

Di panel admin, terbitkan kode akses untuk pelanggan lalu kirim kode secara pribadi. Pelanggan masuk di `/customer/login` untuk melihat masa aktif, daftar tagihan, dan invoice miliknya. Menerbitkan kode baru mencabut akses dengan kode lama. Gunakan HTTPS saat melayani pelanggan dari luar server.

## Operasional

- Pengaturan pelanggan menyimpan profil PPP, nama pool, nomor WhatsApp angka dengan kode negara, dan ID GenieACS. VIP bebas isolir otomatis. Isolir manual berlaku sampai dinonaktifkan oleh admin. Tagihan sekali bayar tidak mengisolir pelanggan.
- Terbit otomatis bersifat opsional. Setiap 15 menit mulai jam 01 WIB aplikasi mencari pelanggan yang belum memiliki tagihan bulan berjalan. Pengingat berbentuk daftar seperti `5,7,14`, berdasarkan tagihan yang sudah terbit. Pengiriman MPWA mencatat respons HTTP sukses per pelanggan, tanggal jatuh tempo dan selisih hari.
- Menu Tim membuat kode masuk untuk `/staff`. Kasir melunasi tagihan, teknisi menandai pekerjaan yang ditugaskan, agen membeli stok kode voucher yang sudah disiapkan admin. Kode harus aktif di router sebelumnya. Klien Android dapat memanggil `GET /api/v1/me` dan `GET /api/v1/work` dengan header `Authorization: Bearer KODE_STAF`. API ini belum menyamai keseluruhan kontrak APK lama.
- Aplikasi memigrasikan database Rust v1 saat dibuka. Untuk migrasi dari Node.js, siapkan snapshot SQLite konsisten. Tentukan `BILLING_DB` berisi lokasi baru yang kosong lalu jalankan `billing-rtrw-rust import-node /lokasi/snapshot.db`. Impor memakai transaksi, membaca skema billing Node dengan katalog, memindahkan paket, pelanggan, biaya, dan total invoice. Rincian line_items dan diskon admin direkonsiliasi terhadap total bersih. Selisih membatalkan impor. Data tanpa rincian memakai satu baris total. Arsip legacy_invoices menyimpan snapshot termasuk invoice batal. Label periode lama ditampilkan jika tersedia, tanggal internal membaca rentang tanggal lengkap Indonesia atau ISO dengan bulan kalender sebagai cadangan. Siklus mengikuti tanggal kedaluwarsa. Paket durasi harian dan status invoice di luar paid/unpaid perlu pemetaan tersendiri. Periksa jumlah, saldo, tanggal, status isolir, dan biaya sekali bayar sebelum mengaktifkan otomatisasi. Konfigurasi perangkat dan sandi tidak diimpor.
- Menu Pengaturan menyediakan ekspor CSV. Untuk menambah pelanggan pada paket yang tersedia, gunakan `billing-rtrw-rust import-csv pelanggan.csv` dengan header `name,plan,day,phone,username`. Impor menambah baris dan membatalkan transaksi jika ada data yang gagal. Gunakan database uji untuk memeriksa hasil sebelum mengimpor sekali ke tujuan.

## Integrasi opsional

Simpan satu variabel per baris di file environment privat. Aktifkan hanya integrasi yang sudah disiapkan. Simulasi perangkat menggunakan loopback.

| Modul | Konfigurasi dan batas |
|---|---|
| MikroTik | `ROS_ADDR=host:port`, `ROS_USER`, `ROS_PASSWORD`. API TCP login langsung untuk RouterOS 6.43+ dan 7 melalui jaringan manajemen tepercaya atau VPN. Baca resource, profil PPP/Hotspot, pool, sesi dan putus sesi PPPoE bernama persis sesuai pelanggan. |
| RADIUS | `RADIUS_BIND` alamat IP lokal, `RADIUS_NAS` IP sumber satu router, `RADIUS_SECRET` minimal 16 byte, `RADIUS_USERS_FILE` lokasi JSON privat pemetaan username ke sandi PPP. UDP 1812 PAP/CHAP dan 1813 accounting, profil MikroTik dan Framed-Pool. Gunakan Message-Authenticator. `RADIUS_LEGACY=1` mengizinkan Access-Request tanpa atribut tersebut untuk pengujian kompatibilitas jaringan privat. Tidak mencakup EAP/MS-CHAP. |
| Isolir | `ISOLIR_POOL` wajib sesuai nama pool router, `ISOLIR_PROFILE` opsional. `ROS_AUTO_DISCONNECT=1` memutus sesi saat status isolir berubah, termasuk saat pertama menemukan pelanggan terisolir. Gunakan hanya setelah memeriksa pemetaan akun. `ISOLIR_LISTEN=IP-LAN:3002` melayani HTTP. Nama dan total tampil jika tepat satu sesi accounting cocok dengan IP sumber dalam 15 menit terakhir. |
| QRIS | `QRIS_PAYLOAD` teks EMV statis dengan tag 01 bernilai 11 dan mata uang 360. Kode unik 1–999 berlaku 15 menit. `QRIS_SECRET` minimal 32 byte. Forwarder terpercaya harus memverifikasi pembayaran dan mengirim POST JSON ke `/api/webhook/qris` dengan header `x-webhook-secret` dan contoh `{"invoice":1,"reference":"ref-uji","amount":100001}`. Nominal termasuk kode. Dukungan ini memerlukan payload teks dan data terstruktur, bukan unggahan poster atau pembacaan notifikasi mentah. |
| MPWA | `MPWA_URL`, `MPWA_KEY`, `MPWA_SENDER`, `MPWA_SECRET` minimal 32 byte. POST `/api/webhook/mpwa` dengan header `x-webhook-secret` dan JSON `message_id`, `from`, `message`, `isGroup`. Perintah yang didukung adalah **cek tagihan**. Verifikasi nomor pemilik melalui gateway. |
| ACS | `ACS_USER` dan `ACS_PASSWORD` minimal 16 byte mengaktifkan endpoint HTTP Basic `/acs` untuk Inform dan telemetri parameter yang dikirim ONU. Untuk tugas WiFi dan reboot gunakan `GENIEACS_URL` menuju NBI serta `GENIE_SSID_PATH` dan `GENIE_KEY_PATH` sesuai jalur perangkat. Jalur saat ini berlaku global. Inform bawaan belum menjalankan seluruh RPC CWMP. |
| OLT | `OLT_ADDR` adalah IP OLT. `OLT_OID` default sysDescr. Gunakan konfigurasi Net-SNMP privat untuk komunitas v2c. Untuk provisioning, sediakan adaptor `OLT_GATEWAY` dan `OLT_TOKEN`. Endpoint POST `/provision` menerima JSON serial, pon, profile, subscriber, header Idempotency-Key dan Bearer. Adaptor wajib mencegah duplikasi dan mengembalikan `{"success":true}` setelah konfirmasi perangkat. Driver langsung HSGQ-G02ID dan tabel ONU vendor belum tersedia. |

## Pengujian

`cargo test --locked` menguji logika billing, QRIS, RADIUS dan parsing Inform. Workflow memeriksa kompilasi, binary MUSL, transaksi melalui HTTP, layanan tiruan, impor dan pemulihan setelah restart. Uji perangkat terbatas pada kontainer Ubuntu 22.04 dan 24.04 dua inti dengan RAM 2 GiB tanpa swap. Build dilakukan pada runner terpisah. Perlu uji fisik untuk menilai firmware, throughput, media penyimpanan, autentikasi perangkat nyata, QRIS merchant dan pengiriman WhatsApp.

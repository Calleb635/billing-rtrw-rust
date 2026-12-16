# Billing RT/RW Rust 0.2

Aplikasi Rust untuk paket, pelanggan, tagihan, pembayaran, akses jaringan, dan operasi staf. Server Axum menggunakan SQLite tertanam. Versi ini ditujukan untuk uji penerimaan sebelum migrasi produksi. Referensi fitur berasal dari [billing-rtrw](https://github.com/Calleb635/billing-rtrw) dan dokumentasi AliJayaNet-Bill.

## Instalasi paket Linux

1. Buka [GitHub Actions](https://github.com/Calleb635/billing-rtrw-rust/actions/workflows/rust.yml), pilih proses hijau untuk commit yang diinginkan. Periksa `uname -m` dan unduh artefak `billing-rtrw-rust-aarch64` untuk STB ARM64 atau `billing-rtrw-rust-x86_64` untuk PC. Ekstrak ZIP lalu masuk ke direktori hasil ekstraksi.
2. Jalankan `sudo bash install.sh`. Installer memeriksa SHA256 binary dan unit, membuat akun layanan non-root serta meminta sandi awal. Untuk pemasangan ulang, simpan cadangan SQLite lebih dulu. File konfigurasi lama digunakan kembali.
3. Lihat `sudo systemctl status billing-rtrw-rust` dan `sudo journalctl -u billing-rtrw-rust -n 30`. File konfigurasi layanan ada di `/etc/billing-rtrw-rust.env`, database di `/var/lib/billing-rtrw-rust/data/billing-rust.db`. Setelah mengubah konfigurasi, jalankan `sudo systemctl restart billing-rtrw-rust`.
4. Secara bawaan, akses admin dibatasi ke localhost. Dari komputer Anda jalankan `ssh -L 8301:127.0.0.1:3001 pengguna@IP-STB`, buka `http://127.0.0.1:8301/admin` dan login dengan nama `admin` dan sandi tadi. Gunakan HTTPS untuk akses pelanggan dan staf. Buka **Penyiapan** untuk memeriksa konfigurasi ISP, router, MPWA dan paket.

Paket berupa binary statis MUSL yang dibangun sebelum dipasang di STB. Untuk SNMP saja, sediakan `snmpget` dari paket `snmp`.

## Build dari sumber

Gunakan toolchain Rust stable, linker C dan perangkat build dasar. Pada Ubuntu 22.04 pasang `build-essential` dan Rust stable untuk arsitektur server. Dari direktori repo:

```bash
cargo build --release --locked
read -rsp 'Sandi admin (minimal 12 karakter): ' BILLING_PASSWORD
echo
export BILLING_PASSWORD
./target/release/billing-rtrw-rust
```

Buka `http://127.0.0.1:3001/admin` dan gunakan akun `admin` dengan sandi tersebut. Untuk server jarak jauh, gunakan terowongan SSH atau reverse proxy HTTPS. Kredensial memakai HTTP Basic. Nama pengguna dapat ditetapkan melalui `BILLING_ADMIN`, alamat listener dengan `BILLING_LISTEN`, dan file database dengan `BILLING_DB`. Lokasi awal adalah `data/billing-rust.db`. Jalankan berdampingan dengan billing lama menggunakan port lain. Simpan sandi di pengelola layanan saat dipakai berkelanjutan.

## Alur admin

Buat paket dan pelanggan, tetapkan tanggal siklus, lalu tambahkan biaya sebelum menerbitkan tagihan. Tagihan bulanan menyimpan harga dan rincian pada saat terbit. Menerbitkan ulang periode yang sama membuka invoice yang sudah ada. Item katalog dapat dipasang sebagai biaya per pelanggan atau diterbitkan pada invoice sekali bayar terpisah. Pembayaran invoice sekali bayar tidak memperpanjang masa aktif. Diskon dalam rupiah dapat diubah sebelum pembayaran. Gunakan fungsi cetak browser pada halaman invoice untuk mencetak atau menyimpan PDF.

Pilih tanggal siklus 0 untuk menagih bulan kalender penuh, termasuk Februari 28 atau 29 hari. Untuk tanggal siklus 1–31, periode prabayar dimulai pada tanggal siklus di bulan tagihan. Periode pascabayar berakhir pada tanggal siklus di bulan tagihan. Untuk tanggal 29–31 yang melampaui akhir bulan, aplikasi menggunakan hari terakhir bulan tersebut. Contoh prabayar dengan siklus 15 Januari berakhir 15 Februari. Pembayaran ulang bersifat idempoten.

## Portal pelanggan

Di panel admin, terbitkan kode akses untuk pelanggan lalu kirim kode secara pribadi. Pelanggan masuk di `/customer/login` untuk melihat masa aktif, daftar tagihan, dan invoice miliknya. Menerbitkan kode baru mencabut akses dengan kode lama. Gunakan HTTPS saat melayani pelanggan dari luar server.

## Operasional

- Pengaturan pelanggan menyimpan profil PPP, nama pool, nomor WhatsApp angka dengan kode negara, dan ID GenieACS. VIP bebas isolir otomatis. Isolir manual berlaku sampai dinonaktifkan oleh admin. Tagihan sekali bayar tidak mengisolir pelanggan.
- Terbit otomatis bersifat opsional. Setiap 15 menit mulai jam 01 WIB aplikasi mencari pelanggan yang belum memiliki tagihan bulan berjalan. Pengingat berbentuk daftar seperti `5,7,14`, berdasarkan tagihan yang sudah terbit. Pengiriman MPWA mencatat respons HTTP sukses per pelanggan, tanggal jatuh tempo dan selisih hari.
- Menu Tim membuat kode masuk untuk `/staff`. Kasir melunasi tagihan, teknisi menandai pekerjaan yang ditugaskan, agen membeli stok kode voucher yang sudah disiapkan admin. Kode harus aktif di router sebelumnya. Klien Android dapat memanggil `GET /api/v1/me` dan `GET /api/v1/work` dengan header `Authorization: Bearer KODE_STAF`. API ini belum menyamai keseluruhan kontrak APK lama.
- Aplikasi memigrasikan database Rust v1 saat dibuka. Untuk migrasi dari Node.js, siapkan snapshot SQLite konsisten. Tentukan `BILLING_PASSWORD` serta `BILLING_DB` berisi lokasi baru yang kosong lalu jalankan `billing-rtrw-rust import-node /lokasi/snapshot.db`. Impor memakai transaksi, membaca skema billing Node dengan katalog, memindahkan paket, pelanggan, biaya, dan total invoice. Periode historis dipetakan ke bulan kalender dan satu baris total, jenis paket mengikuti paket saat impor. Siklus mengikuti tanggal kedaluwarsa. Paket durasi harian dan status invoice di luar paid/unpaid perlu pemetaan tersendiri. Periksa jumlah, saldo, tanggal, status isolir, dan biaya sekali bayar sebelum mengaktifkan otomatisasi. Konfigurasi perangkat dan sandi tidak diimpor.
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

# Billing RT/RW Rust

Implementasi Rust untuk billing RT/RW, terinspirasi dari [billing-rtrw](https://github.com/Calleb635/billing-rtrw). Server HTTP menggunakan Axum dengan SQLite tertanam. Antarmuka admin berbahasa Indonesia dirender di server. Tahap ini mencakup paket, pelanggan, tagihan, biaya bulanan dan sekali pada tagihan berikutnya, diskon, serta pencatatan pembayaran manual.

## Menjalankan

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

## Status migrasi

Basis data Rust memiliki skema tersendiri. Impor database lama dan kesetaraan penuh dengan aplikasi Node.js masih dalam pengembangan. Modul yang masih perlu dipindahkan mencakup peran staf, penagihan otomatis, gateway pembayaran dan QRIS, RADIUS, MikroTik, ACS, OLT, WhatsApp, serta API Android. Pertahankan aplikasi lama untuk layanan operasional tersebut.

## Verifikasi

`cargo test` memeriksa siklus pembayaran, percobaan ulang, diskon, tahun kabisat dan penolakan database asing. Workflow GitHub Actions membangun dan menjalankan uji HTTP di Linux x86-64 dan ARM64.

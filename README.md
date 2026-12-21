# Kurang Kirim (Rust + Axum + MySQL)

## Cara jalanin
1. Pasang Rust (https://rustup.rs) dan MySQL/MariaDB.
2. Buat database dan user (ganti passwordnya):

       CREATE DATABASE kurang_kirim;
       CREATE USER 'kurang'@'127.0.0.1' IDENTIFIED BY 'ganti_password';
       GRANT ALL ON kurang_kirim.* TO 'kurang'@'127.0.0.1';

3. Salin `.env.example` menjadi `.env`, sesuaikan DATABASE_URL.
4. `cargo run --release`  (tabel dibuat otomatis)
5. Buka http://localhost:8080, lalu isi Master Toko dulu.
   Dari HP satu jaringan: http://IP-KOMPUTER:8080

## Catatan
- Backup: dump database DAN folder `uploads/` (atau bucket R2 kalau `STORAGE=r2`).
- Tanpa login: jangan dibuka ke internet.
- Jalankan dari folder proyek (lokasi `.env` dan `uploads/`).
- Tanggal default mengikuti zona waktu server.

## Jalanin pakai Docker
1. `cp .env.example .env`, lalu ganti DB_PASSWORD dan DB_ROOT_PASSWORD.
2. `docker compose up -d --build`
3. Buka http://IP-SERVER:8080 (port bisa diganti lewat APP_PORT).

## Lampiran di Cloudflare R2 (opsional)
Default-nya lampiran disimpan di folder `uploads`. Untuk pindah ke R2, isi di `.env`:
`STORAGE=r2`, `R2_ACCOUNT_ID`, `R2_BUCKET`, `R2_ACCESS_KEY_ID`, `R2_SECRET_ACCESS_KEY`
(dan `R2_PREFIX` kalau lampiran harus masuk ke folder tertentu di dalam bucket).

### Dua backend sekaligus (R2 lama + S3 baru)
Isi `R2_*` dan `S3_*` (`S3_BUCKET`, `S3_REGION`, `S3_ACCESS_KEY_ID`, `S3_SECRET_ACCESS_KEY`,
opsional `S3_PREFIX`), lalu set `STORAGE=r2` dan `STORAGE_BARU=s3`. Upload baru masuk ke S3;
foto lama tetap dibaca dari R2. Tiap baris `surat_jalan` mencatat backend-nya di kolom
`storage` (ditambahkan otomatis saat aplikasi start; baris lama diisi `r2`).
Tidak ada file yang dihapus atau dipindah otomatis. Kalau hanya satu backend aktif, baris
lama dibaca dari backend itu apa pun isi kolomnya.
- Bucket harus private; file disajikan lewat aplikasi (`/sj/{id}/file`).
- Nama objek di bucket = nilai kolom `file_simpan`, jadi file lama cukup disalin
  apa adanya (mis. `rclone copy <folder uploads> r2:<bucket>`), database tidak berubah.
- Uji penyimpanan: `cargo test`. Uji ke emulator S3:
  `S3_TEST_ENDPOINT=http://127.0.0.1:5000 S3_TEST_BUCKET=uji cargo test s3_emulator`

- Log: `docker compose logs -f app`
- Data ada di volume `db_data` dan `uploads`. `docker compose down` aman,
  tetapi `docker compose down -v` MENGHAPUS semua data.

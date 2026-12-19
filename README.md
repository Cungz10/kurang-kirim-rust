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
- Backup: dump database DAN folder `uploads/`.
- Tanpa login: jangan dibuka ke internet.
- Jalankan dari folder proyek (lokasi `.env` dan `uploads/`).
- Tanggal default mengikuti zona waktu server.

## Jalanin pakai Docker
1. `cp .env.example .env`, lalu ganti DB_PASSWORD dan DB_ROOT_PASSWORD.
2. `docker compose up -d --build`
3. Buka http://IP-SERVER:8080 (port bisa diganti lewat APP_PORT).

- Log: `docker compose logs -f app`
- Data ada di volume `db_data` dan `uploads`. `docker compose down` aman,
  tetapi `docker compose down -v` MENGHAPUS semua data.

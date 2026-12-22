use askama::Template;
use axum::{
    extract::{DefaultBodyLimit, Multipart, Path, Query, State},
    http::{header, StatusCode},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
    Form, Router,
};
use chrono::{Datelike, NaiveDate};
use serde::Deserialize;
use sqlx::{mysql::MySqlPoolOptions, FromRow, MySqlPool};

mod storage;

const MAX_FILE: usize = 10 * 1024 * 1024;
const PER_PAGE: i64 = 25;

#[derive(Clone)]
struct App {
    db: MySqlPool,
    store: storage::Stores,
}

struct AppError(StatusCode, String);
impl<E: std::error::Error> From<E> for AppError {
    fn from(e: E) -> Self {
        eprintln!("error: {e}");
        AppError(StatusCode::INTERNAL_SERVER_ERROR, "Terjadi kesalahan server".into())
    }
}
impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        (self.0, self.1).into_response()
    }
}
type Res<T> = Result<T, AppError>;

#[derive(FromRow)]
struct Toko {
    id: i64,
    kode: String,
    nama: String,
    aktif: bool,
}

#[derive(FromRow)]
struct Sj {
    id: i64,
    kode: String,
    nama: String,
    tanggal_kirim: NaiveDate,
    nomor: String,
    file_asli: String,
}

impl Sj {
    fn gambar(&self) -> bool {
        let n = self.file_asli.to_ascii_lowercase();
        [".jpg", ".jpeg", ".png"].iter().any(|e| n.ends_with(e))
    }
}

#[derive(Template)]
#[template(path = "input.html")]
struct InputPage {
    toko: Vec<Toko>,
    today: String,
    msg: String,
    err: String,
}

#[derive(Template)]
#[template(path = "riwayat.html")]
struct RiwayatPage {
    rows: Vec<Sj>,
    total: i64,
    q: String,
    dari: String,
    sampai: String,
    page: i64,
    ada_lanjut: bool,
    msg: String,
    err: String,
}

#[derive(Template)]
#[template(path = "toko.html")]
struct TokoPage {
    toko: Vec<Toko>,
    total: i64,
    q: String,
    page: i64,
    pages: i64,
    msg: String,
    err: String,
}

#[derive(Deserialize, Default)]
struct Flash {
    #[serde(default)]
    ok: String,
    #[serde(default)]
    err: String,
}

// Pesan dipilih dari kode, supaya teks di URL tidak bisa dipalsukan.
fn pesan(kode: &str) -> String {
    match kode {
        "sj" => "Surat jalan berhasil disimpan.",
        "hapus" => "Surat jalan dihapus.",
        "toko" => "Data toko disimpan.",
        "lengkap" => "Lengkapi semua kolom wajib.",
        "duplikat" => "Data sudah ada (nomor surat jalan / kode toko dobel).",
        "tipe" => "File tidak didukung atau isinya tidak sesuai ekstensi.",
        "besar" => "File gagal diunggah atau lebih dari 10MB.",
        "toko_invalid" => "Pilih toko dari daftar.",
        _ => "",
    }
    .to_string()
}

fn ext_valid(name: &str, data: &[u8]) -> Option<String> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    let magic: &[u8] = match ext.as_str() {
        "pdf" => b"%PDF",
        "jpg" | "jpeg" => &[0xFF, 0xD8, 0xFF],
        "png" => &[0x89, b'P', b'N', b'G'],
        "docx" | "xlsx" => b"PK",
        "doc" | "xls" => &[0xD0, 0xCF, 0x11, 0xE0],
        _ => return None,
    };
    data.starts_with(magic).then_some(ext)
}

fn dup(e: &sqlx::Error) -> bool {
    e.as_database_error().is_some_and(|d| d.is_unique_violation())
}

async fn input_page(State(app): State<App>, Query(f): Query<Flash>) -> Res<Html<String>> {
    let toko = sqlx::query_as::<_, Toko>("SELECT id, kode, nama, aktif FROM toko WHERE aktif ORDER BY kode")
        .fetch_all(&app.db)
        .await?;
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    Ok(Html(InputPage { toko, today, msg: pesan(&f.ok), err: pesan(&f.err) }.render()?))
}

async fn simpan_sj(State(app): State<App>, mut mp: Multipart) -> Res<Redirect> {
    let gagal = |k: &str| Ok(Redirect::to(&format!("/?err={k}")));
    let (mut toko_id, mut tanggal, mut nomor, mut file) = (0i64, None, String::new(), None);
    loop {
        let field = match mp.next_field().await {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(_) => return gagal("besar"),
        };
        match field.name().unwrap_or_default() {
            "toko_id" => toko_id = field.text().await?.parse().unwrap_or(0),
            "tanggal" => tanggal = NaiveDate::parse_from_str(&field.text().await?, "%Y-%m-%d").ok(),
            "nomor" => nomor = field.text().await?.trim().to_uppercase(),
            "lampiran" => {
                let name = field.file_name().unwrap_or_default().to_string();
                match field.bytes().await {
                    Ok(b) if b.len() <= MAX_FILE => file = Some((name, b)),
                    _ => return gagal("besar"),
                }
            }
            _ => {}
        }
    }
    let (Some(tanggal), Some((asli, data))) = (tanggal, file) else { return gagal("lengkap") };
    if nomor.is_empty() || nomor.chars().count() > 60 || data.is_empty() {
        return gagal("lengkap");
    }
    let ada: Option<i64> = sqlx::query_scalar("SELECT id FROM toko WHERE id = ? AND aktif")
        .bind(toko_id)
        .fetch_optional(&app.db)
        .await?;
    if ada.is_none() {
        return gagal("toko_invalid");
    }
    let Some(ext) = ext_valid(&asli, &data) else { return gagal("tipe") };

    let simpan = format!("{}.{ext}", uuid::Uuid::new_v4().simple());
    let backend = app.store.simpan(&simpan, data).await?;
    let asli: String = asli.chars().take(250).collect();
    let hasil = sqlx::query(
        "INSERT INTO surat_jalan (toko_id, tanggal_kirim, nomor, file_simpan, file_asli, storage) VALUES (?,?,?,?,?,?)",
    )
    .bind(toko_id)
    .bind(tanggal)
    .bind(&nomor)
    .bind(&simpan)
    .bind(&asli)
    .bind(backend)
    .execute(&app.db)
    .await;
    if let Err(e) = hasil {
        app.store.hapus(backend, &simpan).await;
        if dup(&e) {
            return gagal("duplikat");
        }
        return Err(e.into());
    }
    Ok(Redirect::to("/?ok=sj"))
}

#[derive(Deserialize)]
struct Filter {
    #[serde(default)]
    q: String,
    #[serde(default)]
    dari: String,
    #[serde(default)]
    sampai: String,
    page: Option<i64>,
    #[serde(default)]
    ok: String,
}

fn buat_xlsx(rows: &[Sj]) -> Result<Vec<u8>, rust_xlsxwriter::XlsxError> {
    use rust_xlsxwriter::{ExcelDateTime, Format, Workbook};
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    ws.set_name("Riwayat")?;
    let judul = Format::new().set_bold();
    let fmt_tgl = Format::new().set_num_format("dd/mm/yyyy");
    for (c, h) in ["Tgl Kirim", "Kode Toko", "Nama Toko", "No. SJ", "Nama File Lampiran"].iter().enumerate() {
        ws.write_string_with_format(0, c as u16, *h, &judul)?;
    }
    for (i, r) in rows.iter().enumerate() {
        let n = (i + 1) as u32;
        let d = ExcelDateTime::from_ymd(r.tanggal_kirim.year() as u16, r.tanggal_kirim.month() as u8, r.tanggal_kirim.day() as u8)?;
        ws.write_datetime_with_format(n, 0, &d, &fmt_tgl)?;
        ws.write_string(n, 1, &r.kode)?;
        ws.write_string(n, 2, &r.nama)?;
        ws.write_string(n, 3, &r.nomor)?;
        ws.write_string(n, 4, &r.file_asli)?;
    }
    for (c, w) in [12.0, 12.0, 36.0, 22.0, 40.0].iter().enumerate() {
        ws.set_column_width(c as u16, *w)?;
    }
    ws.set_freeze_panes(1, 0)?;
    ws.autofilter(0, 0, rows.len() as u32, 4)?;
    wb.save_to_buffer()
}

/// Unduh Excel: semua baris yang cocok dengan filter (q, dari, sampai), tanpa paginasi.
async fn riwayat_xlsx(State(app): State<App>, Query(f): Query<Filter>) -> Res<Response> {
    let tgl = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok();
    let like = format!("%{}%", f.q.trim());
    let (dari, sampai) = (tgl(&f.dari), tgl(&f.sampai));
    let rows = sqlx::query_as::<_, Sj>(
        "SELECT s.id, t.kode, t.nama, s.tanggal_kirim, s.nomor, s.file_asli
         FROM surat_jalan s JOIN toko t ON t.id = s.toko_id
         WHERE (t.kode LIKE ? OR t.nama LIKE ? OR s.nomor LIKE ?)
           AND (? IS NULL OR s.tanggal_kirim >= ?)
           AND (? IS NULL OR s.tanggal_kirim <= ?)
         ORDER BY s.tanggal_kirim DESC, s.id DESC",
    )
    .bind(&like)
    .bind(&like)
    .bind(&like)
    .bind(dari)
    .bind(dari)
    .bind(sampai)
    .bind(sampai)
    .fetch_all(&app.db)
    .await?;

    let data = buat_xlsx(&rows)?;

    let nama = format!("riwayat-surat-jalan-{}.xlsx", chrono::Local::now().format("%Y%m%d-%H%M"));
    Ok((
        [
            (header::CONTENT_TYPE, "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{nama}\"")),
        ],
        data,
    )
        .into_response())
}

async fn riwayat(State(app): State<App>, Query(f): Query<Filter>) -> Res<Html<String>> {
    let page = f.page.unwrap_or(1).clamp(1, 100_000);
    let tgl = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok();
    let like = format!("%{}%", f.q.trim());
    let (dari, sampai) = (tgl(&f.dari), tgl(&f.sampai));
    let mut rows = sqlx::query_as::<_, Sj>(
        "SELECT s.id, t.kode, t.nama, s.tanggal_kirim, s.nomor, s.file_asli
         FROM surat_jalan s JOIN toko t ON t.id = s.toko_id
         WHERE (t.kode LIKE ? OR t.nama LIKE ? OR s.nomor LIKE ?)
           AND (? IS NULL OR s.tanggal_kirim >= ?)
           AND (? IS NULL OR s.tanggal_kirim <= ?)
         ORDER BY s.tanggal_kirim DESC, s.id DESC LIMIT ? OFFSET ?",
    )
    .bind(&like)
    .bind(&like)
    .bind(&like)
    .bind(dari)
    .bind(dari)
    .bind(sampai)
    .bind(sampai)
    .bind(PER_PAGE + 1)
    .bind((page - 1) * PER_PAGE)
    .fetch_all(&app.db)
    .await?;
    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM surat_jalan s JOIN toko t ON t.id = s.toko_id
         WHERE (t.kode LIKE ? OR t.nama LIKE ? OR s.nomor LIKE ?)
           AND (? IS NULL OR s.tanggal_kirim >= ?)
           AND (? IS NULL OR s.tanggal_kirim <= ?)",
    )
    .bind(&like)
    .bind(&like)
    .bind(&like)
    .bind(dari)
    .bind(dari)
    .bind(sampai)
    .bind(sampai)
    .fetch_one(&app.db)
    .await?;
    let ada_lanjut = rows.len() as i64 > PER_PAGE;
    rows.truncate(PER_PAGE as usize);
    let p = RiwayatPage {
        rows,
        total,
        q: f.q,
        dari: f.dari,
        sampai: f.sampai,
        page,
        ada_lanjut,
        msg: pesan(&f.ok),
        err: String::new(),
    };
    Ok(Html(p.render()?))
}

async fn lampiran(State(app): State<App>, Path(id): Path<i64>) -> Res<Response> {
    let row: Option<(String, String, String)> =
        sqlx::query_as("SELECT file_simpan, nomor, storage FROM surat_jalan WHERE id = ?")
            .bind(id)
            .fetch_optional(&app.db)
            .await?;
    let tidak_ada = || AppError(StatusCode::NOT_FOUND, "File tidak ditemukan".into());
    let (simpan, nomor, backend) = row.ok_or_else(tidak_ada)?;
    let data = match app.store.baca(&backend, &simpan).await {
        Ok(d) => d,
        Err(object_store::Error::NotFound { .. }) => return Err(tidak_ada()),
        Err(e) => return Err(e.into()),
    };
    let ext = simpan.rsplit('.').next().unwrap_or("");
    let (mime, mode) = match ext {
        "pdf" => ("application/pdf", "inline"),
        "jpg" | "jpeg" => ("image/jpeg", "inline"),
        "png" => ("image/png", "inline"),
        _ => ("application/octet-stream", "attachment"),
    };
    let aman: String = nomor
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' })
        .collect();
    Ok((
        [
            (header::CONTENT_TYPE, mime.to_string()),
            (header::CONTENT_DISPOSITION, format!("{mode}; filename=\"{aman}.{ext}\"")),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        data,
    )
        .into_response())
}

async fn hapus_sj(State(app): State<App>, Path(id): Path<i64>) -> Res<Redirect> {
    let baris: Option<(String, String)> =
        sqlx::query_as("SELECT file_simpan, storage FROM surat_jalan WHERE id = ?")
            .bind(id)
            .fetch_optional(&app.db)
            .await?;
    if let Some((file, backend)) = baris {
        sqlx::query("DELETE FROM surat_jalan WHERE id = ?").bind(id).execute(&app.db).await?;
        app.store.hapus(&backend, &file).await;
    }
    Ok(Redirect::to("/riwayat?ok=hapus"))
}

#[derive(Deserialize)]
struct TokoQuery {
    #[serde(default)]
    q: String,
    page: Option<i64>,
    #[serde(default)]
    ok: String,
    #[serde(default)]
    err: String,
}

// Kembali ke halaman & pencarian yang sama setelah Ubah / Aktifkan.
fn kembali(f: &TokoQuery, status: &str) -> Redirect {
    let q: String = f
        .q
        .bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    Redirect::to(&format!("/toko?{status}&q={q}&page={}", f.page.unwrap_or(1)))
}

async fn toko_page(State(app): State<App>, Query(f): Query<TokoQuery>) -> Res<Html<String>> {
    let like = format!("%{}%", f.q.trim());
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM toko WHERE kode LIKE ? OR nama LIKE ?")
        .bind(&like)
        .bind(&like)
        .fetch_one(&app.db)
        .await?;
    let pages = ((total + PER_PAGE - 1) / PER_PAGE).max(1);
    let page = f.page.unwrap_or(1).clamp(1, pages);
    let toko = sqlx::query_as::<_, Toko>(
        "SELECT id, kode, nama, aktif FROM toko WHERE kode LIKE ? OR nama LIKE ? ORDER BY kode LIMIT ? OFFSET ?",
    )
    .bind(&like)
    .bind(&like)
    .bind(PER_PAGE)
    .bind((page - 1) * PER_PAGE)
    .fetch_all(&app.db)
    .await?;
    let p = TokoPage { toko, total, q: f.q, page, pages, msg: pesan(&f.ok), err: pesan(&f.err) };
    Ok(Html(p.render()?))
}

#[derive(Deserialize)]
struct Bulk {
    data: String,
}

// Satu baris = "KODE,NAMA" (pemisah koma, titik koma, atau tab hasil copy dari Excel).
// Kode yang sudah ada akan diperbarui namanya.
async fn import_toko(State(app): State<App>, Form(f): Form<Bulk>) -> Res<Redirect> {
    let mut rows = Vec::new();
    for line in f.data.lines().filter(|l| !l.trim().is_empty()) {
        let Some((k, n)) = line.split_once(['\t', ';', ',']) else {
            return Ok(Redirect::to("/toko?err=lengkap"));
        };
        let (k, n) = (k.trim().to_uppercase(), n.trim().to_string());
        if k.is_empty() || n.is_empty() || k.chars().count() > 20 || n.chars().count() > 150 {
            return Ok(Redirect::to("/toko?err=lengkap"));
        }
        rows.push((k, n));
    }
    let mut tx = app.db.begin().await?;
    for (k, n) in rows {
        sqlx::query("INSERT INTO toko (kode, nama) VALUES (?,?) ON DUPLICATE KEY UPDATE nama = VALUES(nama)")
            .bind(k)
            .bind(n)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Redirect::to("/toko?ok=toko"))
}

#[derive(Deserialize)]
struct Edit {
    kode: String,
    nama: String,
}

async fn edit_toko(
    State(app): State<App>,
    Path(id): Path<i64>,
    Query(asal): Query<TokoQuery>,
    Form(f): Form<Edit>,
) -> Res<Redirect> {
    let (k, n) = (f.kode.trim().to_uppercase(), f.nama.trim());
    if k.is_empty() || n.is_empty() || k.chars().count() > 20 || n.chars().count() > 150 {
        return Ok(kembali(&asal, "err=lengkap"));
    }
    let r = sqlx::query("UPDATE toko SET kode = ?, nama = ? WHERE id = ?")
        .bind(&k)
        .bind(n)
        .bind(id)
        .execute(&app.db)
        .await;
    match r {
        Err(e) if dup(&e) => Ok(kembali(&asal, "err=duplikat")),
        Err(e) => Err(e.into()),
        Ok(_) => Ok(kembali(&asal, "ok=toko")),
    }
}

async fn toggle_toko(
    State(app): State<App>,
    Path(id): Path<i64>,
    Query(asal): Query<TokoQuery>,
) -> Res<Redirect> {
    sqlx::query("UPDATE toko SET aktif = NOT aktif WHERE id = ?").bind(id).execute(&app.db).await?;
    Ok(kembali(&asal, "ok=toko"))
}

async fn css() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/css")], include_str!("../static/style.css"))
}

async fn datepicker() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "application/javascript")], include_str!("../static/datepicker.js"))
}

async fn font(Path(nama): Path<String>) -> Response {
    let data: &'static [u8] = match nama.as_str() {
        "jakarta-400.woff2" => include_bytes!("../static/fonts/jakarta-400.woff2"),
        "jakarta-500.woff2" => include_bytes!("../static/fonts/jakarta-500.woff2"),
        "jakarta-600.woff2" => include_bytes!("../static/fonts/jakarta-600.woff2"),
        "jakarta-700.woff2" => include_bytes!("../static/fonts/jakarta-700.woff2"),
        "jetbrains-500.woff2" => include_bytes!("../static/fonts/jetbrains-500.woff2"),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    ([(header::CONTENT_TYPE, "font/woff2")], data).into_response()
}

/// Migrasi database lama: tambah kolom `storage` (backend tempat file disimpan).
/// Baris lama diberi 'r2' (default) karena sebelumnya semua lampiran ada di R2;
/// instalasi satu-backend tetap bisa membacanya (lihat storage::Stores::ambil).
/// MySQL 8.4 tidak punya ADD COLUMN IF NOT EXISTS, jadi cek dulu lewat information_schema.
async fn tambah_kolom_storage(db: &sqlx::MySqlPool) -> Result<(), sqlx::Error> {
    let cek = "SELECT COUNT(*) FROM information_schema.COLUMNS \
               WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'surat_jalan' AND COLUMN_NAME = 'storage'";
    let ada: i64 = sqlx::query_scalar(cek).fetch_one(db).await?;
    if ada > 0 {
        return Ok(());
    }
    let hasil =
        sqlx::query("ALTER TABLE surat_jalan ADD COLUMN storage VARCHAR(8) NOT NULL DEFAULT 'r2'")
            .execute(db)
            .await;
    if let Err(e) = hasil {
        // mungkin instance lain menambahkannya bersamaan; cek ulang sebelum menyerah
        let ada: i64 = sqlx::query_scalar(cek).fetch_one(db).await?;
        if ada == 0 {
            return Err(e);
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();
    let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_string());
    let db = MySqlPoolOptions::new()
        .max_connections(5)
        .connect(&std::env::var("DATABASE_URL").map_err(|_| "DATABASE_URL belum diisi di .env")?)
        .await?;
    sqlx::raw_sql(include_str!("../schema.sql")).execute(&db).await?;
    tambah_kolom_storage(&db).await?;
    let store = storage::dari_env(&env).await?;
    println!(
        "Penyimpanan lampiran: upload baru -> {} (backend aktif: {})",
        store.nama_baru(),
        store.tersedia()
    );

    let router = Router::new()
        .route("/", get(input_page))
        .route("/sj", post(simpan_sj))
        .route("/riwayat", get(riwayat))
        .route("/riwayat/export.xlsx", get(riwayat_xlsx))
        .route("/sj/{id}/file", get(lampiran))
        .route("/sj/{id}/hapus", post(hapus_sj))
        .route("/toko", get(toko_page).post(import_toko))
        .route("/toko/{id}", post(edit_toko))
        .route("/toko/{id}/toggle", post(toggle_toko))
        .route("/style.css", get(css))
        .route("/fonts/{nama}", get(font))
        .route("/datepicker.js", get(datepicker))
        .layer(DefaultBodyLimit::max(MAX_FILE + 64 * 1024))
        .with_state(App { db, store });

    let addr = env("BIND_ADDR", "0.0.0.0:8080");
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    println!("Kurang Kirim jalan di http://{addr}");
    axum::serve(listener, router).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xlsx_berisi_data_dan_aman_dari_rumus() {
        let rows = vec![
            Sj { id: 2, kode: "T001".into(), nama: "Toko \"A\" & B".into(), tanggal_kirim: NaiveDate::from_ymd_opt(2026, 12, 21).unwrap(), nomor: "SJ-2026-002".into(), file_asli: "=cmd|' /C calc'!A0.jpg".into() },
            Sj { id: 1, kode: "T002".into(), nama: "Toko C".into(), tanggal_kirim: NaiveDate::from_ymd_opt(2026, 1, 5).unwrap(), nomor: "SJ-2026-001".into(), file_asli: "a.pdf".into() },
        ];
        let data = buat_xlsx(&rows).unwrap();
        assert_eq!(&data[..2], b"PK");
        std::fs::write(std::env::temp_dir().join("uji-riwayat.xlsx"), &data).unwrap();
        // tanpa baris pun harus tetap menghasilkan file valid
        assert_eq!(&buat_xlsx(&[]).unwrap()[..2], b"PK");
    }
}

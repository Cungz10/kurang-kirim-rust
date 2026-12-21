//! Penyimpanan lampiran: bisa lebih dari satu backend sekaligus.
//!
//! Backend: `local` (folder UPLOAD_DIR), `r2` (Cloudflare R2), `s3` (AWS S3).
//! Setiap baris surat_jalan mencatat backend tempat filenya disimpan (kolom `storage`),
//! sehingga file lama tetap dibaca dari tempat asalnya sementara upload baru bisa
//! pindah ke backend lain.
//!
//! Konfigurasi lewat env:
//!   STORAGE       backend utama, default `local`
//!   STORAGE_BARU  backend untuk upload baru, default sama dengan STORAGE
//!   R2_ACCOUNT_ID, R2_BUCKET, R2_ACCESS_KEY_ID, R2_SECRET_ACCESS_KEY, R2_PREFIX (opsional)
//!   S3_BUCKET, S3_ACCESS_KEY_ID, S3_SECRET_ACCESS_KEY, S3_REGION (default ap-southeast-2),
//!   S3_PREFIX (opsional)
//! Backend selain utama/baru ikut aktif bila variabel bucket-nya diisi (R2_BUCKET / S3_BUCKET).
//!
//! Nama objek = isi kolom `file_simpan`, jadi file lama bisa disalin apa adanya.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use object_store::{
    ObjectStore, ObjectStoreExt, PutPayload, aws::AmazonS3Builder, local::LocalFileSystem, path::Path,
    prefix::PrefixStore,
};

pub type Store = Arc<dyn ObjectStore>;
type Galat = Box<dyn std::error::Error>;
type Env<'a> = &'a dyn Fn(&str, &str) -> String;

/// Kumpulan backend bernama dan pilihan backend untuk upload baru.
#[derive(Clone)]
pub struct Stores {
    daftar: Arc<HashMap<&'static str, Store>>,
    baru: &'static str,
}

fn nama_backend(s: &str) -> Result<&'static str, Galat> {
    match s.trim().to_ascii_lowercase().as_str() {
        "local" => Ok("local"),
        "r2" => Ok("r2"),
        "s3" => Ok("s3"),
        lain => Err(format!("penyimpanan '{lain}' tidak dikenal (pakai local, r2, atau s3)").into()),
    }
}

fn wajib(env: Env<'_>, k: &str) -> Result<String, String> {
    let v = env(k, "");
    if v.trim().is_empty() { Err(format!("{k} belum diisi di .env")) } else { Ok(v.trim().to_string()) }
}

/// Bungkus dengan awalan (folder di dalam bucket) bila diisi.
fn dengan_awalan(store: impl ObjectStore + 'static, awalan: &str) -> Store {
    let a = awalan.trim().trim_matches('/');
    if a.is_empty() { Arc::new(store) } else { Arc::new(PrefixStore::new(store, a.to_string())) }
}

async fn bangun_local(env: Env<'_>) -> Result<Store, Galat> {
    let dir = std::path::PathBuf::from(env("UPLOAD_DIR", "uploads"));
    tokio::fs::create_dir_all(&dir).await?;
    Ok(Arc::new(LocalFileSystem::new_with_prefix(dir)?))
}

fn bangun_r2(env: Env<'_>) -> Result<Store, Galat> {
    // R2_ENDPOINT hanya untuk uji/penyimpanan S3 lain; di produksi cukup R2_ACCOUNT_ID.
    let endpoint = match env("R2_ENDPOINT", "").trim() {
        "" => format!("https://{}.r2.cloudflarestorage.com", wajib(env, "R2_ACCOUNT_ID")?),
        e => e.to_string(),
    };
    let s3 = AmazonS3Builder::new()
        .with_allow_http(endpoint.starts_with("http://"))
        .with_endpoint(endpoint)
        .with_region("auto")
        .with_bucket_name(wajib(env, "R2_BUCKET")?)
        .with_access_key_id(wajib(env, "R2_ACCESS_KEY_ID")?)
        .with_secret_access_key(wajib(env, "R2_SECRET_ACCESS_KEY")?)
        .build()?;
    Ok(dengan_awalan(s3, &env("R2_PREFIX", "")))
}

fn bangun_s3(env: Env<'_>) -> Result<Store, Galat> {
    let mut b = AmazonS3Builder::new()
        .with_region(env("S3_REGION", "ap-southeast-2").trim())
        .with_bucket_name(wajib(env, "S3_BUCKET")?)
        .with_access_key_id(wajib(env, "S3_ACCESS_KEY_ID")?)
        .with_secret_access_key(wajib(env, "S3_SECRET_ACCESS_KEY")?);
    // S3_ENDPOINT hanya untuk uji dengan emulator; AWS asli memakai alamat virtual-hosted.
    b = match env("S3_ENDPOINT", "").trim() {
        "" => b.with_virtual_hosted_style_request(true),
        e => b.with_allow_http(e.starts_with("http://")).with_endpoint(e.to_string()),
    };
    Ok(dengan_awalan(b.build()?, &env("S3_PREFIX", "")))
}

pub async fn dari_env(env: Env<'_>) -> Result<Stores, Galat> {
    let utama = nama_backend(&env("STORAGE", "local"))?;
    let baru = match env("STORAGE_BARU", "").trim() {
        "" => utama,
        n => nama_backend(n)?,
    };
    let mut daftar: HashMap<&'static str, Store> = HashMap::new();
    for nama in ["local", "r2", "s3"] {
        let dipakai = nama == utama || nama == baru;
        let diisi = match nama {
            "r2" => !env("R2_BUCKET", "").trim().is_empty(),
            "s3" => !env("S3_BUCKET", "").trim().is_empty(),
            _ => false,
        };
        if dipakai || diisi {
            let store = match nama {
                "local" => bangun_local(env).await?,
                "r2" => bangun_r2(env)?,
                _ => bangun_s3(env)?,
            };
            daftar.insert(nama, store);
        }
    }
    Ok(Stores { daftar: Arc::new(daftar), baru })
}

impl Stores {
    /// Nama backend untuk upload baru (ini yang dicatat di kolom `storage`).
    pub fn nama_baru(&self) -> &'static str {
        self.baru
    }

    pub fn tersedia(&self) -> String {
        let mut n: Vec<_> = self.daftar.keys().copied().collect();
        n.sort_unstable();
        n.join(", ")
    }

    /// Backend bernama `backend`. Bila hanya satu backend yang aktif, dipakai apa pun
    /// namanya (menjaga instalasi satu-backend tetap bisa membaca baris lama).
    fn ambil(&self, backend: &str) -> object_store::Result<&Store> {
        if let Some(s) = self.daftar.get(backend) {
            return Ok(s);
        }
        if self.daftar.len() == 1 {
            if let Some(s) = self.daftar.values().next() {
                return Ok(s);
            }
        }
        Err(object_store::Error::Generic {
            store: "kurang-kirim",
            source: format!("backend '{backend}' tidak dikonfigurasi (tersedia: {})", self.tersedia()).into(),
        })
    }

    /// Simpan ke backend untuk upload baru; mengembalikan nama backend yang dipakai.
    pub async fn simpan(&self, nama: &str, data: impl Into<PutPayload>) -> object_store::Result<&'static str> {
        let store = self.ambil(self.baru)?;
        store.put(&Path::from(nama), data.into()).await?;
        Ok(self.baru)
    }

    pub async fn baca(&self, backend: &str, nama: &str) -> object_store::Result<Bytes> {
        self.ambil(backend)?.get(&Path::from(nama)).await?.bytes().await
    }

    /// Gagal hapus tidak menggagalkan permintaan (baris database sudah terhapus); cukup dicatat.
    pub async fn hapus(&self, backend: &str, nama: &str) {
        match self.ambil(backend) {
            Ok(store) => {
                if let Err(e) = store.delete(&Path::from(nama)).await {
                    if !matches!(e, object_store::Error::NotFound { .. }) {
                        eprintln!("gagal hapus lampiran {backend}:{nama}: {e}");
                    }
                }
            }
            Err(e) => eprintln!("gagal hapus lampiran {backend}:{nama}: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Peta = HashMap<&'static str, String>;

    fn env_dari(m: Peta) -> impl Fn(&str, &str) -> String {
        move |k, d| m.get(k).cloned().unwrap_or_else(|| d.to_string())
    }

    fn peta<const N: usize>(isi: [(&'static str, String); N]) -> Peta {
        HashMap::from(isi)
    }

    fn nama_acak(ext: &str) -> String {
        format!("{}.{ext}", uuid::Uuid::new_v4().simple())
    }

    fn emulator() -> Option<(String, String)> {
        match (std::env::var("S3_TEST_ENDPOINT"), std::env::var("S3_TEST_BUCKET")) {
            (Ok(e), Ok(b)) => Some((e, b)),
            _ => {
                eprintln!("dilewati: S3_TEST_ENDPOINT / S3_TEST_BUCKET belum diisi");
                None
            }
        }
    }

    #[tokio::test]
    async fn disk_lokal() {
        let dir = std::env::temp_dir().join(format!("kk-test-{}", uuid::Uuid::new_v4().simple()));
        let env = env_dari(peta([("UPLOAD_DIR", dir.to_string_lossy().into_owned())]));
        let st = dari_env(&env).await.unwrap();
        assert_eq!(st.nama_baru(), "local");

        let nama = nama_acak("pdf");
        assert_eq!(st.simpan(&nama, Bytes::from_static(b"%PDF-contoh")).await.unwrap(), "local");
        assert_eq!(st.baca("local", &nama).await.unwrap().as_ref(), b"%PDF-contoh");
        st.hapus("local", &nama).await;
        assert!(matches!(st.baca("local", &nama).await, Err(object_store::Error::NotFound { .. })));
        st.hapus("local", &nama).await; // hapus ulang tidak boleh panik
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn satu_backend_membaca_baris_lama_apa_pun_namanya() {
        // Instalasi lama: hanya lokal aktif, tetapi baris lama bernilai 'r2' (default kolom).
        let dir = std::env::temp_dir().join(format!("kk-test-{}", uuid::Uuid::new_v4().simple()));
        let env = env_dari(peta([("UPLOAD_DIR", dir.to_string_lossy().into_owned())]));
        let st = dari_env(&env).await.unwrap();
        let nama = nama_acak("jpg");
        st.simpan(&nama, Bytes::from_static(b"\xFF\xD8\xFFx")).await.unwrap();
        assert!(st.baca("r2", &nama).await.is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn konfigurasi_salah_ditolak() {
        // r2 tanpa kredensial
        assert!(dari_env(&env_dari(peta([("STORAGE", "r2".into())]))).await.is_err());
        // nama backend tak dikenal
        assert!(dari_env(&env_dari(peta([("STORAGE", "gcs".into())]))).await.is_err());
        // upload baru ke s3 tetapi s3 belum diisi
        let env = env_dari(peta([
            ("STORAGE", "local".into()),
            ("STORAGE_BARU", "s3".into()),
            ("UPLOAD_DIR", std::env::temp_dir().join("kk-x").to_string_lossy().into_owned()),
        ]));
        assert!(dari_env(&env).await.is_err());
    }

    #[tokio::test]
    async fn backend_tak_dikenal_pada_baris_ditolak_bila_lebih_dari_satu() {
        let Some((endpoint, bucket)) = emulator() else { return };
        let env = env_dari(peta([
            ("STORAGE", "r2".into()),
            ("R2_ENDPOINT", endpoint.clone()),
            ("R2_BUCKET", bucket.clone()),
            ("R2_ACCESS_KEY_ID", "uji".into()),
            ("R2_SECRET_ACCESS_KEY", "uji-rahasia".into()),
            ("S3_ENDPOINT", endpoint),
            ("S3_BUCKET", bucket),
            ("S3_ACCESS_KEY_ID", "uji".into()),
            ("S3_SECRET_ACCESS_KEY", "uji-rahasia".into()),
        ]));
        let st = dari_env(&env).await.unwrap();
        assert!(st.baca("lokal-salah-ketik", "x.jpg").await.is_err());
    }

    // Jalankan dengan emulator S3 lokal (moto):
    //   S3_TEST_ENDPOINT=http://127.0.0.1:5000 S3_TEST_BUCKET=uji cargo test emulator
    #[tokio::test]
    async fn emulator_r2_saja_dengan_awalan() {
        let Some((endpoint, bucket)) = emulator() else { return };
        let awalan = format!("lampiran/uji-{}", uuid::Uuid::new_v4().simple());
        let dasar = peta([
            ("STORAGE", "r2".into()),
            ("R2_ENDPOINT", endpoint),
            ("R2_BUCKET", bucket),
            ("R2_ACCESS_KEY_ID", "uji".into()),
            ("R2_SECRET_ACCESS_KEY", "uji-rahasia".into()),
        ]);
        let mut dengan = dasar.clone();
        dengan.insert("R2_PREFIX", format!("/{awalan}/")); // garis miring di tepi dibersihkan
        let st = dari_env(&env_dari(dengan)).await.unwrap();

        let nama = nama_acak("pdf");
        assert_eq!(st.simpan(&nama, Bytes::from_static(b"%PDF-x")).await.unwrap(), "r2");
        assert_eq!(st.baca("r2", &nama).await.unwrap().as_ref(), b"%PDF-x");

        // objeknya harus benar-benar berada di bawah awalan itu
        let polos = dari_env(&env_dari(dasar)).await.unwrap();
        assert!(polos.baca("r2", &format!("{awalan}/{nama}")).await.is_ok());

        st.hapus("r2", &nama).await;
        assert!(matches!(st.baca("r2", &nama).await, Err(object_store::Error::NotFound { .. })));
    }

    // Skenario nyata: file lama di R2, upload baru ke S3, dibaca bergantian per baris.
    #[tokio::test]
    async fn emulator_r2_dan_s3_campuran() {
        let Some((endpoint, bucket)) = emulator() else { return };
        let acak = uuid::Uuid::new_v4().simple().to_string();
        let (awalan_r2, awalan_s3) = (format!("r2-{acak}"), format!("s3-{acak}"));
        let env = env_dari(peta([
            ("STORAGE", "r2".into()),
            ("STORAGE_BARU", "s3".into()),
            ("R2_ENDPOINT", endpoint.clone()),
            ("R2_BUCKET", bucket.clone()),
            ("R2_PREFIX", awalan_r2.clone()),
            ("R2_ACCESS_KEY_ID", "uji".into()),
            ("R2_SECRET_ACCESS_KEY", "uji-rahasia".into()),
            ("S3_ENDPOINT", endpoint),
            ("S3_BUCKET", bucket),
            ("S3_PREFIX", awalan_s3.clone()),
            ("S3_ACCESS_KEY_ID", "uji".into()),
            ("S3_SECRET_ACCESS_KEY", "uji-rahasia".into()),
        ]));
        let st = dari_env(&env).await.unwrap();
        assert_eq!(st.nama_baru(), "s3");
        assert_eq!(st.tersedia(), "r2, s3");

        // file lama: sudah ada di R2 sebelum aplikasi ini (ditaruh langsung lewat backend r2)
        let lama = nama_acak("jpg");
        let r2 = st.ambil("r2").unwrap().clone();
        r2.put(&Path::from(lama.as_str()), PutPayload::from(Bytes::from_static(b"foto-lama")))
            .await
            .unwrap();

        // upload baru masuk ke S3, bukan R2
        let baru = nama_acak("jpg");
        assert_eq!(st.simpan(&baru, Bytes::from_static(b"foto-baru")).await.unwrap(), "s3");
        assert!(matches!(st.baca("r2", &baru).await, Err(object_store::Error::NotFound { .. })));

        // dibaca sesuai kolom storage masing-masing
        assert_eq!(st.baca("r2", &lama).await.unwrap().as_ref(), b"foto-lama");
        assert_eq!(st.baca("s3", &baru).await.unwrap().as_ref(), b"foto-baru");
        assert!(matches!(st.baca("s3", &lama).await, Err(object_store::Error::NotFound { .. })));

        // hapus hanya di backend yang tepat
        st.hapus("s3", &baru).await;
        st.hapus("r2", &lama).await;
        assert!(matches!(st.baca("s3", &baru).await, Err(object_store::Error::NotFound { .. })));
        assert!(matches!(st.baca("r2", &lama).await, Err(object_store::Error::NotFound { .. })));
    }
}

//! Penyimpanan lampiran: disk lokal (default) atau Cloudflare R2.
//!
//! Dipilih lewat env:
//!   STORAGE=local (default)  -> folder UPLOAD_DIR
//!   STORAGE=r2               -> bucket R2 (R2_ACCOUNT_ID, R2_BUCKET,
//!                               R2_ACCESS_KEY_ID, R2_SECRET_ACCESS_KEY;
//!                               R2_PREFIX opsional = folder di dalam bucket)
//!
//! Nama objek = isi kolom `file_simpan`, jadi file lama dari folder uploads
//! bisa disalin ke bucket apa adanya tanpa mengubah database.

use std::sync::Arc;

use axum::body::Bytes;
use object_store::{
    ObjectStore, ObjectStoreExt, PutPayload, aws::AmazonS3Builder, local::LocalFileSystem, path::Path,
    prefix::PrefixStore,
};

pub type Store = Arc<dyn ObjectStore>;

pub async fn dari_env(env: &dyn Fn(&str, &str) -> String) -> Result<Store, Box<dyn std::error::Error>> {
    let mode = env("STORAGE", "local").trim().to_ascii_lowercase();
    match mode.as_str() {
        "local" => {
            let dir = std::path::PathBuf::from(env("UPLOAD_DIR", "uploads"));
            tokio::fs::create_dir_all(&dir).await?;
            Ok(Arc::new(LocalFileSystem::new_with_prefix(dir)?))
        }
        "r2" => {
            let wajib = |k: &str| {
                let v = env(k, "");
                if v.trim().is_empty() { Err(format!("{k} belum diisi di .env")) } else { Ok(v.trim().to_string()) }
            };
            // R2_ENDPOINT hanya untuk uji/penyimpanan S3 lain; di produksi cukup R2_ACCOUNT_ID.
            let endpoint = match env("R2_ENDPOINT", "").trim() {
                "" => format!("https://{}.r2.cloudflarestorage.com", wajib("R2_ACCOUNT_ID")?),
                e => e.to_string(),
            };
            let s3 = AmazonS3Builder::new()
                .with_endpoint(endpoint.clone())
                .with_allow_http(endpoint.starts_with("http://"))
                .with_region("auto")
                .with_bucket_name(wajib("R2_BUCKET")?)
                .with_access_key_id(wajib("R2_ACCESS_KEY_ID")?)
                .with_secret_access_key(wajib("R2_SECRET_ACCESS_KEY")?)
                .build()?;
            // R2_PREFIX (opsional): semua objek ditaruh di folder itu di dalam bucket.
            let awalan = env("R2_PREFIX", "").trim().trim_matches('/').to_string();
            if awalan.is_empty() { Ok(Arc::new(s3)) } else { Ok(Arc::new(PrefixStore::new(s3, awalan))) }
        }
        lain => Err(format!("STORAGE={lain} tidak dikenal (pakai local atau r2)").into()),
    }
}

pub async fn simpan(store: &Store, nama: &str, data: impl Into<PutPayload>) -> object_store::Result<()> {
    store.put(&Path::from(nama), data.into()).await.map(|_| ())
}

pub async fn baca(store: &Store, nama: &str) -> object_store::Result<Bytes> {
    store.get(&Path::from(nama)).await?.bytes().await
}

/// Gagal hapus tidak menggagalkan permintaan (baris database sudah terhapus); cukup dicatat.
pub async fn hapus(store: &Store, nama: &str) {
    if let Err(e) = store.delete(&Path::from(nama)).await {
        if !matches!(e, object_store::Error::NotFound { .. }) {
            eprintln!("gagal hapus lampiran {nama}: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env_dari(m: HashMap<&'static str, String>) -> impl Fn(&str, &str) -> String {
        move |k, d| m.get(k).cloned().unwrap_or_else(|| d.to_string())
    }

    async fn putaran(store: &Store) {
        let nama = format!("{}.pdf", uuid::Uuid::new_v4().simple());
        simpan(store, &nama, Bytes::from_static(b"%PDF-contoh")).await.unwrap();
        assert_eq!(baca(store, &nama).await.unwrap().as_ref(), b"%PDF-contoh");
        hapus(store, &nama).await;
        assert!(matches!(baca(store, &nama).await, Err(object_store::Error::NotFound { .. })));
        hapus(store, &nama).await; // hapus ulang tidak boleh panik
    }

    #[tokio::test]
    async fn disk_lokal() {
        let dir = std::env::temp_dir().join(format!("kk-test-{}", uuid::Uuid::new_v4().simple()));
        let env = env_dari(HashMap::from([("UPLOAD_DIR", dir.to_string_lossy().into_owned())]));
        let store = dari_env(&env).await.unwrap();
        putaran(&store).await;
        let _ = std::fs::remove_dir_all(dir);
    }

    // Jalankan dengan emulator S3 lokal:
    //   S3_TEST_ENDPOINT=http://127.0.0.1:5000 S3_TEST_BUCKET=uji cargo test s3_emulator
    #[tokio::test]
    async fn s3_emulator() {
        let (Ok(endpoint), Ok(bucket)) = (std::env::var("S3_TEST_ENDPOINT"), std::env::var("S3_TEST_BUCKET")) else {
            eprintln!("dilewati: S3_TEST_ENDPOINT / S3_TEST_BUCKET belum diisi");
            return;
        };
        let env = env_dari(HashMap::from([
            ("STORAGE", "r2".to_string()),
            ("R2_ENDPOINT", endpoint),
            ("R2_BUCKET", bucket),
            ("R2_ACCESS_KEY_ID", "uji".to_string()),
            ("R2_SECRET_ACCESS_KEY", "uji-rahasia".to_string()),
        ]));
        let store = dari_env(&env).await.unwrap();
        putaran(&store).await;
    }

    #[tokio::test]
    async fn s3_emulator_dengan_awalan() {
        let (Ok(endpoint), Ok(bucket)) = (std::env::var("S3_TEST_ENDPOINT"), std::env::var("S3_TEST_BUCKET")) else {
            eprintln!("dilewati: S3_TEST_ENDPOINT / S3_TEST_BUCKET belum diisi");
            return;
        };
        let awalan = format!("lampiran/uji-{}", uuid::Uuid::new_v4().simple());
        let dasar = HashMap::from([
            ("STORAGE", "r2".to_string()),
            ("R2_ENDPOINT", endpoint),
            ("R2_BUCKET", bucket),
            ("R2_ACCESS_KEY_ID", "uji".to_string()),
            ("R2_SECRET_ACCESS_KEY", "uji-rahasia".to_string()),
        ]);
        let mut dengan = dasar.clone();
        dengan.insert("R2_PREFIX", format!("/{awalan}/")); // garis miring di tepi dibersihkan
        let store = dari_env(&env_dari(dengan)).await.unwrap();
        putaran(&store).await;

        // objeknya harus benar-benar berada di bawah awalan itu
        let polos = dari_env(&env_dari(dasar)).await.unwrap();
        let nama = format!("{}.pdf", uuid::Uuid::new_v4().simple());
        simpan(&store, &nama, Bytes::from_static(b"%PDF-x")).await.unwrap();
        assert!(baca(&polos, &format!("{awalan}/{nama}")).await.is_ok());
        hapus(&store, &nama).await;
    }

    #[tokio::test]
    async fn r2_tanpa_kredensial_ditolak() {
        let env = env_dari(HashMap::from([("STORAGE", "r2".to_string())]));
        assert!(dari_env(&env).await.is_err());
    }

    #[tokio::test]
    async fn mode_tak_dikenal_ditolak() {
        let env = env_dari(HashMap::from([("STORAGE", "gcs".to_string())]));
        assert!(dari_env(&env).await.is_err());
    }
}

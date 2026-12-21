//! KilitX Pano kütüphanesi: komut satırı programı (`main.rs`) ve Android uygulaması (`android.rs`, JNI) kullanır.

pub mod cihaz;
pub mod eklenti;
pub mod firebase;
pub mod kripto;
pub mod kurallar;
pub mod model;
pub mod sunucu;
pub mod web;

#[cfg(target_os = "android")]
mod android;

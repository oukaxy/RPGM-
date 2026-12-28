# `rpgtl-core`

Inti mesin Rust untuk **RPG Maker Translator Native Android** (MV, MZ, dan VX Ace), diekspos ke Kotlin melalui **UniFFI** proc-macros.

## Pengembangan & Pengujian

```bash
# Ekstrak ulang aset kosakata dan fixture acuan dari app.js di root repo:
node native/scripts/gen_vocab_assets.mjs
node native/scripts/gen_fixtures.mjs

# Jalankan seluruh pengujian Rust:
cargo test --manifest-path native/Cargo.toml

# Generate binding Kotlin UniFFI (untuk Android/CI):
cargo build --manifest-path native/Cargo.toml --lib --bin uniffi-bindgen --features bindgen
native/target/debug/uniffi-bindgen generate \
  --library native/target/debug/librpgtl_core.so \
  --language kotlin \
  --out-dir native/android/app/build/generated/uniffi/kotlin
```

## Modul

Status: scaffold awal (Task 1). Daftar modul lengkap akan diperbarui saat facade UniFFI selesai.

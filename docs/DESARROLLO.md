# Desarrollo

Hace falta [Rust](https://rustup.rs), las herramientas de C++ de Visual Studio y el SDK de Windows.

```sh
cargo build --release -p flywave
cargo test --workspace
```

El programa queda en `target/release/FlyWave.exe`. Las versiones firmadas se preparan con `scripts/release-windows.ps1`.

## Imágenes del README

Las saca la prueba `readme_pictures`, con canciones y portadas inventadas (`docs/demo`). Se niega a funcionar si encuentra una cuenta. Necesita una carpeta de datos vacía y la red apagada:

```sh
LOCALAPPDATA=<carpeta vacía> SPOTIFY_ACCESS_TOKEN=demo HTTPS_PROXY=http://127.0.0.1:9 \
FLYWAVE_DEMO_ART=<ruta de docs/demo> FLYWAVE_SETUP_SHOTS=<salida> \
cargo test -p flywave readme_pictures -- --ignored
```

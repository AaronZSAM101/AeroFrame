fn main() {
    println!(
        "cargo:rustc-env=AF_TARGET={}",
        std::env::var("TARGET").unwrap()
    );
    tauri_build::build()
}

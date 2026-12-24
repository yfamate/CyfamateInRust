use std::env;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(cyf_universal)");
    println!("cargo:rustc-check-cfg=cfg(simd_native)");
    let tf = env::var("CARGO_CFG_TARGET_FEATURE").unwrap_or_default();
    let need = ["avx512f", "avx512bw", "avx512vl", "avx512vnni", "avx512vbmi", "avx512vbmi2", "bmi2"];
    if env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64")
        && need.iter().all(|f| tf.split(',').any(|x| x == *f))
    {
        println!("cargo:rustc-cfg=simd_native");
    }
    println!("cargo:rustc-check-cfg=cfg(simd_x2)");
    if env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64") && tf.split(',').any(|x| x == "avx2") {
        println!("cargo:rustc-cfg=simd_x2");
    }
    println!("cargo:rustc-check-cfg=cfg(simd_x4)");
    if env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("aarch64") {
        println!("cargo:rustc-cfg=simd_x4");
    }
    println!("cargo:rustc-check-cfg=cfg(simd_w4)");
    println!("cargo:rustc-check-cfg=cfg(simd_w4_rel)");
    if env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32")
        && tf.split(',').any(|x| x == "simd128")
    {
        println!("cargo:rustc-cfg=simd_w4");
        if tf.split(',').any(|x| x == "relaxed-simd") {
            println!("cargo:rustc-cfg=simd_w4_rel");
        }
    }
}

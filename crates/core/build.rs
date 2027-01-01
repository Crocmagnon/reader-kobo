use std::env;

fn main() {
    // Cross-compiling for Kobo, against the libraries shipped with it.
    if env::var("TARGET").expect("Cargo sets TARGET for build scripts")
        == "armv7-unknown-linux-gnueabihf"
    {
        println!("cargo:rustc-env=PKG_CONFIG_ALLOW_CROSS=1");
        println!("cargo:rustc-link-search=libs");
        // What FreeType needs.
        println!("cargo:rustc-link-lib=z");
        println!("cargo:rustc-link-lib=bz2");
        println!("cargo:rustc-link-lib=png16");
    }
}

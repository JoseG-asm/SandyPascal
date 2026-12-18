fn main() {
    println!("cargo:rerun-if-changed=native");
    let target = std::env::var("TARGET").expect("TARGET");
    if target.starts_with("x86_64-pc-windows-") {
        cc::Build::new()
            .cpp(true)
            .std("c++20")
            .flag("/utf-8")
            .flag("/EHsc")
            .define("WIN32_LEAN_AND_MEAN", None)
            .define("NOMINMAX", None)
            .file("native/sandy_bridge.cpp")
            .compile("sandy_bridge");
    }
}

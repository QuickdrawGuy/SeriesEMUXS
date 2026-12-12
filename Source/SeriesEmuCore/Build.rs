fn main() {
    println!("cargo:rerun-if-changed=D3D12MA");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .include("D3D12MA")
        .file("D3D12MA/D3D12MemAlloc.cpp")
        .file("D3D12MA/Shim.cpp")
        .warnings(false)
        .compile("SeriesEmuD3D12MA");
}

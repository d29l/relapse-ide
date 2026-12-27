fn main() {
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .warnings(false)
        .include("luau/Ast/include")
        .include("luau/Common/include")
        .file("src/bridge.cpp");
    for folder in ["luau/Ast/src", "luau/Common/src"] {
        for file in std::fs::read_dir(folder).expect("the Luau sources are there") {
            let path = file.expect("a readable folder").path();
            if path.extension().is_some_and(|ext| ext == "cpp") {
                build.file(path);
            }
        }
    }
    build.compile("luau-syntax");
    println!("cargo:rerun-if-changed=luau");
    println!("cargo:rerun-if-changed=src/bridge.cpp");
}

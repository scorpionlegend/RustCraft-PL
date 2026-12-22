fn main() {
    println!("cargo:rerun-if-changed=src/plugin.c");
    cc::Build::new()
        .file("src/plugin.c")
        .warnings(true)
        .compile("rcpl_c_abi_plugin");
}

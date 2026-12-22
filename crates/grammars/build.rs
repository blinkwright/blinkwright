//! Compiles the grammar that no crate offers for this version of tree-sitter.

fn main() {
    let folder = "linkerscript";
    cc::Build::new()
        .include(folder)
        .file(format!("{folder}/parser.c"))
        .warnings(false)
        .compile("tree-sitter-linkerscript");
    println!("cargo:rerun-if-changed={folder}");
}

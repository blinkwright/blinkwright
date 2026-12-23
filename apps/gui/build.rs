//! Gives the program its icon on Windows. macOS takes it from the bundle.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    #[cfg(windows)]
    {
        println!("cargo::rerun-if-changed=../../assets/brand/app-icon.ico");
        println!("cargo::rerun-if-changed=windows.rc");
        embed_resource::compile("windows.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("the icon can be added");
    }
}

//! Embeds the icon and the version details that Windows shows for the
//! executable. The version comes from `Cargo.toml`.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    winresource::WindowsResource::new()
        .set_icon("assets/icon.ico")
        .set("ProductName", "Floating Island")
        // Windows uses this as the app's name, e.g. in Startup apps.
        .set("FileDescription", "Floating Island")
        .compile()
        .expect("embed the Windows resources");
}

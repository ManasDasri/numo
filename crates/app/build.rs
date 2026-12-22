use std::{env, path::Path};

// Puts Numo's Info.plist inside the binary too, so a build run outside the app bundle can still
// ask for the microphone and speech recognition.
fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let plist = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../assets/Info.plist");
    let plist = plist.canonicalize().unwrap();
    println!("cargo:rerun-if-changed={}", plist.display());
    println!("cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}", plist.display());
}

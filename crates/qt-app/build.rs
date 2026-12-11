fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=qt.rc");
        println!("cargo:rerun-if-changed=../../packaging/icons/qt.ico");
        embed_resource::compile_for("qt.rc", ["qt"], embed_resource::NONE)
            .manifest_required()
            .expect("embed the qt Windows application icon");
    }
}

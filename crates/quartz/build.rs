fn main() {
    println!("cargo:rerun-if-changed=migrations");
    println!("cargo:rerun-if-changed=quartz.rc");
    println!("cargo:rerun-if-changed=assets/quartz.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("quartz.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("could not compile quartz.rc Windows icon resource");
    }
}

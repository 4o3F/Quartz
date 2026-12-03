fn main() {
    // embed_migrations! does not track new migration directories by itself.
    println!("cargo:rerun-if-changed=migrations");
}

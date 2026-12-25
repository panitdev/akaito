fn main() {
    // Rebuild sqlx::migrate!() when another migration is added.
    println!("cargo:rerun-if-changed=migrations");
}

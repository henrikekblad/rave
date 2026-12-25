// The migrations are embedded by refinery's embed_migrations!, a macro that
// reads the directories without telling Cargo: watching them here rebuilds the
// crate when a migration is added or changed, instead of embedding a stale set.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=migrations");
    println!("cargo:rerun-if-changed=migrations_server");
}

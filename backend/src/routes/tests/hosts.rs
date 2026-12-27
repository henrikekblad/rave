//! Every host the crates call back into the server through is installed
//! once both listeners' routers are built, in the order `main` builds them
//! (the external one first): route tests and the listeners never depend on
//! `main` having installed one (`hosts::install_all`).

use super::*;

#[tokio::test]
async fn hosts_are_installed() {
    let static_dir = setup_static_dir();
    let services = test_services(static_dir.path().to_str().unwrap());
    let _external = create_external_router(services.clone());
    let _main = create_router(services);
    assert_eq!(crate::hosts::missing(), Vec::<&str>::new());
}

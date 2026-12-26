//! Route-table probes (tests only, see the server's `routes/tests/route_table.rs`): a
//! request that carries a [`Probe`] passes every route middleware unchecked
//! (the routes', `auth`'s and `matrix::timing`'s),
//! and each one notes its name, so the test sees which layers guard a route
//! and in what order.

use std::sync::{Arc, Mutex};

use axum::extract::Request;

/// The middleware a probe request passed, outermost first.
#[derive(Clone, Default)]
pub struct Probe(pub Arc<Mutex<Vec<&'static str>>>);

/// In a probe request: note `name` and say so (the middleware then passes
/// the request on without its checks).
pub fn passes(req: &Request, name: &'static str) -> bool {
    match req.extensions().get::<Probe>() {
        Some(probe) => {
            probe.0.lock().unwrap().push(name);
            true
        }
        None => false,
    }
}

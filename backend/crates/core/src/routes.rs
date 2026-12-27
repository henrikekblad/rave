//! Route registration. Each routes module builds its routes as [`Routes`]
//! (`pub fn routes() -> Routes`) and the server's `create_router` merges them
//! and adds the outer layers. Next to each route the module declares what the
//! demo (DEMO_MODE, the server's `demo`) allows on it: changes are refused
//! unless declared with [`Routes::demo`], reads are allowed unless the route
//! is [`Routes::demo_hidden`]. The demo's guard reads these declarations
//! ([`RouteRule`]), so a new route cannot be opened in the demo by accident.
//!
//! [`Routes::authed`] puts the session check and CSRF in front of a group,
//! the pair nearly every route has; the session check is the server's
//! (`auth::middleware::auth_guard`), installed once with
//! [`install_auth_guard`] before the routes are built. The variants for the
//! special cases (password change allowed, administration) are spelled out
//! where used, in the server.

use std::convert::Infallible;
use std::sync::OnceLock;

use axum::Router;
use axum::extract::Request;
use axum::http::Method;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, Route};
use futures::future::BoxFuture;
use tower::{Layer, Service};

use crate::csrf::csrf_protection;

/// The server's session check for [`Routes::authed`]: a signed-in session
/// (put into the request for the handler) or a refusal.
pub type AuthGuard = fn(Request, Next) -> BoxFuture<'static, Response>;

static AUTH_GUARD: OnceLock<AuthGuard> = OnceLock::new();

/// The session check behind [`Routes::authed`] (the server's
/// `auth::middleware::auth_guard`). Installed once, before the first route
/// is built; later calls change nothing.
pub fn install_auth_guard(guard: AuthGuard) {
    let _ = AUTH_GUARD.set(guard);
}

/// Whether the session check was installed (the server refuses to start
/// without it, `hosts::missing`).
pub fn auth_guard_installed() -> bool {
    AUTH_GUARD.get().is_some()
}

async fn auth_guard(req: Request, next: Next) -> Response {
    let guard = AUTH_GUARD.get().expect("rave_core::routes::install_auth_guard before the routes");
    guard(req, next).await
}

/// What a change counts against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Demo {
    /// Any other change.
    Write,
    /// A message leaves (into the sink): send, send later, invitation answers.
    Send,
    /// A draft saved (only new drafts count; the body is capped).
    Draft,
    Search,
    /// A chat message: sent, edited or forwarded.
    Chat,
}

/// The most rows of a table visitors can make, all together: (table, cap).
pub type RowCap = (&'static str, i64);

/// What the demo makes of one route, declared with the route (see
/// [`Routes`]): the changes it allows, what each counts against and
/// how many rows it may make, and whether reads are refused too.
#[derive(Debug, Clone)]
pub struct RouteRule {
    /// The route's path as registered (`/api/tags/{id}`).
    pub path: String,
    /// The changes the demo allows: the method, what it counts against and
    /// the row cap.
    pub changes: Vec<(Method, Demo, Option<RowCap>)>,
    /// The demo refuses reads too.
    pub hidden: bool,
}

impl RouteRule {
    pub fn new(path: &str) -> Self {
        RouteRule { path: path.to_string(), changes: Vec::new(), hidden: false }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    /// The demo allows `method`, counted against `class`, with the most
    /// rows of a table visitors can make with it (all together).
    pub fn allow(&mut self, method: Method, class: Demo, cap: Option<RowCap>) {
        self.changes.push((method, class, cap));
    }

    /// Nothing of the route in the demo (a group reused somewhere the demo
    /// has no business, e.g. under administration).
    pub fn hide(&mut self) {
        self.changes.clear();
        self.hidden = true;
    }

    /// The same rule for the route nested below `prefix`.
    pub fn prefixed(mut self, prefix: &str) -> Self {
        self.path = format!("{prefix}{}", self.path);
        self
    }
}

/// Routes and what the demo makes of each.
#[must_use]
pub struct Routes {
    router: Router,
    rules: Vec<RouteRule>,
}

impl Default for Routes {
    fn default() -> Self {
        Self::new()
    }
}

impl Routes {
    pub fn new() -> Self {
        Routes { router: Router::new(), rules: Vec::new() }
    }

    /// A route (as `Router::route`). The demo refuses its changes and allows
    /// its reads until told otherwise by the calls that follow.
    pub fn route(mut self, path: &str, method_router: MethodRouter) -> Self {
        self.router = self.router.route(path, method_router);
        self.rules.push(RouteRule::new(path));
        self
    }

    /// A route to a service (as `Router::route_service`).
    pub fn route_service<T>(mut self, path: &str, service: T) -> Self
    where
        T: Service<Request, Error = Infallible> + Clone + Send + Sync + 'static,
        T::Response: IntoResponse,
        T::Future: Send + 'static,
    {
        self.router = self.router.route_service(path, service);
        self.rules.push(RouteRule::new(path));
        self
    }

    fn last(&mut self) -> &mut RouteRule {
        self.rules.last_mut().expect("a demo rule follows a route")
    }

    /// The demo allows `method` on the route just added, counted against `class`.
    pub fn demo(mut self, method: Method, class: Demo) -> Self {
        self.last().allow(method, class, None);
        self
    }

    /// As [`Routes::demo`], and the demo keeps at most `cap` rows in `table`
    /// (the change adds one).
    pub fn demo_capped(mut self, method: Method, class: Demo, table: &'static str, cap: i64) -> Self {
        self.last().allow(method, class, Some((table, cap)));
        self
    }

    /// The demo refuses reads of the route just added too (other visitors'
    /// data, lookups on other servers, refused features).
    pub fn demo_hidden(mut self) -> Self {
        self.last().hidden = true;
        self
    }

    /// The demo refuses every route so far, reads included, whatever they
    /// declared (a group reused under administration).
    pub fn demo_hidden_all(mut self) -> Self {
        self.rules.iter_mut().for_each(RouteRule::hide);
        self
    }

    pub fn merge(mut self, other: Routes) -> Self {
        self.router = self.router.merge(other.router);
        self.rules.extend(other.rules);
        self
    }

    pub fn nest(mut self, prefix: &str, other: Routes) -> Self {
        self.router = self.router.nest(prefix, other.router);
        self.rules.extend(other.rules.into_iter().map(|r| r.prefixed(prefix)));
        self
    }

    /// A layer around every route so far (as `Router::layer`).
    pub fn layer<L>(mut self, layer: L) -> Self
    where
        L: Layer<Route> + Clone + Send + Sync + 'static,
        L::Service: Service<Request> + Clone + Send + Sync + 'static,
        <L::Service as Service<Request>>::Response: IntoResponse + 'static,
        <L::Service as Service<Request>>::Error: Into<Infallible> + 'static,
        <L::Service as Service<Request>>::Future: Send + 'static,
    {
        self.router = self.router.layer(layer);
        self
    }

    /// A signed-in session and the CSRF header for every route so far:
    /// CSRF (outer), then `auth_guard`, then the route's own layers.
    pub fn authed(self) -> Self {
        self.layer(middleware::from_fn(auth_guard)).layer(middleware::from_fn(csrf_protection))
    }

    pub fn into_parts(self) -> (Router, Vec<RouteRule>) {
        (self.router, self.rules)
    }
}

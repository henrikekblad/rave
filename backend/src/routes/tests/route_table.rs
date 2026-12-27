//! The route table: every route's methods, the middleware a request passes
//! on its way there (outermost first), its rate limit and what the demo
//! (DEMO_MODE) makes of it, against `route_table.txt`.
//!
//! Each route is probed through the app's routes with a request that carries
//! a [`Probe`]: the route middleware (CSRF, session, administrator, ...) let
//! it through unchecked and note their names (`routes/probe.rs`). The
//! methods come from the `Allow` header of a 405, the rate limit from
//! repeating the request until a 429 (a fresh router per route, so no bucket
//! is shared). The paths come from the routes' registration
//! (`routes::registry`), the demo's rule from their declarations
//! (`crate::demo::describe`).
//!
//! A route added, removed or guarded differently changes the table: update
//! it with `ROUTE_TABLE_UPDATE=1 cargo test route_table` (with
//! `--all-features`) and check the diff. Lines starting `[feature]` are only
//! in builds with that feature.
//!
//! Two more tables come from it: the listener of people outside Rave
//! (`route_table_external.txt`: what its gate lets through, and the
//! middleware and limits behind it) and BASE_PATH (every route below it as at
//! the root, and the root's own lines in `route_table_base_path.txt`).

use super::*;
use crate::routes::probe::Probe;

const SNAPSHOT: &str = include_str!("route_table.txt");
const SNAPSHOT_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/routes/tests/route_table.txt");

/// Requests to paths no route has: what the fallback does.
const UNMATCHED: &[&str] = &["/api/p-unknown", "/api/files/p-id/p-unknown", "/p-unknown"];

/// Most requests sent to find a rate limit (the widest burst is 60).
const RATE_PROBES: usize = 70;

struct Line {
    feature: Option<String>,
    path: String,
    text: String,
}

fn parse(snapshot: &str) -> Vec<Line> {
    snapshot
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let (feature, rest) = match l.strip_prefix('[') {
                Some(r) => {
                    let (f, rest) = r.split_once("] ").expect("[feature] line");
                    (Some(f.to_string()), rest)
                }
                None => (None, l),
            };
            let path = rest.split(' ').nth(1).expect("method and path").to_string();
            Line { feature, path, text: rest.to_string() }
        })
        .collect()
}

fn enabled(feature: Option<&str>) -> bool {
    match feature {
        None => true,
        Some("matrix") => cfg!(feature = "matrix"),
        Some("stickers") => cfg!(feature = "stickers"),
        Some(other) => panic!("unknown feature {other} in route_table.txt"),
    }
}

/// A request path for a route path: `{name}` and `{*name}` become `p-name`.
fn sample(path: &str) -> String {
    path.split('/')
        .map(|s| match s.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            Some(name) => format!("p-{}", name.trim_start_matches('*')),
            None => s.to_string(),
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// One probe request: the status and the middleware it passed.
async fn probe(app: &Router, method: &axum::http::Method, uri: &str) -> (StatusCode, axum::http::HeaderMap, Vec<&'static str>) {
    let probe = Probe::default();
    let req = Request::builder().method(method.clone()).uri(uri).extension(probe.clone()).body(Body::empty()).unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let passed = probe.0.lock().unwrap().clone();
    (resp.status(), resp.headers().clone(), passed)
}

/// The burst of the rate limit in front of a route, if any.
async fn burst(app: &Router, method: &axum::http::Method, uri: &str) -> Option<usize> {
    for n in 0..RATE_PROBES {
        if probe(app, method, uri).await.0 == StatusCode::TOO_MANY_REQUESTS {
            return Some(n);
        }
    }
    None
}

fn demo_rule(policy: &crate::demo::Policy, method: &axum::http::Method, uri: &str) -> String {
    let segments: Vec<&str> = uri.split('/').filter(|s| !s.is_empty()).collect();
    crate::demo::describe(policy, method, &segments)
}

/// What the routes declare for the demo.
fn policy() -> crate::demo::Policy {
    crate::demo::Policy::new(route_rules(&base_test_config("/tmp", "/tmp/rav-test")))
}

/// A route's lines, probed through the app's routes alone (no services: the
/// handlers a probe reaches fail at their first extractor and do nothing).
async fn lines_for(config: &AppConfig, policy: &crate::demo::Policy, path: &str) -> Vec<String> {
    use axum::http::Method;
    let uri = sample(path);
    let app = app_routes(config).into_parts().0;
    let any = Method::from_bytes(b"PROBE").unwrap();
    let (status, headers, _) = probe(&app, &any, &uri).await;
    let methods: Vec<String> = if status == StatusCode::METHOD_NOT_ALLOWED {
        let allow = headers.get(header::ALLOW).and_then(|v| v.to_str().ok()).unwrap_or_default();
        allow.split(',').map(str::trim).filter(|m| !m.is_empty() && *m != "HEAD").map(str::to_string).collect()
    } else {
        vec!["ANY".to_string()]
    };
    assert!(!methods.is_empty(), "{path}: no methods");
    let mut out = Vec::new();
    for m in methods {
        let method = if m == "ANY" { Method::GET } else { Method::from_bytes(m.as_bytes()).unwrap() };
        let app = app_routes(config).into_parts().0;
        let (_, _, passed) = probe(&app, &method, &uri).await;
        let rate = burst(&app, &method, &uri).await.map_or("-".to_string(), |n| n.to_string());
        let demo = if m == "ANY" {
            format!("{} / changes {}", demo_rule(policy, &Method::GET, &uri), demo_rule(policy, &Method::POST, &uri))
        } else {
            demo_rule(policy, &method, &uri)
        };
        let layers = if passed.is_empty() { "-".to_string() } else { passed.join(" ") };
        out.push(format!("{m} {path} | {layers} | rate {rate} | demo {demo}"));
    }
    out
}

/// Through the whole app: the fallback is `create_router`'s.
async fn unmatched_lines(services: &AppServices, policy: &crate::demo::Policy) -> Vec<String> {
    use axum::http::Method;
    let mut out = Vec::new();
    for path in UNMATCHED {
        for method in [Method::GET, Method::POST] {
            let app = create_router(services.clone());
            let (status, _, passed) = probe(&app, &method, path).await;
            let layers = if passed.is_empty() { "-".to_string() } else { passed.join(" ") };
            out.push(format!("{method} {path} | {layers} | unmatched {} | demo {}", status.as_u16(), demo_rule(policy, &method, path)));
        }
    }
    out
}

/// The paths the router has.
fn registered_paths() -> Vec<String> {
    let mut paths: Vec<String> =
        route_rules(&base_test_config("/tmp", "/tmp/rav-test")).iter().map(|r| r.path().to_string()).collect();
    paths.sort();
    paths.dedup();
    paths
}

// The paths are probed a few at a time, each on its own routers (building
// one is most of the time in a debug build).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn route_table() {
    let static_dir = setup_static_dir();
    let services = test_services(static_dir.path().to_str().unwrap());
    let policy = Arc::new(policy());
    let lines = parse(SNAPSHOT);

    let mut probes = tokio::task::JoinSet::new();
    for path in registered_paths() {
        let (config, policy) = (services.config.clone(), policy.clone());
        probes.spawn(async move { lines_for(&config, &policy, &path).await });
    }
    let mut observed = Vec::new();
    while let Some(lines) = probes.join_next().await {
        observed.extend(lines.expect("probing a path"));
    }
    observed.extend(unmatched_lines(&services, &policy).await);

    if std::env::var("ROUTE_TABLE_UPDATE").is_ok_and(|v| v == "1") {
        // Keep each path's feature, and the lines of features this build lacks.
        let feature_of = |path: &str| lines.iter().find(|l| l.path == path).and_then(|l| l.feature.clone());
        let mut out: Vec<(String, String)> = observed
            .iter()
            .map(|text| {
                let path = text.split(' ').nth(1).unwrap();
                let tagged = match feature_of(path) {
                    Some(f) => format!("[{f}] {text}"),
                    None => text.clone(),
                };
                (path.to_string(), tagged)
            })
            .collect();
        for l in lines.iter().filter(|l| !enabled(l.feature.as_deref())) {
            out.push((l.path.clone(), format!("[{}] {}", l.feature.as_deref().unwrap(), l.text)));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        let header: String = SNAPSHOT.lines().take_while(|l| l.starts_with('#')).map(|l| format!("{l}\n")).collect();
        let body: String = out.into_iter().map(|(_, l)| l + "\n").collect();
        std::fs::write(SNAPSHOT_PATH, format!("{header}{body}")).expect("write route_table.txt");
        return;
    }

    let mut expected: Vec<String> = lines.iter().filter(|l| enabled(l.feature.as_deref())).map(|l| l.text.clone()).collect();
    expected.sort();
    observed.sort();
    let missing: Vec<&String> = expected.iter().filter(|l| !observed.contains(l)).collect();
    let extra: Vec<&String> = observed.iter().filter(|l| !expected.contains(l)).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "the route table differs from route_table.txt (ROUTE_TABLE_UPDATE=1 to rewrite it)\nonly in the file:\n{}\nonly in the router:\n{}",
        missing.iter().map(|l| format!("  {l}")).collect::<Vec<_>>().join("\n"),
        extra.iter().map(|l| format!("  {l}")).collect::<Vec<_>>().join("\n"),
    );
}

// ---------------------------------------------------------------------------
// The other listener and BASE_PATH (#241): what reaches a route there.
// ---------------------------------------------------------------------------

const EXTERNAL: &str = include_str!("route_table_external.txt");
const EXTERNAL_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/routes/tests/route_table_external.txt");
const BASE_PATH_TABLE: &str = include_str!("route_table_base_path.txt");
const BASE_PATH_TABLE_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/routes/tests/route_table_base_path.txt");

/// The BASE_PATH of [`route_table_base_path`].
const BASE: &str = "/rave";

/// Requests to the external listener that no route of the main table names:
/// its start, its page's paths, the web app's files, the API's fallback.
const EXTERNAL_PAGES: &[&str] = &["/", "/p-unknown", "/api/p-unknown", "/guest/p-name", "/_next/static/p-chunk.js", "/sw.js", "/favicon.ico", "/index.html"];

/// Requests with BASE_PATH set outside the main table's routes: the root
/// (where only the discovery documents are), and the fallback below it.
const BASE_PATH_PAGES: &[&str] = &[
    "/",
    "/p-unknown",
    "/api/health",
    "/.well-known/assetlinks.json",
    "/.well-known/caldav",
    "/.well-known/carddav",
    "/.well-known/oauth-authorization-server",
    "/.well-known/oauth-authorization-server/rave",
    "/.well-known/openid-configuration",
    "/.well-known/openid-configuration/rave",
    "/.well-known/oauth-protected-resource",
    "/.well-known/oauth-protected-resource/rave/api/mcp",
    "/rave",
    "/rave/",
    "/rave/p-unknown",
    "/rave/api/p-unknown",
    "/rave/_next/static/p-chunk.js",
];

fn layers(passed: &[&'static str]) -> String {
    if passed.is_empty() { "-".to_string() } else { passed.join(" ") }
}

/// The main table's routes in this build: (feature, method, path), an `ANY`
/// route as GET and POST.
fn main_routes() -> Vec<(Option<String>, axum::http::Method, String)> {
    use axum::http::Method;
    parse(SNAPSHOT)
        .into_iter()
        .filter(|l| enabled(l.feature.as_deref()) && l.text.contains(" | rate "))
        .flat_map(|l| {
            let m = l.text.split(' ').next().unwrap().to_string();
            let methods = if m == "ANY" { vec![Method::GET, Method::POST] } else { vec![Method::from_bytes(m.as_bytes()).unwrap()] };
            methods.into_iter().map(move |method| (l.feature.clone(), method, l.path.clone()))
        })
        .collect()
}

/// `observed` (each line with its feature) against a snapshot, or the
/// snapshot rewritten with ROUTE_TABLE_UPDATE=1 (keeping the lines of
/// features this build lacks).
fn check_snapshot(snapshot: &str, file: &str, observed: Vec<(Option<String>, String)>) {
    let lines = parse(snapshot);
    if std::env::var("ROUTE_TABLE_UPDATE").is_ok_and(|v| v == "1") {
        let mut out: Vec<(String, String)> = observed
            .iter()
            .map(|(feature, text)| {
                let path = text.split(' ').nth(1).unwrap().to_string();
                (path, feature.as_ref().map_or_else(|| text.clone(), |f| format!("[{f}] {text}")))
            })
            .collect();
        for l in lines.iter().filter(|l| !enabled(l.feature.as_deref())) {
            out.push((l.path.clone(), format!("[{}] {}", l.feature.as_deref().unwrap(), l.text)));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        let header: String = snapshot.lines().take_while(|l| l.starts_with('#')).map(|l| format!("{l}\n")).collect();
        let body: String = out.into_iter().map(|(_, l)| l + "\n").collect();
        std::fs::write(file, format!("{header}{body}")).expect("write the route table");
        return;
    }
    let mut expected: Vec<String> = lines.iter().filter(|l| enabled(l.feature.as_deref())).map(|l| l.text.clone()).collect();
    let mut observed: Vec<String> = observed.into_iter().map(|(_, t)| t).collect();
    expected.sort();
    observed.sort();
    let missing: Vec<&String> = expected.iter().filter(|l| !observed.contains(l)).collect();
    let extra: Vec<&String> = observed.iter().filter(|l| !expected.contains(l)).collect();
    let name = file.rsplit('/').next().unwrap();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "the routes differ from {name} (ROUTE_TABLE_UPDATE=1 to rewrite it)\nonly in the file:\n{}\nonly in the router:\n{}",
        missing.iter().map(|l| format!("  {l}")).collect::<Vec<_>>().join("\n"),
        extra.iter().map(|l| format!("  {l}")).collect::<Vec<_>>().join("\n"),
    );
}

/// The listener of people outside Rave (`create_external_router`, behind
/// `external_listener::gate`): every route of the main table it lets
/// through, with the middleware after the gate and the rate limit, and what
/// the pages and files around them answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn route_table_external() {
    use axum::http::Method;
    let static_dir = setup_static_dir();
    let services = test_services(static_dir.path().to_str().unwrap());

    // The gate decides before any route's middleware or limit: one router
    // finds what it lets through, a fresh one per route probes it.
    let gate = create_external_router(services.clone());
    let mut probes = tokio::task::JoinSet::new();
    for (feature, method, path) in main_routes() {
        let uri = sample(&path);
        let (_, _, passed) = probe(&gate, &method, &uri).await;
        if passed.first() != Some(&"external_gate") {
            continue;
        }
        let services = services.clone();
        probes.spawn(async move {
            let app = create_external_router(services);
            let (_, _, passed) = probe(&app, &method, &uri).await;
            let rate = burst(&app, &method, &uri).await.map_or("-".to_string(), |n| n.to_string());
            (feature, format!("{method} {path} | {} | rate {rate}", layers(&passed)))
        });
    }
    let mut observed = Vec::new();
    while let Some(line) = probes.join_next().await {
        observed.push(line.expect("probing a route"));
    }
    for path in EXTERNAL_PAGES {
        for method in [Method::GET, Method::POST] {
            let app = create_external_router(services.clone());
            let (status, _, passed) = probe(&app, &method, path).await;
            observed.push((None, format!("{method} {path} | {} | status {}", layers(&passed), status.as_u16())));
        }
    }
    check_snapshot(EXTERNAL, EXTERNAL_PATH, observed);
}

/// BASE_PATH set: every route of the main table answers below it as it
/// does at the root without one (the same middleware, the same status), and
/// the root has only the discovery documents (`route_table_base_path.txt`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn route_table_base_path() {
    use axum::http::Method;
    let static_dir = setup_static_dir();
    let plain = test_services(static_dir.path().to_str().unwrap());
    let mut config = (*plain.config).clone();
    config.base_path = Some(BASE.to_string());
    let based = AppServices { config: Arc::new(config), ..plain.clone() };

    let mut probes = tokio::task::JoinSet::new();
    for (_, method, path) in main_routes() {
        let (plain, based) = (plain.clone(), based.clone());
        probes.spawn(async move {
            let uri = sample(&path);
            let (root_status, _, root_passed) = probe(&create_router(plain), &method, &uri).await;
            let (base_status, _, base_passed) = probe(&create_router(based), &method, &format!("{BASE}{uri}")).await;
            ((root_status, &root_passed) != (base_status, &base_passed)).then(|| {
                format!("  {method} {path}: {} {} at the root, {} {} below {BASE}", root_status.as_u16(), layers(&root_passed), base_status.as_u16(), layers(&base_passed))
            })
        });
    }
    let mut differ = Vec::new();
    while let Some(line) = probes.join_next().await {
        differ.extend(line.expect("probing a route"));
    }
    differ.sort();
    assert!(differ.is_empty(), "below BASE_PATH these routes answer otherwise than at the root:\n{}", differ.join("\n"));

    let mut observed = Vec::new();
    for path in BASE_PATH_PAGES {
        for method in [Method::GET, Method::POST] {
            let (status, _, passed) = probe(&create_router(based.clone()), &method, path).await;
            observed.push((None, format!("{method} {path} | {} | status {}", layers(&passed), status.as_u16())));
        }
    }
    check_snapshot(BASE_PATH_TABLE, BASE_PATH_TABLE_PATH, observed);
}

/// `{BASE_PATH}/` is the app's start as `{BASE_PATH}` is (the same page,
/// headers and query), and the other listener sends it to its page.
#[tokio::test]
async fn base_path_start_with_a_slash() {
    let static_dir = setup_static_dir();
    let plain = test_services(static_dir.path().to_str().unwrap());
    let mut config = (*plain.config).clone();
    config.base_path = Some(BASE.to_string());
    let based = AppServices { config: Arc::new(config), ..plain };

    let get = |app: Router, uri: String| async move {
        let req = Request::builder().uri(uri).body(Body::empty()).unwrap();
        let resp = app.oneshot(req).await.unwrap();
        let (parts, body) = resp.into_parts();
        let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
        (parts.status, parts.headers, body)
    };
    let (status, headers, body) = get(create_router(based.clone()), BASE.to_string()).await;
    assert_eq!(status, StatusCode::OK);
    for uri in [format!("{BASE}/"), format!("{BASE}/?p-query=1")] {
        let (s, h, b) = get(create_router(based.clone()), uri.clone()).await;
        assert_eq!(s, status, "{uri}");
        assert_eq!(b, body, "{uri}");
        for name in [header::CONTENT_TYPE, header::CACHE_CONTROL, header::X_FRAME_OPTIONS, header::CONTENT_SECURITY_POLICY] {
            assert_eq!(h.get(&name), headers.get(&name), "{uri}: {name}");
        }
    }
    // Only BASE_PATH's own slash: the root's other paths stay unanswered.
    let (s, _, _) = get(create_router(based.clone()), format!("{BASE}x/")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (s, h, _) = get(create_external_router(based), format!("{BASE}/")).await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    assert_eq!(h.get(header::LOCATION).unwrap(), &format!("{BASE}/guest"));
}

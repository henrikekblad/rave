//! Signatures kept for signing PDFs (#265) through the router: keep a PNG,
//! list it, fetch its picture, remove it; what is refused.

use super::*;

/// A 2×1 PNG (transparent background).
const PNG_2X1: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00,
    0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0xf4, 0x22, 0x7f, 0x8a, 0x00, 0x00, 0x00, 0x0f, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63,
    0x60, 0x00, 0x02, 0x01, 0x05, 0x83, 0xff, 0x00, 0x02, 0x08, 0x01, 0x60, 0x55, 0x83, 0xe3, 0x2b, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

async fn keep(t: &TestEnv, query: &str, png: &[u8]) -> (StatusCode, serde_json::Value) {
    let (status, _, body) = t.raw("POST", &format!("/api/pdf-signatures?{query}"), &[("content-type", "image/png")], Body::from(png.to_vec())).await;
    (status, serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null))
}

#[tokio::test]
async fn a_kept_signature_is_listed_served_and_removed() {
    let t = TestEnv::builder("alice@example.com").build();
    let (status, sig) = keep(&t, "kind=signature&source=drawn", PNG_2X1).await;
    assert_eq!(status, StatusCode::CREATED, "{sig}");
    assert_eq!((sig["kind"].as_str(), sig["source"].as_str(), sig["width"].as_u64(), sig["height"].as_u64()), (Some("signature"), Some("drawn"), Some(2), Some(1)));
    let id = sig["id"].as_i64().unwrap();
    let (status, initials) = keep(&t, "kind=initials&source=typed", PNG_2X1).await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, list) = t.json("GET", "/api/pdf-signatures", None).await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<i64> = list["signatures"].as_array().unwrap().iter().map(|s| s["id"].as_i64().unwrap()).collect();
    assert_eq!(ids, [initials["id"].as_i64().unwrap(), id], "newest first");

    let (status, headers, png) = t.raw("GET", &format!("/api/pdf-signatures/{id}/image"), &[], Body::empty()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(png, PNG_2X1);
    assert_eq!(headers["content-type"], "image/png");
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert!(headers["content-security-policy"].to_str().unwrap().contains("sandbox"));

    let (status, left) = t.json("DELETE", &format!("/api/pdf-signatures/{id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(left["signatures"].as_array().unwrap().len(), 1, "the list left: {left}");
    let (status, _) = t.json("DELETE", &format!("/api/pdf-signatures/{id}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = t.raw("GET", &format!("/api/pdf-signatures/{id}/image"), &[], Body::empty()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn each_user_has_their_own() {
    let t = TestEnv::builder("alice@example.com").build();
    let (_, sig) = keep(&t, "kind=signature&source=drawn", PNG_2X1).await;
    let (bob, _) = t.add_user("bob@example.com");
    let (_, list) = t.json_as(&bob, "GET", "/api/pdf-signatures", None).await;
    assert_eq!(list["signatures"].as_array().unwrap().len(), 0);
    let (status, _, _) = t.raw_as(&bob, "GET", &format!("/api/pdf-signatures/{}/image", sig["id"]), &[], Body::empty()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn refuses_other_kinds_pictures_and_more_than_the_limit() {
    let t = TestEnv::builder("alice@example.com").build();
    assert_eq!(keep(&t, "kind=stamp&source=drawn", PNG_2X1).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(keep(&t, "kind=signature", PNG_2X1).await.0, StatusCode::BAD_REQUEST, "no source");
    assert_eq!(keep(&t, "kind=signature&source=drawn", b"<svg onload=alert(1)>").await.0, StatusCode::BAD_REQUEST);
    let mut large = PNG_2X1.to_vec();
    large.resize(crate::routes::pdf_signatures::MAX_PNG_BYTES + 1, 0);
    assert_eq!(keep(&t, "kind=signature&source=drawn", &large).await.0, StatusCode::BAD_REQUEST);

    for _ in 0..crate::db::pdf_signatures::MAX_SIGNATURES {
        assert_eq!(keep(&t, "kind=signature&source=typed", PNG_2X1).await.0, StatusCode::CREATED);
    }
    let (status, body) = keep(&t, "kind=initials&source=typed", PNG_2X1).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

use super::*;
use axum::{
    body::{to_bytes, Body},
    http::{Method, Request},
};
use tower::ServiceExt;

const OWNER_TOKEN: &str = "aks-test-owner-token-000000000000";
const LOCAL_TOKEN: &str = "aks-test-local-token-000000000000";
const CLOUD_TOKEN: &str = "aks-test-cloud-token-000000000000";
const READER_TOKEN: &str = "aks-test-reader-token-00000000000";

async fn request(
    app: &Router,
    method: Method,
    path: &str,
    token: &str,
    body: Value,
) -> (StatusCode, Value) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let body = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).unwrap()
    };
    (status, body)
}

fn test_app() -> App {
    let service = KnowledgeService::new(
        Arc::new(SqliteStore::memory().unwrap()),
        vec![Arc::new(HashEmbedding::default())],
    )
    .unwrap();
    let tokens = [
        (OWNER_TOKEN, "owner", Role::Owner),
        (LOCAL_TOKEN, "local-ai", Role::LocalAi),
        (CLOUD_TOKEN, "cloud-ai", Role::CloudAi),
        (READER_TOKEN, "reader", Role::Reader),
    ]
    .into_iter()
    .map(|(token, id, role)| {
        (
            token.into(),
            Principal {
                id: id.into(),
                namespace: "test".into(),
                role,
            },
        )
    })
    .collect();
    App {
        service: Arc::new(service),
        tokens: Arc::new(tokens),
        policy: Arc::new(AccessPolicy::default()),
    }
}

fn test_router() -> Router {
    router(test_app())
}

async fn create_note(app: &Router, title: &str) -> String {
    let (status, object) = request(
        app,
        Method::POST,
        "/v1/native/objects",
        LOCAL_TOKEN,
        json!({"kind": "note", "title": title, "content": "private text", "sensitivity": "restricted"}),
    ).await;
    assert_eq!(status, StatusCode::OK);
    object["object"]["id"].as_str().unwrap().to_owned()
}

async fn release_note(app: &Router, id: &str, revision: u64, title: &str) -> String {
    let (status, projection) = request(
        app,
        Method::PUT,
        &format!("/v1/native/objects/{id}/projection"),
        OWNER_TOKEN,
        json!({"expected_revision": revision, "title": title, "summary": "Reviewed text"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(projection["source_revision"], revision + 1);
    assert_eq!(projection["release"]["revision"], 1);
    projection["release"]["id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn router_serves_knowledge_objects_and_enforces_projection_visibility() {
    let app = test_router();

    let (status, health) = request(&app, Method::GET, "/health", "", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(health["status"], "ok");
    assert_eq!(health["contract_version"], 2);

    let (status, created) = request(
        &app,
        Method::POST,
        "/v1/objects",
        OWNER_TOKEN,
        json!({"kind": "note", "title": "Original", "content": "private", "sensitivity": "restricted"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let id = created["object"]["id"].as_str().unwrap();
    let path = format!("/v1/objects/{id}");

    let (status, _) = request(&app, Method::GET, &path, READER_TOKEN, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, projection) = request(
        &app,
        Method::PUT,
        &format!("{path}/projection"),
        OWNER_TOKEN,
        json!({"expected_revision": 1, "title": "Released", "summary": "Reviewed text"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let release = projection["release"]["id"].as_str().unwrap();
    assert_ne!(release, id);
    let (status, _) = request(&app, Method::GET, &path, READER_TOKEN, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, object) = request(
        &app,
        Method::GET,
        &format!("/v1/objects/{release}"),
        READER_TOKEN,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        object,
        json!({"visibility": "projected", "id": release, "revision": 1, "title": "Released", "summary": "Reviewed text"})
    );

    let (status, listing) =
        request(&app, Method::GET, "/v1/objects", READER_TOKEN, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listing, json!([object]));

    let (status, hits) = request(
        &app,
        Method::POST,
        "/v1/search",
        READER_TOKEN,
        json!({"query": "Reviewed", "mode": "lexical"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hits, json!([{"view": object, "score": 1.0}]));
}

#[tokio::test]
async fn api_families_scope_reads_search_and_graph_independently_of_role() {
    let app = test_router();
    let released = create_note(&app, "private source").await;
    let private = create_note(&app, "private target").await;
    let native = format!("/v1/native/objects/{released}");
    let artifact = format!("/v1/artifacts/objects/{released}");
    let (status, _) = request(
        &app,
        Method::POST,
        &format!("{native}/relations"),
        OWNER_TOKEN,
        json!({"expected_revision": 1, "target": private, "kind": "references"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = request(&app, Method::GET, &artifact, OWNER_TOKEN, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let release = release_note(&app, &released, 2, "Released").await;
    let (status, projection) = request(
        &app,
        Method::GET,
        &format!("{native}/projection"),
        OWNER_TOKEN,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(projection["release"]["id"], release);
    let (status, _) = request(
        &app,
        Method::GET,
        &format!("{native}/projection"),
        LOCAL_TOKEN,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = request(&app, Method::GET, &artifact, OWNER_TOKEN, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let artifact = format!("/v1/artifacts/objects/{release}");

    for token in [OWNER_TOKEN, LOCAL_TOKEN] {
        let (status, view) = request(&app, Method::GET, &native, token, Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(view["object"]["title"], "private source");
    }
    for token in [CLOUD_TOKEN, READER_TOKEN] {
        let (status, _) = request(&app, Method::GET, &native, token, Value::Null).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    let expected = json!({
        "visibility": "projected", "id": release, "revision": 1,
        "title": "Released", "summary": "Reviewed text"
    });
    for token in [OWNER_TOKEN, LOCAL_TOKEN, CLOUD_TOKEN, READER_TOKEN] {
        let (status, view) = request(&app, Method::GET, &artifact, token, Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(view, expected);
    }
    let (status, list) = request(
        &app,
        Method::GET,
        "/v1/artifacts/objects",
        OWNER_TOKEN,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list, json!([expected]));

    let (status, hits) = request(
        &app,
        Method::POST,
        "/v1/artifacts/search",
        OWNER_TOKEN,
        json!({"query": "private", "mode": "lexical"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hits, json!([]));
    let (status, _) = request(
        &app,
        Method::POST,
        "/v1/artifacts/search",
        OWNER_TOKEN,
        json!({"query": "Released", "kind": "note"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, graph) = request(
        &app,
        Method::POST,
        "/v1/artifacts/graph",
        OWNER_TOKEN,
        json!({"root": release}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(graph["nodes"], json!([expected]));
    assert_eq!(graph["edges"], json!([]));
    let (status, graph) = request(
        &app,
        Method::POST,
        "/v1/native/graph",
        OWNER_TOKEN,
        json!({"root": released}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(graph["edges"][0]["target"], private);
    assert_eq!(graph["nodes"][1]["object"]["id"], private);

    let (status, _) = request(
        &app,
        Method::GET,
        &format!("{artifact}/history/3"),
        OWNER_TOKEN,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn api_families_limit_mutations_to_their_data_and_keep_revision_checks() {
    let app = test_router();
    let source = create_note(&app, "raw source").await;
    let target = create_note(&app, "raw target").await;
    let native = format!("/v1/native/objects/{source}");
    let source_release = release_note(&app, &source, 1, "apple").await;
    let artifact = format!("/v1/artifacts/objects/{source_release}");

    let mut movement = json!({
        "expected_revision": 1, "target_id": target, "space_id": "baseline-v1",
        "direction": "towards", "strength": 0.25, "dry_run": false
    });
    let (status, _) = request(
        &app,
        Method::POST,
        &format!("{artifact}/move"),
        CLOUD_TOKEN,
        movement.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let target_release = release_note(&app, &target, 1, "orange").await;
    movement["target_id"] = json!(target_release);
    for (path, token) in [
        (format!("{native}/move"), CLOUD_TOKEN),
        (format!("{artifact}/move"), LOCAL_TOKEN),
        (format!("{artifact}/move"), READER_TOKEN),
    ] {
        let (status, _) = request(&app, Method::POST, &path, token, movement.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    let (status, result) = request(
        &app,
        Method::POST,
        &format!("{artifact}/move"),
        CLOUD_TOKEN,
        movement.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(result["object_id"], source_release);
    assert_eq!(result["revision"], 2);
    let (status, _) = request(
        &app,
        Method::POST,
        &format!("{artifact}/move"),
        OWNER_TOKEN,
        movement,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, old) = request(
        &app,
        Method::GET,
        &format!("{native}/history/2"),
        OWNER_TOKEN,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, current) = request(
        &app,
        Method::GET,
        &format!("{native}/history/3"),
        OWNER_TOKEN,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(old["vectors"][0]["representation"], "raw");
    assert_eq!(
        old["vectors"][0]["adaptive"],
        current["vectors"][0]["adaptive"]
    );
    assert_eq!(old["vectors"][1]["representation"], "projection");
    assert_ne!(
        old["vectors"][1]["adaptive"],
        current["vectors"][1]["adaptive"]
    );

    let (status, _) = request(
        &app,
        Method::POST,
        &format!("{artifact}/semantic/reset"),
        OWNER_TOKEN,
        json!({"expected_revision": 2, "space_id": "baseline-v1", "representation": "raw"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, edge) = request(
        &app,
        Method::POST,
        &format!("{artifact}/relations"),
        CLOUD_TOKEN,
        json!({"expected_revision": 2, "target": target_release, "kind": "related_to"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(edge["representation"], "projection");
    assert_eq!(edge["source"], source_release);
    assert_eq!(edge["target"], target_release);
    let id = edge["id"].as_str().unwrap();
    let (status, _) = request(
        &app,
        Method::DELETE,
        &format!("{native}/relations/{id}"),
        OWNER_TOKEN,
        json!({"expected_revision": 4}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, revision) = request(
        &app,
        Method::DELETE,
        &format!("{artifact}/relations/{id}"),
        CLOUD_TOKEN,
        json!({"expected_revision": 3}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(revision, 4);
}

#[tokio::test]
async fn new_releases_replace_their_ids_and_leave_native_changes_private() {
    let mut state = test_app();
    let app = router(state.clone());
    let source = create_note(&app, "source").await;
    let target = create_note(&app, "target").await;
    let first = release_note(&app, &source, 1, "first release").await;
    let target_release = release_note(&app, &target, 1, "target release").await;
    let artifact = format!("/v1/artifacts/objects/{first}");
    let (status, _) = request(
        &app,
        Method::POST,
        &format!("/v1/native/objects/{source}/relations"),
        OWNER_TOKEN,
        json!({"expected_revision": 2, "target": target, "kind": "references"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, view) = request(&app, Method::GET, &artifact, READER_TOKEN, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(view["revision"], 1);
    let (status, _) = request(
        &app,
        Method::POST,
        &format!("{artifact}/relations"),
        CLOUD_TOKEN,
        json!({"expected_revision": 1, "target": target_release, "kind": "references"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, graph) = request(
        &app,
        Method::POST,
        "/v1/artifacts/graph",
        READER_TOKEN,
        json!({"root": first}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(graph["nodes"][1]["id"], target_release);
    assert_eq!(graph["edges"][0]["target"], target_release);
    let second_target = release_note(&app, &target, 2, "new target").await;
    assert_ne!(second_target, target_release);
    let (status, edges) = request(
        &app,
        Method::GET,
        &format!("{artifact}/relations"),
        READER_TOKEN,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(edges, json!([]));

    let second = release_note(&app, &source, 4, "second release").await;
    assert_ne!(first, second);
    let (status, _) = request(&app, Method::GET, &artifact, READER_TOKEN, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, view) = request(
        &app,
        Method::GET,
        &format!("/v1/artifacts/objects/{second}"),
        READER_TOKEN,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(view["revision"], 1);

    state.policy = Arc::new(serde_json::from_value(json!({"legacy_artifact_ids": true})).unwrap());
    let legacy = router(state);
    let (status, view) = request(
        &legacy,
        Method::GET,
        &format!("/v1/objects/{source}"),
        READER_TOKEN,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(view["id"], source);
    assert_eq!(view["revision"], 5);
    let (status, _) = request(
        &legacy,
        Method::GET,
        &format!("/v1/artifacts/objects/{source}"),
        READER_TOKEN,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn configured_dimensions_restrict_roles_independently() {
    let mut state = test_app();
    let seed = router(state.clone());
    let source = create_note(&seed, "source").await;
    let target = create_note(&seed, "target").await;
    let release = release_note(&seed, &source, 1, "apple").await;
    let target_release = release_note(&seed, &target, 1, "orange").await;
    state.policy = Arc::new(serde_json::from_value(json!({"principals": {
        "owner": {"transmission": ["projection"]},
        "local-ai": {"data": ["raw"], "operations": ["read_raw", "read_projection"]},
        "reader": {"scope": {"namespaces": ["other"]}},
        "cloud-ai": {"operations": ["read_raw", "read_projection", "move"], "learning": ["simulate"]}
    }})).unwrap());
    let app = router(state);
    let artifact = format!("/v1/artifacts/objects/{release}");
    let native = format!("/v1/native/objects/{source}");

    for (token, path, status) in [
        (OWNER_TOKEN, native.as_str(), StatusCode::FORBIDDEN),
        (OWNER_TOKEN, artifact.as_str(), StatusCode::OK),
        (OWNER_TOKEN, "/v1/objects", StatusCode::FORBIDDEN),
        (LOCAL_TOKEN, native.as_str(), StatusCode::OK),
        (LOCAL_TOKEN, artifact.as_str(), StatusCode::FORBIDDEN),
        (READER_TOKEN, "/v1/me", StatusCode::FORBIDDEN),
        (CLOUD_TOKEN, native.as_str(), StatusCode::FORBIDDEN),
    ] {
        let (actual, _) = request(&app, Method::GET, path, token, Value::Null).await;
        assert_eq!(actual, status, "{path}");
    }
    let (status, _) = request(
        &app,
        Method::POST,
        "/v1/native/objects",
        LOCAL_TOKEN,
        json!({"kind": "note", "title": "another", "content": "text", "sensitivity": "restricted"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let mut movement = json!({
        "expected_revision": 1, "target_id": target_release, "space_id": "baseline-v1",
        "direction": "towards", "strength": 0.25, "dry_run": false
    });
    let path = format!("{artifact}/move");
    let (status, _) = request(&app, Method::POST, &path, CLOUD_TOKEN, movement.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    movement["dry_run"] = json!(true);
    let (status, result) = request(&app, Method::POST, &path, CLOUD_TOKEN, movement).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(result["revision"], 1);
    assert_eq!(result["dry_run"], true);
    let (status, _) = request(
        &app,
        Method::POST,
        &format!("{artifact}/semantic/reset"),
        CLOUD_TOKEN,
        json!({"expected_revision": 1, "space_id": "baseline-v1", "representation": "projection"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn studio_pages_edits_archives_and_restores_objects() {
    let app = test_router();
    let first = create_note(&app, "First original").await;
    let second = create_note(&app, "Second original").await;
    let path = format!("/v1/native/objects/{second}");

    for (offset, id) in [(0, &second), (1, &first)] {
        let (status, page) = request(
            &app,
            Method::GET,
            &format!("/v1/native/objects?limit=1&offset={offset}"),
            OWNER_TOKEN,
            Value::Null,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(page.as_array().unwrap().len(), 1);
        assert_eq!(page[0]["object"]["id"], *id);
    }
    let (status, edited) = request(
        &app,
        Method::PUT,
        &path,
        LOCAL_TOKEN,
        json!({"expected_revision": 1, "data": {
            "kind": "note", "title": "Edited", "content": "Updated contents",
            "sensitivity": "restricted", "metadata": {"source": "notebook"},
            "evidence": [{"source": "Experiment A"}],
        }}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(edited["object"]["revision"], 2);
    assert_eq!(edited["object"]["evidence"][0]["source"], "Experiment A");

    let (status, _) = request(
        &app,
        Method::POST,
        &format!("{path}/archive"),
        OWNER_TOKEN,
        json!({"expected_revision": 2}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, items) = request(
        &app,
        Method::GET,
        "/v1/native/archived?limit=1&offset=0",
        OWNER_TOKEN,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(items[0]["id"], second);
    assert_eq!(items[0]["revision"], 3);
    let (status, revisions) = request(
        &app,
        Method::GET,
        &format!("{path}/revisions?before=3&limit=1"),
        OWNER_TOKEN,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(revisions[0]["revision"], 2);
    let (status, restored) = request(
        &app,
        Method::POST,
        &format!("{path}/restore"),
        OWNER_TOKEN,
        json!({"expected_revision": 3, "from_revision": 1}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(restored["object"]["revision"], 4);
    assert_eq!(restored["object"]["title"], "Second original");
}

#[tokio::test]
async fn studio_reimports_a_portable_object_as_a_new_record() {
    let app = test_router();
    let original = create_note(&app, "Existing original").await;
    let export = json!({
        "format": "aks-object-v1",
        "object": {
            "kind": "note", "schema_version": 1, "title": "Copied note", "content": "Original text",
            "sensitivity": "public", "metadata": {"key": "value"}, "evidence": [{"source": "journal"}]
        }
    });
    let input = json!({
        "name": "aks-export.json", "media_type": "application/json",
        "sensitivity": "restricted", "text": export.to_string(),
    });
    let (status, preview) = request(
        &app,
        Method::POST,
        "/v1/native/import/preview",
        LOCAL_TOKEN,
        input.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview["title"], "Copied note");
    assert_eq!(preview["evidence"][0]["source"], "journal");
    assert_eq!(preview["sensitivity"], "restricted");
    let (status, imported) =
        request(&app, Method::POST, "/v1/native/import", LOCAL_TOKEN, input).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(imported["object"]["kind"], "note");
    assert_eq!(imported["object"]["metadata"]["key"], "value");
    assert_ne!(imported["object"]["id"], original);
}

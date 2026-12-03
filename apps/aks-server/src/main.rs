mod access;

use access::{AccessPolicy, Learning};
use aks_core::{KnowledgeService, ports::EmbeddingProvider};
use aks_domain::*;
use aks_embedding::{HashEmbedding,OllamaEmbedding};
use aks_sqlite::SqliteStore;
use axum::{
    extract::{DefaultBodyLimit, FromRequestParts, Path, Query, State},
    http::{header, request::Parts, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{delete, get, post, put},
    Extension, Json, Router,
};
use serde::Serialize;
use serde_json::{json,Value};
use std::{env,net::SocketAddr,path::Path as FilePath,sync::Arc};

#[derive(Clone)]
struct App {
    service: Arc<KnowledgeService>,
    tokens: Arc<Vec<(String, Principal)>>,
    policy: Arc<AccessPolicy>,
}
#[derive(Clone, Copy)]
struct ApiRepresentation(Option<Representation>);

struct RequestAccess {
    principal: Principal,
    representation: Option<Representation>,
    effective_representation: Representation,
}

enum RequestOperation {
    Read,
    Graph,
    Native(Operation),
    Mixed(Operation),
    MixedInput(Operation),
    Semantic(Learning, Option<Representation>),
    Relate,
    RemoveRelation,
}

impl RequestAccess {
    fn authorize(&self, app: &App, request: RequestOperation) -> Result<()> {
        use Representation::{Projection, Raw};
        let representation = self.effective_representation;
        let read = match representation {
            Raw => Operation::ReadRaw,
            Projection => Operation::ReadProjection,
        };
        let graph: &[Representation] = if self.representation.is_none() && representation == Raw {
            &[Raw, Projection]
        } else {
            std::slice::from_ref(&representation)
        };
        let view = std::slice::from_ref(&representation);
        let (operation, data, transmission, learning) = match &request {
            RequestOperation::Read => (read, view, view, None),
            RequestOperation::Graph => (read, graph, graph, None),
            RequestOperation::Native(op) => (*op, &[Raw][..], &[Raw][..], None),
            RequestOperation::Mixed(op) => {
                (*op, &[Raw, Projection][..], &[Raw, Projection][..], None)
            }
            RequestOperation::MixedInput(op) => (*op, &[Raw, Projection][..], &[Raw][..], None),
            RequestOperation::Semantic(action, selected) => (
                Operation::Move,
                selected.as_ref().map_or(view, std::slice::from_ref),
                view,
                Some(*action),
            ),
            RequestOperation::Relate => (Operation::Relate, view, view, None),
            RequestOperation::RemoveRelation => (Operation::Relate, graph, view, None),
        };
        for rep in data.iter().chain(transmission) {
            app.service
                .authorize_representation(&self.principal, *rep)?;
        }
        if matches!(request, RequestOperation::Graph) && graph.len() == 2 {
            app.policy.authorize(
                &self.principal,
                Operation::ReadProjection,
                &[Projection],
                &[Projection],
                None,
            )?;
        }
        app.policy
            .authorize(&self.principal, operation, data, transmission, learning)
    }
}

impl FromRequestParts<App> for RequestAccess {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        app: &App,
    ) -> std::result::Result<Self, ApiError> {
        let principal = principal(app, &parts.headers)?;
        app.policy.authorize_scope(&principal)?;
        let mut representation = parts
            .extensions
            .get::<ApiRepresentation>()
            .ok_or(Error::Internal)?
            .0;
        let role_representation = match principal.role {
            Role::Owner | Role::LocalAi => Representation::Raw,
            Role::CloudAi | Role::Reader => Representation::Projection,
        };
        if representation.is_none()
            && role_representation == Representation::Projection
            && !app.policy.legacy_artifact_ids
        {
            representation = Some(Representation::Projection);
        }
        if let Some(rep) = representation {
            app.service.authorize_representation(&principal, rep)?;
        }
        Ok(Self {
            effective_representation: representation.unwrap_or(role_representation),
            principal,
            representation,
        })
    }
}

#[derive(Debug)]struct ApiError(Error);
impl From<Error> for ApiError{fn from(e:Error)->Self{Self(e)}}
impl IntoResponse for ApiError{fn into_response(self)->Response{
    let status=match &self.0{Error::Invalid(_)=>StatusCode::BAD_REQUEST,Error::NotFound=>StatusCode::NOT_FOUND,Error::Forbidden=>StatusCode::FORBIDDEN,Error::Conflict=>StatusCode::CONFLICT,Error::Limit=>StatusCode::PAYLOAD_TOO_LARGE,Error::Internal=>StatusCode::INTERNAL_SERVER_ERROR,Error::Unavailable=>StatusCode::SERVICE_UNAVAILABLE};
    (status,Json(json!({"error":self.0.to_string()}))).into_response()
}}
type Api<T>=std::result::Result<Json<T>,ApiError>;
fn principal(a:&App,h:&HeaderMap)->Result<Principal>{
    let value=h.get(header::AUTHORIZATION).and_then(|v|v.to_str().ok()).and_then(|v|v.strip_prefix("Bearer ")).ok_or(Error::Forbidden)?;
    // Constant-work comparison for equal-length strings; production should use a vetted auth library.
    let mut found=None;
    for (token,p) in a.tokens.iter(){if token.len()==value.len()&&token.bytes().zip(value.bytes()).fold(0u8,|x,(a,b)|x|(a^b))==0 {found=Some(p.clone());}}
    found.ok_or(Error::Forbidden)
}
async fn run<T: Serialize + Send + 'static>(
    a: App,
    access: RequestAccess,
    operation: RequestOperation,
    f: impl FnOnce(&KnowledgeService, &Principal, Option<Representation>) -> Result<T> + Send + 'static,
) -> Api<T> {
    access.authorize(&a, operation)?;
    let result = tokio::task::spawn_blocking(move || {
        f(&a.service, &access.principal, access.representation)
    })
    .await
    .map_err(|_| ApiError(Error::Internal))??;
    Ok(Json(result))
}
async fn health()->Json<Value>{Json(json!({"status":"ok","contract_version":CONTRACT_VERSION}))}
async fn ui()->Response{let mut r=Html(include_str!("../web/index.html")).into_response();r.headers_mut().insert(header::CACHE_CONTROL,axum::http::HeaderValue::from_static("no-store"));r.headers_mut().insert(header::CONTENT_SECURITY_POLICY,axum::http::HeaderValue::from_static("default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'"));r}
async fn js()->impl IntoResponse{([(header::CONTENT_TYPE,"application/javascript; charset=utf-8"),(header::CACHE_CONTROL,"no-store")],include_str!("../web/app.js"))}
async fn css()->impl IntoResponse{([(header::CONTENT_TYPE,"text/css; charset=utf-8"),(header::CACHE_CONTROL,"no-store")],include_str!("../web/style.css"))}
async fn who(access: RequestAccess) -> Json<Value> {
    let p = access.principal;
    Json(json!({"id":p.id,"role":p.role,"namespace":p.namespace}))
}
#[derive(serde::Deserialize)]
struct ObjectPage {
    limit: Option<usize>,
    offset: Option<usize>,
}

async fn list(
    State(a): State<App>,
    access: RequestAccess,
    Query(q): Query<ObjectPage>,
) -> Api<Vec<ObjectView>> {
    run(a, access, RequestOperation::Read, move |s, p, rep| {
        s.list_page_in(p, q.limit.unwrap_or(100), q.offset.unwrap_or(0), rep)
    })
    .await
}
async fn remove_relation(
    State(a): State<App>,
    access: RequestAccess,
    Path((id, edge)): Path<(Id, Id)>,
    Json(d): Json<RevisionRequest>,
) -> Api<u64> {
    run(
        a,
        access,
        RequestOperation::RemoveRelation,
        move |s, p, rep| s.remove_relation_in(p, id, edge, d, rep),
    )
    .await
}
async fn create(
    State(a): State<App>,
    access: RequestAccess,
    Json(d): Json<CreateObject>,
) -> Api<ObjectView> {
    run(
        a,
        access,
        RequestOperation::Native(Operation::Create),
        move |s, p, _| s.create(p, d),
    )
    .await
}
async fn read(State(a): State<App>, access: RequestAccess, Path(id): Path<Id>) -> Api<ObjectView> {
    run(a, access, RequestOperation::Read, move |s, p, rep| {
        s.read_in(p, id, rep)
    })
    .await
}
async fn edit(
    State(a): State<App>,
    access: RequestAccess,
    Path(id): Path<Id>,
    Json(d): Json<EditObject>,
) -> Api<ObjectView> {
    run(
        a,
        access,
        RequestOperation::Native(Operation::Edit),
        move |s, p, _| s.edit(p, id, d),
    )
    .await
}
async fn search(
    State(a): State<App>,
    access: RequestAccess,
    Json(d): Json<SearchRequest>,
) -> Api<Vec<SearchHit>> {
    run(a, access, RequestOperation::Read, move |s, p, rep| {
        s.search_in(p, d, None, rep)
    })
    .await
}
async fn projection(
    State(a): State<App>,
    access: RequestAccess,
    Path(id): Path<Id>,
) -> Api<Option<Projection>> {
    run(
        a,
        access,
        RequestOperation::Mixed(Operation::ReviewProjection),
        move |service, principal, _| service.projection_for_review(principal, id),
    )
    .await
}

async fn approve(
    State(a): State<App>,
    access: RequestAccess,
    Path(id): Path<Id>,
    Json(d): Json<ApproveProjection>,
) -> Api<Projection> {
    run(
        a,
        access,
        RequestOperation::Mixed(Operation::ReviewProjection),
        move |s, p, _| s.approve_projection(p, id, d),
    )
    .await
}
async fn revoke(
    State(a): State<App>,
    access: RequestAccess,
    Path(id): Path<Id>,
    Json(d): Json<RevisionRequest>,
) -> Api<u64> {
    run(
        a,
        access,
        RequestOperation::MixedInput(Operation::ReviewProjection),
        move |s, p, _| s.revoke_projection(p, id, d),
    )
    .await
}
async fn move_object(
    State(a): State<App>,
    access: RequestAccess,
    Path(id): Path<Id>,
    Json(d): Json<MoveRequest>,
) -> Api<MoveResult> {
    let learning = if d.dry_run {
        Learning::Simulate
    } else {
        Learning::Apply
    };
    run(
        a,
        access,
        RequestOperation::Semantic(learning, None),
        move |s, p, rep| s.move_in(p, id, d, rep),
    )
    .await
}
async fn relate(
    State(a): State<App>,
    access: RequestAccess,
    Path(id): Path<Id>,
    Json(d): Json<CreateRelation>,
) -> Api<Relation> {
    run(a, access, RequestOperation::Relate, move |s, p, rep| {
        s.relate_in(p, id, d, rep)
    })
    .await
}
async fn relations(
    State(a): State<App>,
    access: RequestAccess,
    Path(id): Path<Id>,
) -> Api<Vec<Relation>> {
    run(a, access, RequestOperation::Graph, move |s, p, rep| {
        s.relations_in(p, id, rep)
    })
    .await
}
async fn archive(
    State(a): State<App>,
    access: RequestAccess,
    Path(id): Path<Id>,
    Json(d): Json<RevisionRequest>,
) -> Api<u64> {
    run(
        a,
        access,
        RequestOperation::Native(Operation::Archive),
        move |s, p, _| s.archive(p, id, d),
    )
    .await
}
async fn restore(
    State(a): State<App>,
    access: RequestAccess,
    Path(id): Path<Id>,
    Json(d): Json<RestoreRequest>,
) -> Api<ObjectView> {
    run(
        a,
        access,
        RequestOperation::Native(Operation::Restore),
        move |s, p, _| s.restore(p, id, d),
    )
    .await
}
async fn history(
    State(a): State<App>,
    access: RequestAccess,
    Path((id, rev)): Path<(Id, u64)>,
) -> Api<Snapshot> {
    run(
        a,
        access,
        RequestOperation::Mixed(Operation::History),
        move |s, p, _| s.history(p, id, rev),
    )
    .await
}
async fn reindex(
    State(a): State<App>,
    access: RequestAccess,
    Path(id): Path<Id>,
    Json(d): Json<RevisionRequest>,
) -> Api<u64> {
    run(
        a,
        access,
        RequestOperation::MixedInput(Operation::ManageSpace),
        move |s, p, _| s.reindex(p, id, d),
    )
    .await
}
async fn audit(State(a): State<App>, access: RequestAccess) -> Api<Vec<Event>> {
    run(
        a,
        access,
        RequestOperation::Native(Operation::Audit),
        |s, p, _| s.audit(p, 100),
    )
    .await
}
async fn schemas(State(a): State<App>, access: RequestAccess) -> Api<Vec<Schema>> {
    run(
        a,
        access,
        RequestOperation::Native(Operation::ReadRaw),
        |s, p, _| s.schemas(p),
    )
    .await
}
async fn schema_register(
    State(a): State<App>,
    access: RequestAccess,
    Json(d): Json<Schema>,
) -> Api<Schema> {
    run(
        a,
        access,
        RequestOperation::Native(Operation::ManageSchema),
        move |s, p, _| s.register_schema(p, d),
    )
    .await
}
async fn spaces(State(a): State<App>, access: RequestAccess) -> Api<Vec<Space>> {
    let operation = if access.representation.is_none()
        && access.effective_representation == Representation::Projection
    {
        RequestOperation::Read
    } else {
        RequestOperation::Native(Operation::ReadRaw)
    };
    run(a, access, operation, |s, p, _| s.spaces(p)).await
}
async fn space_register(
    State(a): State<App>,
    access: RequestAccess,
    Path(id): Path<String>,
) -> Api<Space> {
    run(
        a,
        access,
        RequestOperation::Native(Operation::ManageSpace),
        move |s, p, _| s.register_space(p, &id),
    )
    .await
}
#[derive(serde::Deserialize)]
struct Page {
    limit: Option<usize>,
    before: Option<u64>,
    after: Option<u64>,
}
async fn import_preview(
    State(a): State<App>,
    access: RequestAccess,
    Json(d): Json<ImportRequest>,
) -> Api<CreateObject> {
    run(
        a,
        access,
        RequestOperation::Native(Operation::Create),
        move |s, p, _| s.import_preview(p, d),
    )
    .await
}
async fn import_text(
    State(a): State<App>,
    access: RequestAccess,
    Json(d): Json<ImportRequest>,
) -> Api<ObjectView> {
    run(
        a,
        access,
        RequestOperation::Native(Operation::Create),
        move |s, p, _| s.import_text(p, d),
    )
    .await
}
async fn archived(
    State(a): State<App>,
    access: RequestAccess,
    Query(q): Query<ObjectPage>,
) -> Api<Vec<KnowledgeObject>> {
    run(
        a,
        access,
        RequestOperation::Native(Operation::History),
        move |s, p, _| s.archived_page(p, q.limit.unwrap_or(100), q.offset.unwrap_or(0)),
    )
    .await
}
async fn revision_list(
    State(a): State<App>,
    access: RequestAccess,
    Path(id): Path<Id>,
    Query(q): Query<Page>,
) -> Api<Vec<RevisionInfo>> {
    run(
        a,
        access,
        RequestOperation::Native(Operation::History),
        move |s, p, _| s.revision_list(p, id, q.before, q.limit.unwrap_or(100)),
    )
    .await
}
async fn event_page(
    State(a): State<App>,
    access: RequestAccess,
    Query(q): Query<Page>,
) -> Api<EventPage> {
    run(
        a,
        access,
        RequestOperation::Native(Operation::Audit),
        move |s, p, _| s.event_page(p, q.after.unwrap_or(0), q.limit.unwrap_or(100)),
    )
    .await
}
async fn graph(
    State(a): State<App>,
    access: RequestAccess,
    Json(d): Json<GraphRequest>,
) -> Api<GraphResult> {
    run(a, access, RequestOperation::Graph, move |s, p, rep| {
        s.graph_in(p, d, rep)
    })
    .await
}
async fn temporal(
    State(a): State<App>,
    access: RequestAccess,
    Json(d): Json<TemporalSearchRequest>,
) -> Api<Vec<SearchHit>> {
    run(
        a,
        access,
        RequestOperation::Native(Operation::ReadRaw),
        move |s, p, rep| s.search_in(p, d.search, Some(d.valid_at), rep),
    )
    .await
}
async fn reset(
    State(a): State<App>,
    access: RequestAccess,
    Path(id): Path<Id>,
    Json(d): Json<ResetSemanticRequest>,
) -> Api<u64> {
    run(
        a,
        access,
        RequestOperation::Semantic(Learning::Reset, Some(d.representation)),
        move |s, p, rep| s.reset_semantics_in(p, id, d, rep),
    )
    .await
}
async fn spatial(
    State(a): State<App>,
    access: RequestAccess,
    Json(d): Json<SpatialRequest>,
) -> Api<SpatialResult> {
    run(
        a,
        access,
        RequestOperation::Native(Operation::History),
        move |s, p, _| s.spatial(p, d),
    )
    .await
}
fn tokens()->std::result::Result<Vec<(String,Principal)>,String>{
    let ns=env::var("AKS_NAMESPACE").unwrap_or_else(|_|"default".into());validate_name(&ns).map_err(|e|e.to_string())?;
    let mut result:Vec<(String,Principal)>=vec![];
    for (var,id,role) in [("AKS_OWNER_TOKEN","owner",Role::Owner),("AKS_LOCAL_TOKEN","local-ai",Role::LocalAi),("AKS_CLOUD_TOKEN","cloud-ai",Role::CloudAi),("AKS_READER_TOKEN","reader",Role::Reader)]{
        match env::var(var){Ok(token)=>{if token.len()<32||token.len()>256||!token.bytes().all(|b|b.is_ascii_graphic())||result.iter().any(|(t,_)|t==&token){return Err(format!("{var} must be unique and 32–256 printable ASCII bytes"));}result.push((token,Principal{id:id.into(),namespace:ns.clone(),role}));},Err(_) if role==Role::Owner=>return Err("AKS_OWNER_TOKEN required".into()),Err(_)=>{}}
    }Ok(result)
}
fn knowledge_routes() -> Router<App> {
    Router::new()
        .route("/me", get(who))
        .route("/objects", get(list))
        .route("/objects/{id}", get(read))
        .route("/search", post(search))
        .route("/graph", post(graph))
        .route("/objects/{id}/move", post(move_object))
        .route("/objects/{id}/relations", get(relations).post(relate))
        .route("/objects/{id}/relations/{edge}", delete(remove_relation))
        .route("/objects/{id}/semantic/reset", post(reset))
}

fn native_routes() -> Router<App> {
    knowledge_routes()
        .route("/objects", post(create))
        .route("/objects/{id}", put(edit))
        .route("/objects/{id}/projection", get(projection).put(approve).delete(revoke))
        .route("/objects/{id}/archive", post(archive))
        .route("/objects/{id}/restore", post(restore))
        .route("/objects/{id}/history/{rev}", get(history))
        .route("/objects/{id}/reindex", post(reindex))
        .route("/audit", get(audit))
        .route("/schemas", get(schemas).post(schema_register))
        .route("/spaces", get(spaces))
        .route("/spaces/{id}", post(space_register))
        .route("/import/preview", post(import_preview))
        .route("/import", post(import_text))
        .route("/archived", get(archived))
        .route("/objects/{id}/revisions", get(revision_list))
        .route("/events", get(event_page))
        .route("/search/temporal", post(temporal))
        .route("/spatial", post(spatial))
}

fn router(app: App) -> Router {
    Router::new()
        .route("/", get(ui))
        .route("/app.js", get(js))
        .route("/style.css", get(css))
        .route("/health", get(health))
        .nest(
            "/v1/native",
            native_routes().layer(Extension(ApiRepresentation(Some(Representation::Raw)))),
        )
        .nest(
            "/v1/artifacts",
            knowledge_routes().layer(Extension(ApiRepresentation(Some(
                Representation::Projection,
            )))),
        )
        .nest(
            "/v1",
            native_routes().layer(Extension(ApiRepresentation(None))),
        )
        .layer(DefaultBodyLimit::max(1024 * 1024))
        .with_state(app)
}
#[tokio::main]
async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let database = env::var_os("AKS_DB").unwrap_or_else(|| "aks.sqlite3".into());
    let args: Vec<_> = env::args_os().skip(1).collect();
    if run_maintenance(&args, FilePath::new(&database))? {
        return Ok(());
    }
    let tokens = tokens().map_err(std::io::Error::other)?;
    let policy = match env::var_os("AKS_ACCESS_POLICY") {
        Some(path) => AccessPolicy::load(FilePath::new(&path))?,
        None => AccessPolicy::default(),
    };
    let addr: SocketAddr = env::var("AKS_BIND")
        .unwrap_or_else(|_| "127.0.0.1:8080".into())
        .parse()?;
    if !addr.ip().is_loopback() && env::var("AKS_ALLOW_REMOTE").as_deref() != Ok("1") {
        return Err(std::io::Error::other(
            "non-loopback binding requires AKS_ALLOW_REMOTE=1 and a secured reverse proxy",
        )
        .into());
    }
    let store = Arc::new(SqliteStore::open(&database)?);
    let mut providers: Vec<Arc<dyn EmbeddingProvider>> = vec![
        Arc::new(HashEmbedding::default()),
        Arc::new(HashEmbedding::alternate()),
    ];
    if let Ok(model) = env::var("AKS_OLLAMA_MODEL") {
        let version = env::var("AKS_OLLAMA_MODEL_VERSION")?;
        let dims: usize = env::var("AKS_OLLAMA_DIMENSIONS")?.parse()?;
        let provider =
            tokio::task::spawn_blocking(move || OllamaEmbedding::new(model, version, dims))
                .await??;
        providers.push(Arc::new(provider));
    }
    let service = Arc::new(KnowledgeService::new(store, providers)?);
    let app = router(App {
        service,
        tokens: Arc::new(tokens),
        policy: Arc::new(policy),
    });
    let listener = tokio::net::TcpListener::bind(addr).await?;
    eprintln!("AKS listening on {}", listener.local_addr()?);
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

fn run_maintenance(
    args: &[std::ffi::OsString],
    database: &FilePath,
) -> std::result::Result<bool, Box<dyn std::error::Error>> {
    use aks_sqlite::maintenance;
    const HELP: &str = "aks-server [serve]\n\
        aks-server backup <new-backup.sqlite3>\n\
        aks-server verify-backup <backup.sqlite3>\n\
        aks-server restore <backup.sqlite3> <new-database.sqlite3>\n\
        AKS_DB selects the working database (default aks.sqlite3).";
    match args {
        [] => return Ok(false),
        [arg] if arg == "serve" => return Ok(false),
        [arg] if arg == "--help" || arg == "-h" => println!("{HELP}"),
        [arg, target] if arg == "backup" => {
            maintenance::copy_to_new_file(database, FilePath::new(target))?;
            println!(
                "Backup verified and saved to {}",
                FilePath::new(target).display()
            );
        }
        [arg, source] if arg == "verify-backup" => {
            maintenance::verify(FilePath::new(source))?;
            println!("Backup verified");
        }
        [arg, source, target] if arg == "restore" => {
            maintenance::copy_to_new_file(FilePath::new(source), FilePath::new(target))?;
            println!("Database restored to {}", FilePath::new(target).display());
        }
        _ => return Err(std::io::Error::other(format!("Invalid arguments\n{HELP}")).into()),
    }
    Ok(true)
}

#[cfg(test)]
mod tests;

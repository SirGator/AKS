//! Stable domain contracts. No database, HTTP or model dependencies.
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

pub const CONTRACT_VERSION: u32 = 2;
pub type Id = Uuid;
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid input: {0}")] Invalid(String),
    #[error("not found")] NotFound,
    #[error("operation forbidden")] Forbidden,
    #[error("revision conflict")] Conflict,
    #[error("storage or internal error")] Internal,
    #[error("resource limit exceeded")] Limit,
    #[error("service unavailable")] Unavailable,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Role { Owner, LocalAi, CloudAi, Reader }
#[derive(Debug, Clone)]
pub struct Principal { pub id: String, pub namespace: String, pub role: Role }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    ReadRaw,
    ReadProjection,
    Create,
    Edit,
    Move,
    Relate,
    ReviewProjection,
    Archive,
    Restore,
    History,
    ManageSpace,
    ManageSchema,
    Audit,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Sensitivity {
    Public,
    #[default]
    Internal,
    Restricted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Evidence { pub source: String, pub locator: Option<String>, pub note: Option<String> }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeObject {
    pub id: Id, pub namespace: String, pub revision: u64, pub kind: String,
    pub schema_version: u32, pub title: String, pub content: String,
    pub metadata: Value, pub sensitivity: Sensitivity, pub evidence: Vec<Evidence>,
    pub valid_from: Option<DateTime<Utc>>, pub valid_until: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>, pub updated_at: DateTime<Utc>, pub archived: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateObject {
    pub kind: String, #[serde(default="one")] pub schema_version: u32,
    pub title: String, pub content: String, #[serde(default)] pub metadata: Value,
    #[serde(default)] pub sensitivity: Sensitivity, #[serde(default)] pub evidence: Vec<Evidence>,
    pub valid_from: Option<DateTime<Utc>>, pub valid_until: Option<DateTime<Utc>>,
}
fn one() -> u32 { 1 }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditObject { pub expected_revision: u64, pub data: CreateObject }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Schema {
    pub kind: String, pub version: u32, #[serde(default)] pub required_metadata: Vec<String>,
    #[serde(default)] pub description: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Space {
    pub id: String, pub provider: String, pub model_version: String, pub dimensions: usize, pub metric: Metric,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all="snake_case")]
pub enum Metric { Cosine }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Representation { Raw, Projection }
impl Representation { pub fn key(self) -> &'static str { match self { Self::Raw => "raw", Self::Projection => "projection" } } }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VectorState {
    pub object_id: Id, pub space_id: String, pub representation: Representation,
    pub source_revision: u64, pub base: Vec<f32>, pub adaptive: Vec<f32>,
}
/// A separately reviewed, explicitly released view. Not automatically anonymous.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Projection {
    pub object_id: Id,
    pub source_revision: u64,
    pub title: String,
    pub summary: String,
    pub approved_by: String,
    pub approved_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<ArtifactRelease>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactRelease {
    pub id: Id,
    pub revision: u64,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub migrated: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApproveProjection { pub expected_revision: u64, pub title: String, pub summary: String }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag="visibility", rename_all="snake_case")]
pub enum ObjectView {
    Raw { object: KnowledgeObject },
    Projected { id: Id, revision: u64, title: String, summary: String },
}
impl ObjectView {
    pub fn id(&self) -> Id { match self { Self::Raw {object} => object.id, Self::Projected {id,..} => *id } }
    pub fn text(&self) -> String { match self { Self::Raw {object} => format!("{} {}", object.title, object.content), Self::Projected {title,summary,..} => format!("{} {}",title,summary) } }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoveRequest {
    pub expected_revision: u64, pub target_id: Id, pub space_id: String,
    pub direction: MoveDirection, pub strength: f32, pub dry_run: bool,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum MoveDirection { Towards, Away }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoveResult { pub object_id: Id, pub revision: u64, pub similarity_before: f32, pub similarity_after: f32, pub dry_run: bool }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Relation {
    pub id: Id,
    pub source: Id,
    pub target: Id,
    pub kind: String,
    pub representation: Representation,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub target_release: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_artifact_id: Option<Id>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateRelation { pub expected_revision: u64, pub target: Id, pub kind: String }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub id: Id, pub namespace: String, pub object_id: Option<Id>, pub revision: Option<u64>,
    pub actor: String, pub kind: String, pub time: DateTime<Utc>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchRequest { pub query: String, pub space_id: Option<String>, pub kind: Option<String>, pub limit: Option<usize>, pub mode: Option<SearchMode> }
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum SearchMode { Lexical, Semantic, Hybrid }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit { pub view: ObjectView, pub score: f32 }
/// Canonical snapshot: includes semantic state, projection and outgoing graph edges.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot { pub object: KnowledgeObject, pub vectors: Vec<VectorState>, pub projection: Option<Projection>, pub relations: Vec<Relation> }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevisionRequest { pub expected_revision: u64 }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestoreRequest { pub expected_revision: u64, pub from_revision: u64 }

pub fn validate_name(s: &str) -> Result<()> {
    if s.is_empty() || s.len() > 80 || !s.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-.:".contains(&c)) { return Err(Error::Invalid("invalid identifier".into())); }
    Ok(())
}
pub fn validate_content(d: &CreateObject, schema: &Schema) -> Result<()> {
    if d.title.trim().is_empty() || d.title.len()>512 || d.content.len()>262_144 || d.evidence.len()>128 || d.metadata.to_string().len()>65_536 { return Err(Error::Invalid("content limits or empty title".into())); }
    if !d.metadata.is_object() && !d.metadata.is_null() { return Err(Error::Invalid("metadata must be an object or null".into())); }
    if d.kind!=schema.kind || d.schema_version!=schema.version { return Err(Error::Invalid("schema mismatch".into())); }
    for key in &schema.required_metadata { if d.metadata.get(key).is_none() { return Err(Error::Invalid(format!("missing metadata key: {key}"))); } }
    if let (Some(a),Some(b))=(&d.valid_from,&d.valid_until) { if a>b { return Err(Error::Invalid("invalid validity interval".into())); } }
    if d.evidence.iter().any(|e| e.source.trim().is_empty() || e.source.len()>2048 || e.locator.as_ref().is_some_and(|s|s.len()>2048) || e.note.as_ref().is_some_and(|s|s.len()>4096)) { return Err(Error::Invalid("invalid evidence".into())); }
    Ok(())
}

// V0.2 extension contracts. Existing wire DTOs remain backwards compatible.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportRequest {
    pub name: String, pub media_type: String, pub text: String,
    #[serde(default)] pub sensitivity: Sensitivity,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphRequest { pub root: Id, pub depth: Option<usize>, pub limit: Option<usize> }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphResult { pub nodes: Vec<ObjectView>, pub edges: Vec<Relation>, pub truncated: bool }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TemporalSearchRequest { pub search: SearchRequest, pub valid_at: DateTime<Utc> }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResetSemanticRequest { pub expected_revision: u64, pub space_id: String, pub representation: Representation }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RevisionInfo { pub revision: u64, pub updated_at: DateTime<Utc>, pub archived: bool }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SequencedEvent { pub sequence: u64, pub event: Event }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventPage { pub events: Vec<SequencedEvent>, pub next_after: u64 }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpatialPoint { pub id: Id, pub x: f32, pub y: f32 }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpatialRequest { pub space_id: String, pub limit: Option<usize> }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpatialResult { pub points: Vec<SpatialPoint>, pub method: String }

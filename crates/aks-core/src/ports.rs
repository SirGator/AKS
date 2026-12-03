use aks_domain::*;

/// Canonical store. Implementations must make snapshot, revision and outbox atomic.
/// `commit` must check current revision and all dependencies inside its transaction.
pub trait Store: Send + Sync {
    fn get(&self, namespace: &str, id: Id) -> Result<Snapshot>;
    fn get_artifact(&self, namespace: &str, id: Id) -> Result<Snapshot>;
    /// Active snapshots ordered by ID after the exclusive cursor.
    fn scan_page(
        &self,
        namespace: &str,
        representation: Representation,
        after: Option<Id>,
        limit: usize,
    ) -> Result<Vec<Snapshot>>;
    /// Active snapshots ordered by most recent update, with ascending IDs for ties.
    fn recent(&self, namespace: &str, representation: Representation, limit: usize, offset: usize)
        -> Result<Vec<Snapshot>>;
    fn recent_artifacts(&self, namespace: &str, limit: usize, offset: usize) -> Result<Vec<Snapshot>>;
    fn commit(&self, previous: Option<u64>, next: &Snapshot, dependencies: &[(Id,u64)], event: &Event) -> Result<()>;
    fn history(&self, namespace: &str, id: Id, revision: u64) -> Result<Snapshot>;
    fn events(&self, namespace: &str, limit: usize) -> Result<Vec<Event>>;
    /// Archived records and revision metadata are owner-only at the application boundary.
    fn archived(&self, namespace: &str, limit: usize, offset: usize) -> Result<Vec<Snapshot>>;
    fn revisions(&self, namespace: &str, id: Id, before: Option<u64>, limit: usize) -> Result<Vec<RevisionInfo>>;
    fn events_after(&self, namespace: &str, after: u64, limit: usize) -> Result<Vec<SequencedEvent>>;
    fn schemas(&self, namespace: &str) -> Result<Vec<Schema>>;
    fn register_schema(&self, namespace: &str, schema: &Schema, event: &Event) -> Result<()>;
    fn spaces(&self, namespace: &str) -> Result<Vec<Space>>;
    fn register_space(&self, namespace: &str, space: &Space, event: &Event) -> Result<()>;
}
/// Implementations must declare whether text may leave the process. The default service
/// refuses all non-local providers; an explicit egress policy is needed for future adapters.
pub trait EmbeddingProvider: Send + Sync {
    fn descriptor(&self) -> Space;
    fn is_local(&self) -> bool;
    fn embed(&self, text: &str) -> Result<Vec<f32>>;
}
pub trait Policy: Send + Sync {
    fn allows(&self, principal: &Principal, operation: Operation, object: Option<&KnowledgeObject>) -> bool;
}
pub trait ProjectionProvider: Send + Sync {
    fn view(&self, object: &Snapshot) -> Result<ObjectView>;
}
pub trait SemanticStrategy: Send + Sync {
    fn move_vector(&self, from: &[f32], target: &[f32], direction: MoveDirection, strength: f32) -> Result<Vec<f32>>;
}
pub trait SearchStrategy: Send + Sync {
    fn score(&self, mode: SearchMode, query: &str, query_vec: &[f32], view: &ObjectView, candidate_vec: Option<&[f32]>) -> Result<f32>;
}
// Future ports intentionally not connected to production runtime yet.
pub trait ExtractionProvider: Send + Sync { fn extract(&self, media_type: &str, bytes: &[u8]) -> Result<Vec<CreateObject>>; }
pub trait VerificationProvider: Send + Sync { fn verify(&self, before: Option<&Snapshot>, after: &Snapshot) -> Result<()>; }
pub trait VectorIndex: Send + Sync { fn replace(&self, namespace: &str, state: &VectorState) -> Result<()>; fn remove(&self, namespace: &str, id: Id) -> Result<()>; }
pub trait EventConsumer: Send + Sync { fn handle(&self, event: &Event) -> Result<()>; }

/// New experiment providers are registered in trusted host code, never by uploading code via HTTP.
pub trait SpatialStrategy: Send + Sync {
    fn layout(&self, vectors: &[(Id, Vec<f32>)]) -> Result<Vec<SpatialPoint>>;
}
pub trait LearningStrategy: Send + Sync {
    /// A proposal is not an authorization to mutate canonical knowledge.
    fn propose(&self, visible: &[ObjectView]) -> Result<Vec<SemanticProposal>>;
}
#[derive(Debug, Clone)]
pub struct SemanticProposal { pub object: Id, pub target: Id, pub space: String, pub direction: MoveDirection, pub strength: f32 }

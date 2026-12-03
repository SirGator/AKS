//! Application extensions. All persistent writes still use KnowledgeService::commit.
use super::*;
use std::collections::{HashSet,VecDeque};

pub struct TextExtraction;
impl ExtractionProvider for TextExtraction {
    fn extract(&self, media_type: &str, bytes: &[u8]) -> Result<Vec<CreateObject>> {
        Ok(vec![self.extract_document(
            media_type,
            bytes,
            "Imported document",
        )?])
    }
}
impl TextExtraction {
    fn extract_document(&self, media_type: &str, bytes: &[u8], name: &str) -> Result<CreateObject> {
        if bytes.len() > 262_144 {
            return Err(Error::Limit);
        }
        if !matches!(
            media_type,
            "text/plain" | "text/markdown" | "application/json" | "text/csv"
        ) {
            return Err(Error::Invalid("unsupported media type".into()));
        }
        let text =
            std::str::from_utf8(bytes).map_err(|_| Error::Invalid("UTF-8 required".into()))?;
        let text = text.trim_start_matches('\u{feff}');
        if text.trim().is_empty() {
            return Err(Error::Invalid("empty document".into()));
        }
        if media_type == "application/json" {
            let mut value: serde_json::Value =
                serde_json::from_str(text).map_err(|_| Error::Invalid("invalid JSON".into()))?;
            if value.get("format").and_then(serde_json::Value::as_str) == Some("aks-object-v1") {
                let object = value
                    .as_object_mut()
                    .and_then(|export| export.remove("object"))
                    .ok_or_else(|| Error::Invalid("AKS export is missing its object".into()))?;
                return serde_json::from_value(object)
                    .map_err(|_| Error::Invalid("invalid AKS object export".into()));
            }
        }
        Ok(CreateObject {
            kind: "document".into(),
            schema_version: 1,
            title: name.into(),
            content: text.to_owned(),
            metadata: serde_json::json!({"media_type":media_type}),
            sensitivity: Sensitivity::Restricted,
            evidence: vec![],
            valid_from: None,
            valid_until: None,
        })
    }
}
impl KnowledgeService {
    pub fn import_preview(&self, p: &Principal, r: ImportRequest) -> Result<CreateObject> {
        self.authorize(p, Operation::Create, None)?;
        if r.name.trim().is_empty() || r.name.len() > 512 {
            return Err(Error::Invalid("invalid document name".into()));
        }
        let mut d = TextExtraction.extract_document(&r.media_type, r.text.as_bytes(), &r.name)?;
        d.sensitivity = r.sensitivity;
        validate_content(&d, &self.schema(&p.namespace, &d)?)?;
        Ok(d)
    }
    pub fn import_text(&self, p: &Principal, r: ImportRequest) -> Result<ObjectView> {
        self.create(p, self.import_preview(p, r)?)
    }
    pub fn archived(&self, p: &Principal, limit: usize) -> Result<Vec<KnowledgeObject>> {
        self.archived_page(p, limit, 0)
    }
    pub fn archived_page(
        &self,
        p: &Principal,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<KnowledgeObject>> {
        self.authorize(p, Operation::History, None)?;
        Ok(self
            .store
            .archived(&p.namespace, limit, offset)?
            .into_iter()
            .map(|snapshot| snapshot.object)
            .collect())
    }
    pub fn revision_list(&self,p:&Principal,id:Id,before:Option<u64>,limit:usize)->Result<Vec<RevisionInfo>>{
        self.authorize(p,Operation::History,None)?;self.store.get(&p.namespace,id)?;self.store.revisions(&p.namespace,id,before,limit)
    }
    pub fn event_page(&self,p:&Principal,after:u64,limit:usize)->Result<EventPage>{
        self.authorize(p,Operation::Audit,None)?;let events=self.store.events_after(&p.namespace,after,limit)?;
        let next_after=events.last().map(|e|e.sequence).unwrap_or(after);Ok(EventPage{events,next_after})
    }
    /// Directed breadth-first traversal. Never return an edge whose endpoint is not visible.
    pub fn graph(&self, p: &Principal, r: GraphRequest) -> Result<GraphResult> {
        self.graph_in(p, r, None)
    }
    pub fn graph_in(
        &self,
        p: &Principal,
        r: GraphRequest,
        rep: Option<Representation>,
    ) -> Result<GraphResult> {
        let depth = r.depth.unwrap_or(2).min(5);
        let limit = r.limit.unwrap_or(50).clamp(1, 200);
        let root = self.read_in(p, r.root, rep)?;
        let mut nodes = vec![root];
        let mut edges = vec![];
        let mut seen = HashSet::from([r.root]);
        let mut edge_ids = HashSet::new();
        let mut queue = VecDeque::from([(r.root, 0usize)]);
        let mut truncated = false;
        while let Some((id, d)) = queue.pop_front() {
            if d >= depth {
                continue;
            }
            for edge in self.relations_in(p, id, rep)? {
                if edges.len() >= 2000 {
                    truncated = true;
                    break;
                }
                if !seen.contains(&edge.target) {
                    if nodes.len() >= limit {
                        truncated = true;
                        continue;
                    }
                    match self.read_in(p, edge.target, rep) {
                        Ok(view) => {
                            seen.insert(edge.target);
                            nodes.push(view);
                            queue.push_back((edge.target, d + 1));
                        }
                        Err(Error::NotFound | Error::Forbidden) => continue,
                        Err(e) => return Err(e),
                    }
                }
                if edge_ids.insert(edge.id) {
                    edges.push(edge);
                }
            }
        }
        Ok(GraphResult {
            nodes,
            edges,
            truncated,
        })
    }
    /// Reset only the requested representation; cannot be used by a Cloud AI to reset raw vectors.
    pub fn reset_semantics(&self, p: &Principal, id: Id, r: ResetSemanticRequest) -> Result<u64> {
        self.reset_semantics_in(p, id, r, None)
    }
    pub fn reset_semantics_in(
        &self,
        p: &Principal,
        id: Id,
        r: ResetSemanticRequest,
        requested: Option<Representation>,
    ) -> Result<u64> {
        self.authorize(p, Operation::Move, None)?;
        let artifact = requested == Some(Representation::Projection);
        let rep = self.resolve_representation(p, requested)?;
        if (requested.is_some() || p.role != Role::Owner) && r.representation != rep {
            return Err(Error::Forbidden);
        }
        let old = self.visible_at(p, id, rep, artifact)?;
        Self::expected_in(&old, r.expected_revision, artifact)?;
        let mut next = old.clone();
        let v = next
            .vectors
            .iter_mut()
            .find(|v| v.space_id == r.space_id && v.representation == r.representation)
            .ok_or(Error::NotFound)?;
        v.adaptive = v.base.clone();
        self.bump(&mut next)?;
        if r.representation == Representation::Projection {
            Self::bump_release(&mut next)?;
        }
        self.commit(p, Some(&old), &next, &[], "semantic.reset")?;
        Self::revision_in(&next, artifact)
    }
    /// Owner-only visualization: projected coordinates can themselves expose private structure.
    pub fn spatial(&self,p:&Principal,r:SpatialRequest)->Result<SpatialResult>{
        self.authorize(p,Operation::History,None)?;self.provider(&p.namespace,&r.space_id)?;
        let limit = r.limit.unwrap_or(200).clamp(1, 500);
        let mut vectors = Vec::with_capacity(limit);
        let mut after = None;
        while vectors.len() < limit {
            let rows = self.store.scan_page(
                &p.namespace,
                Representation::Raw,
                after,
                SCAN_PAGE_SIZE,
            )?;
            let last_page = rows.len() < SCAN_PAGE_SIZE;
            after = rows.last().map(|snapshot| snapshot.object.id);
            let remaining = limit - vectors.len();
            vectors.extend(rows.into_iter().filter_map(|snapshot| {
                snapshot.vectors.into_iter()
                    .find(|vector| vector.space_id == r.space_id && vector.representation == Representation::Raw)
                    .map(|vector| (snapshot.object.id, vector.adaptive))
            }).take(remaining));
            if last_page {
                break;
            }
        }
        Ok(SpatialResult{points:AxisLayout.layout(&vectors)?,method:"two_highest_variance_axes_v1".into()})
    }
}
/// Deterministic lightweight visualization, not PCA/UMAP or a semantic distance guarantee.
pub struct AxisLayout;
impl SpatialStrategy for AxisLayout {
    fn layout(&self,vectors:&[(Id,Vec<f32>)])->Result<Vec<SpatialPoint>>{
        if vectors.is_empty(){return Ok(vec![]);}
        let dims=vectors[0].1.len();if dims==0||vectors.iter().any(|(_,v)|v.len()!=dims||v.iter().any(|x|!x.is_finite())){return Err(Error::Invalid("invalid spatial input".into()));}
        let n=vectors.len() as f64;
        let mut axes:Vec<(usize,f64)>= (0..dims).map(|i|{let mean=vectors.iter().map(|(_,v)|v[i] as f64).sum::<f64>()/n;let var=vectors.iter().map(|(_,v)|(v[i] as f64-mean).powi(2)).sum::<f64>()/n;(i,var)}).collect();
        axes.sort_by(|a,b|b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let x=axes[0].0;let y=axes.get(1).map(|p|p.0);
        Ok(vectors.iter().map(|(id,v)|SpatialPoint{id:*id,x:v[x],y:y.map(|i|v[i]).unwrap_or(0.)}).collect())
    }
}

//! Application facade: every user-facing read and mutation passes policy checks.
pub mod ports;
pub mod strategies;
pub mod extensions;
use aks_domain::*;
use chrono::Utc;
use ports::*;
use strategies::*;
use std::{collections::HashMap, sync::Arc};

pub const DEFAULT_SPACE: &str = "baseline-v1";
const SCAN_PAGE_SIZE: usize = 64;
const MAX_SPACES: usize = 8;

pub struct KnowledgeService {
    store: Arc<dyn Store>, policy: Arc<dyn Policy>, projection: Arc<dyn ProjectionProvider>,
    plasticity: Arc<dyn SemanticStrategy>, searcher: Arc<dyn SearchStrategy>,
    verifier: Arc<dyn VerificationProvider>, providers: HashMap<String, Arc<dyn EmbeddingProvider>>,
}
impl KnowledgeService {
    pub fn new(store: Arc<dyn Store>, providers: Vec<Arc<dyn EmbeddingProvider>>) -> Result<Self> {
        let mut map=HashMap::new();
        for p in providers {
            let s=p.descriptor(); validate_name(&s.id)?;
            if !p.is_local() || s.dimensions==0 || s.dimensions>4096 || map.contains_key(&s.id) {return Err(Error::Invalid("unsafe or duplicate embedding provider".into()));}
            map.insert(s.id,p);
        }
        if !map.contains_key(DEFAULT_SPACE) {return Err(Error::Invalid("default embedding provider required".into()));}
        Ok(Self{store,policy:Arc::new(DefaultPolicy),projection:Arc::new(ReviewedProjection),plasticity:Arc::new(BoundedPlasticity),searcher:Arc::new(HybridSearch),verifier:Arc::new(InvariantVerifier),providers:map})
    }
    /// Only trusted host code may install strategies; never exposed to API callers.
    pub fn with_strategies(mut self,plasticity:Arc<dyn SemanticStrategy>,searcher:Arc<dyn SearchStrategy>)->Self {self.plasticity=plasticity; self.searcher=searcher; self}
    fn authorize(&self,p:&Principal,op:Operation,o:Option<&KnowledgeObject>)->Result<()> {
        validate_name(&p.namespace)?;
        if !self.policy.allows(p,op,o) {return Err(Error::Forbidden);} Ok(())
    }
    fn event(&self,p:&Principal,kind:&str,o:Option<&KnowledgeObject>)->Event {Event{id:Id::new_v4(),namespace:p.namespace.clone(),object_id:o.map(|x|x.id),revision:o.map(|x|x.revision),actor:p.id.clone(),kind:kind.into(),time:Utc::now()}}
    fn rep(&self,p:&Principal)->Representation {if self.policy.allows(p,Operation::ReadRaw,None){Representation::Raw}else{Representation::Projection}}
    fn read_operation(rep: Representation) -> Operation {
        match rep {
            Representation::Raw => Operation::ReadRaw,
            Representation::Projection => Operation::ReadProjection,
        }
    }
    pub fn authorize_representation(&self, p: &Principal, rep: Representation) -> Result<()> {
        self.authorize(p, Self::read_operation(rep), None)
    }
    fn resolve_representation(
        &self,
        p: &Principal,
        rep: Option<Representation>,
    ) -> Result<Representation> {
        let rep = rep.unwrap_or_else(|| self.rep(p));
        self.authorize_representation(p, rep)?;
        Ok(rep)
    }
    fn view_in(&self, p: &Principal, s: &Snapshot, rep: Representation) -> Result<ObjectView> {
        if s.object.archived
            || !self
                .policy
                .allows(p, Self::read_operation(rep), Some(&s.object))
        {
            return Err(Error::NotFound);
        }
        match rep {
            Representation::Raw => Ok(ObjectView::Raw {
                object: s.object.clone(),
            }),
            Representation::Projection => self.projection.view(s),
        }
    }
    fn view(&self, p: &Principal, s: &Snapshot) -> Result<ObjectView> {
        self.view_in(p, s, self.rep(p))
    }
    fn visible_in(&self, p: &Principal, id: Id, rep: Representation) -> Result<Snapshot> {
        self.visible_at(p, id, rep, false)
    }
    fn visible(&self, p: &Principal, id: Id) -> Result<Snapshot> {
        self.visible_in(p, id, self.rep(p))
    }
    fn release(s: &Snapshot) -> Result<&ArtifactRelease> {
        s.projection
            .as_ref()
            .and_then(|projection| projection.release.as_ref())
            .ok_or(Error::NotFound)
    }
    fn get_in(&self, p: &Principal, id: Id, artifact: bool) -> Result<Snapshot> {
        if artifact {
            self.store.get_artifact(&p.namespace, id)
        } else {
            self.store.get(&p.namespace, id)
        }
    }
    fn visible_at(
        &self,
        p: &Principal,
        id: Id,
        rep: Representation,
        artifact: bool,
    ) -> Result<Snapshot> {
        let snapshot = self.get_in(p, id, artifact)?;
        self.view_in(p, &snapshot, rep)?;
        Ok(snapshot)
    }
    fn output_view(
        &self,
        p: &Principal,
        s: &Snapshot,
        rep: Representation,
        artifact: bool,
    ) -> Result<ObjectView> {
        let mut view = self.view_in(p, s, rep)?;
        if artifact {
            let release = Self::release(s)?;
            if let ObjectView::Projected { id, revision, .. } = &mut view {
                *id = release.id;
                *revision = release.revision;
            }
        }
        Ok(view)
    }
    fn revision_in(s: &Snapshot, artifact: bool) -> Result<u64> {
        if artifact {
            Ok(Self::release(s)?.revision)
        } else {
            Ok(s.object.revision)
        }
    }
    fn expected_in(s: &Snapshot, revision: u64, artifact: bool) -> Result<()> {
        if Self::revision_in(s, artifact)? != revision {
            return Err(Error::Conflict);
        }
        Ok(())
    }
    fn bump_release(s: &mut Snapshot) -> Result<()> {
        if let Some(release) = s
            .projection
            .as_mut()
            .and_then(|projection| projection.release.as_mut())
        {
            release.revision = release.revision.checked_add(1).ok_or(Error::Limit)?;
            release.updated_at = s.object.updated_at;
        }
        Ok(())
    }
    fn expected(&self,s:&Snapshot,r:u64)->Result<()> {if s.object.revision!=r {Err(Error::Conflict)}else{Ok(())}}
    fn bump(&self,s:&mut Snapshot)->Result<()> {
        s.object.revision=s.object.revision.checked_add(1).ok_or(Error::Limit)?; s.object.updated_at=Utc::now();
        for v in &mut s.vectors{v.source_revision=s.object.revision;}
        if let Some(p)=&mut s.projection {p.source_revision=s.object.revision;}
        Ok(())
    }
    fn commit(&self,p:&Principal,before:Option<&Snapshot>,next:&Snapshot,deps:&[(Id,u64)],kind:&str)->Result<()> {
        self.verifier.verify(before,next)?;
        // Independent dimensional and drift invariants, even for custom algorithms.
        for v in &next.vectors {
            let d=self.provider(&p.namespace,&v.space_id)?.descriptor();
            if v.base.len()!=d.dimensions || cosine(&v.base,&v.adaptive)? < 0.5-1e-5 {return Err(Error::Invalid("dimensions or maximum drift exceeded".into()));}
        }
        self.store.commit(before.map(|s|s.object.revision),next,deps,&self.event(p,kind,Some(&next.object)))
    }
    pub fn schemas(&self,p:&Principal)->Result<Vec<Schema>> {
        // Schema names/metadata requirements are not exposed to restricted clients.
        self.authorize(p,Operation::ReadRaw,None)?; self.all_schemas(&p.namespace)
    }
    fn all_schemas(&self,ns:&str)->Result<Vec<Schema>> {
        let mut s:Vec<Schema>=["document","note","claim","hypothesis","concept","code","task","event","person","artifact","dataset","observation"].into_iter().map(|k|Schema{kind:k.into(),version:1,required_metadata:vec![],description:"Built-in open metadata schema".into()}).collect();
        s.extend(self.store.schemas(ns)?); Ok(s)
    }
    fn schema(&self,ns:&str,data:&CreateObject)->Result<Schema>{self.all_schemas(ns)?.into_iter().find(|s|s.kind==data.kind&&s.version==data.schema_version).ok_or(Error::Invalid("unknown object schema".into()))}
    pub fn register_schema(&self,p:&Principal,s:Schema)->Result<Schema>{
        self.authorize(p,Operation::ManageSchema,None)?;validate_name(&s.kind)?;
        if s.version==0 || s.required_metadata.len()>64 || s.description.len()>4096 {return Err(Error::Invalid("invalid schema".into()));}
        for k in &s.required_metadata{validate_name(k)?;}
        if self.all_schemas(&p.namespace)?.iter().any(|x|x.kind==s.kind&&x.version==s.version){return Err(Error::Conflict);}
        self.store.register_schema(&p.namespace,&s,&self.event(p,"schema.registered",None))?;Ok(s)
    }
    fn all_spaces(&self,ns:&str)->Result<Vec<Space>> {
        let mut s=vec![self.providers.get(DEFAULT_SPACE).ok_or(Error::Internal)?.descriptor()];s.extend(self.store.spaces(ns)?);Ok(s)
    }
    pub fn spaces(&self,p:&Principal)->Result<Vec<Space>> {
        self.authorize(p,Operation::ReadProjection,None)?;self.all_spaces(&p.namespace)
    }
    pub fn register_space(&self,p:&Principal,id:&str)->Result<Space>{
        self.authorize(p,Operation::ManageSpace,None)?;
        if self.all_spaces(&p.namespace)?.iter().any(|s|s.id==id){return Err(Error::Conflict);}
        if self.all_spaces(&p.namespace)?.len()>=MAX_SPACES{return Err(Error::Limit);}
        let s=self.providers.get(id).ok_or(Error::Invalid("provider not installed".into()))?.descriptor();
        self.store.register_space(&p.namespace,&s,&self.event(p,"space.registered",None))?;Ok(s)
    }
    fn provider(&self,ns:&str,id:&str)->Result<&Arc<dyn EmbeddingProvider>>{
        let expected=self.all_spaces(ns)?.into_iter().find(|s|s.id==id).ok_or(Error::Invalid("unknown space".into()))?;
        let p=self.providers.get(id).ok_or(Error::Unavailable)?;let d=p.descriptor();
        if d.provider!=expected.provider||d.model_version!=expected.model_version||d.dimensions!=expected.dimensions||d.metric!=expected.metric{return Err(Error::Unavailable);}
        Ok(p)
    }
    fn embedding(&self,p:&dyn EmbeddingProvider,text:&str)->Result<Vec<f32>>{let v=normalize(p.embed(text)?)?;if v.len()!=p.descriptor().dimensions{return Err(Error::Invalid("provider dimension mismatch".into()));}Ok(v)}
    fn vector_states(&self,s:&Snapshot,r:Representation)->Result<Vec<VectorState>> {
        let o=&s.object;
        let text=match r{Representation::Raw=>format!("{} {}",o.title,o.content),Representation::Projection=>self.projection.view(s)?.text()};
        self.all_spaces(&o.namespace)?.iter().map(|space|{
            let p=self.provider(&o.namespace,&space.id)?;
            let base=self.embedding(p.as_ref(),&text)?;
            Ok(VectorState{object_id:o.id,space_id:space.id.clone(),representation:r,source_revision:o.revision,adaptive:base.clone(),base})
        }).collect()
    }
    pub fn create(&self,p:&Principal,d:CreateObject)->Result<ObjectView>{
        self.authorize(p,Operation::Create,None)?;validate_content(&d,&self.schema(&p.namespace,&d)?)?;
        let now=Utc::now();let o=KnowledgeObject{id:Id::new_v4(),namespace:p.namespace.clone(),revision:1,kind:d.kind,schema_version:d.schema_version,title:d.title,content:d.content,metadata:d.metadata,sensitivity:d.sensitivity,evidence:d.evidence,valid_from:d.valid_from,valid_until:d.valid_until,created_at:now,updated_at:now,archived:false};
        let mut s=Snapshot{object:o,vectors:vec![],projection:None,relations:vec![]};s.vectors=self.vector_states(&s,Representation::Raw)?;
        self.commit(p,None,&s,&[],"object.created")?;self.view(p,&s)
    }
    pub fn read(&self, p: &Principal, id: Id) -> Result<ObjectView> {
        self.read_in(p, id, None)
    }
    pub fn read_in(
        &self,
        p: &Principal,
        id: Id,
        rep: Option<Representation>,
    ) -> Result<ObjectView> {
        let artifact = rep == Some(Representation::Projection);
        let rep = self.resolve_representation(p, rep)?;
        let snapshot = self.get_in(p, id, artifact)?;
        self.output_view(p, &snapshot, rep, artifact)
    }
    pub fn edit(&self,p:&Principal,id:Id,req:EditObject)->Result<ObjectView>{
        self.authorize(p,Operation::Edit,None)?;let old=self.visible(p,id)?;self.authorize(p,Operation::Edit,Some(&old.object))?;self.expected(&old,req.expected_revision)?;
        let d=req.data;validate_content(&d,&self.schema(&p.namespace,&d)?)?;
        // Local AI cannot lower classification; release is a separate owner operation.
        if p.role!=Role::Owner && d.sensitivity!=old.object.sensitivity{return Err(Error::Forbidden);}
        let mut s=old.clone(); self.bump(&mut s)?;let o=&mut s.object;
        o.kind=d.kind;o.schema_version=d.schema_version;o.title=d.title;o.content=d.content;o.metadata=d.metadata;o.sensitivity=d.sensitivity;o.evidence=d.evidence;o.valid_from=d.valid_from;o.valid_until=d.valid_until;
        // Any raw edit revokes reviewed views, derived vectors and projected outgoing edges.
        s.projection=None;s.relations.retain(|r|r.representation==Representation::Raw);
        s.vectors=self.vector_states(&s,Representation::Raw)?;
        self.commit(p,Some(&old),&s,&[],"object.edited")?;self.view(p,&s)
    }
    pub fn projection_for_review(&self, p: &Principal, id: Id) -> Result<Option<Projection>> {
        self.authorize(p, Operation::ReviewProjection, None)?;
        Ok(self.visible_in(p, id, Representation::Raw)?.projection)
    }

    pub fn approve_projection(
        &self,
        p: &Principal,
        id: Id,
        r: ApproveProjection,
    ) -> Result<Projection> {
        self.authorize(p, Operation::ReviewProjection, None)?;
        let old = self.visible(p, id)?;
        self.expected(&old, r.expected_revision)?;
        if r.title.trim().is_empty()
            || r.title.len() > 512
            || r.summary.trim().is_empty()
            || r.summary.len() > 8192
        {
            return Err(Error::Invalid("invalid projection".into()));
        }
        let mut s = old.clone();
        self.bump(&mut s)?;
        let approved_at = s.object.updated_at;
        let released = Projection {
            object_id: id,
            source_revision: s.object.revision,
            title: r.title,
            summary: r.summary,
            approved_by: p.id.clone(),
            approved_at,
            release: Some(ArtifactRelease {
                id: Id::new_v4(),
                revision: 1,
                updated_at: approved_at,
                migrated: false,
            }),
        };
        s.projection = Some(released.clone());
        s.vectors
            .retain(|v| v.representation == Representation::Raw);
        s.relations
            .retain(|r| r.representation == Representation::Raw);
        let vectors = self.vector_states(&s, Representation::Projection)?;
        s.vectors.extend(vectors);
        self.commit(p, Some(&old), &s, &[], "projection.approved")?;
        Ok(released)
    }
    pub fn revoke_projection(&self,p:&Principal,id:Id,r:RevisionRequest)->Result<u64>{
        self.authorize(p,Operation::ReviewProjection,None)?;let old=self.visible(p,id)?;self.expected(&old,r.expected_revision)?;
        let mut s=old.clone();self.bump(&mut s)?;s.projection=None;s.vectors.retain(|v|v.representation==Representation::Raw);s.relations.retain(|r|r.representation==Representation::Raw);
        self.commit(p,Some(&old),&s,&[],"projection.revoked")?;Ok(s.object.revision)
    }
    pub fn list(&self, p: &Principal, limit: usize) -> Result<Vec<ObjectView>> {
        self.list_in(p, limit, None)
    }
    pub fn list_in(
        &self,
        p: &Principal,
        limit: usize,
        rep: Option<Representation>,
    ) -> Result<Vec<ObjectView>> {
        self.list_page_in(p, limit, 0, rep)
    }
    pub fn list_page_in(
        &self,
        p: &Principal,
        limit: usize,
        offset: usize,
        rep: Option<Representation>,
    ) -> Result<Vec<ObjectView>> {
        let artifact = rep == Some(Representation::Projection);
        let rep = self.resolve_representation(p, rep)?;
        let limit = limit.clamp(1, 100);
        let rows = if artifact {
            self.store.recent_artifacts(&p.namespace, limit, offset)?
        } else {
            self.store.recent(&p.namespace, rep, limit, offset)?
        };
        let mut out = Vec::with_capacity(rows.len());
        for snapshot in rows {
            match self.output_view(p, &snapshot, rep, artifact) {
                Ok(view) => out.push(view),
                Err(Error::NotFound | Error::Forbidden) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(out)
    }
    pub fn search(&self, p: &Principal, r: SearchRequest) -> Result<Vec<SearchHit>> {
        self.search_at(p, r, None)
    }
    pub fn search_at(
        &self,
        p: &Principal,
        r: SearchRequest,
        valid_at: Option<chrono::DateTime<Utc>>,
    ) -> Result<Vec<SearchHit>> {
        self.search_in(p, r, valid_at, None)
    }
    pub fn search_in(
        &self,
        p: &Principal,
        r: SearchRequest,
        valid_at: Option<chrono::DateTime<Utc>>,
        rep: Option<Representation>,
    ) -> Result<Vec<SearchHit>> {
        let artifact = rep == Some(Representation::Projection);
        let rep = self.resolve_representation(p, rep)?;
        if r.query.trim().is_empty() || r.query.len() > 4096 {
            return Err(Error::Invalid("invalid query".into()));
        }
        let space = r.space_id.as_deref().unwrap_or(DEFAULT_SPACE);
        // Kind is raw metadata, never available as a restricted query filter.
        if rep == Representation::Projection && (r.kind.is_some() || valid_at.is_some()) {
            return Err(Error::Forbidden);
        }
        let mode = r.mode.unwrap_or(SearchMode::Hybrid);
        let query_vector = if matches!(mode, SearchMode::Lexical) {
            Vec::new()
        } else {
            self.embedding(self.provider(&p.namespace, space)?.as_ref(), &r.query)?
        };
        let limit = r.limit.unwrap_or(20).clamp(1, 100);
        let mut hits: Vec<SearchHit> = Vec::with_capacity(limit);
        let mut after = None;
        loop {
            let rows = self
                .store
                .scan_page(&p.namespace, rep, after, SCAN_PAGE_SIZE)?;
            let last_page = rows.len() < SCAN_PAGE_SIZE;
            after = rows.last().map(|snapshot| snapshot.object.id);
            for snapshot in rows {
                if r.kind
                    .as_ref()
                    .is_some_and(|kind| kind != &snapshot.object.kind)
                {
                    continue;
                }
                if valid_at.as_ref().is_some_and(|time| {
                    snapshot
                        .object
                        .valid_from
                        .as_ref()
                        .is_some_and(|start| start > time)
                        || snapshot
                            .object
                            .valid_until
                            .as_ref()
                            .is_some_and(|end| end < time)
                }) {
                    continue;
                }
                let view = match self.output_view(p, &snapshot, rep, artifact) {
                    Ok(view) => view,
                    Err(Error::NotFound | Error::Forbidden) => continue,
                    Err(error) => return Err(error),
                };
                let vector = snapshot
                    .vectors
                    .iter()
                    .find(|vector| vector.space_id == space && vector.representation == rep)
                    .map(|vector| vector.adaptive.as_slice());
                let score = self
                    .searcher
                    .score(mode, &r.query, &query_vector, &view, vector)?;
                if !score.is_finite() {
                    return Err(Error::Internal);
                }
                if score <= 0.0 {
                    continue;
                }
                let position = hits
                    .binary_search_by(|hit| {
                        score
                            .total_cmp(&hit.score)
                            .then_with(|| hit.view.id().cmp(&view.id()))
                    })
                    .unwrap_or_else(|position| position);
                if position < limit {
                    if hits.len() == limit {
                        hits.pop();
                    }
                    hits.insert(position, SearchHit { view, score });
                }
            }
            if last_page {
                return Ok(hits);
            }
        }
    }
    pub fn move_object(&self, p: &Principal, id: Id, r: MoveRequest) -> Result<MoveResult> {
        self.move_in(p, id, r, None)
    }
    pub fn move_in(
        &self,
        p: &Principal,
        id: Id,
        r: MoveRequest,
        rep: Option<Representation>,
    ) -> Result<MoveResult> {
        self.authorize(p, Operation::Move, None)?;
        let artifact = rep == Some(Representation::Projection);
        let rep = self.resolve_representation(p, rep)?;
        if id == r.target_id {
            return Err(Error::Invalid("cannot move towards self".into()));
        }
        let old = self.visible_at(p, id, rep, artifact)?;
        let target = self.visible_at(p, r.target_id, rep, artifact)?;
        Self::expected_in(&old, r.expected_revision, artifact)?;
        self.provider(&p.namespace, &r.space_id)?;
        let find = |s: &Snapshot| {
            s.vectors
                .iter()
                .position(|v| v.space_id == r.space_id && v.representation == rep)
                .ok_or(Error::Invalid("space not indexed for object".into()))
        };
        let i = find(&old)?;
        let t = &target.vectors[find(&target)?].adaptive;
        let v = &old.vectors[i];
        if !r.strength.is_finite() || !(0.0..=0.25).contains(&r.strength) {
            return Err(Error::Invalid("strength out of bounds".into()));
        }
        let new =
            normalize(
                self.plasticity
                    .move_vector(&v.adaptive, t, r.direction, r.strength)?,
            )?;
        let before = cosine(&v.adaptive, t)?;
        let after = cosine(&new, t)?;
        if (matches!(r.direction, MoveDirection::Towards) && after + 1e-5 < before)
            || (matches!(r.direction, MoveDirection::Away) && after - 1e-5 > before)
        {
            return Err(Error::Invalid("unexpected movement".into()));
        }
        if cosine(&v.base, &new)? < 0.5 - 1e-5 {
            return Err(Error::Invalid("maximum drift exceeded".into()));
        }
        let mut s = old.clone();
        s.vectors[i].adaptive = new;
        if !r.dry_run {
            self.bump(&mut s)?;
            if rep == Representation::Projection {
                Self::bump_release(&mut s)?;
            }
            self.commit(
                p,
                Some(&old),
                &s,
                &[(target.object.id, target.object.revision)],
                "semantic.moved",
            )?;
        }
        Ok(MoveResult {
            object_id: id,
            revision: Self::revision_in(&s, artifact)?,
            similarity_before: before,
            similarity_after: after,
            dry_run: r.dry_run,
        })
    }
    pub fn relate(&self, p: &Principal, id: Id, r: CreateRelation) -> Result<Relation> {
        self.relate_in(p, id, r, None)
    }
    pub fn relate_in(
        &self,
        p: &Principal,
        id: Id,
        r: CreateRelation,
        rep: Option<Representation>,
    ) -> Result<Relation> {
        self.authorize(p, Operation::Relate, None)?;
        let artifact = rep == Some(Representation::Projection);
        let rep = self.resolve_representation(p, rep)?;
        let old = self.visible_at(p, id, rep, artifact)?;
        let target = self.visible_at(p, r.target, rep, artifact)?;
        Self::expected_in(&old, r.expected_revision, artifact)?;
        validate_name(&r.kind)?;
        if id == r.target {
            return Err(Error::Invalid("self relation".into()));
        }
        if old.relations.iter().any(|x| {
            x.target == target.object.id
                && x.kind == r.kind
                && x.representation == rep
                && Self::edge_matches_target(x, &target)
        }) {
            return Err(Error::Conflict);
        }
        if old
            .relations
            .iter()
            .filter(|edge| edge.representation == rep)
            .count()
            >= 1024
        {
            return Err(Error::Limit);
        }
        let edge = Relation {
            id: Id::new_v4(),
            source: old.object.id,
            target: target.object.id,
            kind: r.kind,
            representation: rep,
            created_at: Utc::now(),
            target_release: if rep == Representation::Projection {
                target.projection.as_ref().map(|p| p.approved_at)
            } else {
                None
            },
            target_artifact_id: if rep == Representation::Projection {
                Some(Self::release(&target)?.id)
            } else {
                None
            },
        };
        let mut s = old.clone();
        self.bump(&mut s)?;
        if rep == Representation::Projection {
            Self::bump_release(&mut s)?;
        }
        s.relations.push(edge.clone());
        self.commit(
            p,
            Some(&old),
            &s,
            &[(target.object.id, target.object.revision)],
            "relation.created",
        )?;
        if artifact {
            Self::artifact_edge(edge, id, &target)
        } else {
            Ok(edge)
        }
    }
    pub fn remove_relation(
        &self,
        p: &Principal,
        id: Id,
        edge: Id,
        r: RevisionRequest,
    ) -> Result<u64> {
        self.remove_relation_in(p, id, edge, r, None)
    }
    pub fn remove_relation_in(
        &self,
        p: &Principal,
        id: Id,
        edge: Id,
        r: RevisionRequest,
        requested: Option<Representation>,
    ) -> Result<u64> {
        self.authorize(p, Operation::Relate, None)?;
        let artifact = requested == Some(Representation::Projection);
        let rep = self.resolve_representation(p, requested)?;
        let old = self.visible_at(p, id, rep, artifact)?;
        Self::expected_in(&old, r.expected_revision, artifact)?;
        let exclusive = requested.is_some() || p.role != Role::Owner;
        let mut s = old.clone();
        let index = s
            .relations
            .iter()
            .position(|relation| {
                relation.id == edge && (!exclusive || relation.representation == rep)
            })
            .ok_or(Error::NotFound)?;
        let removed = s.relations.remove(index);
        self.bump(&mut s)?;
        if removed.representation == Representation::Projection {
            Self::bump_release(&mut s)?;
        }
        self.commit(p, Some(&old), &s, &[], "relation.removed")?;
        Self::revision_in(&s, artifact)
    }
    pub fn relations(&self, p: &Principal, id: Id) -> Result<Vec<Relation>> {
        self.relations_in(p, id, None)
    }
    pub fn relations_in(
        &self,
        p: &Principal,
        id: Id,
        requested: Option<Representation>,
    ) -> Result<Vec<Relation>> {
        let artifact = requested == Some(Representation::Projection);
        let rep = self.resolve_representation(p, requested)?;
        let snapshot = self.visible_at(p, id, rep, artifact)?;
        let exclusive = requested.is_some() || rep == Representation::Projection;
        let mut out = Vec::new();
        for relation in snapshot.relations {
            if exclusive && relation.representation != rep {
                continue;
            }
            match self.visible_in(p, relation.target, rep) {
                Ok(target) if Self::edge_matches_target(&relation, &target) => {
                    if artifact {
                        out.push(Self::artifact_edge(relation, id, &target)?);
                    } else {
                        out.push(relation);
                    }
                }
                Ok(_) | Err(Error::NotFound | Error::Forbidden) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(out)
    }
    fn edge_matches_target(edge: &Relation, target: &Snapshot) -> bool {
        if edge.representation == Representation::Raw {
            return true;
        }
        let Some(projection) = &target.projection else {
            return false;
        };
        let Some(release) = &projection.release else {
            return false;
        };
        match edge.target_artifact_id {
            Some(id) => id == release.id,
            None => release.migrated && edge.target_release == Some(projection.approved_at),
        }
    }
    fn artifact_edge(mut edge: Relation, source: Id, target: &Snapshot) -> Result<Relation> {
        edge.source = source;
        edge.target = Self::release(target)?.id;
        edge.target_release = None;
        edge.target_artifact_id = None;
        Ok(edge)
    }
    pub fn reindex(&self, p: &Principal, id: Id, r: RevisionRequest) -> Result<u64> {
        self.authorize(p, Operation::ManageSpace, None)?;
        let old = self.visible(p, id)?;
        self.expected(&old, r.expected_revision)?;
        let mut s = old.clone();
        self.bump(&mut s)?;
        let mut vectors = self.vector_states(&s, Representation::Raw)?;
        if s.projection.is_some() {
            vectors.extend(self.vector_states(&s, Representation::Projection)?);
        }
        // Keep adaptive state for unchanged registered spaces; new spaces receive base.
        for v in &mut vectors {
            if let Some(prev) = s.vectors.iter().find(|x| {
                x.space_id == v.space_id && x.representation == v.representation && x.base == v.base
            }) {
                v.adaptive = prev.adaptive.clone();
            }
        }
        let projected = |snapshot: &Snapshot| {
            snapshot
                .vectors
                .iter()
                .filter(|v| v.representation == Representation::Projection)
                .count()
        };
        let changed = vectors
            .iter()
            .filter(|v| v.representation == Representation::Projection)
            .any(|v| {
                !old.vectors.iter().any(|previous| {
                    previous.representation == Representation::Projection
                        && previous.space_id == v.space_id
                        && previous.base == v.base
                        && previous.adaptive == v.adaptive
                })
            });
        s.vectors = vectors;
        if changed || projected(&old) != projected(&s) {
            Self::bump_release(&mut s)?;
        }
        self.commit(p, Some(&old), &s, &[], "object.reindexed")?;
        Ok(s.object.revision)
    }
    pub fn archive(&self,p:&Principal,id:Id,r:RevisionRequest)->Result<u64>{
        self.authorize(p,Operation::Archive,None)?;let old=self.visible(p,id)?;self.expected(&old,r.expected_revision)?;let mut s=old.clone();self.bump(&mut s)?;s.object.archived=true;s.projection=None;s.vectors.retain(|v|v.representation==Representation::Raw);s.relations.retain(|r|r.representation==Representation::Raw);
        self.commit(p,Some(&old),&s,&[],"object.archived")?;Ok(s.object.revision)
    }
    pub fn restore(&self,p:&Principal,id:Id,r:RestoreRequest)->Result<ObjectView>{
        self.authorize(p,Operation::Restore,None)?;let old=self.store.get(&p.namespace,id)?;self.expected(&old,r.expected_revision)?;
        let mut s=self.store.history(&p.namespace,id,r.from_revision)?;s.object.revision=old.object.revision;self.bump(&mut s)?;s.object.archived=false;
        // Historical approval must never silently become a new release.
        s.projection=None;s.vectors.retain(|v|v.representation==Representation::Raw);s.relations.retain(|r|r.representation==Representation::Raw);
        // Historical raw edges remain valid when their targets are archived.
        // Relation reads hide those edges until the targets are restored.
        let mut deps = Vec::with_capacity(s.relations.len());
        for edge in &s.relations {
            let target = self.store.get(&p.namespace, edge.target)?;
            deps.push((target.object.id, target.object.revision));
        }
        self.commit(p,Some(&old),&s,&deps,"object.restored")?;self.view(p,&s)
    }
    pub fn history(&self,p:&Principal,id:Id,rev:u64)->Result<Snapshot>{self.authorize(p,Operation::History,None)?;self.store.history(&p.namespace,id,rev)}
    pub fn audit(&self,p:&Principal,limit:usize)->Result<Vec<Event>>{self.authorize(p,Operation::Audit,None)?;self.store.events(&p.namespace,limit.clamp(1,100))}
}

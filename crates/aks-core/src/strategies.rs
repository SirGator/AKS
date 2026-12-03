use aks_domain::*;
use crate::ports::*;
use std::collections::HashSet;

pub struct DefaultPolicy;
impl Policy for DefaultPolicy {
    fn allows(&self,p:&Principal,op:Operation,o:Option<&KnowledgeObject>)->bool {
        if o.is_some_and(|x|x.namespace!=p.namespace) { return false; }
        use Operation::*;
        match p.role {
            Role::Owner=>true,
            Role::LocalAi=>matches!(op,ReadRaw|ReadProjection|Create|Edit),
            Role::CloudAi=>matches!(op,ReadProjection|Move|Relate),
            Role::Reader=>matches!(op,ReadProjection),
        }
    }
}
pub struct ReviewedProjection;
impl ProjectionProvider for ReviewedProjection {
    fn view(&self,s:&Snapshot)->Result<ObjectView>{
        let p=s.projection.as_ref().ok_or(Error::NotFound)?;
        if s.object.archived || p.object_id!=s.object.id || p.source_revision!=s.object.revision {return Err(Error::NotFound);}
        Ok(ObjectView::Projected{id:s.object.id,revision:s.object.revision,title:p.title.clone(),summary:p.summary.clone()})
    }
}
pub fn normalize(mut v:Vec<f32>)->Result<Vec<f32>>{
    if v.is_empty() || v.iter().any(|x|!x.is_finite()) {return Err(Error::Invalid("invalid vector".into()));}
    let n=v.iter().map(|x|(*x as f64).powi(2)).sum::<f64>().sqrt();
    if n<1e-12 {return Err(Error::Invalid("zero vector".into()));}
    for x in &mut v {*x=(*x as f64/n) as f32;}
    Ok(v)
}
pub fn cosine(a:&[f32],b:&[f32])->Result<f32>{
    if a.len()!=b.len() || a.is_empty(){return Err(Error::Invalid("vector dimensions".into()));}
    if a.iter().chain(b).any(|x|!x.is_finite()){return Err(Error::Invalid("nonfinite vector".into()));}
    let (dot,aa,bb)=a.iter().zip(b).fold((0.0f64,0.0f64,0.0f64),|(d,x,y),(u,v)|{let (u,v)=(*u as f64,*v as f64);(d+u*v,x+u*u,y+v*v)});
    if aa<=1e-24||bb<=1e-24{return Err(Error::Invalid("zero vector".into()));}
    Ok((dot/(aa*bb).sqrt()).clamp(-1.,1.) as f32)
}
pub struct BoundedPlasticity;
impl SemanticStrategy for BoundedPlasticity {
    fn move_vector(&self,from:&[f32],target:&[f32],direction:MoveDirection,strength:f32)->Result<Vec<f32>>{
        if !strength.is_finite() || !(0.0..=0.25).contains(&strength) {return Err(Error::Invalid("strength must be 0..0.25".into()));}
        let before=cosine(from,target)?;
        let factor=match direction{MoveDirection::Towards=>strength,MoveDirection::Away=>-strength};
        let next=normalize(from.iter().zip(target).map(|(a,b)|a+factor*b).collect())?;
        let after=cosine(&next,target)?;
        if (factor>0. && after+1e-5<before)||(factor<0. && after-1e-5>before){return Err(Error::Invalid("unexpected movement".into()));}
        Ok(next)
    }
}
fn tokens(s:&str)->HashSet<String>{s.split(|c:char|!c.is_alphanumeric()).filter(|s|!s.is_empty()).map(str::to_lowercase).collect()}
pub struct HybridSearch;
impl SearchStrategy for HybridSearch {
    fn score(&self,mode:SearchMode,query:&str,q:&[f32],view:&ObjectView,v:Option<&[f32]>)->Result<f32>{
        let qt=tokens(query);let vt=tokens(&view.text());
        let lex=qt.intersection(&vt).count() as f32 / qt.len().max(1) as f32;
        let sem=if matches!(mode,SearchMode::Lexical){0.}else{match v {Some(v)=>cosine(q,v)?.max(0.),None=>0.}};
        Ok(match mode{SearchMode::Lexical=>lex,SearchMode::Semantic=>sem,SearchMode::Hybrid=>0.55*lex+0.45*sem})
    }
}
pub struct InvariantVerifier;
impl VerificationProvider for InvariantVerifier {
    fn verify(&self, before: Option<&Snapshot>, after: &Snapshot) -> Result<()> {
        let o = &after.object;
        if let Some(old) = before {
            if old.object.id != o.id
                || old.object.namespace != o.namespace
                || old.object.created_at != o.created_at
                || old.object.revision.checked_add(1) != Some(o.revision)
            {
                return Err(Error::Invalid("identity or revision invariant".into()));
            }
        } else if o.revision != 1 {
            return Err(Error::Invalid("initial revision".into()));
        }
        if after.vectors.iter().any(|v| {
            v.object_id != o.id
                || v.source_revision != o.revision
                || v.base.len() != v.adaptive.len()
                || cosine(&v.base, &v.adaptive).is_err()
        }) {
            return Err(Error::Invalid("vector invariant".into()));
        }
        if let Some(projection) = &after.projection {
            if projection.object_id != o.id
                || projection.source_revision != o.revision
                || o.archived
                || !projection
                    .release
                    .as_ref()
                    .is_some_and(|release| release.id != o.id && release.revision > 0)
            {
                return Err(Error::Invalid("projection invariant".into()));
            }
        }
        if after
            .relations
            .iter()
            .any(|r| r.source != o.id || r.target == o.id)
        {
            return Err(Error::Invalid("relation invariant".into()));
        }
        Ok(())
    }
}

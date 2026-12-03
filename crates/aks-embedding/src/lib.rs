//! Deterministic local lexical vector baseline, not a trained semantic model.
use aks_core::{ports::EmbeddingProvider,strategies::normalize};
use aks_domain::*;
use reqwest::{blocking::Client, redirect::Policy};
use std::time::Duration;

pub struct HashEmbedding { id:String, dimensions:usize, bigrams:bool }
impl Default for HashEmbedding {fn default()->Self{Self{id:"baseline-v1".into(),dimensions:256,bigrams:true}}}
impl HashEmbedding {pub fn alternate()->Self{Self{id:"lexical-wide-v1".into(),dimensions:512,bigrams:false}}}
fn hash(s:&str)->u64{s.as_bytes().iter().fold(0xcbf29ce484222325u64,|h,b|(h^u64::from(*b)).wrapping_mul(0x100000001b3))}
impl EmbeddingProvider for HashEmbedding {
    fn descriptor(&self)->Space{Space{id:self.id.clone(),provider:"local-feature-hash".into(),model_version:if self.bigrams{"word-bigram-v1"}else{"word-v1"}.into(),dimensions:self.dimensions,metric:Metric::Cosine}}
    fn is_local(&self)->bool{true}
    fn embed(&self,text:&str)->Result<Vec<f32>>{
        let mut v=vec![0.;self.dimensions];let words:Vec<String>=text.split(|c:char|!c.is_alphanumeric()).filter(|s|!s.is_empty()).map(str::to_lowercase).take(100_000).collect();
        let mut add=|s:&str,w:f32|{let h=hash(s);v[(h%self.dimensions as u64) as usize]+=if h>>63==0{w}else{-w};};
        for s in &words{add(s,1.);}
        if self.bigrams{for pair in words.windows(2){add(&format!("{} {}",pair[0],pair[1]),0.5);}}
        if v.iter().all(|x|*x==0.){v[0]=1.;}
        normalize(v)
    }
}

/// Opt-in local Ollama adapter. The destination is fixed to IPv4 loopback;
/// redirects and proxy discovery are disabled.
/// The operator is responsible for ensuring the local daemon/model never forwards data.
pub struct OllamaEmbedding { space:Space, model:String, client:Client }
impl OllamaEmbedding {
    pub fn new(model:String,model_version:String,dimensions:usize)->Result<Self>{
        if model.is_empty() || model.len()>128 || model_version.is_empty() || dimensions==0 || dimensions>4096 {return Err(Error::Invalid("invalid Ollama configuration".into()));}
        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|_| Error::Unavailable)?;
        Ok(Self{space:Space{id:"ollama-local-v1".into(),provider:format!("ollama:{model}"),model_version,dimensions,metric:Metric::Cosine},model,client})
    }
}
impl EmbeddingProvider for OllamaEmbedding {
    fn descriptor(&self)->Space{self.space.clone()}
    fn is_local(&self)->bool{true}
    fn embed(&self,text:&str)->Result<Vec<f32>>{
        let response = self.client.post("http://127.0.0.1:11434/api/embed")
            .json(&serde_json::json!({"model":self.model,"input":text,"truncate":false}))
            .send()
            .map_err(|_| Error::Unavailable)?;
        if !response.status().is_success() {
            return Err(Error::Unavailable);
        }
        let body:serde_json::Value=response.json().map_err(|_|Error::Unavailable)?;
        let rows=body.get("embeddings").and_then(|v|v.as_array()).ok_or(Error::Unavailable)?;
        if rows.len()!=1{return Err(Error::Unavailable);}
        let v:Vec<f32>=serde_json::from_value(rows[0].clone()).map_err(|_|Error::Unavailable)?;
        if v.len()!=self.space.dimensions{return Err(Error::Unavailable);}normalize(v)
    }
}

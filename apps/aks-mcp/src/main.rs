//! Minimal local MCP stdio bridge, protocol 2024-11-05. No network listener.
//! All tools use the server's artifact API and expose released projections.
use reqwest::{blocking::Client, redirect::Policy};
use serde_json::{json,Value};
use std::{io::{self,BufRead,Write}, time::Duration};
const MAX_LINE:usize=1_048_576;
fn schema(props:Value,required:Value)->Value{json!({"type":"object","properties":props,"required":required,"additionalProperties":false})}
fn tools()->Value{json!([
 {"name":"aks_search","description":"Search released knowledge artifacts","inputSchema":schema(json!({"query":{"type":"string"},"mode":{"type":"string","enum":["lexical","semantic","hybrid"]},"limit":{"type":"integer","minimum":1,"maximum":100}}),json!(["query"]))},
 {"name":"aks_read","description":"Read a released knowledge artifact","inputSchema":schema(json!({"id":{"type":"string"}}),json!(["id"]))},
 {"name":"aks_graph","description":"Traverse released artifact relations","inputSchema":schema(json!({"root":{"type":"string"},"depth":{"type":"integer"},"limit":{"type":"integer"}}),json!(["root"]))},
 {"name":"aks_move","description":"Simulate or apply a bounded semantic change; server enforces role and revision","inputSchema":schema(json!({"id":{"type":"string"},"target_id":{"type":"string"},"expected_revision":{"type":"integer"},"space_id":{"type":"string"},"direction":{"enum":["towards","away"]},"strength":{"type":"number"},"dry_run":{"type":"boolean"}}),json!(["id","target_id","expected_revision","space_id","direction","strength","dry_run"]))}
])}
fn id(v:&Value,key:&str)->Result<String,String>{let x=v.get(key).and_then(Value::as_str).ok_or_else(||"missing UUID".to_owned())?;uuid::Uuid::parse_str(x).map(|id|id.to_string()).map_err(|_|"invalid UUID".into())}
fn call(client:&Client,base:&str,token:&str,name:&str,mut a:Value)->Result<Value,String>{
    if !a.is_object(){return Err("arguments must be object".into());}
    let request=match name {
        "aks_search"=>client.post(format!("{base}/search")).json(&a),
        "aks_read"=>client.get(format!("{base}/objects/{}",id(&a,"id")?)),
        "aks_graph"=>client.post(format!("{base}/graph")).json(&a),
        "aks_move"=>{let object=id(&a,"id")?;a.as_object_mut().ok_or("invalid arguments")?.remove("id");client.post(format!("{base}/objects/{object}/move")).json(&a)},
        _=>return Err("unknown tool".into())
    };
    let response = request.bearer_auth(token).send().map_err(|_| "AKS server unavailable")?;
    if !response.status().is_success() {
        return Err(format!("AKS HTTP {}", response.status().as_u16()));
    }
    response.json().map_err(|_| "invalid server response".into())
}
fn reply(id:Value,result:Value)->Value{json!({"jsonrpc":"2.0","id":id,"result":result})}
fn error(id:Value,code:i32,message:&str)->Value{json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})}
fn main()->Result<(),Box<dyn std::error::Error>>{
    let token=std::env::var("AKS_MCP_TOKEN")?;
    let port:u16=std::env::var("AKS_MCP_PORT").unwrap_or_else(|_|"8080".into()).parse()?;
    let base=format!("http://127.0.0.1:{port}/v1/artifacts");
    let client = Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(30))
        .build()?;
    let stdin=io::stdin();let mut input=stdin.lock();let mut output=io::stdout().lock();let mut ready=false;
    loop {
        let mut bytes=Vec::new();let n=std::io::Read::take(&mut input,(MAX_LINE+1) as u64).read_until(b'\n',&mut bytes)?;
        if n == 0 {
            break;
        }
        if n > MAX_LINE {
            return Err("MCP line too large".into());
        }
        let response=match serde_json::from_slice::<Value>(&bytes){
            Err(_)=>Some(error(Value::Null,-32700,"Parse error")),
            Ok(v)=>{let id=v.get("id").cloned();let method=v.get("method").and_then(Value::as_str).unwrap_or("");
                if v.get("jsonrpc").and_then(Value::as_str)!=Some("2.0")||!v.is_object(){Some(error(id.unwrap_or(Value::Null),-32600,"Invalid request"))}
                else if id.is_none(){None}
                else{let id=id.unwrap_or(Value::Null);let p=v.get("params").cloned().unwrap_or(json!({}));Some(match method {
                    "initialize"=>{ready=true;reply(id,json!({"protocolVersion":"2024-11-05","capabilities":{"tools":{}},"serverInfo":{"name":"aks-mcp","version":env!("CARGO_PKG_VERSION")}}))},
                    "ping"=>reply(id,json!({})),
                    "tools/list" if ready=>reply(id,json!({"tools":tools()})),
                    "tools/call" if ready=>{let name=p.get("name").and_then(Value::as_str).unwrap_or("");let args=p.get("arguments").cloned().unwrap_or(json!({}));let (text,is_error)=match call(&client,&base,&token,name,args){Ok(v)=>(v.to_string(),false),Err(e)=>(e,true)};reply(id,json!({"content":[{"type":"text","text":text}],"isError":is_error}))},
                    _=>error(id,-32601,"Method not available")
                })}}
        };
        if let Some(r)=response{serde_json::to_writer(&mut output,&r)?;output.write_all(b"\n")?;output.flush()?;}
    }Ok(())
}
